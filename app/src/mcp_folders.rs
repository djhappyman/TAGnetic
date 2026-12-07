//! Desktop-owned folder instances. A path reused after closing has a new ID.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tagrex_commands::ErrorDto;
use tagrex_service::{FolderEditOrigin, Service, ServiceError};
use tauri::{Emitter, Manager};

use super::{
    mcp_control::{trusted_window, AgentControl},
    ssh_remote::{RemoteError, RemoteSessions},
};

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Folder {
    id: String,
    origin: String,
    path: String,
    connection_id: Option<u32>,
    source: String,
}

struct LiveFolder {
    folder: Folder,
    closed: AtomicBool,
    stage: Mutex<()>,
    canonical: Option<PathBuf>,
    working: Mutex<BTreeMap<String, usize>>,
}

#[derive(Default)]
pub(crate) struct OpenFolders {
    entries: Mutex<BTreeMap<String, Arc<LiveFolder>>>,
    staging_roots: Mutex<BTreeMap<u32, Vec<String>>>,
    retired: Mutex<BTreeSet<String>>,
}

fn unavailable() -> ServiceError {
    ServiceError::new(
        "folder_closed",
        "That folder is no longer available. List the open folders again.",
    )
}

fn shell(error: impl std::fmt::Display) -> ErrorDto {
    ErrorDto::plain(error.to_string())
}

fn remote_error(error: RemoteError) -> ServiceError {
    if let Some((code, message)) = error.workspace_problem() {
        return ServiceError::new(code, message);
    }
    ServiceError::new(error.code, error.message)
}

fn mixed_stage_roots() -> ServiceError {
    ServiceError::new(
        "multiple_stage_roots",
        "Update the TAGnetic SSH helper to stage tracks from multiple workspaces in one request.",
    )
}

struct SshFolder<'a> {
    remote: &'a RemoteSessions,
    connection: u32,
    principal: &'a str,
    origin: &'a FolderEditOrigin,
    path: &'a str,
    roots: &'a [String],
}

