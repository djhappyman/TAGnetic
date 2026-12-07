//! Read-only, private copies for native Studio audition. Review and export
//! retain the authoritative recording and destination on the SSH server.
use super::{main_window, RemoteError, RemoteSessions, State, WebviewWindow};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::ipc::Channel;
use tokio::io::AsyncWriteExt;

const AUDITION_BYTES_MAX: u64 = 16 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct StudioCopies(Mutex<HashMap<String, Arc<Copy>>>);

struct Copy {
    directory: tempfile::TempDir,
    cancelled: AtomicBool,
}

#[derive(Deserialize)]
struct SourceBlock {
    bytes: u64,
    offset: u64,
    data: String,
}

#[derive(Clone, Serialize)]
pub(crate) struct CopyProgress {
    received: u64,
    total: u64,
}

fn error(message: impl ToString) -> RemoteError {
    RemoteError::new("remote.studio_cache", message.to_string())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // A scoped desktop request and its progress channel.
pub(crate) async fn ssh_remote_prepare_studio_file(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    copies: State<'_, StudioCopies>,
    connection_id: u32,
    root: String,
    source_id: String,
    request_id: String,
    source_name: String,
    output_index: Option<usize>,
    progress: Channel<CopyProgress>,
) -> Result<String, RemoteError> {
    main_window(&window)?;
    if request_id.is_empty() || request_id.len() > 96 {
        return Err(error("Invalid Studio preview request"));
    }
    let extension = Path::new(&source_name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("wav")
        .to_ascii_lowercase();
    if output_index.is_some() && extension != "flac" {
        return Err(error("A Convert preview must use FLAC"));
    }
    if !matches!(
        extension.as_str(),
        "wav" | "aif" | "aiff" | "aifc" | "flac" | "mp3"
    ) {
        return Err(error(
            "This recording format cannot be auditioned in Audio Studio",
        ));
    }
    let copy = {
        let mut active = copies
            .0
            .lock()
            .map_err(|_| error("Studio cache unavailable"))?;
        if active.len() >= 4 || active.contains_key(&request_id) {
            return Err(error(
                "Close a Studio preview before opening another recording",
            ));
        }
        let directory = tempfile::Builder::new()
            .prefix("tagnetic-studio-ssh-")
            .tempdir()
            .map_err(error)?;
        tagrex_service::private_storage::ensure_private_dir(directory.path()).map_err(error)?;
        let copy = Arc::new(Copy {
            directory,
            cancelled: AtomicBool::new(false),
        });
        active.insert(request_id.clone(), Arc::clone(&copy));
        copy
    };
    let result = async {
        let session = sessions.session(connection_id)?;
        let access = session
            .media
            .as_ref()
            .ok_or_else(|| error("The SSH helper does not stream Studio recordings"))?;
        let lane = access.new_lane(&session.closed).await?;
        let path = copy.directory.path().join(format!("Recording.{extension}"));
        let mut output = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await
            .map_err(error)?;
        let mut received = 0;
        let mut expected = None;
        loop {
            if copy.cancelled.load(Ordering::Acquire) {
                return Err(error("Loading the Studio preview was cancelled"));
            }
            let (tool, args, block_limit) = match output_index {
                Some(index) => (
                    "studio.convert_audition",
                    json!({"id":source_id,"index":index}),
                    AUDITION_BYTES_MAX,
                ),
                None => (
                    "studio.source_bytes",
                    json!({"id":source_id,"offset":received}),
                    512 * 1024,
                ),
            };
            let response = lane
                .request(
                    "workspace.call",
                    json!({
                        "root":root,"tool":tool,"args":args
                    }),
                )
                .await?;
            let block: SourceBlock =
                serde_json::from_value(response).map_err(|_| RemoteError::protocol())?;
            if output_index.is_some() && block.bytes > block_limit {
                return Err(RemoteError::protocol());
            }
            let bytes = STANDARD
                .decode(block.data)
                .map_err(|_| RemoteError::protocol())?;
            if block.offset != received
                || block.bytes == 0
                || expected.is_some_and(|size| size != block.bytes)
                || bytes.len() != block.bytes.saturating_sub(received).min(block_limit) as usize
            {
                return Err(RemoteError::protocol());
            }
            expected = Some(block.bytes);
            output.write_all(&bytes).await.map_err(error)?;
            received += bytes.len() as u64;
            if progress
                .send(CopyProgress {
                    received,
                    total: block.bytes,
                })
                .is_err()
            {
                return Err(error("The Studio preview has closed"));
            }
            if received == block.bytes {
                break;
            }
        }
        output.flush().await.map_err(error)?;
        if copy.cancelled.load(Ordering::Acquire) {
            return Err(error("Loading the Studio preview was cancelled"));
        }
        Ok(path.to_string_lossy().into_owned())
    }
    .await;
    if result.is_err() {
        if let Ok(mut active) = copies.0.lock() {
            if active
                .get(&request_id)
                .is_some_and(|item| Arc::ptr_eq(item, &copy))
            {
                active.remove(&request_id);
            }
        }
    }
    result
}

#[tauri::command]
pub(crate) fn ssh_remote_release_studio_file(
    window: WebviewWindow,
    copies: State<'_, StudioCopies>,
    request_id: String,
) -> Result<(), RemoteError> {
    main_window(&window)?;
    if let Some(copy) = copies
        .0
        .lock()
        .map_err(|_| error("Studio cache unavailable"))?
        .remove(&request_id)
    {
        copy.cancelled.store(true, Ordering::Release);
    }
    Ok(())
}
