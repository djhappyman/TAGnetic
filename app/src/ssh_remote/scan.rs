//! One recursive scan cursor per SSH session, with bounded delivery to the webview.
use super::{RemoteError, Session, MAX_FRAME_BYTES, REQUEST_DEADLINE};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::Read,
    sync::{Arc, Mutex},
    time::Duration,
};
use tagrex_commands::TrackDto;
use tauri::ipc::Channel;
use tokio::{sync::watch, time::timeout};

const FIRST_PAGE_ROWS: usize = 64;
const DEFAULT_PAGE_ROWS: usize = 128;
const MAX_PAGE_ROWS: usize = 256;
const MAX_IN_FLIGHT_ROWS: usize = 512;
const MAX_IN_FLIGHT_PAGES: u32 = 4;

pub(super) fn page_rows(advertised_max: Option<usize>) -> usize {
    advertised_max
        .unwrap_or(DEFAULT_PAGE_ROWS)
        .clamp(1, MAX_PAGE_ROWS)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    files: Vec<TrackDto>,
    next_cursor: Option<String>,
    scanned: u64,
    skipped: u64,
    done: bool,
}

#[derive(Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Event {
    Page {
        scan_id: u32,
        sequence: u32,
        files: Vec<TrackDto>,
        scanned: u64,
        skipped: u64,
        done: bool,
        ack_required: bool,
    },
    Stopped {
        scan_id: u32,
    },
    Failed {
        scan_id: u32,
        error: RemoteError,
    },
}

#[derive(Default, PartialEq)]
enum Flow {
    #[default]
    Running,
    Awaiting(u32),
    Stopped,
    Finished,
}

struct Job {
    id: u32,
    flow: watch::Sender<Flow>,
}

impl Job {
    fn stop(&self) -> bool {
        self.end(Flow::Stopped)
    }

    fn finish(&self) -> bool {
        self.end(Flow::Finished)
    }

    fn end(&self, terminal: Flow) -> bool {
        self.flow.send_if_modified(|flow| {
            if matches!(flow, Flow::Stopped | Flow::Finished) {
                return false;
            }
            *flow = terminal;
            true
        })
    }
}

#[derive(Default)]
struct Current {
    last_id: u32,
    job: Option<Arc<Job>>,
}

#[derive(Default)]
pub(super) struct Scans {
    current: Mutex<Current>,
    cursor_owner: tokio::sync::Mutex<()>,
}

impl Scans {
    pub(super) fn start(
        session: Arc<Session>,
        path: String,
        on_event: Channel<Event>,
    ) -> Result<u32, RemoteError> {
        if *session.closed.borrow() {
            return Err(RemoteError::disconnected());
        }
        let job = {
            let mut current = session
                .scans
                .current
                .lock()
                .map_err(|_| RemoteError::disconnected())?;
            current.last_id = current.last_id.checked_add(1).ok_or_else(|| {
                RemoteError::new(
                    "remote.scan_limit",
                    "Reconnect before starting another scan.",
                )
            })?;
            let job = Arc::new(Job {
                id: current.last_id,
                flow: watch::channel(Flow::default()).0,
            });
            if let Some(previous) = current.job.replace(job.clone()) {
                previous.stop();
            }
            job
        };
        let scan_id = job.id;
        tauri::async_runtime::spawn(async move {
            let result = run(&session, &job, &path, &on_event).await;
            let terminal = match result {
                Err(error) if job.finish() => Some(Event::Failed { scan_id, error }),
                _ if *job.flow.borrow() == Flow::Stopped => Some(Event::Stopped { scan_id }),
                _ => None,
            };
            if let Ok(mut current) = session.scans.current.lock() {
                if current
                    .job
                    .as_ref()
                    .is_some_and(|active| active.id == scan_id)
                {
                    current.job.take();
                }
            }
            if let Some(event) = terminal {
                let _ = on_event.send(event);
            }
        });
        Ok(scan_id)
    }

    pub(super) fn stop(&self, scan_id: u32) -> bool {
        self.job(scan_id).is_some_and(|job| job.stop())
    }

    pub(super) fn acknowledge(&self, scan_id: u32, sequence: u32) -> bool {
        self.job(scan_id).is_some_and(|job| {
            job.flow.send_if_modified(|flow| {
                if *flow != Flow::Awaiting(sequence) {
                    return false;
                }
                *flow = Flow::Running;
                true
            })
        })
    }

    fn job(&self, scan_id: u32) -> Option<Arc<Job>> {
        self.current
            .lock()
            .ok()?
            .job
            .as_ref()
            .filter(|job| job.id == scan_id)
            .cloned()
    }
}

