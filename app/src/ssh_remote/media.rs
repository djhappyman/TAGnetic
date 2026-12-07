//! Playback requests use their own SSH transport. The decoder consumes encoded
//! pages on a producer thread and never performs I/O on the audio callback.
use super::{
    bootstrap, password, start_transport, Helper, RemoteError, RemoteHello, RemoteSessions,
    SshTarget, State, WebviewWindow, CONNECT_DEADLINE, PROTOCOL, REQUEST_DEADLINE,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    ffi::{OsStr, OsString},
    io::{self, Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{Arc, Mutex as StdMutex},
    time::Duration,
};
use tagrex_player::{Player, StreamTrack};
use tokio::{
    runtime::Handle,
    sync::{watch, Mutex},
    time::timeout,
};

const PAGE_BYTES: usize = 512 * 1024;
pub(super) const METHODS: [&str; 3] = ["media.open", "media.read", "media.close"];

pub(super) struct Access {
    target: SshTarget,
    config: Option<OsString>,
    login: Option<password::Login>,
    managed: bool,
    lane: Mutex<Option<Arc<Lane>>>,
}

impl Access {
    pub(super) fn new(
        target: SshTarget,
        config: Option<&OsStr>,
        login: Option<password::Login>,
        managed: bool,
    ) -> Self {
        Self {
            target,
            config: config.map(OsStr::to_owned),
            login,
            managed,
            lane: Mutex::new(None),
        }
    }

    async fn lane(&self, closed: &watch::Sender<bool>) -> Result<Arc<Lane>, RemoteError> {
        let mut current = self.lane.lock().await;
        if let Some(lane) = current.as_ref() {
            if !*lane.closed.borrow() {
                return Ok(lane.clone());
            }
        }
        let lane = self.new_lane(closed).await?;
        *current = Some(lane.clone());
        Ok(lane)
    }

    pub(super) async fn new_lane(
        &self,
        closed: &watch::Sender<bool>,
    ) -> Result<Arc<Lane>, RemoteError> {
        let config = self.config.as_deref();
        let mut helper = if self.managed {
            bootstrap::start_media_lane(&self.target, config, self.login.as_ref()).await?
        } else {
            let (mut helper, _askpass) =
                start_transport(&self.target, config, self.login.clone(), None).await?;
            hello(&mut helper).await?;
            return Ok(Arc::new(Lane::new(helper, closed.subscribe())));
        };
        hello(&mut helper).await?;
        Ok(Arc::new(Lane::new(helper, closed.subscribe())))
    }
}

async fn hello(helper: &mut Helper) -> Result<(), RemoteError> {
    let reply = timeout(
        CONNECT_DEADLINE,
        helper.exchange("hello", json!({"protocol": PROTOCOL})),
    )
    .await
    .map_err(|_| RemoteError::timed_out())??;
    let hello: RemoteHello = serde_json::from_value(reply?).map_err(|_| RemoteError::protocol())?;
    if hello.protocol == PROTOCOL && METHODS.iter().all(|method| has(&hello, method)) {
        Ok(())
    } else {
        Err(RemoteError::new(
            "remote.playback_helper",
            "Update the SSH helper to play audio from this server",
        ))
    }
}

pub(super) fn has(hello: &RemoteHello, method: &str) -> bool {
    hello.capabilities.iter().any(|entry| entry == method)
}

pub(super) struct Lane {
    helper: Mutex<Option<Helper>>,
    parent: watch::Receiver<bool>,
    closed: watch::Sender<bool>,
}
impl Lane {
    fn new(helper: Helper, parent: watch::Receiver<bool>) -> Self {
        Self {
            helper: Mutex::new(Some(helper)),
            parent,
            closed: watch::channel(false).0,
        }
    }

    pub(super) async fn request(
        &self,
        method: &'static str,
        params: Value,
    ) -> Result<Value, RemoteError> {
        let mut parent = self.parent.clone();
        let cancelled = async {
            let _ = parent.wait_for(|closed| *closed).await;
        };
        let exchange = async {
            let mut slot = self.helper.lock().await;
            let mut helper = slot.take().ok_or_else(RemoteError::disconnected)?;
            let mut guard = super::ExchangeGuard {
                closed: &self.closed,
                synced: false,
            };
            let result = if method == "workspace.call" {
                helper.exchange_workspace(&params).await?
            } else {
                helper.exchange(method, params).await?
            };
            *slot = Some(helper);
            guard.synced = true;
            result
        };
        tokio::select! {
            biased;
            _ = cancelled => Err(RemoteError::disconnected()),
            reply = timeout(REQUEST_DEADLINE, exchange) => reply.unwrap_or_else(|_| Err(RemoteError::timed_out())),
        }
    }
}

#[derive(Deserialize)]
struct Opened {
    stream: u32,
    bytes: u64,
}

#[derive(Deserialize)]
struct Page {
    offset: u64,
    data: String,
    eof: bool,
}

struct Reader {
    lane: Arc<Lane>,
    runtime: Handle,
    opened: Opened,
    offset: u64,
    page_offset: u64,
    page: Vec<u8>,
    read_error: Arc<StdMutex<Option<String>>>,
}

impl Reader {
    fn refill(&mut self) -> io::Result<()> {
        let offset = self.offset / PAGE_BYTES as u64 * PAGE_BYTES as u64;
        let response = self
            .runtime
            .block_on(self.lane.request(
                "media.read",
                json!({
                    "stream": self.opened.stream, "offset": offset, "length": PAGE_BYTES,
                }),
            ))
            .map_err(|err| io::Error::other(err.message))?;
        let page: Page = serde_json::from_value(response).map_err(io::Error::other)?;
        let want = (self.opened.bytes - offset).min(PAGE_BYTES as u64);
        if page.offset != offset
            || page.eof != (offset + want == self.opened.bytes)
            || page.data.len() != (want as usize).div_ceil(3) * 4
        {
            return Err(io::Error::other("Invalid audio range from the SSH helper"));
        }
        let data = STANDARD.decode(page.data).map_err(io::Error::other)?;
        if data.len() as u64 != want {
            return Err(io::Error::other(
                "Incomplete audio range from the SSH helper",
            ));
        }
        self.page_offset = offset;
        self.page = data;
        Ok(())
    }
}

impl Read for Reader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if *self.lane.parent.borrow() {
            let error = "The SSH connection closed";
            *self
                .read_error
                .lock()
                .unwrap_or_else(|failure| failure.into_inner()) = Some(error.to_owned());
            return Err(io::Error::other(error));
        }
        if self.offset >= self.opened.bytes || output.is_empty() {
            return Ok(0);
        }
        if !(self.page_offset..self.page_offset + self.page.len() as u64).contains(&self.offset) {
            self.refill().inspect_err(|error| {
                *self
                    .read_error
                    .lock()
                    .unwrap_or_else(|failure| failure.into_inner()) = Some(error.to_string());
            })?;
        }
        let start = (self.offset - self.page_offset) as usize;
        let bytes = &self.page[start..];
        let count = bytes.len().min(output.len());
        output[..count].copy_from_slice(&bytes[..count]);
        self.offset += count as u64;
        Ok(count)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.offset = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(delta) => self.offset.checked_add_signed(delta),
            SeekFrom::End(delta) => self.opened.bytes.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid audio seek"))?;
        Ok(self.offset)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let lane = self.lane.clone();
        let stream = self.opened.stream;
        self.runtime.spawn(async move {
            let _ = lane.request("media.close", json!({"stream": stream})).await;
        });
    }
}

