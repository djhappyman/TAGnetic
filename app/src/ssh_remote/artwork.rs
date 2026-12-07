//! Compare the Inspector's selection using only the connected helper's metadata.
use super::{main_window, RemoteError, RemoteSessions, WORKSPACE_LIMIT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::future::Future;
use tauri::{State, WebviewWindow};
use tokio::sync::{watch, Mutex};

const MAX_FILES: usize = 100_000;
const PAGE_FILES: usize = 32;
const PAGE_BYTES: usize = 512 * 1024;
const SUMMARY_METHOD: &str = "track.artwork_summary";
pub(super) const SUPERSEDED: &str = "remote.artwork_superseded";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    paths: Vec<String>,
    total: usize,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
struct Image {
    mime: String,
    data_base64: String,
}

#[derive(Deserialize)]
struct Page {
    with_cover: usize,
    distinct: bool,
    signature: Option<String>,
    sample: Option<Image>,
}

#[derive(Serialize)]
pub(crate) struct Summary {
    total: usize,
    with_cover: usize,
    distinct: bool,
    samples: Vec<Image>,
}

pub(super) struct Reads {
    summary_supported: bool,
    intent: watch::Sender<u64>,
    serial: Mutex<()>,
}

impl Reads {
    pub(super) fn new(summary_supported: bool) -> Self {
        Self {
            summary_supported,
            intent: watch::channel(0).0,
            serial: Mutex::new(()),
        }
    }

    fn advance(&self, intent: u64) -> bool {
        self.intent.send_if_modified(|current| {
            if intent <= *current {
                return false;
            }
            *current = intent;
            true
        })
    }

    async fn read<F: Future<Output = Result<Value, RemoteError>>>(
        &self,
        intent: u64,
        selection: Selection,
        request: impl FnMut(&'static str, Value) -> F,
    ) -> Result<Option<Summary>, RemoteError> {
        if !self.advance(intent) {
            return Ok(None);
        }
        let mut changed = self.intent.subscribe();
        let _serial = tokio::select! {
            biased;
            _ = changed.wait_for(|current| *current != intent) => return Ok(None),
            guard = self.serial.lock() => guard,
        };
        // Session::exchange must finish any frame already sent or the shared
        // transport will close. Cancel waiting jobs and check between frames.
        collect(
            selection,
            self.summary_supported,
            || *self.intent.borrow() == intent,
            request,
        )
        .await
    }
}

fn page_len(paths: &[String]) -> Result<usize, RemoteError> {
    let mut bytes = 0;
    let mut len = 0;
    for path in paths.iter().take(PAGE_FILES) {
        let size = serde_json::to_string(path)
            .map_err(|_| RemoteError::protocol())?
            .len()
            + 1;
        if size > PAGE_BYTES {
            return Err(RemoteError::protocol());
        }
        if bytes + size > PAGE_BYTES {
            break;
        }
        bytes += size;
        len += 1;
    }
    Ok(len)
}

async fn collect<F: Future<Output = Result<Value, RemoteError>>>(
    Selection { paths, total }: Selection,
    summary_supported: bool,
    current: impl Fn() -> bool,
    mut request: impl FnMut(&'static str, Value) -> F,
) -> Result<Option<Summary>, RemoteError> {
    if paths.len() > total
        || paths.len() > MAX_FILES
        || paths.iter().map(String::len).sum::<usize>() > WORKSPACE_LIMIT
    {
        return Err(RemoteError::new(
            "remote.invalid_request",
            "Select fewer files to compare their artwork.",
        ));
    }

    let mut with_cover = 0;
    let mut distinct = false;
    let mut sample = None;
    if paths.len() == 1 || !summary_supported {
        // Legacy helpers can compare only the returned previews.
        for path in paths {
            if !current() {
                return Ok(None);
            }
            let reply = request("track.artwork", json!({ "path": path })).await?;
            if let Some(image) = serde_json::from_value::<Option<Image>>(reply)
                .map_err(|_| RemoteError::protocol())?
            {
                with_cover += 1;
                if let Some(first) = &sample {
                    distinct |= &image != first;
                } else {
                    sample = Some(image);
                }
            }
        }
    } else {
        let mut rest = paths.as_slice();
        let mut signature = None;
        while !rest.is_empty() {
            if !current() {
                return Ok(None);
            }
            let (batch, remaining) = rest.split_at(page_len(rest)?);
            let reply = request(
                SUMMARY_METHOD,
                json!({ "paths": batch, "sample": sample.is_none() }),
            )
            .await?;
            let page: Page = serde_json::from_value(reply).map_err(|_| RemoteError::protocol())?;
            if page.with_cover > batch.len() || page.signature.is_some() != (page.with_cover > 0) {
                return Err(RemoteError::protocol());
            }
            with_cover += page.with_cover;
            if let Some(digest) = page.signature {
                distinct |=
                    page.distinct || signature.as_ref().is_some_and(|first| first != &digest);
                signature.get_or_insert(digest);
                if sample.is_none() {
                    sample = Some(page.sample.ok_or_else(RemoteError::protocol)?);
                }
            }
            rest = remaining;
        }
    }
    Ok(current().then(|| Summary {
        total,
        with_cover,
        distinct: distinct || (with_cover > 0 && with_cover < total),
        samples: sample.into_iter().collect(),
    }))
}

#[tauri::command]
pub(crate) async fn ssh_remote_artwork_selection(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    connection_id: u32,
    request_id: u64,
    selection: Option<Selection>,
) -> Result<Option<Summary>, RemoteError> {
    main_window(&window)?;
    let intent = request_id
        .checked_mul(2)
        .filter(|value| *value != 0)
        .ok_or_else(RemoteError::protocol)?;
    let session = sessions.session(connection_id)?;
    let Some(selection) = selection else {
        // An odd intent retires its matching read even if the cancellation
        // arrives before the original Tauri command starts.
        session.artwork_reads.advance(intent + 1);
        return Ok(None);
    };
    let reads = &session.artwork_reads;
    let current = || *reads.intent.borrow() == intent;
    let reply = reads
        .read(intent, selection, |method, params| {
            session.request_while_current(method, params, current)
        })
        .await;
    if *session.closed.borrow() {
        sessions.disconnect(connection_id)?;
    }
    match reply {
        Err(error) if error.code == SUPERSEDED => Ok(None),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::ready;
    use tokio::sync::oneshot;

    fn selection(len: usize, total: usize) -> Selection {
        Selection {
            paths: (0..len)
                .map(|index| {
                    if index % 2 == 0 {
                        format!("/records/{index}.flac")
                    } else {
                        format!("/archive/{index}.flac")
                    }
                })
                .collect(),
            total,
        }
    }

    fn sample(data: &str) -> Value {
        json!({ "mime": "image/png", "data_base64": data })
    }

    #[tokio::test]
    async fn matches_covers_across_roots_and_pages_with_only_one_image() {
        let mut sizes = Vec::new();
        let summary = collect(
            selection(65, 65),
            true,
            || true,
            |method, params| {
                assert_eq!(method, SUMMARY_METHOD);
                let files = params["paths"].as_array().unwrap();
                let wants_sample = sizes.is_empty();
                assert_eq!(params["sample"], wants_sample);
                assert!(files[0].as_str().unwrap().starts_with("/records/"));
                if files.len() > 1 {
                    assert!(files[1].as_str().unwrap().starts_with("/archive/"));
                }
                sizes.push(files.len());
                ready(Ok(json!({
                    "with_cover": files.len(), "distinct": false, "signature": "one cover",
                    "sample": if wants_sample { sample("fixture") } else { Value::Null },
                })))
            },
        )
        .await
        .unwrap()
        .unwrap();

        assert_eq!(sizes, [32, 32, 1]);
        assert_eq!(
            serde_json::to_value(summary).unwrap(),
            json!({ "total":65, "with_cover":65, "distinct":false, "samples":[sample("fixture")] })
        );
    }

    #[tokio::test]
    async fn compares_digests_and_counts_files_known_to_have_no_cover() {
        for (total, another_digest, expected_mixed) in
            [(33, false, false), (34, false, true), (33, true, true)]
        {
            let mut calls = 0;
            let summary = collect(selection(33, total), true, || true, |_, params| {
                calls += 1;
                let wants_sample = calls == 1;
                let digest = if wants_sample || !another_digest { "first" } else { "second" };
                ready(Ok(json!({
                    "with_cover": params["paths"].as_array().unwrap().len(),
                    "distinct":false, "signature":digest, "sample":if wants_sample { sample("fixture") } else { Value::Null },
                })))
            })
            .await
            .unwrap()
            .unwrap();
            assert_eq!(summary.with_cover, 33);
            assert_eq!(summary.distinct, expected_mixed);
            assert_eq!(summary.samples.len(), 1);
        }
    }

    #[tokio::test]
    async fn keeps_single_track_compatibility_for_older_helpers() {
        let mut calls = 0;
        let summary = collect(
            selection(3, 3),
            false,
            || true,
            |method, params| {
                calls += 1;
                assert_eq!(method, "track.artwork");
                assert!(params["path"].is_string());
                ready(Ok(match calls {
                    1 => sample("first"),
                    2 => Value::Null,
                    _ => sample("second"),
                }))
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(calls, 3);
        assert_eq!(summary.with_cover, 2);
        assert!(summary.distinct);
        assert_eq!(
            serde_json::to_value(summary.samples).unwrap(),
            json!([sample("first")])
        );
    }

    #[test]
    fn counts_escaped_path_bytes_before_packing_pages() {
        let paths = vec!["\\".repeat(48 * 1024); 32];
        assert_eq!(page_len(&paths).unwrap(), 5);
    }

    #[tokio::test]
    async fn rejects_cancelled_before_start_without_sending_a_request() {
        let reads = Reads::new(true);
        assert!(reads.advance(3));
        let result = reads
            .read(2, selection(1, 1), |_, _| async {
                panic!("cancelled read")
            })
            .await
            .unwrap();
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn stops_abandoned_work_after_the_sent_frame_and_drops_queued_selections() {
        let reads = Reads::new(true);
        let (started_send, started) = oneshot::channel();
        let (finish, frame) = oneshot::channel();
        let mut started_send = Some(started_send);
        let mut frame = Some(frame);
        let old = reads.read(2, selection(65, 65), |method, params| {
            assert_eq!(method, SUMMARY_METHOD);
            assert_eq!(params["paths"].as_array().unwrap().len(), 32);
            // A second frame on this selection indicates cancellation failed.
            started_send.take().unwrap().send(()).unwrap();
            let frame = frame.take().unwrap();
            async move {
                frame.await.unwrap();
                Ok(json!({
                    "with_cover":32, "distinct":false, "signature":"old", "sample":sample("old"),
                }))
            }
        });
        let middle = async {
            // Wait until the old request has entered its frame before queuing.
            started.await.unwrap();
            reads
                .read(4, selection(65, 65), |_, _| async {
                    panic!("superseded wait")
                })
                .await
        };
        let latest = async {
            let mut intent = reads.intent.subscribe();
            {
                let _queued = intent.wait_for(|value| *value == 4).await.unwrap();
            }
            assert!(
                !reads.advance(3),
                "a late cancellation cannot retire the newer request"
            );
            assert!(
                reads.advance(5),
                "the current queued request can be cancelled"
            );
            // The old request still awaits its reply. Completing it must let
            // the final read use the same connection without another old page.
            finish.send(()).unwrap();
            reads
                .read(6, selection(1, 1), |method, _| async move {
                    assert_eq!(method, "track.artwork");
                    Ok(sample("latest"))
                })
                .await
        };

        let (old, middle, latest) = tokio::join!(old, middle, latest);
        assert!(old.unwrap().is_none());
        assert!(middle.unwrap().is_none());
        assert_eq!(
            serde_json::to_value(latest.unwrap().unwrap().samples).unwrap(),
            json!([sample("latest")])
        );
    }
}