async fn run(
    session: &Session,
    job: &Job,
    path: &str,
    on_event: &Channel<Event>,
) -> Result<(), RemoteError> {
    let mut closed = session.closed.subscribe();
    let mut stopped = job.flow.subscribe();
    // A new job wakes the previous one immediately. The helper supports one
    // cursor, so inherit the lane only after the previous job cleans its cursor.
    let _cursor_owner = tokio::select! {
        biased;
        _ = stopped.wait_for(|flow| *flow == Flow::Stopped) => return Ok(()),
        _ = closed.wait_for(|closed| *closed) => return Err(RemoteError::disconnected()),
        owner = session.scans.cursor_owner.lock() => owner,
    };
    let mut cursor = None;
    let result = pump(session, job, path, on_event, &mut cursor).await;
    // A transmitted request stays alive until its reply or transport deadline.
    // Dropping it earlier would sacrifice the verified SSH connection.
    if let Some(cursor) = cursor {
        let _ = session
            .request("scan.cancel", json!({ "cursor": cursor }))
            .await;
    }
    result
}

fn scan_page(response: Value) -> Result<Page, RemoteError> {
    if let Some(encoding) = response.get("encoding") {
        if encoding != "gzip" {
            return Err(RemoteError::protocol());
        }
        let encoded = response["data"]
            .as_str()
            .ok_or_else(RemoteError::protocol)?;
        let compressed = STANDARD
            .decode(encoded)
            .map_err(|_| RemoteError::protocol())?;
        let mut decoded = Vec::new();
        GzDecoder::new(compressed.as_slice())
            .take(MAX_FRAME_BYTES as u64 + 1)
            .read_to_end(&mut decoded)
            .map_err(|_| RemoteError::protocol())?;
        if decoded.len() > MAX_FRAME_BYTES {
            return Err(RemoteError::protocol());
        }
        return serde_json::from_slice(&decoded).map_err(|_| RemoteError::protocol());
    }
    serde_json::from_value(response).map_err(|_| RemoteError::protocol())
}

async fn pump(
    session: &Session,
    job: &Job,
    path: &str,
    on_event: &Channel<Event>,
    cursor: &mut Option<String>,
) -> Result<(), RemoteError> {
    let mut sequence = 0_u32;
    let mut scanned = 0;
    let mut skipped = 0;
    let page_rows = session.scan_page_rows;
    let pages_in_flight = ((MAX_IN_FLIGHT_ROWS / page_rows) as u32).min(MAX_IN_FLIGHT_PAGES);
    while *job.flow.borrow() != Flow::Stopped {
        let (method, limit) = if sequence == 0 {
            ("scan", FIRST_PAGE_ROWS.min(page_rows))
        } else if session.scan_compact {
            ("scan.compact", MAX_IN_FLIGHT_ROWS)
        } else {
            ("scan", page_rows)
        };
        let mut params = json!({ "path": path, "limit": limit });
        if let Some(cursor) = cursor.as_ref() {
            params["cursor"] = json!(cursor);
        }
        let page = scan_page(session.request(method, params).await?)?;
        if page.done == page.next_cursor.is_some()
            || page
                .next_cursor
                .as_ref()
                .is_some_and(|cursor| cursor.is_empty())
            || page.files.len() > limit
            || page.scanned < scanned
            || page.skipped < skipped
        {
            return Err(RemoteError::protocol());
        }
        *cursor = page.next_cursor;
        if *job.flow.borrow() == Flow::Stopped {
            return Ok(());
        }
        sequence = sequence.checked_add(1).ok_or_else(RemoteError::protocol)?;
        scanned = page.scanned;
        skipped = page.skipped;
        let ack_required =
            !page.done && (session.scan_compact || sequence.is_multiple_of(pages_in_flight));
        if ack_required {
            let awaiting = job.flow.send_if_modified(|flow| {
                if *flow != Flow::Running {
                    return false;
                }
                *flow = Flow::Awaiting(sequence);
                true
            });
            if !awaiting {
                return Ok(());
            }
        }
        if page.done && !job.finish() {
            return Ok(());
        }
        on_event
            .send(Event::Page {
                scan_id: job.id,
                sequence,
                files: page.files,
                scanned,
                skipped,
                done: page.done,
                ack_required,
            })
            .map_err(|_| RemoteError::disconnected())?;
        if page.done {
            return Ok(());
        }
        if ack_required {
            wait_for_credit(session, job, REQUEST_DEADLINE).await?;
        }
    }
    Ok(())
}