impl SshFolder<'_> {
    fn primary(&self) -> &str {
        self.owner(self.path)
    }

    fn owner(&self, path: &str) -> &str {
        self.roots
            .iter()
            .filter(|root| wire_path_within(path, root))
            .max_by_key(|root| root.len())
            .map_or(self.path, String::as_str)
    }

    fn related_roots(&self) -> BTreeSet<&str> {
        let mut related = BTreeSet::from([self.primary()]);
        related.extend(
            self.roots.iter().map(String::as_str).filter(|root| {
                wire_path_within(root, self.path) || wire_path_within(self.path, root)
            }),
        );
        related
    }

    fn writers(&self) -> Vec<&str> {
        let primary = self.primary();
        std::iter::once(primary)
            .chain(
                self.roots
                    .iter()
                    .map(String::as_str)
                    .filter(|root| *root != primary && wire_path_within(root, self.path)),
            )
            .collect()
    }

    fn stage_owner(&self, paths: &[Value]) -> Result<&str, ServiceError> {
        let mut owner = None;
        for path in paths {
            let path = path.as_str().ok_or_else(unavailable)?;
            if !wire_path_within(path, self.path) {
                return Err(unavailable());
            }
            let root = self.owner(path);
            if owner.is_some_and(|previous| previous != root) {
                return Err(mixed_stage_roots());
            }
            owner = Some(root);
        }
        Ok(owner.unwrap_or_else(|| self.primary()))
    }

    async fn helper(&self, root: &str, tool: &str, args: Value) -> Result<Value, ServiceError> {
        self.remote
            .open_folder_request(self.connection, root, tool, args)
            .await
            .map_err(remote_error)
    }

    fn agent_envelope(&self, tool: &str, args: Value, prepared_import: Option<Value>) -> Value {
        let mut envelope = json!({
            "principal":self.principal,"origin":self.origin,"root":self.path,"tool":tool,"args":args,
        });
        if let Some(prepared) = prepared_import {
            envelope["prepared_import"] = prepared;
        }
        envelope
    }

    async fn agent(
        &self,
        root: &str,
        tool: &str,
        args: Value,
        prepared_import: Option<Value>,
    ) -> Result<Value, ServiceError> {
        self.helper(
            root,
            "workspace.agent",
            self.agent_envelope(tool, args, prepared_import),
        )
        .await
    }

    async fn selection_page(
        &self,
        selection: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, ServiceError> {
        self.agent(
            self.primary(),
            "files.selection_page",
            json!({"selection":selection,"offset":offset,"limit":limit,"fields":[]}),
            None,
        )
        .await
    }

    async fn preserve_selection_owner(&self, request: &mut Value) -> Result<&str, ServiceError> {
        let Some(selection) = request["selection"].as_str() else {
            return request["paths"]
                .as_array()
                .map_or(Ok(self.primary()), |paths| self.stage_owner(paths));
        };
        if !self
            .roots
            .iter()
            .any(|root| root != self.primary() && wire_path_within(root, self.path))
        {
            return Ok(self.primary());
        }
        let mut paths = Vec::new();
        let mut owner = None;
        let mut offset = 0usize;
        let max_files = tagrex_service::Grant::default().max_files;
        loop {
            let page = self.selection_page(selection, offset, 500).await?;
            let total = page["total"]
                .as_u64()
                .and_then(|count| usize::try_from(count).ok())
                .filter(|count| *count <= max_files)
                .ok_or_else(unavailable)?;
            let rows = page["rows"].as_array().ok_or_else(unavailable)?;
            let tracks = rows
                .iter()
                .map(|row| row["path"].clone())
                .collect::<Vec<_>>();
            if !tracks.is_empty() {
                let next_owner = self.stage_owner(&tracks)?;
                if owner.is_some_and(|previous| previous != next_owner) {
                    return Err(mixed_stage_roots());
                }
                owner = Some(next_owner);
                if next_owner != self.primary() {
                    paths.extend(tracks);
                }
            }
            offset += rows.len();
            if offset == total {
                break;
            }
            if offset > total
                || rows.is_empty()
                || page["next_offset"].as_u64() != Some(offset as u64)
            {
                return Err(unavailable());
            }
        }
        let owner = owner.unwrap_or_else(|| self.primary());
        if owner != self.primary() {
            let fields = request.as_object_mut().ok_or_else(unavailable)?;
            fields.remove("selection");
            fields.insert("paths".into(), Value::Array(paths));
        }
        Ok(owner)
    }

    async fn find_draft(&self, args: Value) -> Result<(&str, Value), ServiceError> {
        let mut missing = None;
        for root in self.related_roots() {
            match self.agent(root, "draft.get", args.clone(), None).await {
                Ok(value) => return Ok((root, value)),
                Err(error) if error.code == "invalid_handle" => missing = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(missing.unwrap_or_else(unavailable))
    }

    async fn drafts(&self, args: Value) -> Result<Value, ServiceError> {
        let mut drafts = Vec::new();
        for root in self.related_roots() {
            let mut page = self.agent(root, "draft.list", args.clone(), None).await?;
            drafts.append(page["drafts"].as_array_mut().ok_or_else(unavailable)?);
        }
        Ok(json!({"drafts": drafts}))
    }

    async fn staging(&self, args: Value) -> Result<Value, ServiceError> {
        let roots = self.related_roots();
        if roots.len() == 1 {
            return self.agent(self.primary(), "staging.get", args, None).await;
        }
        let offset = args["offset"].as_u64().unwrap_or(0);
        let limit = args["limit"].as_u64().unwrap_or(100).clamp(1, 500);
        let mut changes = Vec::new();
        let mut files = 0u64;
        let mut revision = 0u64;
        for root in roots {
            let remaining = limit.saturating_sub(changes.len() as u64);
            let mut page = self
                .agent(
                    root,
                    "staging.get",
                    json!({"offset":offset.saturating_sub(files),"limit":remaining.max(1)}),
                    None,
                )
                .await?;
            files = files.saturating_add(page["files"].as_u64().ok_or_else(unavailable)?);
            revision = revision.saturating_add(page["revision"].as_u64().ok_or_else(unavailable)?);
            if remaining > 0 {
                changes.append(page["changes"].as_array_mut().ok_or_else(unavailable)?);
            }
        }
        let next = offset.saturating_add(changes.len() as u64);
        Ok(json!({"revision":revision,"files":files,"offset":offset,
            "next_offset":(next < files).then_some(next),"changes":changes}))
    }

    async fn copy_artwork(&self, asset: &str, target: &str) -> Result<String, ServiceError> {
        const MAX_BYTES: usize = 16 * 1024 * 1024;
        let source = self.primary();
        let info = self
            .agent(source, "artwork.inspect", json!({"asset":asset}), None)
            .await?;
        let bytes = info["bytes"]
            .as_u64()
            .and_then(|size| usize::try_from(size).ok())
            .filter(|size| (1..=MAX_BYTES).contains(size))
            .ok_or_else(unavailable)?;
        let length = bytes.div_ceil(3) * 4;
        let kind = info["kind"].as_str().ok_or_else(unavailable)?;
        let mut encoded = String::with_capacity(length);
        while encoded.len() < length {
            let page = self
                .agent(
                    source,
                    "artwork.read",
                    json!({"asset":asset,"offset":encoded.len(),"limit":128 * 1024}),
                    None,
                )
                .await?;
            let data = page["data"].as_str().ok_or_else(unavailable)?;
            let next = encoded.len().saturating_add(data.len());
            if page["offset"].as_u64() != Some(encoded.len() as u64)
                || page["total"].as_u64() != Some(length as u64)
                || data.is_empty()
                || next > length
            {
                return Err(unavailable());
            }
            encoded.push_str(data);
        }
        let uploaded = self
            .agent(
                target,
                "artwork.upload",
                json!({"data_base64":encoded,"kind":kind}),
                None,
            )
            .await?;
        uploaded["asset"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(unavailable)
    }
}

impl LiveFolder {
    fn available(&self, remote: &RemoteSessions) -> bool {
        !self.closed.load(Ordering::Acquire)
            && self.folder.connection_id.map_or_else(
                || self.canonical.is_some(),
                |id| remote.available_open_folder(id),
            )
    }

    fn require_available(&self, remote: &RemoteSessions) -> Result<(), ServiceError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(unavailable());
        }
        match self.folder.connection_id {
            Some(connection) => remote
                .require_open_folder(connection, false)
                .map_err(|error| ServiceError::new(error.code, error.message)),
            None if self.canonical.is_some() => Ok(()),
            None => Err(unavailable()),
        }
    }

    fn start(&self, author: String) -> Result<Work<'_>, ServiceError> {
        let mut working = self.working.lock().map_err(|_| unavailable())?;
        if self.closed.load(Ordering::Acquire) {
            return Err(unavailable());
        }
        *working.entry(author.clone()).or_default() += 1;
        Ok(Work {
            folder: self,
            author,
        })
    }
}

