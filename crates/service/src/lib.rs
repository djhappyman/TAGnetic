//! One authorized service over the desktop's existing session and journal.
//!
//! External connections have private selections and sealed plans. The service
//! never constructs a second `App`, accepts an executable client-authored plan,
//! exposes account credentials, or treats an MCP roots list as authorization.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tagrex_commands::{
    App, CandidateDto, CoverArtDto, PlanDto, ReleaseDto, SearchQueryDto, TrackDto,
};

mod artwork_policy;
mod catalog;
mod domains;
mod json_accounting;
mod open_folders;
pub use open_folders::{
    open_folder_tool, open_folder_tool_catalog, FolderEditOrigin, PreparedFolderImport,
};
mod outputs;
mod plans;
pub mod private_storage;
mod recovery;
mod saved_rows;
use saved_rows::SnapshotRows;
mod ssh_agent_group;
pub use ssh_agent_group::{
    combine_ssh_agent_draft_digest, SshAgentGroupRequest, SshAgentStageScope,
};
mod ssh_group_scope;
mod ssh_reorganize;
pub use ssh_reorganize::SshMoveTarget;
mod ssh_numbering;
mod ssh_search;
mod ssh_text_list;
mod staging;
pub use catalog::{tool_catalog, ToolDefinition};
pub use plans::SshFolderCoverReview;
pub use ssh_group_scope::{
    merge_ssh_group_plans, SshGroupHistory, SshGroupQuick, SshGroupScope, SshHistoryRebase,
    SshRedoReview,
};
pub use ssh_numbering::{preview_ssh_group_numbering, SshNumberingScope};
pub use staging::{
    SharedStageSnapshot, StageArtworkCover, StageArtworkDelta, StageBlockDelta, StageDelta,
    StageFieldDelta, StageFieldRef, StageIntent, StageIntentOutcome, StageIntentRequest,
    StageRenameDelta, StageTagDelta,
};

pub type SharedApp = Arc<Mutex<Option<App>>>;
pub type ServiceResult<T> = Result<T, ServiceError>;
type EventSink = Arc<dyn Fn(&str, Value) + Send + Sync>;
const MAX_HANDLES: usize = 256;
const MAX_ARGUMENT_BYTES: usize = 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
pub const SSH_RELEASE_IMAGE_PAGE_BYTES: usize = 512 * 1024;
const SSH_RELEASE_IMAGE_TTL: std::time::Duration = std::time::Duration::from_secs(15 * 60);
const MAX_PAGE: usize = 500;
const MAX_SELECTION_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceError {
    pub code: String,
    pub message: String,
}
impl ServiceError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_argument", message)
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new("conflict", message)
    }
}
impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for ServiceError {}
impl From<std::io::Error> for ServiceError {
    fn from(_: std::io::Error) -> Self {
        Self::new(
            "storage_error",
            "Application service storage is unavailable",
        )
    }
}
impl From<serde_json::Error> for ServiceError {
    fn from(error: serde_json::Error) -> Self {
        Self::invalid(error.to_string())
    }
}
impl From<tagrex_commands::query::QueryError> for ServiceError {
    fn from(error: tagrex_commands::query::QueryError) -> Self {
        match error {
            tagrex_commands::query::QueryError::Cancelled => {
                Self::new("cancelled", "This query lane was cancelled or superseded")
            }
            tagrex_commands::query::QueryError::Resource(
                tagrex_core::resources::AdmissionError::Busy,
            ) => Self::new("resource_busy", error.to_string()),
            tagrex_commands::query::QueryError::Resource(
                tagrex_core::resources::AdmissionError::TooLarge,
            ) => Self::new("resource_limit", error.to_string()),
            other => Self::invalid(other.to_string()),
        }
    }
}

impl From<tagrex_commands::AppError> for ServiceError {
    fn from(error: tagrex_commands::AppError) -> Self {
        // Provider responses may contain credential-bearing request URLs. Do not
        // propagate their error bodies; the provider adapter supplies safe errors.
        let code = match &error {
            tagrex_commands::AppError::Output(tagrex_commands::OutputError::RecoveryRequired {
                ..
            }) => "recovery_required",
            tagrex_commands::AppError::Output(tagrex_commands::OutputError::Resource(
                tagrex_core::resources::AdmissionError::Busy,
            )) => "resource_busy",
            tagrex_commands::AppError::Output(tagrex_commands::OutputError::Resource(
                tagrex_core::resources::AdmissionError::TooLarge,
            )) => "resource_limit",
            tagrex_commands::AppError::Output(tagrex_commands::OutputError::Changed(_)) => {
                "stale_file"
            }
            tagrex_commands::AppError::Resource(tagrex_core::resources::AdmissionError::Busy) => {
                "resource_busy"
            }
            tagrex_commands::AppError::Resource(
                tagrex_core::resources::AdmissionError::TooLarge,
            ) => "resource_limit",
            tagrex_commands::AppError::Plan(tagrex_core::plan::PlanError::RollbackIncomplete {
                ..
            })
            | tagrex_commands::AppError::Plan(tagrex_core::plan::PlanError::RecoveryRequired {
                ..
            }) => "recovery_required",
            tagrex_commands::AppError::Plan(tagrex_core::plan::PlanError::Cancelled) => {
                "cancelled_and_restored"
            }
            tagrex_commands::AppError::Plan(
                tagrex_core::plan::PlanError::UndoPreflightConflict(_),
            ) => "undo_conflict",
            tagrex_commands::AppError::Plan(
                tagrex_core::plan::PlanError::Stale(_)
                | tagrex_core::plan::PlanError::ChangedSinceApplied(_),
            ) => "stale_file",
            tagrex_commands::AppError::Plan(tagrex_core::plan::PlanError::OutsideRoot(_))
            | tagrex_commands::AppError::OutsideRoot(_) => "permission_denied",
            tagrex_commands::AppError::Plan(tagrex_core::plan::PlanError::RenameCollision(_)) => {
                "collision"
            }
            tagrex_commands::AppError::Provider(_) => {
                return Self::new(
                    "provider_error",
                    "The connected source request failed; account credentials are not returned",
                )
            }
            _ => "application_error",
        };
        Self::new(code, error.to_string())
    }
}

