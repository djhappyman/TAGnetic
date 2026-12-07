//! Server-owned TAGnetic workspaces, scoped to explicitly configured roots.
use crate::protocol::RpcError;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tagrex_commands::App;
use tagrex_player::tempo::{TempoDetector, TempoError};
use tagrex_service::{
    private_storage, BpmAnalysisOptions, DesktopBackend, Principal, Service, ServiceError,
    StageIntent,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Intents {
    revision: u64,
    edits: Vec<StageIntent>,
    #[serde(default)]
    folder_origins: std::collections::BTreeMap<String, String>,
}

pub(super) struct Workspace {
    pub(super) studio: crate::studio::RemoteStudio,
    artwork: crate::artwork::Jobs,
    service: Service,
    principal: Principal,
    profile: PathBuf,
}

impl Workspace {
    pub(super) fn agent_service(&self) -> &Service {
        &self.service
    }

    pub(super) fn preview_text_list(
        &self,
        paths: &[PathBuf],
        assignments: &tagrex_commands::TextListAssignments<'_>,
    ) -> Result<tagrex_commands::PlanDto, RpcError> {
        self.service
            .preview_ssh_text_list(&self.principal, paths, assignments)
            .map_err(service_error)
    }

    pub(super) fn numbering_scope<'a>(
        &'a self,
        revision: u64,
        paths: &'a [PathBuf],
    ) -> tagrex_service::SshNumberingScope<'a> {
        tagrex_service::SshNumberingScope {
            service: &self.service,
            principal: &self.principal,
            revision,
            paths,
        }
    }

    pub(super) fn prepare_group(
        &self,
        revision: u64,
        paths: &[String],
    ) -> Result<tagrex_service::SshGroupScope<'_>, RpcError> {
        self.service
            .prepare_ssh_group_scope(&self.principal, revision, paths)
            .map_err(service_error)
    }

    pub(super) fn prepare_group_quick(
        &self,
        revision: u64,
        paths: &[String],
        tool: &str,
        request: &Value,
        open_image: impl Fn(&Path) -> io::Result<File>,
    ) -> Result<tagrex_service::SshGroupQuick<'_>, RpcError> {
        self.service
            .prepare_ssh_group_quick(&self.principal, revision, paths, tool, request, open_image)
            .map_err(service_error)
    }

    pub(super) fn settle_group_recovery(
        &self,
        revision: u64,
        paths: &[String],
        plan_digest: &str,
        operation: &str,
    ) -> Result<(), RpcError> {
        self.service
            .settle_recovered_ssh_group_scope(
                &self.principal,
                revision,
                paths,
                plan_digest,
                operation,
            )
            .map_err(service_error)
    }

    pub(super) fn group_restore(
        &self,
        revision: u64,
        paths: &[String],
        plan_digest: &str,
        operation: &str,
    ) -> Result<tagrex_service::SshGroupHistory<'_>, RpcError> {
        self.service
            .lock_group_restore(&self.principal, revision, paths, plan_digest, operation)
            .map_err(service_error)
    }

    pub(super) fn group_history(
        &self,
        paths: &[PathBuf],
        moving: bool,
    ) -> Result<tagrex_service::SshGroupHistory<'_>, RpcError> {
        self.service
            .lock_ssh_group_history(&self.principal, paths, moving)
            .map_err(service_error)
    }

    pub(super) fn guard_audio_replacement(
        &self,
        paths: &[PathBuf],
    ) -> io::Result<tagrex_service::SshGroupHistory<'_>> {
        self.service
            .lock_ssh_group_history(&self.principal, paths, true)
            .map_err(|error| if error.code == "conflict" {
                io::Error::other("Apply or clear staged edits to the affected recordings before replacing them.")
            } else {
                io::Error::other(error.message)
            })
    }

    pub(super) fn group_history_recovery(
        &self,
    ) -> Result<tagrex_service::SshGroupHistory<'_>, RpcError> {
        self.service
            .lock_ssh_group_history_recovery(&self.principal)
            .map_err(service_error)
    }

    pub(super) fn latest_history_order(&self) -> Result<u64, RpcError> {
        self.service
            .latest_ssh_history_order(&self.principal)
            .map_err(service_error)
    }

    pub(super) fn history_order(
        &self,
        operation: &str,
        redo: bool,
    ) -> Result<Option<u64>, RpcError> {
        self.service
            .ssh_history_order(&self.principal, operation, redo)
            .map_err(service_error)
    }

    pub(super) fn export_connection(
        &self,
        args: &Value,
        paths: &[PathBuf],
        rows: &[tagrex_commands::TrackDto],
        open_track: impl Fn(&Path) -> io::Result<File>,
    ) -> Result<Value, RpcError> {
        self.service
            .export_ssh_connection(&self.principal, args, paths, rows, open_track)
            .map_err(service_error)
    }

    pub(super) fn scan_duplicates(
        &self,
        args: &Value,
        paths: Vec<PathBuf>,
        read_row: impl Fn(&Path) -> Result<tagrex_commands::TrackDto, ServiceError> + Send + 'static,
        open_track: impl Fn(&Path) -> io::Result<File> + Send + 'static,
    ) -> Result<Value, RpcError> {
        self.service
            .scan_ssh_duplicates(&self.principal, args, paths, read_row, open_track)
            .map_err(service_error)
    }

    pub(super) fn profile(&self) -> &Path {
        &self.profile
    }

    pub(super) fn has_file_review(&self) -> Result<bool, RpcError> {
        self.service.has_ssh_file_review().map_err(service_error)
    }

    pub(super) fn apply_file_preferences(
        &self,
        preferences: Option<&tagrex_commands::FileOperationPreferences>,
        locks: &[String],
    ) -> Result<(), RpcError> {
        self.service
            .apply_ssh_file_preferences(&self.principal, preferences, locks)
            .map_err(service_error)?;
        if let Some(preferences) = preferences {
            self.studio.apply_file_preferences(preferences);
        }
        Ok(())
    }

    pub(super) fn writes_idle(&self) -> bool {
        self.studio.exports_idle() && self.service.write_workers_idle()
    }

    pub(super) fn validate_trash(&self, paths: &[PathBuf]) -> Result<(), RpcError> {
        self.service
            .validate_ssh_trash(&self.principal, paths)
            .map_err(service_error)
    }

    pub(super) fn folder_artwork(
        &self,
        tool: &str,
        args: &Value,
        find_image: impl FnOnce(&[PathBuf]) -> io::Result<Option<(PathBuf, File)>>,
        scope: &crate::library::Root,
    ) -> Result<Value, RpcError> {
        self.service
            .ssh_folder_artwork(
                &self.principal,
                args,
                tool == "desktop.stage_folder_artwork",
                find_image,
                |path| scope.read_approved_covers(path),
            )
            .map_err(service_error)
    }

    pub(super) fn review_folder_cover(
        &self,
        paths: &[PathBuf],
        cover: &tagrex_commands::CoverArtDto,
        scope: &crate::library::Root,
    ) -> Result<tagrex_service::SshFolderCoverReview<'_>, RpcError> {
        self.service
            .review_ssh_folder_cover(&self.principal, &json!({"paths":paths}), cover, |path| {
                scope.read_approved_covers(path)
            })
            .map_err(service_error)
    }

    pub(super) fn prepare_reorganize(
        &self,
        args: &Value,
        target: tagrex_service::SshMoveTarget,
        stage: bool,
    ) -> Result<Value, RpcError> {
        let plan = self
            .service
            .prepare_ssh_reorganize(&self.principal, args, target, stage)
            .map_err(service_error)?;
        serde_json::to_value(plan).map_err(|error| RpcError::unavailable(error.to_string()))
    }

    pub(super) fn import_artwork(
        &self,
        tool: &str,
        args: &Value,
        open_image: impl Fn(&Path) -> io::Result<File>,
    ) -> Result<Value, RpcError> {
        let (request, key) = if tool == "desktop.quick" {
            let key = args["idempotency_key"]
                .as_str()
                .ok_or_else(|| RpcError::invalid("An artwork write key is required"))?;
            (&args["args"], Some(key))
        } else {
            (args, None)
        };
        self.service
            .ssh_import_sibling_artwork(&self.principal, request, key, open_image)
            .map_err(service_error)
    }

    pub(super) fn online_import(
        &self,
        args: &Value,
        undo: bool,
        open_track: impl Fn(&Path) -> io::Result<File>,
    ) -> Result<Value, RpcError> {
        if undo {
            self.service
                .undo_ssh_online_import(&self.principal, args, open_track)
        } else {
            self.service
                .stage_ssh_online_import(&self.principal, args, open_track)
        }
        .map_err(service_error)
    }

    pub(super) fn open(
        root: &Path,
        data: &Path,
        clock: Arc<crate::grouped::GroupedWrites>,
        check_root: impl Fn() -> io::Result<()> + Send + Sync + 'static,
        open_track: impl Fn(&Path) -> io::Result<File> + Send + Sync + 'static,
    ) -> io::Result<Self> {
        check_root()?;
        let directory_path = data.join(format!(
            "library-{:x}",
            Sha256::digest(root.as_os_str().as_encoded_bytes())
        ));
        private_storage::ensure_private_dir(&directory_path)?;
        let app =
            App::open(root, &directory_path.join("journal.sqlite3")).map_err(io::Error::other)?;
        let (preferences, locks) = clock
            .file_preferences()
            .map_err(|error| io::Error::other(error.message))?;
        app.apply_file_preferences(&preferences);
        app.set_locked_fields(&locks);
        let (service, principal) = Service::new_ssh_workspace(
            Arc::new(Mutex::new(Some(app))),
            directory_path.clone(),
            root.to_owned(),
            check_root,
        )
        .map_err(io::Error::other)?;
        service
            .set_ssh_history_clock(move || clock.reserve_sequence())
            .map_err(io::Error::other)?;
        service
            .set_desktop_backend(Arc::new(HeadlessAnalysis { open_track }))
            .map_err(io::Error::other)?;
        let studio = crate::studio::RemoteStudio::new(directory_path.join("audio-cache"));
        studio.apply_file_preferences(&preferences);
        Ok(Self {
            studio,
            artwork: crate::artwork::Jobs::default(),
            service,
            principal,
            profile: directory_path,
        })
    }

    pub(super) fn call(&self, tool: &str, args: Value) -> Result<Value, RpcError> {
        if tool == "workspace.tools" {
            let tools: Vec<_> = Service::tool_catalog()
                .into_iter()
                .filter(|tool| eligible(&tool.name))
                .collect();
            return Ok(json!({"tools": tools}));
        }
        match tool {
            "workspace.folder_tools" => return Ok(tagrex_service::open_folder_tool_catalog()),
            "workspace.agent" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct AgentCall {
                    principal: String,
                    #[serde(default)]
                    origin: Option<tagrex_service::FolderEditOrigin>,
                    root: Option<std::path::PathBuf>,
                    tool: String,
                    args: Value,
                    prepared_import: Option<tagrex_service::PreparedFolderImport>,
                }
                let request: AgentCall = serde_json::from_value(args)
                    .map_err(|error| RpcError::invalid(error.to_string()))?;
                if request.prepared_import.is_some() && request.origin.is_none() {
                    return Err(RpcError::invalid(
                        "A prepared release requires an open folder",
                    ));
                }
                return match request.origin {
                    Some(origin) => self.service.call_ssh_open_folder(
                        &request.principal,
                        origin,
                        request.root.as_deref(),
                        &request.tool,
                        request.args,
                        request.prepared_import,
                    ),
                    None => {
                        self.service
                            .call_ssh_agent(&request.principal, &request.tool, request.args)
                    }
                }
                .map_err(service_error);
            }
            "artwork.upload" => {
                return self
                    .service
                    .upload_artwork(&self.principal, &args)
                    .map_err(service_error);
            }
            "desktop.artwork_job" => return self.artwork.run(&self.service, &self.principal, args),
            "desktop.artwork_stage" => {
                self.service
                    .stage_ssh_optimised_artwork(&self.principal, &args)
                    .map_err(service_error)?;
                return self.stage_snapshot();
            }
            "desktop.preview_numbers" | "desktop.preview_fields" | "desktop.preview_mask" => {
                return self
                    .service
                    .preview_ssh_tool(&self.principal, tool, &args)
                    .map_err(service_error);
            }
            "desktop.align" | "desktop.import_order" => {
                return self
                    .service
                    .match_ssh_release(&self.principal, &args, tool == "desktop.import_order")
                    .map_err(service_error);
            }
            "desktop.folder_stage_authors" => {
                return self
                    .service
                    .open_folder_stage_authors()
                    .map_err(service_error)
            }
            "desktop.close_folder_stage" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct CloseFolder {
                    folders: Vec<String>,
                    paths: Vec<std::path::PathBuf>,
                    retained: Vec<std::path::PathBuf>,
                    revision: Option<u64>,
                }
                let request: CloseFolder = serde_json::from_value(args)
                    .map_err(|error| RpcError::invalid(error.to_string()))?;
                return self
                    .service
                    .closing_folder_stage(
                        &request.folders,
                        &request.paths,
                        &request.retained,
                        request.revision,
                    )
                    .map_err(service_error);
            }
            "desktop.stage" => return self.stage_snapshot(),
            "desktop.edit" => {
                let request: Intents = serde_json::from_value(args)
                    .map_err(|error| RpcError::invalid(error.to_string()))?;
                self.service
                    .stage_ssh_intents_in_folders(
                        &self.principal,
                        request.edits,
                        request.revision,
                        request.folder_origins,
                    )
                    .map_err(service_error)?;
                self.service.checkpoint_ssh_stage().map_err(service_error)?;
                return self.stage_snapshot();
            }
            "desktop.clear" => {
                let revision = args
                    .get("revision")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| RpcError::invalid("A stage revision is required"))?;
                self.service
                    .clear_ssh_stage(&self.principal, revision)
                    .map_err(service_error)?;
                self.service.checkpoint_ssh_stage().map_err(service_error)?;
                return self.stage_snapshot();
            }
            "desktop.quick" => {
                return self
                    .service
                    .commit_ssh_quick(&self.principal, &args)
                    .map_err(service_error);
            }
            "desktop.apply" => {
                return self
                    .service
                    .commit_ssh_stage(&self.principal, &args)
                    .map_err(service_error);
            }
            _ => {}
        }
        if !eligible(tool) {
            return Err(RpcError::denied(
                "This operation is not available to the SSH workspace",
            ));
        }
        let result = self
            .service
            .call(&self.principal, tool, args)
            .map_err(service_error)?;
        if tool.starts_with("draft.") || matches!(tool, "history.undo" | "history.redo") {
            self.service.checkpoint_ssh_stage().map_err(service_error)?;
        }
        Ok(result)
    }

    fn stage_snapshot(&self) -> Result<Value, RpcError> {
        let snapshot = self.service.shared_stage().map_err(service_error)?;
        let mut response = json!({"revision":snapshot.revision,"plan":snapshot.plan});
        if let Some(plan) = &snapshot.plan {
            let targets = self
                .service
                .staged_reorganize_targets(plan)
                .map_err(service_error)?;
            if !targets.is_empty() {
                response["reorganize_targets"] = json!(targets);
            }
        }
        Ok(response)
    }
}