struct Work<'a> {
    folder: &'a LiveFolder,
    author: String,
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        if let Ok(mut working) = self.folder.working.lock() {
            if let Some(count) = working.get_mut(&self.author) {
                *count -= 1;
                if *count == 0 {
                    working.remove(&self.author);
                }
            }
        }
    }
}

impl OpenFolders {
    pub(crate) fn activity_label(&self, id: &str) -> Option<String> {
        let folders = self.entries.lock().ok()?;
        let folder = &folders.get(id)?.folder;
        let path = folder.path.trim_end_matches(['/', '\\']);
        let name = path
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(&folder.path);
        Some(format!("{name} · {}", folder.source))
    }

    fn snapshot(&self) -> Result<Vec<Arc<LiveFolder>>, ServiceError> {
        Ok(self
            .entries
            .lock()
            .map_err(|_| unavailable())?
            .values()
            .cloned()
            .collect())
    }

    fn staging_roots(&self, id: u32) -> Result<Vec<String>, ServiceError> {
        Ok(self
            .staging_roots
            .lock()
            .map_err(|_| unavailable())?
            .get(&id)
            .cloned()
            .unwrap_or_default())
    }

    fn sync(
        &self,
        folders: Vec<Folder>,
        roots: BTreeMap<u32, Vec<String>>,
    ) -> Result<(), ServiceError> {
        *self.staging_roots.lock().map_err(|_| unavailable())? = roots;
        let mut current = self.entries.lock().map_err(|_| unavailable())?;
        let mut retired = self.retired.lock().map_err(|_| unavailable())?;
        let mut next = BTreeMap::new();
        for folder in folders {
            if folder.id.is_empty()
                || folder.id.len() > 128
                || folder.origin.is_empty()
                || folder.origin.len() > 128
                || folder.path.is_empty()
                || next.contains_key(&folder.id)
            {
                return Err(ServiceError::new(
                    "invalid_scope",
                    "Invalid open folder identity.",
                ));
            }
            if retired.contains(&folder.id) {
                continue;
            }
            let entry = match current.get(&folder.id) {
                Some(existing)
                    if existing.folder == folder && !existing.closed.load(Ordering::Acquire) =>
                {
                    existing.clone()
                }
                Some(_) => {
                    return Err(ServiceError::new(
                        "stale_scope",
                        "A closed or changed folder needs a new identity.",
                    ))
                }
                None => Arc::new(LiveFolder {
                    canonical: if folder.connection_id.is_none() {
                        std::fs::canonicalize(&folder.path).ok()
                    } else {
                        None
                    },
                    folder,
                    closed: AtomicBool::new(false),
                    stage: Mutex::new(()),
                    working: Mutex::default(),
                }),
            };
            next.insert(entry.folder.id.clone(), entry);
        }
        for (id, folder) in &*current {
            if !next.contains_key(id) {
                folder.closed.store(true, Ordering::Release);
                retired.insert(id.clone());
            }
        }
        *current = next;
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn mcp_sync_open_folders(
    window: tauri::WebviewWindow,
    folders: Vec<Folder>,
    staging_roots: Option<BTreeMap<u32, Vec<String>>>,
) -> Result<(), ErrorDto> {
    trusted_window(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<OpenFolders>()
            .sync(folders, staging_roots.unwrap_or_default())
            .map_err(shell)
    })
    .await
    .map_err(shell)?
}

pub(crate) fn call(app: &tauri::AppHandle, args: Value) -> Result<Value, ServiceError> {
    let principal = args["principal_id"].as_str().ok_or_else(unavailable)?;
    let control = app.state::<AgentControl>();
    let label = control.service.open_folder_author(principal)?;
    let author = args["author"]
        .as_str()
        .filter(|name| !name.is_empty())
        .unwrap_or(&label)
        .to_owned();
    let remote = app.state::<RemoteSessions>();
    let folders = app.state::<OpenFolders>().snapshot()?;
    let request = &args["arguments"];
    let action = request["action"].as_str().unwrap_or("list");
    if action == "list" {
        let available: Vec<_> = folders
            .iter()
            .map(|entry| {
                json!({
                    "id":entry.folder.id, "folder":entry.folder.path,
                    "source":entry.folder.source, "available":entry.available(&remote),
                })
            })
            .collect();
        return Ok(json!({"folders":available}));
    }
    let folder = folders
        .into_iter()
        .find(|entry| request["folder"].as_str() == Some(entry.folder.id.as_str()))
        .ok_or_else(unavailable)?;
    if action == "tools" {
        folder.require_available(&remote)?;
        if let Some(connection) = folder.folder.connection_id {
            let roots = app.state::<OpenFolders>().staging_roots(connection)?;
            let root = roots
                .iter()
                .filter(|root| wire_path_within(&folder.folder.path, root))
                .max_by_key(|root| root.len())
                .unwrap_or(&folder.folder.path);
            return tauri::async_runtime::block_on(remote.open_folder_request(
                connection,
                root,
                "workspace.folder_tools",
                json!({}),
            ))
            .map_err(|error| ServiceError::new(error.code, error.message));
        }
        return Ok(tagrex_service::open_folder_tool_catalog());
    }
    let tool = tagrex_service::open_folder_tool(action).ok_or_else(|| {
        ServiceError::new(
            "invalid_action",
            "Choose an operation from action tools for this open folder.",
        )
    })?;
    let mut request = request.get("request").cloned().unwrap_or_else(|| json!({}));
    if !request.is_object() {
        return Err(ServiceError::new(
            "invalid_argument",
            "Folder requests must be objects.",
        ));
    }
    let staging = tool.starts_with("draft.") && !matches!(tool, "draft.list" | "draft.get");
    let _work = folder.start(author.clone())?;
    let _stage = if staging {
        Some(folder.stage.lock().map_err(|_| unavailable())?)
    } else {
        None
    };
    folder.require_available(&remote)?;
    let mut stage_roots = Vec::new();
    let result = if let Some(connection) = folder.folder.connection_id {
        let origin = FolderEditOrigin {
            folder: folder.folder.origin.clone(),
            author,
        };
        let known_roots = app.state::<OpenFolders>().staging_roots(connection)?;
        let ssh = SshFolder {
            remote: &remote,
            connection,
            principal,
            origin: &origin,
            path: &folder.folder.path,
            roots: &known_roots,
        };
        tauri::async_runtime::block_on(async {
            let writers = ssh.writers();
            let grouped = writers.len() > 1
                && remote.supports_grouped_open_folder(connection)
                && (tool.starts_with("draft.") || tool == "staging.get");
            if !grouped {
                match tool {
                    "draft.list" => return ssh.drafts(request).await,
                    "staging.get" => return ssh.staging(request).await,
                    "draft.get" => return ssh.find_draft(request).await.map(|(_, draft)| draft),
                    _ => {}
                }
            }
            let mut root = if staging && !grouped {
                ssh.preserve_selection_owner(&mut request).await?
            } else {
                ssh.primary()
            };
            if let Some(draft) = request["draft"].as_str().filter(|_| staging && !grouped) {
                let (owner, _) = ssh.find_draft(json!({"draft":draft,"limit":1})).await?;
                if tool == "draft.discard" {
                    root = owner;
                } else if owner != root {
                    return Err(mixed_stage_roots());
                }
            }
            let call = |tool: &'static str, args: Value| ssh.helper(root, tool, args);
            let prepared_import = if let Some(release) = request["release"]
                .as_str()
                .filter(|_| tool == "draft.import")
            {
                remote
                    .require_open_folder(connection, true)
                    .map_err(|error| ServiceError::new(error.code, error.message))?;
                let files = if let Some(selection) = request["selection"].as_str() {
                    let page = ssh.selection_page(selection, 0, 1).await?;
                    page["total"]
                        .as_u64()
                        .and_then(|total| usize::try_from(total).ok())
                        .ok_or_else(unavailable)?
                } else {
                    request["paths"]
                        .as_array()
                        .ok_or_else(|| ServiceError::invalid("Choose tracks in the open folder."))?
                        .len()
                };
                let indices = request
                    .get("track_indices")
                    .cloned()
                    .map(serde_json::from_value::<Vec<usize>>)
                    .transpose()?;
                let prepared = control.service.prepare_open_folder_import(
                    principal,
                    release,
                    indices.as_deref(),
                    files,
                )?;
                let fields = request.as_object_mut().ok_or_else(unavailable)?;
                for name in ["release", "track_indices", "import"] {
                    fields.remove(name);
                }
                Some(serde_json::to_value(prepared)?)
            } else {
                None
            };
            let asset = if tool == "draft.artwork" && request["remove"] != true {
                Some(
                    request["asset"]
                        .as_str()
                        .ok_or_else(|| ServiceError::invalid("Choose artwork to stage."))?,
                )
            } else {
                None
            };
            let mut upload = None;
            let mut copied = None;
            let local_cover = asset
                .map(|asset| control.service.open_folder_cover(principal, asset))
                .transpose()?
                .flatten();
            if let Some(cover) = local_cover {
                use base64::Engine as _;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(cover.data_base64.as_bytes())
                    .map_err(|_| {
                        ServiceError::new("artwork_invalid", "The selected artwork is unavailable.")
                    })?;
                let track = if let Some(selection) = request["selection"].as_str() {
                    let page = ssh.selection_page(selection, 0, 1).await?;
                    page["rows"][0]["path"].as_str().map(str::to_owned)
                } else {
                    request["paths"][0].as_str().map(str::to_owned)
                }
                .ok_or_else(|| ServiceError::invalid("Choose tracks in the open folder."))?;
                let begin = call(
                    "files.release_image_begin",
                    json!({"path":track,"mime":cover.mime,"bytes":bytes.len()}),
                )
                .await?;
                let handle = begin["handle"].as_str().ok_or_else(unavailable)?.to_owned();
                upload = Some(handle.clone());
                let mut offset = 0;
                for page in bytes.chunks(tagrex_service::SSH_RELEASE_IMAGE_PAGE_BYTES) {
                    let response = call(
                        "files.release_image_append",
                        json!({"handle":handle,"offset":offset,
                        "data_base64":base64::engine::general_purpose::STANDARD.encode(page)}),
                    )
                    .await;
                    offset += page.len();
                    if !response
                        .as_ref()
                        .is_ok_and(|response| response["received"].as_u64() == Some(offset as u64))
                    {
                        let _ = call("handles.release", json!({"handle":handle})).await;
                        return Err(ServiceError::new(
                            "artwork_transfer",
                            "The SSH helper did not receive the complete image.",
                        ));
                    }
                }
                request["asset"] = json!(handle);
            } else if let Some(asset) = asset.filter(|_| root != ssh.primary()) {
                // The artwork handle was issued in the folder's read workspace.
                // Import only that owned image into the one track-owning workspace.
                let handle = ssh.copy_artwork(asset, root).await?;
                copied = Some(handle.clone());
                request["asset"] = json!(handle);
            }
            let roots_current = staging
                .then(|| app.state::<OpenFolders>().staging_roots(connection))
                .transpose();
            let mut response = match roots_current {
                Ok(Some(roots)) if roots != known_roots => Err(ServiceError::new(
                    "scope_changed",
                    "The open SSH workspaces changed. Review the selection again before staging.",
                )),
                Ok(_) if grouped => {
                    let mut envelope = ssh.agent_envelope(tool, request, prepared_import);
                    envelope["scopes"] = json!(writers);
                    ssh.helper(root, "connection.agent_folder", envelope).await
                }
                Ok(_) => ssh.agent(root, tool, request, prepared_import).await,
                Err(error) => Err(error),
            };
            if let Some(handle) = upload {
                let _ = call("handles.release", json!({"handle":handle})).await;
            }
            if let Some(handle) = copied {
                let _ = ssh
                    .agent(root, "handles.release", json!({"handle":handle}), None)
                    .await;
            }
            if let Ok(result) = &mut response {
                if grouped {
                    let changed = result
                        .as_object_mut()
                        .and_then(|object| object.remove("stage_roots"));
                    if staging {
                        stage_roots.extend(
                            changed
                                .as_ref()
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str)
                                .filter(|root| writers.contains(root))
                                .map(str::to_owned),
                        );
                    }
                } else if staging {
                    stage_roots.push(root.to_owned());
                }
            }
            response
        })?
    } else {
        control.service.call_in_open_folder(
            principal,
            folder.canonical.as_ref().ok_or_else(unavailable)?,
            &folder.folder.id,
            &folder.folder.origin,
            &author,
            tool,
            request,
        )?
    };
    folder.require_available(&remote)?;
    if let Some(connection) = folder.folder.connection_id {
        for root in stage_roots {
            let _ = app.emit(
                "tagrex://remote-agent-stage-changed",
                json!({"connectionId":connection,"root":root}),
            );
        }
    }
    Ok(result)
}