#[tauri::command]
pub(crate) async fn ssh_remote_play(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    player: State<'_, Player>,
    connection_id: u32,
    path: String,
    duration_secs: Option<f64>,
    next: bool,
) -> Result<(), RemoteError> {
    super::main_window(&window)?;
    let session = sessions.session(connection_id)?;
    let access = session.media.as_ref().ok_or_else(|| {
        RemoteError::new(
            "remote.playback_helper",
            "Update the SSH helper to play audio from this server",
        )
    })?;
    let intent = {
        let mut current = sessions
            .playback_intent
            .lock()
            .map_err(|_| RemoteError::disconnected())?;
        if !next {
            *current = current.wrapping_add(1);
        }
        *current
    };
    let lane = access.lane(&session.closed).await?;
    let response = lane.request("media.open", json!({"path": path})).await?;
    let opened: Opened = serde_json::from_value(response).map_err(|_| RemoteError::protocol())?;
    let size = opened.bytes;
    let read_error = Arc::new(StdMutex::new(None));
    let reader = Reader {
        lane,
        runtime: Handle::current(),
        opened,
        offset: 0,
        page_offset: 0,
        page: Vec::new(),
        read_error: read_error.clone(),
    };
    let current = sessions
        .playback_intent
        .lock()
        .map_err(|_| RemoteError::disconnected())?;
    if *session.closed.borrow() || *current != intent {
        return Ok(());
    }
    let duration = duration_secs
        .and_then(|secs| Duration::try_from_secs_f64(secs).ok())
        .unwrap_or_default();
    let track = StreamTrack {
        path: PathBuf::from(path),
        size,
        duration,
        reader: Box::new(reader),
        read_error,
    };
    let result = if next {
        player.set_next_stream(track)
    } else {
        player.play_stream(track)
    };
    result.map_err(|err| RemoteError::new("remote.playback", err.to_string()))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires a configured disposable loopback SSH helper with a long WAV fixture"]
    async fn remote_media_uses_a_separate_transport_and_seeks_by_range() {
        let host = std::env::var("TAGNETIC_TEST_SSH_HOST").unwrap();
        let config = std::env::var_os("TAGNETIC_DEV_SSH_CONFIG").unwrap();
        let target = SshTarget {
            host,
            user: None,
            port: None,
        };
        let sessions = RemoteSessions::default();
        let connected = sessions
            .connect(&target, Some(&config), None, None)
            .await
            .unwrap();
        let id = connected.connection_id;
        let session = sessions.session(id).unwrap();
        let root = &connected.hello.roots[0];
        let path = format!("{root}/stream.wav");
        let lane = session
            .media
            .as_ref()
            .unwrap()
            .lane(&session.closed)
            .await
            .unwrap();
        let opened: Opened = serde_json::from_value(
            lane.request("media.open", json!({"path":path}))
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(opened.bytes > PAGE_BYTES as u64 * 4);
        let size = opened.bytes;
        assert!(session
            .request(
                "media.read",
                json!({"stream":opened.stream,"offset":0,"length":1})
            )
            .await
            .is_err());
        let runtime = Handle::current();
        let fetch = tokio::task::spawn_blocking(move || {
            let mut reader = Reader {
                lane,
                runtime,
                opened,
                offset: 0,
                page_offset: 0,
                page: Vec::new(),
                read_error: Default::default(),
            };
            let mut first = [0; 4];
            reader.read_exact(&mut first).unwrap();
            assert_eq!(&first, b"RIFF");
            assert_eq!(reader.page.len(), PAGE_BYTES);
            reader.seek(SeekFrom::End(-16)).unwrap();
            let mut tail = [0; 16];
            reader.read_exact(&mut tail).unwrap();
            assert_eq!(reader.offset, size);
            assert!(reader.page_offset > PAGE_BYTES as u64);
        });
        let scan = session
            .request("scan", json!({"path":root,"limit":1}))
            .await
            .unwrap();
        assert_eq!(scan["files"][0]["path"], path);
        fetch.await.unwrap();
        sessions.disconnect(id).unwrap();
    }
}
