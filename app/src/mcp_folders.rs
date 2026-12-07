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
    ssh_remote::RemoteSessions,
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

impl LiveFolder {
    fn available(&self, remote: &RemoteSessions) -> bool {
        !self.closed.load(Ordering::Acquire)
            && self.folder.connection_id.map_or_else(
                || self.canonical.is_some(),
                |id| remote.available_open_folder(id),
            )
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
        if !folder.available(&remote) {
            return Err(unavailable());
        }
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
    if !folder.available(&remote) {
        return Err(unavailable());
    }
    let mut stage_root = None;
    let result = if let Some(connection) = folder.folder.connection_id {
        let origin = FolderEditOrigin {
            folder: folder.folder.origin.clone(),
            author,
        };
        let known_roots = app.state::<OpenFolders>().staging_roots(connection)?;
        let resolve_root = |path: &str| {
            known_roots
                .iter()
                .filter(|root| wire_path_within(path, root))
                .max_by_key(|root| root.len())
                .map(String::as_str)
        };
        let path = &folder.folder.path;
        let mut root = resolve_root(path).unwrap_or(path);
        if staging {
            if let Some(paths) = request["paths"].as_array() {
                let mut owners = paths.iter().map(|value| {
                    let track = value.as_str().ok_or_else(unavailable)?;
                    if !wire_path_within(track, path) {
                        return Err(unavailable());
                    }
                    Ok(resolve_root(track).unwrap_or(path.as_str()))
                });
                if let Some(owner) = owners.next() {
                    root = owner?;
                    for owner in owners {
                        if owner? != root {
                            return Err(ServiceError::new(
                                "multiple_stage_roots",
                                "Stage files from each SSH workspace in a separate request.",
                            ));
                        }
                    }
                }
            }
        }
        stage_root = Some(root.to_owned());
        tauri::async_runtime::block_on(async {
            let call = |tool: &'static str, args: Value| {
                let remote = &remote;
                async move {
                    remote
                        .open_folder_request(connection, root, tool, args)
                        .await
                        .map_err(|error| ServiceError::new(error.code, error.message))
                }
            };
            let agent_call = |tool: &'static str, args: Value| {
                call(
                    "workspace.agent",
                    json!({
                        "principal":principal,"origin":origin,"root":path,"tool":tool,"args":args,
                    }),
                )
            };
            let mut upload = None;
            let local_cover = if tool == "draft.artwork" && request["remove"] != true {
                let asset = request["asset"]
                    .as_str()
                    .ok_or_else(|| ServiceError::invalid("Choose artwork to stage."))?;
                control.service.open_folder_cover(principal, asset)?
            } else {
                None
            };
            if let Some(cover) = local_cover {
                use base64::Engine as _;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(cover.data_base64.as_bytes())
                    .map_err(|_| {
                        ServiceError::new("artwork_invalid", "The selected artwork is unavailable.")
                    })?;
                let track = if let Some(selection) = request["selection"].as_str() {
                    let page = agent_call(
                        "files.selection_page",
                        json!({"selection":selection,"limit":1,"fields":[]}),
                    )
                    .await?;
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
            }
            let response = agent_call(tool, request).await;
            if let Some(handle) = upload {
                let _ = call("handles.release", json!({"handle":handle})).await;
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
    if !folder.available(&remote) {
        return Err(unavailable());
    }
    if staging {
        if let Some(connection) = folder.folder.connection_id {
            let _ = app.emit(
                "tagrex://remote-agent-stage-changed",
                json!({"connectionId":connection,"root":stage_root}),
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