fn wire_path_within(path: &str, root: &str) -> bool {
    let root = root.trim_end_matches('/');
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

#[cfg(test)]
mod routing_tests {
    use super::*;

    #[test]
    fn nested_ssh_stage_requests_keep_one_track_owner() {
        let remote = RemoteSessions::default();
        let origin = FolderEditOrigin {
            folder: "open-music".into(),
            author: "Agent".into(),
        };
        let roots = ["/music", "/music/album", "/music/album/disc", "/other"].map(str::to_owned);
        let folder = SshFolder {
            remote: &remote,
            connection: 1,
            principal: "agent",
            origin: &origin,
            path: "/music",
            roots: &roots,
        };
        assert_eq!(folder.primary(), "/music");
        assert_eq!(
            folder.related_roots(),
            BTreeSet::from(["/music", "/music/album", "/music/album/disc"])
        );
        assert_eq!(
            folder
                .stage_owner(&[
                    json!("/music/album/disc/b.flac"),
                    json!("/music/album/disc/a.flac")
                ])
                .unwrap(),
            "/music/album/disc"
        );
        assert_eq!(
            folder
                .stage_owner(&[json!("/music/album/b.flac"), json!("/music/albums/a.flac")])
                .unwrap_err()
                .code,
            "multiple_stage_roots"
        );
        assert_eq!(
            folder
                .stage_owner(&[json!("/other/a.flac")])
                .unwrap_err()
                .code,
            "folder_closed"
        );
        let album = SshFolder {
            path: "/music/album",
            ..folder
        };
        assert_eq!(album.writers(), ["/music/album", "/music/album/disc"]);
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Revision {
    connection_id: Option<u32>,
    root: String,
    revision: u64,
}

fn stage_info(
    service: &Service,
    remote: &RemoteSessions,
    connection: Option<u32>,
    root: &str,
    closing: &[Arc<LiveFolder>],
    retained: &[Arc<LiveFolder>],
    revision: Option<u64>,
) -> Result<Value, ServiceError> {
    let selected = |entry: &&Arc<LiveFolder>| entry.folder.connection_id == connection;
    let ids: Vec<_> = closing
        .iter()
        .filter(selected)
        .map(|entry| entry.folder.origin.clone())
        .collect();
    let canonical = |entry: &Arc<LiveFolder>| {
        let path = PathBuf::from(&entry.folder.path);
        if connection.is_none() {
            std::fs::canonicalize(&path).unwrap_or(path)
        } else {
            path
        }
    };
    let paths: Vec<_> = closing.iter().filter(selected).map(canonical).collect();
    let retained: Vec<_> = retained
        .iter()
        .filter(|entry| entry.folder.connection_id == connection)
        .map(canonical)
        .collect();
    match connection {
        Some(id) => tauri::async_runtime::block_on(async {
            match remote
                .open_folder_request(
                    id,
                    root,
                    "desktop.close_folder_stage",
                    json!({"folders":ids,"paths":paths,"retained":retained,"revision":revision}),
                )
                .await
            {
                Err(error) if error.code == "remote.agent_helper_update" => {
                    let stage = remote
                        .open_folder_request(id, root, "desktop.stage", json!({}))
                        .await?;
                    let affected = stage["plan"]["changes"].as_array().is_some_and(|changes| {
                        changes
                            .iter()
                            .filter_map(|change| change["path"].as_str())
                            .any(|path| {
                                paths
                                    .iter()
                                    .any(|root| wire_path_within(path, &root.to_string_lossy()))
                                    && !retained
                                        .iter()
                                        .any(|root| wire_path_within(path, &root.to_string_lossy()))
                            })
                    });
                    if affected {
                        return Err(error);
                    }
                    Ok(json!({"files":0, "authors":[], "revision":stage["revision"]}))
                }
                result => result,
            }
        })
        .map_err(|error| ServiceError::new(error.code, error.message)),
        None => service.closing_folder_stage(&ids, &paths, &retained, revision),
    }
}

#[tauri::command]
pub(crate) async fn mcp_close_open_folders(
    window: tauri::WebviewWindow,
    ids: Vec<String>,
    revisions: Option<Vec<Revision>>,
    expected_working: Option<BTreeSet<String>>,
) -> Result<Value, ErrorDto> {
    trusted_window(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, ServiceError> {
        let registry = app.state::<OpenFolders>();
        let service = &app.state::<AgentControl>().service;
        let remote = app.state::<RemoteSessions>();
        let (closing, retained): (Vec<_>, Vec<_>) = registry
            .snapshot()?
            .into_iter()
            .partition(|entry| ids.contains(&entry.folder.id));
        if closing.len() != ids.len() {
            return Err(unavailable());
        }
        // Stage calls and closes linearize on the same folder instance. Reads
        // can finish independently, but their result is discarded after close.
        let _guards = if revisions.is_some() {
            closing
                .iter()
                .map(|entry| entry.stage.lock().map_err(|_| unavailable()))
                .collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        let mut groups = BTreeSet::new();
        let mut active = BTreeSet::new();
        for entry in &closing {
            let folder = &entry.folder;
            if let Some(id) = folder.connection_id {
                let roots = registry.staging_roots(id)?;
                let mut found = false;
                for root in roots {
                    if wire_path_within(&folder.path, &root)
                        || wire_path_within(&root, &folder.path)
                    {
                        groups.insert((Some(id), root));
                        found = true;
                    }
                }
                if !found {
                    groups.insert((Some(id), folder.path.clone()));
                }
            } else {
                groups.insert((None, String::new()));
            }
            active.extend(
                entry
                    .working
                    .lock()
                    .map_err(|_| unavailable())?
                    .keys()
                    .cloned(),
            );
        }
        let mut observed = Vec::new();
        let mut authors = BTreeSet::new();
        let mut files = 0u64;
        for (connection_id, root) in groups {
            let info = stage_info(
                service,
                &remote,
                connection_id,
                &root,
                &closing,
                &retained,
                None,
            )?;
            files += info["files"].as_u64().unwrap_or(0);
            let revision = info["revision"].as_u64().ok_or_else(unavailable)?;
            observed.push(Revision {
                connection_id,
                root,
                revision,
            });
            authors.extend(
                info["authors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned),
            );
        }
        if let Some(expected) = revisions {
            if observed != expected {
                return Err(ServiceError::new(
                    "stage_changed",
                    "Staged work changed. Check the folder again before closing.",
                ));
            }
            {
                let activity = closing
                    .iter()
                    .map(|entry| entry.working.lock().map_err(|_| unavailable()))
                    .collect::<Result<Vec<_>, _>>()?;
                if expected_working.as_ref().is_some_and(|expected| {
                    activity
                        .iter()
                        .any(|working| working.keys().any(|author| !expected.contains(author)))
                }) {
                    return Err(ServiceError::new(
                        "folder_activity_changed",
                        "An agent started working in this folder. Check it again before closing.",
                    ));
                }
                for entry in &closing {
                    entry.closed.store(true, Ordering::Release);
                }
            }
            for revision in &observed {
                if let Err(error) = stage_info(
                    service,
                    &remote,
                    revision.connection_id,
                    &revision.root,
                    &closing,
                    &retained,
                    Some(revision.revision),
                ) {
                    for entry in &closing {
                        entry.closed.store(false, Ordering::Release);
                    }
                    return Err(error);
                }
                if let Some(id) = revision.connection_id {
                    let _ = app.emit(
                        "tagrex://remote-agent-stage-changed",
                        json!({"connectionId":id,"root":revision.root}),
                    );
                }
            }
            let mut entries = registry.entries.lock().map_err(|_| unavailable())?;
            registry
                .retired
                .lock()
                .map_err(|_| unavailable())?
                .extend(ids.iter().cloned());
            entries.retain(|id, _| !ids.contains(id));
        }
        Ok(json!({"files":files, "authors":authors, "working":active, "revisions":observed}))
    })
    .await
    .map_err(shell)?
    .map_err(shell)
}

#[tauri::command]
pub(crate) async fn mcp_open_folder_authors(
    window: tauri::WebviewWindow,
    connection_id: Option<u32>,
    roots: Vec<String>,
) -> Result<Value, ErrorDto> {
    trusted_window(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, ServiceError> {
        let Some(id) = connection_id else {
            return app
                .state::<AgentControl>()
                .service
                .open_folder_stage_authors();
        };
        let remote = app.state::<RemoteSessions>();
        let mut authors: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for root in BTreeSet::from_iter(roots) {
            let result = tauri::async_runtime::block_on(remote.open_folder_request(
                id,
                &root,
                "desktop.folder_stage_authors",
                json!({}),
            ))
            .map_err(|error| ServiceError::new(error.code, error.message))?;
            for (path, names) in result.as_object().into_iter().flatten() {
                authors.entry(path.clone()).or_default().extend(
                    names
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                );
            }
        }
        Ok(json!(authors))
    })
    .await
    .map_err(shell)?
    .map_err(shell)
}

#[tauri::command]
pub(crate) async fn mcp_keep_local_stage(window: tauri::WebviewWindow) -> Result<(), ErrorDto> {
    trusted_window(&window)?;
    let service = window.state::<AgentControl>().service.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.keep_local_stage_for_next_launch().map_err(shell)
    })
    .await
    .map_err(shell)?
}

#[tauri::command]
pub(crate) async fn mcp_restore_local_stage(
    window: tauri::WebviewWindow,
) -> Result<bool, ErrorDto> {
    trusted_window(&window)?;
    let service = window.state::<AgentControl>().service.clone();
    tauri::async_runtime::spawn_blocking(move || service.restore_kept_local_stage().map_err(shell))
        .await
        .map_err(shell)?
}