fn eligible(tool: &str) -> bool {
    // The transport identifies the desktop account. Desktop settings, pairing
    // or other sources never become part of this account's workspace.
    tool.starts_with("files.") && !matches!(tool, "files.write" | "files.open")
        || tool.starts_with("draft.")
        || tool.starts_with("history.")
        || tool.starts_with("operations.")
        || tool.starts_with("artwork.") && tool != "artwork.fetch"
        || matches!(
            tool,
            "exports.create" | "analysis.duplicates" | "analysis.bpm" | "schema.catalog"
        )
        || matches!(
            tool,
            "session.status"
                | "staging.get"
                | "plan.commit"
                | "queries.cancel"
                | "handles.release"
                | "masks.render"
        )
}

struct HeadlessAnalysis<F> {
    open_track: F,
}

impl<F> DesktopBackend for HeadlessAnalysis<F>
where
    F: Fn(&Path) -> io::Result<File> + Send + Sync,
{
    fn call(&self, action: &str, _: Value) -> Result<Value, ServiceError> {
        Err(ServiceError::new(
            "unavailable",
            format!("{action} is not a headless action"),
        ))
    }

    fn bpm_with_options(
        &self,
        paths: &[PathBuf],
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize),
        options: BpmAnalysisOptions,
    ) -> Result<Value, ServiceError> {
        let mut detector = TempoDetector::new()
            .map_err(|message| ServiceError::new("analysis_failed", message))?;
        let duration = Duration::from_secs(u64::from(options.max_minutes) * 60);
        let mut detected = Vec::new();
        let mut skipped = 0;
        let mut no_tempo = 0;
        let mut failed = Vec::new();
        let mut completed = 0;
        for (index, path) in paths.iter().enumerate() {
            progress(index, paths.len());
            if cancel.load(Ordering::Acquire) {
                break;
            }
            let Ok(file) = (self.open_track)(path) else {
                failed.push(path);
                completed += 1;
                continue;
            };
            if options.max_minutes > 0 {
                let length = file.try_clone().ok().and_then(|read| {
                    tagrex_core::model::TagEngine::read_with_props_file(
                        read,
                        Path::new(path.file_name()?),
                    )
                    .ok()
                });
                if length.is_some_and(|read| read.props.duration_secs > duration.as_secs()) {
                    skipped += 1;
                    completed += 1;
                    continue;
                }
            }
            match detector.detect_file(file, cancel) {
                Ok(Some(bpm)) => detected.push(
                    json!({"path":path,"bpm":tagrex_commands::bpm_in_range(bpm, options.floor)}),
                ),
                Err(TempoError::Cancelled) => break,
                Ok(None) => no_tempo += 1,
                Err(TempoError::Failed(_)) => failed.push(path),
            }
            completed += 1;
        }
        progress(completed, paths.len());
        Ok(json!({"detected":detected,"skipped":skipped,"no_tempo":no_tempo,"failed":failed}))
    }
}

pub(super) fn service_error(error: tagrex_service::ServiceError) -> RpcError {
    RpcError::workspace(error.code, error.message)
}
