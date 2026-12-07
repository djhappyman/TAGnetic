//! Provider downloads for server-side sidecar images. Keep the original MIME
//! and bytes on the native path without turning the download into embedded art.
use super::{main_window, RemoteSessions, State, WebviewWindow};
use crate::{shell_error, with_providers, ProviderState, IMAGE_ADMISSION};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use tagrex_commands::ErrorDto;
use tagrex_service::SSH_RELEASE_IMAGE_PAGE_BYTES;

#[tauri::command]
#[allow(clippy::too_many_arguments)] // The request binds provider and SSH destination fields.
pub(crate) async fn ssh_remote_prepare_release_image(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    providers: State<'_, ProviderState>,
    connection_id: u32,
    root: String,
    path: String,
    source: String,
    token: String,
    url: String,
) -> Result<String, ErrorDto> {
    main_window(&window).map_err(|error| shell_error(error.message))?;
    let session = sessions
        .session(connection_id)
        .map_err(|error| shell_error(error.message))?;
    let provider = providers.source(&source)?;
    let hub = provider.clone();
    let fetch = provider
        .jobs
        .run(move || {
            with_providers(&hub, |hub| {
                hub.image_fetch(&source, &token).map_err(ErrorDto::from)
            })
        })
        .await?;
    let image = IMAGE_ADMISSION
        .run(move || fetch.fetch_bytes(&url).map_err(ErrorDto::from))
        .await?;
    let request = |tool: &'static str, args: Value| {
        let session = &session;
        let root = &root;
        async move {
            session
                .request(
                    "workspace.call",
                    json!({"root":root,"tool":tool,"args":args}),
                )
                .await
                .map_err(|error| shell_error(error.message))
        }
    };
    let started = request(
        "files.release_image_begin",
        json!({"path":path,"mime":image.mime,"bytes":image.data.len()}),
    )
    .await?;
    let handle = started["handle"]
        .as_str()
        .filter(|handle| !handle.is_empty())
        .ok_or_else(|| shell_error("The SSH helper did not return a release image handle."))?;
    let uploaded = async {
        let mut offset = 0;
        for page in image.data.chunks(SSH_RELEASE_IMAGE_PAGE_BYTES) {
            let response = request(
                "files.release_image_append",
                json!({"handle":handle,"offset":offset,"data_base64":STANDARD.encode(page)}),
            )
            .await?;
            offset += page.len();
            if response["received"].as_u64() != Some(offset as u64) {
                return Err(shell_error(
                    "The SSH helper did not acknowledge the release image page.",
                ));
            }
        }
        Ok(handle.to_owned())
    }
    .await;
    if uploaded.is_err() {
        let _ = request("handles.release", json!({"handle":handle})).await;
    }
    uploaded
}