async fn wait_for_credit(
    session: &Session,
    job: &Job,
    deadline: Duration,
) -> Result<(), RemoteError> {
    let mut flow = job.flow.subscribe();
    let mut closed = session.closed.subscribe();
    tokio::select! {
        biased;
        _ = closed.wait_for(|closed| *closed) => Err(RemoteError::disconnected()),
        acknowledged = timeout(deadline, flow.wait_for(|state| !matches!(state, Flow::Awaiting(_)))) => {
            if acknowledged.is_err() {
                return Err(RemoteError::new(
                    "remote.scan_view_timeout",
                    "The file view stopped accepting results. Open the folder again to rescan.",
                ));
            }
            Ok(())
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::ssh_remote::{Helper, RemoteSessions, SshTarget};
    use serde_json::Value;
    use std::collections::HashSet;
    use tauri::ipc::InvokeResponseBody;
    use tokio::{
        process::Command,
        sync::{mpsc, Mutex as AsyncMutex, Semaphore},
    };

    const TEST_DEADLINE: Duration = Duration::from_secs(4);
    const PAGES_IN_FLIGHT: u32 = 4;

    fn fixture(page_rows: usize) -> Arc<Session> {
        fixture_with_compact(page_rows, false)
    }

    fn fixture_with_compact(page_rows: usize, scan_compact: bool) -> Arc<Session> {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            r#"
                id=0
                scans=0
                cancelled=no
                while IFS= read -r request; do
                    id=$((id+1))
                    case "$request" in
                        *'"method":"scan.cancel"'*)
                            cancelled=yes
                            result='{"cancelled":true}'
                            ;;
                        *'"path":"/after"'*)
                            if [ "$cancelled" != yes ]; then exit 1; fi
                            result='{"files":[],"scanned":0,"skipped":0,"done":true,"nextCursor":null}'
                            ;;
                        *'"method":"browse"'*)
                            result="{\"scans\":$scans,\"cancelled\":\"$cancelled\"}"
                            ;;
                        *)
                            scans=$((scans+1))
                            if [ "$scans" -eq 1 ]; then
                                case "$request" in *'"limit":64'*) ;; *) exit 1;; esac
                            else
                                case "$request" in *'"limit":'"$1"*'"cursor"'*|*'"cursor"'*'"limit":'"$1"*) ;; *) exit 1;; esac
                                case "$request" in *'"method":"'"$2"'"'*) ;; *) exit 1;; esac
                            fi
                            if [ "$scans" -eq 5 ]; then
                                result='{"files":[],"scanned":5,"skipped":1,"done":true,"nextCursor":null}'
                            else
                                result="{\"files\":[{\"path\":\"/music/$scans.flac\",\"format\":\"FLAC\",\"tags\":{}}],\"scanned\":$scans,\"skipped\":0,\"done\":false,\"nextCursor\":\"scan-1\"}"
                            fi
                            ;;
                    esac
                    printf '{"jsonrpc":"2.0","id":%d,"result":%s}\n' "$id" "$result"
                done
            "#,
        ]);
        let continuation = if scan_compact {
            ("scan.compact", MAX_IN_FLIGHT_ROWS)
        } else {
            ("scan", page_rows)
        };
        command.args(["fixture", &continuation.1.to_string(), continuation.0]);
        Arc::new(Session {
            helper: AsyncMutex::new(Some(Helper::start(command).unwrap())),
            closed: watch::channel(false).0,
            pending: Semaphore::new(2),
            scans: Scans::default(),
            artwork_reads: super::super::artwork::Reads::new(false),
            scan_page_rows: page_rows,
            scan_compact,
            media: None,
            file_preferences: None,
            agent_stage: false,
            open_folder_agents: false,
            open_folder_release_receipts: false,
            open_folder_grouped_stage: false,
            _permit: Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap(),
        })
    }

    fn frontend() -> (Channel<Event>, mpsc::UnboundedReceiver<Value>) {
        let (send, receive) = mpsc::unbounded_channel();
        let on_event = Channel::new(move |event| {
            let InvokeResponseBody::Json(json) = event else {
                panic!("expected a JSON scan event");
            };
            send.send(serde_json::from_str(&json).unwrap()).unwrap();
            Ok(())
        });
        (on_event, receive)
    }

    async fn take(receiver: &mut mpsc::UnboundedReceiver<Value>) -> Value {
        timeout(TEST_DEADLINE, receiver.recv())
            .await
            .expect("scan event was not delivered")
            .expect("scan channel closed unexpectedly")
    }

    #[tokio::test]
    async fn scan_waits_for_view_credit_before_fetching_another_page() {
        let session = fixture(page_rows(None));
        let (on_event, mut receive) = frontend();
        let scan_id = Scans::start(session.clone(), "/first".into(), on_event).unwrap();
        for sequence in 1..=PAGES_IN_FLIGHT {
            let page = take(&mut receive).await;
            assert_eq!(page["kind"], "page");
            assert_eq!(page["scanId"], scan_id);
            assert_eq!(page["sequence"], sequence);
            assert_eq!(page["scanned"], sequence);
            assert_eq!(page["files"][0]["path"], format!("/music/{sequence}.flac"));
            assert_eq!(page["ackRequired"], sequence == PAGES_IN_FLIGHT);
        }
        assert!(!session.scans.acknowledge(scan_id + 1, PAGES_IN_FLIGHT));
        assert!(!session.scans.acknowledge(scan_id, PAGES_IN_FLIGHT - 1));
        let helper = session.request("browse", json!({})).await.unwrap();
        assert_eq!(helper["scans"], PAGES_IN_FLIGHT);
        assert!(session.scans.acknowledge(scan_id, PAGES_IN_FLIGHT));

        let terminal = take(&mut receive).await;
        assert_eq!(terminal["sequence"], PAGES_IN_FLIGHT + 1);
        assert_eq!(terminal["done"], true);
        assert_eq!(terminal["ackRequired"], false);
        assert_eq!(terminal["skipped"], 1);
    }

    #[tokio::test]
    async fn larger_pages_negotiate_a_smaller_credit_window() {
        let session = fixture(page_rows(Some(10_000)));
        let (on_event, mut receive) = frontend();
        let scan_id = Scans::start(session.clone(), "/first".into(), on_event).unwrap();
        assert_eq!(take(&mut receive).await["ackRequired"], false);
        let second = take(&mut receive).await;
        assert_eq!(second["sequence"], 2);
        assert_eq!(second["ackRequired"], true);
        let helper = session.request("browse", json!({})).await.unwrap();
        assert_eq!(helper["scans"], 2);
        assert!(session.scans.acknowledge(scan_id, 2));
        assert_eq!(take(&mut receive).await["sequence"], 3);
        assert!(session.scans.stop(scan_id));
    }

    #[tokio::test]
    async fn compact_scan_keeps_previews_and_control_requests_between_bounded_batches() {
        let session = fixture_with_compact(page_rows(Some(256)), true);
        let (on_event, mut receive) = frontend();
        let scan_id = Scans::start(session.clone(), "/first".into(), on_event).unwrap();
        let first = take(&mut receive).await;
        assert_eq!(first["sequence"], 1);
        assert_eq!(first["ackRequired"], true);
        let helper = session.request("browse", json!({})).await.unwrap();
        assert_eq!(helper["scans"], 1);
        assert!(session.scans.acknowledge(scan_id, 1));
        let second = take(&mut receive).await;
        assert_eq!(second["sequence"], 2);
        assert_eq!(second["ackRequired"], true);
        assert!(session.scans.stop(scan_id));
        assert_eq!(take(&mut receive).await["kind"], "stopped");
        let helper = session.request("browse", json!({})).await.unwrap();
        assert_eq!(helper["scans"], 2);
        assert_eq!(helper["cancelled"], "yes");
    }

    #[test]
    fn compact_scan_decoder_limits_expansion_and_rejects_bad_gzip() {
        use flate2::{write::GzEncoder, Compression};
        use std::io::Write;

        let pack = |bytes: &[u8]| {
            let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
            gzip.write_all(bytes).unwrap();
            json!({"encoding":"gzip","data":STANDARD.encode(gzip.finish().unwrap())})
        };
        let valid = br#"{"files":[],"nextCursor":null,"scanned":0,"skipped":0,"done":true}"#;
        assert!(scan_page(pack(valid)).unwrap().done);
        let mut oversized = valid.to_vec();
        oversized.resize(MAX_FRAME_BYTES + 1, b' ');
        assert!(scan_page(pack(&oversized)).is_err());
        assert!(scan_page(json!({"encoding":"gzip","data":"eA=="})).is_err());
    }

    #[tokio::test]
    async fn supersession_releases_credit_wait_and_cleans_old_cursor_before_next_scan() {
        let session = fixture(page_rows(None));
        let (first, mut old) = frontend();
        let first_id = Scans::start(session.clone(), "/first".into(), first).unwrap();
        for _ in 0..PAGES_IN_FLIGHT {
            take(&mut old).await;
        }

        let (second, mut new) = frontend();
        let second_id = Scans::start(session.clone(), "/after".into(), second).unwrap();
        assert!(second_id > first_id);
        assert!(!session.scans.acknowledge(first_id, PAGES_IN_FLIGHT));
        assert!(!session.scans.stop(first_id));
        assert_eq!(
            take(&mut old).await,
            json!({ "kind": "stopped", "scanId": first_id })
        );
        let page = take(&mut new).await;
        assert_eq!(page["scanId"], second_id);
        assert_eq!(page["done"], true);
        let helper = session.request("browse", json!({})).await.unwrap();
        assert_eq!(helper["cancelled"], "yes");
        assert_eq!(helper["scans"], PAGES_IN_FLIGHT);
    }

    #[tokio::test]
    async fn terminal_page_can_never_be_followed_by_stopped() {
        let session = fixture(page_rows(None));
        let (send, mut receive) = mpsc::unbounded_channel();
        let callback_session = session.clone();
        let on_event = Channel::new(move |event| {
            let InvokeResponseBody::Json(json) = event else {
                panic!("expected a JSON scan event");
            };
            let page: Value = serde_json::from_str(&json).unwrap();
            let scan_id = page["scanId"].as_u64().unwrap().try_into().unwrap();
            if page["ackRequired"] == true {
                let sequence = page["sequence"].as_u64().unwrap().try_into().unwrap();
                assert!(callback_session.scans.acknowledge(scan_id, sequence));
            }
            if page["done"] == true {
                assert!(!callback_session.scans.stop(scan_id));
            }
            send.send(page).unwrap();
            Ok(())
        });
        Scans::start(session, "/first".into(), on_event).unwrap();
        for _ in 0..PAGES_IN_FLIGHT {
            assert_eq!(take(&mut receive).await["done"], false);
        }
        assert_eq!(take(&mut receive).await["done"], true);
        assert_eq!(timeout(TEST_DEADLINE, receive.recv()).await.unwrap(), None);
    }

    #[tokio::test]
    async fn unreachable_view_releases_credit_wait_on_session_close() {
        let session = fixture(page_rows(None));
        let (on_event, mut receive) = frontend();
        let scan_id = Scans::start(session.clone(), "/first".into(), on_event).unwrap();
        for _ in 0..PAGES_IN_FLIGHT {
            take(&mut receive).await;
        }
        session.closed.send_replace(true);
        let event = take(&mut receive).await;
        assert_eq!(event["scanId"], scan_id);
        assert_eq!(event["error"]["code"], "remote.disconnected");
        assert!(!session.scans.stop(scan_id));
    }

    #[tokio::test]
    #[ignore = "requires a configured disposable SSH helper and audio fixture"]
    async fn stream_over_verified_loopback_ssh_uses_one_connection() {
        let config = std::env::var_os("TAGNETIC_DEV_SSH_CONFIG").expect("disposable SSH config");
        let expected = std::env::var("TAGNETIC_TEST_SSH_TRACKS")
            .expect("known fixture track count")
            .parse::<usize>()
            .unwrap();
        let target = SshTarget {
            host: std::env::var("TAGNETIC_TEST_SSH_HOST").expect("disposable SSH alias"),
            user: None,
            port: None,
        };
        let sessions = RemoteSessions::default();
        let connection = sessions
            .connect(&target, Some(&config), None, None)
            .await
            .unwrap();
        let id = connection.connection_id;
        let root = connection
            .hello
            .roots
            .first()
            .expect("fixture library root");
        let session = sessions.session(id).unwrap();
        let (on_event, mut receive) = frontend();
        let scan_id = Scans::start(session.clone(), root.clone(), on_event).unwrap();
        let mut paths = HashSet::new();
        let mut credits = 0;
        loop {
            let page = take(&mut receive).await;
            assert_eq!(page["kind"], "page", "{page}");
            assert_eq!(page["scanId"], scan_id);
            assert_eq!(page["skipped"], 0);
            for file in page["files"].as_array().unwrap() {
                assert!(paths.insert(file["path"].as_str().unwrap().to_owned()));
            }
            if page["done"] == true {
                assert_eq!(page["scanned"], expected);
                break;
            }
            if page["ackRequired"] == true {
                let sequence = page["sequence"].as_u64().unwrap().try_into().unwrap();
                assert!(session.scans.acknowledge(scan_id, sequence));
                credits += 1;
            }
        }
        assert_eq!(paths.len(), expected);
        assert!(credits > 0, "exercise at least one credit window");
        let folders = session
            .request("browse", json!({ "path": root }))
            .await
            .unwrap();
        assert_eq!(folders["path"], *root);
        sessions.disconnect(id).unwrap();
    }
}