/// Issued only by a trusted desktop action. Empty field/provider sets mean no
/// field/provider restriction; an empty root set never grants filesystem access.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub roots: Vec<PathBuf>,
    /// Optional exact-file write scope; empty means the explicitly granted roots.
    #[serde(default)]
    pub write_files: BTreeSet<PathBuf>,
    pub actions: BTreeSet<String>,
    #[serde(default)]
    pub fields: BTreeSet<String>,
    #[serde(default)]
    pub providers: BTreeSet<String>,
    pub max_files: usize,
    #[serde(default)]
    pub expires_at: Option<u64>,
}
impl Default for Grant {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            write_files: BTreeSet::new(),
            actions: ["read".into(), "stage".into()].into(),
            fields: BTreeSet::new(),
            providers: BTreeSet::new(),
            max_files: 100_000,
            expires_at: None,
        }
    }
}
#[derive(Debug, Clone)]
pub struct Principal {
    id: String,
    epoch: u64,
    folder: Option<open_folders::FolderPrincipal>,
    session_name: Option<String>,
}
impl Principal {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name_session(&mut self, name: Option<String>) {
        self.session_name = name;
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Pairing {
    pub principal_id: String,
    pub credential: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct ClientRecord {
    id: String,
    label: String,
    credential_hash: String,
    epoch: u64,
    revoked: bool,
    grant: Grant,
}
#[derive(Default, Serialize, Deserialize)]
struct SecurityStore {
    enabled: bool,
    clients: Vec<ClientRecord>,
}

/// Trusted adapters use the same saved-settings owner as the desktop. The CAS
/// revision is SHA-256 of the serialized JSON value (`settings_revision`).
pub trait SettingsBackend: Send + Sync {
    fn read(&self) -> ServiceResult<Value>;
    fn compare_and_write(&self, expected_revision: &str, value: Value) -> ServiceResult<()>;
}
/// Keeps all provider credentials, clients, rate limits and refresh logic in
/// the existing desktop provider owner. Errors must be redacted by the adapter.
pub trait ProviderBackend: Send + Sync {
    fn status(&self) -> ServiceResult<Value>;
    fn search(&self, source: &str, query: &SearchQueryDto) -> ServiceResult<Vec<CandidateDto>>;
    fn fetch_release(&self, source: &str, id: &str) -> ServiceResult<ReleaseDto>;
    fn fetch_image(&self, source: &str, url: &str) -> ServiceResult<CoverArtDto>;
}
/// Optional shell capabilities are explicitly enumerated by the desktop owner.
/// There is intentionally no arbitrary invoke/eval/shell command endpoint.
pub trait DesktopBackend: Send + Sync {
    fn call(&self, action: &str, args: Value) -> ServiceResult<Value>;
    fn bpm_with_options(
        &self,
        paths: &[PathBuf],
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize),
        _options: BpmAnalysisOptions,
    ) -> ServiceResult<Value> {
        self.bpm(paths, cancel, progress)
    }

    fn bpm(
        &self,
        _paths: &[PathBuf],
        _cancel: &AtomicBool,
        _progress: &mut dyn FnMut(usize, usize),
    ) -> ServiceResult<Value> {
        Err(ServiceError::new(
            "unavailable",
            "This host does not provide native BPM analysis",
        ))
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BpmAnalysisOptions {
    pub floor: u32,
    pub max_minutes: u16,
}

#[derive(Clone)]
struct SavedSnapshot {
    generation: u64,
    rows: Arc<SnapshotRows>,
    index: Arc<tagrex_commands::query::QueryIndex>,
}

impl SavedSnapshot {
    fn new(
        generation: u64,
        rows: Arc<SnapshotRows>,
        index: Arc<tagrex_commands::query::QueryIndex>,
    ) -> ServiceResult<Self> {
        // These owners are immutable. Check their ordered pairing before
        // caching so each later handle can reuse that validation.
        if index.rows.len() != rows.len()
            || index
                .rows
                .iter()
                .zip(rows.iter())
                .any(|(native, dto)| native.path != dto.path)
        {
            return Err(ServiceError::new(
                "stale_snapshot",
                "Saved rows and native query rows no longer describe one snapshot",
            ));
        }
        Ok(Self {
            generation,
            rows,
            index,
        })
    }
}

#[derive(Clone)]
struct Snapshot {
    owner: String,
    id: String,
    rows: Arc<SnapshotRows>,
    index: Arc<tagrex_commands::query::QueryIndex>,
}
#[derive(Clone)]
struct Selection {
    owner: String,
    paths: Vec<PathBuf>,
    bytes: usize,
}
#[derive(Clone)]
struct Asset {
    owner: String,
    cover: CoverArtDto,
    digest: String,
    bytes: usize,
    width: u32,
    height: u32,
}
struct SshReleaseImage {
    track: PathBuf,
    mime: String,
    data: Vec<u8>,
    length: usize,
    touched: std::time::Instant,
}
#[derive(Clone)]
struct ReleaseReceipt {
    owner: String,
    source: String,
    release: ReleaseDto,
}
#[derive(Clone)]
struct ImageReceipt {
    owner: String,
    source: String,
    url: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct OperationRecord {
    id: String,
    owner: String,
    key_hash: String,
    digest: String,
    plan_id: String,
    status: String,
    processed: usize,
    total: usize,
    result: Option<Value>,
    error: Option<ServiceError>,
    #[serde(default)]
    interrupted_phase: Option<String>,
    #[serde(default)]
    library_root: Option<PathBuf>,
    #[serde(default)]
    accepted_digest: Option<String>,
    #[serde(default)]
    scope_digest: Option<String>,
    #[serde(default)]
    scope_id: Option<String>,
}
struct Operation {
    record: Mutex<OperationRecord>,
    cancel: AtomicBool,
}
struct State {
    security: SecurityStore,
    snapshots: HashMap<String, Snapshot>,
    snapshot_cache: Option<SavedSnapshot>,
    selections: HashMap<String, Selection>,
    query_lanes: HashMap<(String, String), (String, Arc<AtomicBool>)>,
    plans: HashMap<String, plans::SealedPlan>,
    assets: HashMap<String, Asset>,
    ssh_release_images: HashMap<String, SshReleaseImage>,
    releases: HashMap<String, ReleaseReceipt>,
    image_receipts: HashMap<String, ImageReceipt>,
    operations: HashMap<String, Arc<Operation>>,
    manual_plan: Option<PlanDto>,
    manual_revision: u64,
    stage: staging::StageState,
    recovery_required: bool,
    redo_revision: u64,
}
type HistoryClock = Box<dyn Fn() -> io::Result<u64> + Send + Sync>;

/// Desktop authority supplied by an already authenticated, private transport.
struct SshOwner {
    grant: Grant,
    agent_grant: Grant,
    check_root: Box<dyn Fn() -> io::Result<()> + Send + Sync>,
    reviewed_files: Mutex<BTreeMap<String, plans::Identity>>,
    checkpoint: Mutex<staging::SshCheckpointState>,
    history_clock: Mutex<Option<HistoryClock>>,
}

const SSH_OWNER_ID: &str = "tagnetic-ssh-desktop";
const SSH_AGENT_PREFIX: &str = "tagnetic-ssh-agent-";

struct Inner {
    app: SharedApp,
    directory: PathBuf,
    epoch: String,
    state: Mutex<State>,
    settings: Mutex<Option<Arc<dyn SettingsBackend>>>,
    providers: Mutex<Option<Arc<dyn ProviderBackend>>>,
    desktop: Mutex<Option<Arc<dyn DesktopBackend>>>,
    desktop_open_folders: std::sync::atomic::AtomicBool,
    events: Mutex<Option<EventSink>>,
    mutation: Mutex<()>,
    write_workers: std::sync::atomic::AtomicUsize,
    build_snapshot: Mutex<()>,
    _profile_lease: File,
    ssh_owner: Option<SshOwner>,
    #[cfg(test)]
    fail_next_spawn: AtomicBool,
    #[cfg(test)]
    panic_after_apply: AtomicBool,
}
#[derive(Clone)]
pub struct Service(Arc<Inner>);
impl Service {
    /// Attach to the existing session. `data_dir` is service-owned, private
    /// persistent state under the application profile, never a media directory.
    pub fn new(app: SharedApp, data_dir: PathBuf) -> ServiceResult<Self> {
        Self::with_authority(app, data_dir, None)
    }

    /// Attach an authenticated SSH account to a server-owned library session.
    /// The caller owns the transport, the pinned approved root and the storage
    /// location. The authority is never issued through the agent pairing API.
    pub fn new_ssh_workspace(
        app: SharedApp,
        data_dir: PathBuf,
        root: PathBuf,
        check_root: impl Fn() -> io::Result<()> + Send + Sync + 'static,
    ) -> ServiceResult<(Self, Principal)> {
        check_root()?;
        let owner = SshOwner {
            agent_grant: Grant {
                roots: vec![root.clone()],
                actions: ["read", "stage"].into_iter().map(str::to_owned).collect(),
                ..Grant::default()
            },
            grant: Grant {
                roots: vec![root],
                actions: ["read", "stage", "write", "history", "outputs", "trash"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                ..Grant::default()
            },
            check_root: Box::new(check_root),
            reviewed_files: Mutex::new(BTreeMap::new()),
            checkpoint: Mutex::default(),
            history_clock: Mutex::default(),
        };
        let service = Self::with_authority(app, data_dir, Some(owner))?;
        service.restore_ssh_checkpoint()?;
        service.recover_completed_ssh_apply()?;
        service.recover_completed_ssh_undo()?;
        Ok((
            service,
            Principal {
                id: SSH_OWNER_ID.to_owned(),
                epoch: 1,
                folder: None,
                session_name: None,
            },
        ))
    }

    /// The authenticated SSH desktop binds the external actor after a local
    /// grant check. Only that actor's stable identifier crosses the transport,
    /// so draft and snapshot ownership remain independent between agents.
    pub fn call_ssh_agent(&self, actor: &str, tool: &str, args: Value) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none()
            || actor.is_empty()
            || actor.len() > 128
            || !actor
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
            || !matches!(
                tool,
                "files.snapshot"
                    | "files.page"
                    | "files.query"
                    | "files.read"
                    | "handles.release"
                    | "staging.get"
                    | "draft.create"
            )
        {
            return Err(denied());
        }
        let principal = Principal {
            id: format!("{SSH_AGENT_PREFIX}{}", hash(actor.as_bytes())),
            epoch: 1,
            folder: None,
            session_name: None,
        };
        let result = self.call(&principal, tool, args)?;
        if tool == "draft.create" {
            self.checkpoint_ssh_stage()?;
        }
        Ok(result)
    }

    fn with_authority(
        app: SharedApp,
        data_dir: PathBuf,
        ssh_owner: Option<SshOwner>,
    ) -> ServiceResult<Self> {
        private_storage::ensure_private_dir(&data_dir)?;
        let profile_lease = private_storage::open_private_lock(&data_dir.join("profile.lock"))?;
        profile_lease.try_lock().map_err(|_| {
            ServiceError::new(
                "profile_busy",
                "Another service owns this profile; connect to its existing desktop",
            )
        })?;
        let security: SecurityStore =
            read_json(&data_dir.join("clients.json"))?.unwrap_or_default();
        let previous: Vec<OperationRecord> =
            read_json(&data_dir.join("operations.json"))?.unwrap_or_default();
        let mut recovery_required = false;
        let operations = previous.into_iter().map(|mut record| {
            if record.status=="recovery_required" {recovery_required=true;}
            if matches!(record.status.as_str(), "queued" | "preflight" | "writing" | "rolling_back" | "undoing" | "redoing") {
                record.interrupted_phase=Some(record.status.clone());
                record.status = "recovery_required".into();
                record.error = Some(ServiceError::new("unknown_outcome", "The application stopped before this operation had a durable terminal receipt; inspect journal before retrying"));
                recovery_required = true;
            }
            (record.id.clone(), Arc::new(Operation { record: Mutex::new(record), cancel: AtomicBool::new(false) }))
        }).collect();
        let mut stage = staging::StageState::default();
        // The stage session identifies this process' live stage to delta
        // callers; it is never persisted and never an authorization token.
        stage.session = opaque("stage")?;
        Ok(Self(Arc::new(Inner {
            app,
            directory: data_dir,
            epoch: opaque("epoch")?,
            state: Mutex::new(State {
                security,
                snapshots: HashMap::new(),
                snapshot_cache: None,
                selections: HashMap::new(),
                query_lanes: HashMap::new(),
                plans: HashMap::new(),
                assets: HashMap::new(),
                ssh_release_images: HashMap::new(),
                releases: HashMap::new(),
                image_receipts: HashMap::new(),
                operations,
                manual_plan: None,
                manual_revision: 0,
                stage,
                recovery_required,
                redo_revision: 0,
            }),
            settings: Mutex::new(None),
            providers: Mutex::new(None),
            desktop: Mutex::new(None),
            desktop_open_folders: std::sync::atomic::AtomicBool::new(false),
            events: Mutex::new(None),
            mutation: Mutex::new(()),
            write_workers: std::sync::atomic::AtomicUsize::new(0),
            build_snapshot: Mutex::new(()),
            _profile_lease: profile_lease,
            ssh_owner,
            #[cfg(test)]
            fail_next_spawn: AtomicBool::new(false),
            #[cfg(test)]
            panic_after_apply: AtomicBool::new(false),
        })))
    }
    pub fn tool_catalog() -> Vec<ToolDefinition> {
        tool_catalog()
    }
    pub fn set_settings_backend(&self, backend: Arc<dyn SettingsBackend>) -> ServiceResult<()> {
        *lock(&self.0.settings)? = Some(backend);
        Ok(())
    }
    pub fn set_provider_backend(&self, backend: Arc<dyn ProviderBackend>) -> ServiceResult<()> {
        *lock(&self.0.providers)? = Some(backend);
        Ok(())
    }
    pub fn set_desktop_backend(&self, backend: Arc<dyn DesktopBackend>) -> ServiceResult<()> {
        *lock(&self.0.desktop)? = Some(backend);
        Ok(())
    }
    pub fn set_event_sink(&self, sink: EventSink) -> ServiceResult<()> {
        *lock(&self.0.events)? = Some(sink);
        Ok(())
    }
    pub fn set_enabled(&self, enabled: bool) -> ServiceResult<()> {
        let mut state = lock(&self.0.state)?;
        state.security.enabled = enabled;
        if !enabled {
            for (_, lane) in state.query_lanes.values() {
                lane.store(true, Ordering::Release);
            }
            for operation in state.operations.values() {
                operation.cancel.store(true, Ordering::Release);
            }
        }
        write_json(&self.0.directory.join("clients.json"), &state.security)?;
        drop(state);
        if !enabled {
            self.stop_analysis()?;
        }
        self.emit("service_changed", json!({"enabled":enabled}));
        Ok(())
    }
    pub fn enabled(&self) -> ServiceResult<bool> {
        Ok(lock(&self.0.state)?.security.enabled)
    }
    pub fn pair_client(&self, label: String, mut grant: Grant) -> ServiceResult<Pairing> {
        if label.trim().is_empty()
            || label.len() > 128
            || grant.max_files == 0
            || grant.max_files > 1_000_000
        {
            return Err(ServiceError::invalid(
                "Provide a short client label and a 1..1000000 file budget",
            ));
        }
        let known = [
            "read",
            "stage",
            "write",
            "providers",
            "settings",
            "outputs",
            "history",
            "open",
            "trash",
            "playback",
            "ui",
            "ssh_read",
            "ssh_stage",
            "open_folders",
        ];
        if grant.actions.iter().any(|a| !known.contains(&a.as_str())) {
            return Err(ServiceError::invalid("Unknown grant action"));
        }
        for root in &mut grant.roots {
            *root = fs::canonicalize(&*root)?;
            if !root.is_dir() {
                return Err(ServiceError::invalid(
                    "Grant roots must be existing directories",
                ));
            }
        }
        let mut write_files = BTreeSet::new();
        for path in &grant.write_files {
            let canonical = fs::canonicalize(path)?;
            if !canonical.is_file() || !grant.roots.iter().any(|r| canonical.starts_with(r)) {
                return Err(ServiceError::invalid(
                    "Exact write files must be existing files inside approved roots",
                ));
            }
            write_files.insert(canonical);
        }
        grant.write_files = write_files;
        let credential = opaque("tagnetic")?;
        let id = opaque("client")?;
        let record = ClientRecord {
            id: id.clone(),
            label,
            credential_hash: hash(credential.as_bytes()),
            epoch: 1,
            revoked: false,
            grant,
        };
        let mut state = lock(&self.0.state)?;
        if state.security.clients.len() >= 64 {
            return Err(ServiceError::new(
                "quota",
                "Revoke/remove obsolete clients before pairing more",
            ));
        }
        state.security.clients.push(record);
        let mut published = false;
        if let Err(error) = write_json_with_publication(
            &self.0.directory.join("clients.json"),
            &state.security,
            || published = true,
        ) {
            // A directory sync can fail after the new file is visible. Keep
            // memory aligned with that file, but never hand out a credential
            // when its durability could not be confirmed.
            if !published {
                state.security.clients.pop();
            }
            return Err(error);
        }
        drop(state);
        self.emit("service_changed", json!({"paired":id}));
        Ok(Pairing {
            principal_id: id,
            credential,
        })
    }
    pub fn list_clients(&self) -> ServiceResult<Value> {
        let state = lock(&self.0.state)?;
        Ok(
            json!({"enabled":state.security.enabled,"clients":state.security.clients.iter().map(|c| json!({"id":c.id,"label":c.label,"grant":c.grant,"revoked":c.revoked})).collect::<Vec<_>>() }),
        )
    }
    pub fn has_agent_pairing(&self) -> ServiceResult<bool> {
        Ok(lock(&self.0.state)?
            .security
            .clients
            .iter()
            .any(|client| !client.revoked && !expired(&client.grant)))
    }
    pub fn revoke_client(&self, id: &str) -> ServiceResult<()> {
        let mut state = lock(&self.0.state)?;
        let client = state
            .security
            .clients
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or_else(|| ServiceError::new("not_found", "Client not found"))?;
        client.revoked = true;
        client.epoch += 1;
        for operation in state.operations.values() {
            if lock(&operation.record)?.owner == id {
                operation.cancel.store(true, Ordering::Release);
            }
        }
        for ((owner, _), (_, lane)) in &state.query_lanes {
            if owner == id {
                lane.store(true, Ordering::Release);
            }
        }
        state.snapshots.retain(|_, s| s.owner != id);
        state.selections.retain(|_, s| s.owner != id);
        state.plans.retain(|_, p| p.owner != id);
        state.assets.retain(|_, a| a.owner != id);
        state.releases.retain(|_, release| release.owner != id);
        state.image_receipts.retain(|_, image| image.owner != id);
        write_json(&self.0.directory.join("clients.json"), &state.security)?;
        drop(state);
        self.cancel_analysis_for(id)?;
        self.emit("service_changed", json!({"revoked":id}));
        Ok(())
    }
    pub fn require_desktop_open_folders(&self) {
        self.0.desktop_open_folders.store(true, Ordering::Release);
    }

    pub fn repair_desktop_pairing(&self, id: &str) -> ServiceResult<()> {
        let mut state = lock(&self.0.state)?;
        let client = state
            .security
            .clients
            .iter_mut()
            .find(|client| client.id == id && !client.revoked && !expired(&client.grant))
            .ok_or_else(denied)?;
        if client.grant.actions.contains("open_folders") {
            return Ok(());
        }
        let previous = client.grant.clone();
        client.grant.roots.clear();
        client.grant.write_files.clear();
        client.grant.actions = ["read", "open_folders", "providers"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut published = false;
        if let Err(error) = write_json_with_publication(
            &self.0.directory.join("clients.json"),
            &state.security,
            || published = true,
        ) {
            if !published {
                if let Some(client) = state
                    .security
                    .clients
                    .iter_mut()
                    .find(|client| client.id == id)
                {
                    client.grant = previous;
                }
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn authenticate(&self, credential: &str) -> ServiceResult<Principal> {
        if credential.len() > 4096 {
            return Err(denied());
        }
        let digest = hash(credential.as_bytes());
        let state = lock(&self.0.state)?;
        if !state.security.enabled {
            return Err(ServiceError::new(
                "disabled",
                "External agent access is disabled",
            ));
        }
        let client = state
            .security
            .clients
            .iter()
            .find(|c| {
                constant_eq(c.credential_hash.as_bytes(), digest.as_bytes())
                    && !c.revoked
                    && !expired(&c.grant)
            })
            .ok_or_else(denied)?;
        if self.0.desktop_open_folders.load(Ordering::Acquire)
            && !client.grant.actions.contains("open_folders")
        {
            return Err(ServiceError::new(
                "pairing_upgrade",
                "In TAGnetic, open Settings → MCP connection and copy the repaired setup for this pairing.",
            ));
        }
        Ok(Principal {
            id: client.id.clone(),
            epoch: client.epoch,
            folder: None,
            session_name: None,
        })
    }
    fn grant(&self, principal: &Principal, action: &str) -> ServiceResult<Grant> {
        let state = lock(&self.0.state)?;
        Ok(self.grant_in_state(&state, principal, action)?.clone())
    }
    fn check_grant(&self, principal: &Principal, action: &str) -> ServiceResult<()> {
        let state = lock(&self.0.state)?;
        self.grant_in_state(&state, principal, action).map(|_| ())
    }
    fn grant_in_state<'a>(
        &'a self,
        state: &'a State,
        principal: &'a Principal,
        action: &str,
    ) -> ServiceResult<&'a Grant> {
        if let Some(folder) = &principal.folder {
            if !folder.grant.actions.contains(action) {
                return Err(denied());
            }
            if let Some(client) = &folder.client {
                self.grant_in_state(state, client, "open_folders")?;
            } else {
                let owner = self.0.ssh_owner.as_ref().ok_or_else(denied)?;
                (owner.check_root)()?;
            }
            return Ok(&folder.grant);
        }
        if principal.epoch == 1
            && (principal.id == SSH_OWNER_ID || principal.id.starts_with(SSH_AGENT_PREFIX))
        {
            let owner = self.0.ssh_owner.as_ref().ok_or_else(denied)?;
            let grant = if principal.id == SSH_OWNER_ID {
                &owner.grant
            } else {
                &owner.agent_grant
            };
            if !grant.actions.contains(action) {
                return Err(denied());
            }
            (owner.check_root)()?;
            return Ok(grant);
        }
        let client = state
            .security
            .clients
            .iter()
            .find(|c| {
                c.id == principal.id
                    && c.epoch == principal.epoch
                    && !c.revoked
                    && !expired(&c.grant)
            })
            .ok_or_else(denied)?;
        if !state.security.enabled || !client.grant.actions.contains(action) {
            return Err(denied());
        }
        Ok(&client.grant)
    }
    pub fn stop_all(&self) -> ServiceResult<()> {
        self.stop_analysis()?;
        for (_, lane) in lock(&self.0.state)?.query_lanes.values() {
            lane.store(true, Ordering::Release);
        }
        for operation in lock(&self.0.state)?.operations.values() {
            operation.cancel.store(true, Ordering::Release);
        }
        self.emit("operation_changed", json!({"stop_requested":true}));
        Ok(())
    }
    pub fn operations(&self) -> ServiceResult<Value> {
        let operations: Vec<_> = lock(&self.0.state)?.operations.values().cloned().collect();
        let records = operations
            .iter()
            .map(|op| lock(&op.record).map(|r| r.clone()))
            .collect::<ServiceResult<Vec<_>>>()?;
        Ok(json!({"operations":records}))
    }
    pub fn has_ssh_file_review(&self) -> ServiceResult<bool> {
        let state = lock(&self.0.state)?;
        Ok(state.recovery_required
            || state
                .manual_plan
                .as_ref()
                .is_some_and(|plan| !plan.changes.is_empty()))
    }

    /// A workspace adapter calls this while holding the connection mutation
    /// gate, so active workers and reviewed previews cannot change policy.
    pub fn apply_ssh_file_preferences(
        &self,
        principal: &Principal,
        settings: Option<&tagrex_commands::FileOperationPreferences>,
        fields: &[String],
    ) -> ServiceResult<()> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let _mutation = lock(&self.0.mutation)?;
        let app = lock(&self.0.app)?;
        let app = app.as_ref().ok_or_else(no_library)?;
        if let Some(settings) = settings {
            app.apply_file_preferences(settings);
            let mut state = lock(&self.0.state)?;
            // An unadmitted sealed preview belongs to the old interpretation.
            state.plans.clear();
            state.snapshot_cache = None;
        }
        app.set_locked_fields(fields);
        Ok(())
    }

    /// Detached writers own this count through receipt persistence.
    pub fn write_workers_idle(&self) -> bool {
        self.0.write_workers.load(Ordering::Acquire) == 0
    }

    pub fn agent_work_status(&self) -> ServiceResult<Value> {
        let (operations, recovery_required) = {
            let state = lock(&self.0.state)?;
            (
                state.operations.values().cloned().collect::<Vec<_>>(),
                state.recovery_required,
            )
        };
        let mut active = Vec::new();
        for operation in operations {
            let record = lock(&operation.record)?;
            if matches!(
                record.status.as_str(),
                "queued" | "preflight" | "writing" | "rolling_back"
            ) {
                active.push(json!({"id":record.id,"principal":record.owner,"status":record.status,"processed":record.processed,"total":record.total}));
            }
        }
        active.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Ok(json!({"writes":active,"recovery_required":recovery_required}))
    }

    pub fn notify_agent_activity(&self) {
        self.emit("agent_activity_changed", json!({}));
    }
    /// Trusted desktop-only adoption: MCP clients receive sanitized diffs instead.
    pub fn draft_plan(&self, principal_id: &str, draft_id: &str) -> ServiceResult<PlanDto> {
        let state = lock(&self.0.state)?;
        let sealed = state
            .plans
            .get(draft_id)
            .filter(|p| p.owner == principal_id)
            .ok_or_else(missing_handle)?;
        Ok(if sealed.live {
            state
                .manual_plan
                .as_ref()
                .map(|plan| staging::filtered(plan, |key| sealed.scope.contains(key)))
                .unwrap_or_else(|| staging::filtered(&sealed.plan, |_| false))
        } else {
            sealed.plan.clone()
        })
    }
    pub fn draft_review(&self, principal_id: &str, draft_id: &str) -> ServiceResult<Value> {
        let state = lock(&self.0.state)?;
        let plan = state
            .plans
            .get(draft_id)
            .filter(|p| p.owner == principal_id)
            .ok_or_else(missing_handle)?;
        Ok(plans::describe_live(&state, plan, 0, MAX_PAGE))
    }
    /// Trusted desktop publishes its staged plan solely for immediate-write
    /// rebase. Agent drafts never replace this value or the human's desired edits.
    pub fn set_manual_plan(&self, plan: Option<PlanDto>) -> ServiceResult<u64> {
        let revision = lock(&self.0.state)?.manual_revision;
        Ok(self.publish_manual_plan(plan, revision)?.revision)
    }
    pub fn manual_plan(&self) -> ServiceResult<Option<PlanDto>> {
        Ok(lock(&self.0.state)?.manual_plan.clone())
    }
    pub fn client_tool_catalog(&self, principal: &Principal) -> Vec<ToolDefinition> {
        let mut tools = Self::tool_catalog();
        if self.grant(principal, "open_folders").is_ok() {
            tools.retain(|tool| open_folder_connector_tool(&tool.name));
        } else {
            tools.retain(|tool| tool.name != "workspace.open_folders");
        }
        tools
    }
    pub fn call(&self, principal: &Principal, tool: &str, args: Value) -> ServiceResult<Value> {
        self.check_grant(principal, "read")?;
        if !json_accounting::fits_wire_cap(&args)? {
            return Err(ServiceError::new(
                "quota",
                "Tool arguments exceed 1 MiB; use handles and pages",
            ));
        }
        if !args.is_object() {
            return Err(ServiceError::invalid("Tool arguments must be an object"));
        }
        if principal.folder.is_none()
            && self.grant(principal, "open_folders").is_ok()
            && !open_folder_connector_tool(tool)
        {
            return Err(ServiceError::new(
                "folder_scope_required",
                "Use workspace.open_folders to choose a folder open in TAGnetic.",
            ));
        }
        let result = match tool {
            "session.status" => self.session_status(principal),
            "staging.get" => self.stage_get(principal, &args),
            "files.snapshot" => self.snapshot(principal),
            "files.page" => self.page(principal, &args),
            "files.query" => self.query(principal, &args),
            "files.suggest" => self.suggest_ssh_files(principal, args),
            "files.search" => self.search_ssh_files(principal, args),
            "files.invalidate_read_view" => self.invalidate_ssh_read_view(principal),
            "files.save_release_images" => self.save_ssh_release_images(principal, &args),
            "files.release_image_begin" => self.begin_ssh_release_image(principal, &args),
            "files.release_image_append" => self.append_ssh_release_image(principal, &args),
            "queries.cancel" => self.cancel_query(principal, &args),
            "files.select" => self.select(principal, &args),
            "files.read" => self.read_tracks(principal, &args),
            "files.field" => self.field(principal, &args),
            "files.selection_page" => self.selection_page(principal, &args),
            "draft.list" => self.own_drafts(principal),
            "draft.create"
            | "draft.get"
            | "draft.discard"
            | "draft.transform"
            | "draft.rename"
            | "draft.move"
            | "draft.from_name"
            | "draft.from_text"
            | "draft.from_table"
            | "draft.from_sidecars"
            | "draft.number"
            | "draft.import"
            | "draft.artwork"
            | "draft.clear_tags"
            | "draft.remove_block"
            | "draft.convert_block"
            | "draft.fix_encoding"
            | "plan.commit"
            | "files.write"
            | "operations.status"
            | "operations.cancel"
            | "history.list"
            | "history.undo"
            | "history.redo" => self.plan_call(principal, tool, &args),
            _ => self.domain_call(principal, tool, &args),
        }?;
        // A grant can expire/revoke while native/network work is running.
        // Do not publish its result after that authorization boundary changes.
        self.check_grant(principal, "read")?;
        if !json_accounting::fits_wire_cap(&result)? {
            let handle = result
                .get("draft")
                .or_else(|| result.get("operation"))
                .or_else(|| result.get("release"))
                .and_then(Value::as_str)
                .unwrap_or("none");
            return Err(ServiceError::new("response_too_large",format!("Response exceeds 1 MiB; use smaller pages or explicit files.field. Retained result handle: {handle}")));
        }
        Ok(result)
    }
    fn session_status(&self, principal: &Principal) -> ServiceResult<Value> {
        let grant = self.grant(principal, "read")?;
        let app = lock(&self.0.app)?;
        Ok(
            json!({"open":app.is_some(),"principal":principal.id,"actions":grant.actions,"roots":grant.roots,"max_files":grant.max_files,"epoch":self.0.epoch,"recovery_required":lock(&self.0.state)?.recovery_required,"capabilities":self.client_tool_catalog(principal).iter().map(|t| &t.name).collect::<Vec<_>>()}),
        )
    }
    fn snapshot(&self, principal: &Principal) -> ServiceResult<Value> {
        let grant = self.grant(principal, "read")?;
        let _build = self.0.build_snapshot.try_lock().map_err(|_| {
            ServiceError::new(
                "busy",
                "A snapshot is being prepared; retry this read-only request shortly",
            )
        })?;
        let app_guard = lock(&self.0.app)?;
        let app = app_guard.as_ref().ok_or_else(no_library)?;
        let cached = {
            let state = lock(&self.0.state)?;
            state.snapshot_cache.clone().filter(|saved| {
                Some(saved.generation) == app.query_snapshot_id() && saved.index.is_current()
            })
        };
        let mut retired_cache = None;
        let saved = if let Some(saved) = cached {
            saved
        } else {
            let rows = Arc::new(SnapshotRows::all(app.list_tracks()?));
            let index = app.query_snapshot()?;
            let saved = SavedSnapshot::new(index.id, rows, index)?;
            retired_cache = lock(&self.0.state)?.snapshot_cache.replace(saved.clone());
            saved
        };
        let full_scope =
            principal.folder.is_none() && permitted(&grant, app.library_root(), false).is_ok();
        let generation = app.query_snapshot_id().ok_or_else(|| {
            ServiceError::new(
                "stale_snapshot",
                "Metadata interpretation changed while preparing the snapshot; retry",
            )
        })?;
        let native_index = saved.index;
        let all_rows = saved.rows;
        let source_root = app.library_root().to_path_buf();
        drop(app_guard);
        // Last-owner destruction can walk a large saved model; release both
        // registries before dropping the replaced cached rows/index.
        drop(retired_cache);
        let rows = if full_scope {
            all_rows
        } else {
            // Evaluate scope once and share all metadata strings. The admitted
            // position vector drives both DTO access and native row selection.
            Arc::new(SnapshotRows::selected(all_rows, |row| {
                permitted(&grant, Path::new(&row.path), false).is_ok()
            })?)
        };
        {
            let state = lock(&self.0.state)?;
            quota(state.snapshots.len())?;
            let indexed: usize = state.snapshots.values().map(|s| s.rows.len()).sum();
            if indexed.saturating_add(rows.len()) > 400_000 {
                return Err(ServiceError::new(
                    "quota",
                    "Snapshot index budget is 400000 retained rows; release unused snapshots",
                ));
            }
        }
        // Index forking is pure CPU over admitted immutable rows. It must not hold
        // the desktop App mutex or park other native commands for hundreds of ms.
        let index = Arc::new(native_index.fork_snapshot_rows(rows.positions())?);
        {
            let guard = lock(&self.0.app)?;
            let app = guard.as_ref().ok_or_else(no_library)?;
            if app.query_snapshot_id() != Some(generation)
                || app.library_root() != source_root
                || !index.is_current()
            {
                return Err(ServiceError::new(
                    "stale_snapshot",
                    "The opened files changed while preparing this snapshot; retry",
                ));
            }
        }
        let id = opaque("snapshot")?;
        let total = rows.len();
        let mut state = lock(&self.0.state)?;
        // Revocation can retire every handle while this build is waiting for
        // the App mutex. Validate under the same lock as insertion so a denied
        // caller cannot leave an unreachable retained snapshot after revocation.
        self.grant_in_state(&state, principal, "read")?;
        quota(state.snapshots.len())?;
        let indexed_rows: usize = state.snapshots.values().map(|s| s.rows.len()).sum();
        if indexed_rows.saturating_add(total) > 400_000 {
            return Err(ServiceError::new(
                "quota",
                "Snapshot index budget is 400000 retained rows; release unused snapshots",
            ));
        }
        // Saved DTOs and admitted native row owners are shared. Each client
        // retains independent query/cancellation/derived-cache state.
        state.snapshots.insert(
            id.clone(),
            Snapshot {
                owner: principal.id.clone(),
                id: id.clone(),
                rows,
                index,
            },
        );
        Ok(json!({"snapshot":id,"total":total,"page_size":100}))
    }
    fn get_snapshot(&self, principal: &Principal, args: &Value) -> ServiceResult<Snapshot> {
        let id = required(args, "snapshot")?;
        lock(&self.0.state)?
            .snapshots
            .get(id)
            .filter(|s| s.owner == principal.id)
            .cloned()
            .ok_or_else(missing_handle)
    }
    fn page(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let snapshot = self.get_snapshot(principal, args)?;
        let offset = number(args, "offset", 0);
        let limit = number(args, "limit", 100).clamp(1, MAX_PAGE);
        let fields: Option<Vec<String>> = args
            .get("fields")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?;
        let rows: Vec<_> = snapshot
            .rows
            .iter()
            .skip(offset)
            .take(limit)
            .map(|row| project_track(row, fields.as_deref()))
            .collect();
        Ok(
            json!({"snapshot":snapshot.id,"offset":offset,"next_offset":(offset+rows.len()<snapshot.rows.len()).then_some(offset+rows.len()),"total":snapshot.rows.len(),"rows":rows}),
        )
    }
    fn query(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let snapshot = self.get_snapshot(principal, args)?;
        let query: tagrex_commands::query::QueryModel = serde_json::from_value(
            args.get("query")
                .cloned()
                .ok_or_else(|| ServiceError::invalid("query is required"))?,
        )?;
        let fields: Option<Vec<String>> = args
            .get("fields")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?;
        let request = tagrex_commands::query::QueryRequest {
            request_id: 1,
            snapshot_id: Some(snapshot.index.id),
            query,
        };
        let lane = args.get("lane").and_then(Value::as_str).unwrap_or("query");
        if lane.len() > 64 || lane.chars().any(char::is_control) {
            return Err(ServiceError::invalid(
                "Query lane must be short printable text",
            ));
        }
        let query_request = match args.get("query_request").and_then(Value::as_str) {
            Some(id) => id.to_owned(),
            None => opaque("query")?,
        };
        if query_request.len() > 128 || query_request.chars().any(char::is_control) {
            return Err(ServiceError::invalid(
                "Query request ID must be short printable text",
            ));
        }
        let key = (principal.id.clone(), lane.to_string());
        let cancel = Arc::new(AtomicBool::new(false));
        let expiry = {
            let mut state = lock(&self.0.state)?;
            let grant = self.grant_in_state(&state, principal, "read")?;
            // Expiries beyond the monotonic clock's representable range
            // cannot occur during this query. Publication still checks it.
            let expiry = grant.expires_at.and_then(|expiry| {
                std::time::Instant::now()
                    .checked_add(std::time::Duration::from_secs(expiry.saturating_sub(now())))
            });
            if !state.query_lanes.contains_key(&key)
                && state
                    .query_lanes
                    .keys()
                    .filter(|(owner, _)| owner == &principal.id)
                    .count()
                    >= 8
            {
                return Err(ServiceError::new(
                    "busy",
                    "At most eight query lanes may run per client",
                ));
            }
            if let Some((_, previous)) = state
                .query_lanes
                .insert(key.clone(), (query_request.clone(), cancel.clone()))
            {
                previous.store(true, Ordering::Release);
            }
            expiry
        };
        let outcome = snapshot.index.query(&request, || {
            cancel.load(Ordering::Acquire)
                || expiry.is_some_and(|deadline| std::time::Instant::now() >= deadline)
        });
        {
            let mut state = lock(&self.0.state)?;
            if state
                .query_lanes
                .get(&key)
                .is_some_and(|(_, current)| Arc::ptr_eq(current, &cancel))
            {
                state.query_lanes.remove(&key);
            }
        }
        let result = outcome.map_err(ServiceError::from)?;
        self.check_grant(principal, "read")?;
        let bytes = result
            .indices
            .iter()
            .filter_map(|i| snapshot.rows.get(*i))
            .map(|r| r.path.len() + std::mem::size_of::<PathBuf>())
            .sum();
        {
            let state = lock(&self.0.state)?;
            selection_budget(&state, bytes)?;
        }
        let paths: Vec<_> = result
            .indices
            .iter()
            .filter_map(|i| snapshot.rows.get(*i))
            .map(|r| PathBuf::from(&r.path))
            .collect();
        let id = opaque("selection")?;
        let offset = number(args, "offset", 0);
        let limit = number(args, "limit", 100).clamp(1, MAX_PAGE);
        let rows: Vec<_> = result
            .indices
            .iter()
            .skip(offset)
            .take(limit)
            .filter_map(|i| snapshot.rows.get(*i))
            .map(|row| project_track(row, fields.as_deref()))
            .collect();
        let response = json!({"snapshot":snapshot.id,"selection":id,"lane":lane,"query_request":query_request,"matched":result.matched,"total":result.total,"rows":rows,"next_offset":(offset+rows.len()<result.matched).then_some(offset+rows.len())});
        json_accounting::check_response(&response)?;
        let mut state = lock(&self.0.state)?;
        self.grant_in_state(&state, principal, "read")?;
        quota(state.selections.len())?;
        selection_budget(&state, bytes)?;
        state.selections.insert(
            id.clone(),
            Selection {
                owner: principal.id.clone(),
                paths,
                bytes,
            },
        );
        Ok(response)
    }
    fn select(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let snapshot = self.get_snapshot(principal, args)?;
        let indices = args
            .get("indices")
            .map(Vec::<usize>::deserialize)
            .transpose()?;
        let path_at = |index| {
            snapshot
                .rows
                .get(index)
                .map(|row| row.path.as_str())
                .ok_or_else(|| ServiceError::invalid("Selection index is outside snapshot"))
        };
        let path_bytes = |path: &str| path.len() + std::mem::size_of::<PathBuf>();
        let estimated_bytes = if let Some(indices) = &indices {
            indices
                .iter()
                .map(|&i| path_at(i).map(path_bytes))
                .sum::<ServiceResult<usize>>()?
        } else {
            snapshot.rows.iter().map(|row| path_bytes(&row.path)).sum()
        };
        {
            let state = lock(&self.0.state)?;
            selection_budget(&state, estimated_bytes)?;
        }
        let paths = if let Some(indices) = indices {
            indices
                .into_iter()
                .map(|i| path_at(i).map(PathBuf::from))
                .collect::<ServiceResult<Vec<_>>>()?
        } else {
            snapshot
                .rows
                .iter()
                .map(|r| PathBuf::from(&r.path))
                .collect()
        };
        let grant = self.grant(principal, "read")?;
        check_paths(&grant, &paths, false)?;
        let id = opaque("selection")?;
        let count = paths.len();
        let mut state = lock(&self.0.state)?;
        self.grant_in_state(&state, principal, "read")?;
        quota(state.selections.len())?;
        selection_budget(&state, estimated_bytes)?;
        state.selections.insert(
            id.clone(),
            Selection {
                owner: principal.id.clone(),
                paths,
                bytes: estimated_bytes,
            },
        );
        Ok(json!({"selection":id,"count":count}))
    }
    fn paths(
        &self,
        principal: &Principal,
        args: &Value,
        action: &str,
    ) -> ServiceResult<Vec<PathBuf>> {
        let grant = self.grant(principal, action)?;
        let paths = if let Some(id) = args.get("selection").and_then(Value::as_str) {
            lock(&self.0.state)?
                .selections
                .get(id)
                .filter(|s| s.owner == principal.id)
                .map(|s| s.paths.clone())
                .ok_or_else(missing_handle)?
        } else {
            serde_json::from_value::<Vec<PathBuf>>(
                args.get("paths")
                    .cloned()
                    .ok_or_else(|| ServiceError::invalid("selection or paths is required"))?,
            )?
        };
        check_paths(&grant, &paths, action == "write")?;
        Ok(paths)
    }
    fn read_tracks(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let paths = self.paths(principal, args, "read")?;
        if paths.len() > MAX_PAGE {
            return Err(ServiceError::new(
                "quota",
                "Read at most 500 tracks; use snapshot pages for larger selections",
            ));
        }
        let app = lock(&self.0.app)?;
        let app = app.as_ref().ok_or_else(no_library)?;
        let fields: Option<Vec<String>> = args
            .get("fields")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?;
        Ok(
            json!({"tracks":app.read_track_rows(&paths)?.iter().map(|row|project_track(row,fields.as_deref())).collect::<Vec<_>>()}),
        )
    }
    fn selection_page(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let grant = self.grant(principal, "read")?;
        let offset = number(args, "offset", 0);
        let limit = number(args, "limit", 100).clamp(1, MAX_PAGE);
        let (total, selected) = {
            let state = lock(&self.0.state)?;
            let selection = state
                .selections
                .get(required(args, "selection")?)
                .filter(|s| s.owner == principal.id)
                .ok_or_else(missing_handle)?;
            (
                selection.paths.len(),
                selection
                    .paths
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        };
        let rows = if selected.is_empty() {
            Vec::new()
        } else {
            check_paths(&grant, &selected, false)?;
            let guard = lock(&self.0.app)?;
            guard
                .as_ref()
                .ok_or_else(no_library)?
                .read_track_rows(&selected)?
        };
        let fields: Option<Vec<String>> = args
            .get("fields")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?;
        Ok(
            json!({"rows":rows.iter().map(|row|project_track(row,fields.as_deref())).collect::<Vec<_>>(),"offset":offset,"total":total,"next_offset":(offset+rows.len()<total).then_some(offset+rows.len())}),
        )
    }
    fn cancel_query(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let lane = args.get("lane").and_then(Value::as_str).unwrap_or("query");
        let key = (principal.id.clone(), lane.to_string());
        let state = lock(&self.0.state)?;
        let expected = args.get("query_request").and_then(Value::as_str);
        let found = state
            .query_lanes
            .get(&key)
            .filter(|(request, _)| expected.is_none_or(|expected| expected == request));
        if let Some((_, cancel)) = found {
            cancel.store(true, Ordering::Release);
        }
        Ok(json!({"lane":lane,"cancel_requested":found.is_some()}))
    }
    fn own_drafts(&self, principal: &Principal) -> ServiceResult<Value> {
        let state = lock(&self.0.state)?;
        let drafts = state.plans.values().filter(|plan| plan.owner == principal.id).map(|plan| {
            let files = if plan.live {
                state.stage.live_scope_files(&plan.scope)
            } else {
                plan.plan.changes.len()
            };
            json!({"draft":plan.id,"digest":plan.digest,"files":files,"description":plan.plan.description})
        }).collect::<Vec<_>>();
        Ok(json!({"drafts":drafts}))
    }
    fn field(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let paths = self.paths(principal, args, "read")?;
        if paths.len() != 1 {
            return Err(ServiceError::invalid(
                "Select one file for an explicit field read",
            ));
        }
        let field = required(args, "field")?;
        let offset = number(args, "offset", 0);
        let limit = number(args, "limit", 16 * 1024).clamp(1, 64 * 1024);
        let app = lock(&self.0.app)?;
        let row = app.as_ref().ok_or_else(no_library)?.read_track(&paths[0])?;
        let value = row.tags.get(field).map(String::as_str).unwrap_or("");
        let chunk: String = value.chars().skip(offset).take(limit).collect();
        let read = chunk.chars().count();
        let total = value.chars().count();
        Ok(
            json!({"path":paths[0],"field":field,"offset":offset,"unit":"unicode_scalar","value":chunk,"total":total,"next_offset":(offset+read<total).then_some(offset+read)}),
        )
    }
    fn emit(&self, event: &str, value: Value) {
        let sink = self.0.events.lock().ok().and_then(|sink| sink.clone());
        if let Some(sink) = sink {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sink(event, value)));
        }
    }
    fn settings(&self) -> ServiceResult<Arc<dyn SettingsBackend>> {
        lock(&self.0.settings)?.clone().ok_or_else(|| {
            ServiceError::new("unavailable", "Desktop settings adapter is not installed")
        })
    }
    fn providers(&self) -> ServiceResult<Arc<dyn ProviderBackend>> {
        lock(&self.0.providers)?.clone().ok_or_else(|| {
            ServiceError::new("unavailable", "Desktop provider adapter is not installed")
        })
    }
}

fn selection_budget(state: &State, additional: usize) -> ServiceResult<()> {
    let retained: usize = state.selections.values().map(|s| s.bytes).sum();
    if retained.saturating_add(additional) > MAX_SELECTION_BYTES {
        Err(ServiceError::new(
            "quota",
            "Selection paths exceed the 64 MiB service budget; release unused selections",
        ))
    } else {
        Ok(())
    }
}

fn project_track(row: &TrackDto, fields: Option<&[String]>) -> Value {
    // Project references before serialization, so an omitted megabyte of lyrics
    // is never cloned into a temporary JSON value merely to be discarded.
    let tags: BTreeMap<_, _> = row
        .tags
        .iter()
        .filter(|(key, _)| fields.is_none_or(|fields| fields.contains(key)))
        .collect();
    json!({"path":row.path,"format":row.format,"tags":tags,"unreadable":row.unreadable,"read_error":row.read_error,"duration_secs":row.duration_secs,"tag_blocks":row.tag_blocks,"compilation_field":row.compilation_field,"has_cover":row.has_cover})
}

pub fn settings_revision(value: &Value) -> String {
    hash(&serde_json::to_vec(value).unwrap_or_default())
}
fn lock<T>(mutex: &Mutex<T>) -> ServiceResult<MutexGuard<'_, T>> {
    mutex.lock().map_err(|_| {
        ServiceError::new(
            "service_unavailable",
            "Application service lock is poisoned",
        )
    })
}
fn open_folder_connector_tool(tool: &str) -> bool {
    matches!(
        tool,
        "workspace.open_folders"
            | "schema.catalog"
            | "session.status"
            | "settings.get"
            | "presets.list"
            | "providers.search"
            | "providers.release"
            | "providers.release_tracks"
            | "providers.status"
            | "artwork.fetch"
            | "artwork.read"
            | "artwork.resize"
            | "artwork.inspect"
            | "handles.release"
    )
}

fn required<'a>(args: &'a Value, key: &str) -> ServiceResult<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ServiceError::invalid(format!("{key} is required")))
}
fn number(args: &Value, key: &str, default: usize) -> usize {
    args.get(key)
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(default)
}
fn flag(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}
fn no_library() -> ServiceError {
    ServiceError::new("no_session", "Open files in TAGnetic first")
}
fn denied() -> ServiceError {
    ServiceError::new(
        "permission_denied",
        "This client is not authorized for the requested scope",
    )
}
fn missing_handle() -> ServiceError {
    ServiceError::new(
        "invalid_handle",
        "Handle is missing, expired, or owned by another client",
    )
}
fn quota(size: usize) -> ServiceResult<()> {
    if size >= MAX_HANDLES {
        Err(ServiceError::new(
            "quota",
            "Release unused handles before creating more",
        ))
    } else {
        Ok(())
    }
}
fn expired(grant: &Grant) -> bool {
    grant.expires_at.is_some_and(|expiry| now() >= expiry)
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}
fn opaque(prefix: &str) -> ServiceResult<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|_| {
        ServiceError::new("entropy_error", "Secure random identity generation failed")
    })?;
    Ok(format!(
        "{prefix}_{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
}
fn permitted(grant: &Grant, path: &Path, mutation: bool) -> ServiceResult<PathBuf> {
    let canonical = fs::canonicalize(path)
        .map_err(|_| ServiceError::new("invalid_path", "File is missing or inaccessible"))?;
    // OpenSSH uses ordinary drive and UNC paths on Windows. Existing local
    // grants retain their already canonicalized, possibly verbatim paths.
    #[cfg(windows)]
    let canonical = if grant.roots.iter().any(|root| canonical.starts_with(root)) {
        canonical
    } else {
        grant
            .roots
            .iter()
            .find_map(|root| {
                let resolved_root = fs::canonicalize(root).ok()?;
                let relative = canonical.strip_prefix(&resolved_root).ok()?;
                Some(root.join(relative))
            })
            .unwrap_or(canonical)
    };
    if !grant.roots.iter().any(|root| canonical.starts_with(root)) {
        return Err(denied());
    }
    // A symlink name is not an approved regular-file identity. Hard links may
    // alias an unapproved root; refuse mutations rather than silently widen it.
    if mutation && !grant.write_files.is_empty() && !grant.write_files.contains(&canonical) {
        return Err(denied());
    }
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(ServiceError::new(
            "unsafe_path",
            "Symbolic links are not supported for agent file operations",
        ));
    }
    #[cfg(unix)]
    if mutation {
        use std::os::unix::fs::MetadataExt;
        if fs::metadata(path)?.nlink() > 1 {
            return Err(ServiceError::new(
                "unsafe_path",
                "Mutating multiply-linked files requires a separate explicit policy",
            ));
        }
    }
    Ok(canonical)
}
fn destination(grant: &Grant, path: &Path) -> ServiceResult<()> {
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(ServiceError::new(
            "unsafe_path",
            "Output paths cannot contain parent traversal",
        ));
    }
    let mut ancestor = path;
    while !ancestor.exists() {
        ancestor = ancestor
            .parent()
            .ok_or_else(|| ServiceError::invalid("Output has no existing ancestor"))?;
    }
    permitted(grant, ancestor, false)?;
    Ok(())
}
fn check_paths(grant: &Grant, paths: &[PathBuf], mutation: bool) -> ServiceResult<()> {
    if paths.is_empty() || paths.len() > grant.max_files {
        return Err(ServiceError::new(
            "quota",
            "Selection is empty or exceeds this client's file budget",
        ));
    }
    let mut seen = BTreeSet::new();
    for path in paths {
        let canonical = permitted(grant, path, mutation)?;
        if !seen.insert(canonical) {
            return Err(ServiceError::invalid(
                "Selection contains duplicate file identities",
            ));
        }
    }
    Ok(())
}
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> ServiceResult<Option<T>> {
    match private_storage::read_bounded(path, 64 * 1024 * 1024) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes).map_err(|_| {
            ServiceError::new(
                "storage_error",
                "Service state is malformed; preserve it for recovery",
            )
        })?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}
fn write_json<T: Serialize>(path: &Path, value: &T) -> ServiceResult<()> {
    write_json_with_publication(path, value, || {})
}
fn write_json_with_publication<T: Serialize>(
    path: &Path,
    value: &T,
    published: impl FnOnce(),
) -> ServiceResult<()> {
    private_storage::write_atomic_with_publication(
        path,
        &serde_json::to_vec_pretty(value)?,
        published,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;

impl Drop for Inner {
    fn drop(&mut self) {
        outputs::retire_analysis(&self.epoch);
    }
}

#[cfg(test)]
mod scale_tests;

#[cfg(test)]
mod handle_lifecycle_tests;

#[cfg(test)]
mod lifecycle_history_independent_tests;
