//! Connection-wide reviewed writes. Each library retains its own staging
//! checkpoint, while one native executor owns the combined journal batch.
use crate::{
    library::{identity, Identity, Root, MAX_ROOTS},
    protocol::RpcError,
    workspace::{service_error, Workspace},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard,
    },
};
use tagrex_commands::{BatchDto, FileOperationPreferences, UndoReportDto};
use tagrex_core::{
    journal::{HistoryFileVersions, SqliteJournal, UndoJournal},
    model::{ModelPolicy, PolicyScope},
    plan::{ChangePlan, Executor, PlanError, UndoMode},
};
use tagrex_service::{
    merge_ssh_group_plans, private_storage, SshGroupHistory, SshHistoryRebase, SshRedoReview,
};

mod quick;
mod reorganize;

const MAX_LEDGER_BYTES: u64 = 64 * 1024 * 1024;
const MAX_GROUPS: usize = 1_000;
const MAX_GROUP_FILES: usize = 100_000;

const MAX_FILE_PREFERENCES: u64 = 64 * 1024;

#[derive(Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct FilePreferenceRequest {
    pub settings: FileOperationPreferences,
    pub locked_fields: Vec<String>,
}

pub(super) struct FilePreferenceUpdate {
    pub applied: bool,
    pub locks_applied: bool,
    pub epoch: u64,
}

type Result<T> = std::result::Result<T, RpcError>;
pub(super) type OpenScope = (Arc<Root>, Arc<Workspace>);

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct ReviewedScope {
    pub root: String,
    revision: u64,
    paths: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ApplyRequest {
    pub scopes: Vec<ReviewedScope>,
    idempotency_key: String,
    #[serde(default)]
    quick: Option<Vec<quick::Intent>>,
}

#[derive(Clone, Deserialize, Serialize)]
struct PreparedScope {
    identity: Identity,
    plan_digest: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Queued,
    Writing,
    Settling,
    Succeeded,
    Failed,
    Cancelled,
    Undoing,
    Undone,
    Redoing,
    Restoring,
}

impl Phase {
    fn unfinished(self) -> bool {
        matches!(
            self,
            Self::Queued
                | Self::Writing
                | Self::Settling
                | Self::Undoing
                | Self::Redoing
                | Self::Restoring
        )
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct Record {
    operation: String,
    selection: Vec<ReviewedScope>,
    prepared: BTreeMap<String, PreparedScope>,
    journal_identity: Option<Identity>,
    order: Option<u64>,
    undo_order: Option<u64>,
    phase: Phase,
    batch: Option<BatchDto>,
    error: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    history_rebases: BTreeMap<String, SshHistoryRebase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    redone_from: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quick_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quick_paths: Option<Vec<PathBuf>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    move_targets: BTreeMap<PathBuf, tagrex_service::SshMoveTarget>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    move_pairs: BTreeMap<PathBuf, PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prune_sources: Option<BTreeSet<PathBuf>>,
}

impl Record {
    fn total(&self) -> usize {
        self.quick_paths.as_ref().map_or_else(
            || self.selection.iter().map(|scope| scope.paths.len()).sum(),
            Vec::len,
        )
    }

    fn paths(&self) -> Vec<&Path> {
        if let Some(paths) = self.quick_paths.as_ref() {
            return paths.iter().map(PathBuf::as_path).collect();
        }
        self.selection
            .iter()
            .flat_map(|scope| scope.paths.iter())
            .map(Path::new)
            .collect()
    }

    fn marker(&self) -> String {
        let kind = if self.quick_digest.is_some() {
            "quick"
        } else {
            "stage"
        };
        format!("TAGnetic grouped {kind} {}", self.operation)
    }

    fn undo_key(&self, batch: i64) -> String {
        format!("group-undo:{}:{batch}", self.operation)
    }

    fn redo_key(&self, batch: i64) -> String {
        format!("group-redo:{}:{batch}", self.operation)
    }
}

struct Active {
    operation: String,
    processed: AtomicUsize,
    cancel: AtomicBool,
}

pub(super) struct GroupedWrites {
    directory: PathBuf,
    _lease: std::fs::File,
    gate: RwLock<()>,
    records: Mutex<BTreeMap<String, Record>>,
    sequence: Mutex<u64>,
    file_preferences: Mutex<FilePreferenceRequest>,
    file_preferences_epoch: AtomicU64,
    file_model: ModelPolicy,
    active: Mutex<Option<Arc<Active>>>,
    redo: Mutex<Vec<Arc<Redo>>>,
}

struct Redo {
    operation: String,
    plan: ChangePlan,
    reviews: Vec<SshRedoReview>,
}

struct ActiveGuard<'a>(&'a GroupedWrites);

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.0.active.lock() {
            *slot = None;
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| RpcError::unavailable("The grouped write owner is unavailable"))
}

fn write_error(error: impl std::fmt::Display) -> RpcError {
    RpcError::unavailable(error.to_string())
}

impl GroupedWrites {
    pub fn open(directory: &Path) -> io::Result<Self> {
        let directory = directory.join("connection-history");
        private_storage::ensure_private_dir(&directory)?;
        let lease = private_storage::open_private_lock(&directory.join("profile.lock"))?;
        lease.try_lock().map_err(|error| {
            io::Error::other(format!(
                "The grouped history worker is already owned: {error}"
            ))
        })?;
        let path = directory.join("operations.json");
        let mut records: BTreeMap<String, Record> = if path.try_exists()? {
            let mut bytes = Vec::new();
            private_storage::open_private_read(&path)?
                .take(MAX_LEDGER_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_LEDGER_BYTES {
                return Err(io::Error::other(
                    "Grouped operation storage exceeds its limit",
                ));
            }
            serde_json::from_slice(&bytes)?
        } else {
            BTreeMap::new()
        };
        if records.len() > MAX_GROUPS
            || records.iter().any(|(key, record)| key != &record.operation)
        {
            return Err(io::Error::other("Invalid grouped operation storage"));
        }
        // Queued was persisted before the native write phase. Its worker
        // cannot reach the executor unless Writing is durable first.
        let mut changed = false;
        for record in records
            .values_mut()
            .filter(|record| record.phase == Phase::Queued)
        {
            record.phase = Phase::Failed;
            record.error = Some(
                "The helper stopped before writing any files. Review and Apply again.".to_owned(),
            );
            changed = true;
        }
        if changed {
            Self::save_file(&path, &records)?;
        }
        let sequence_file = directory.join("sequence");
        let sequence: u64 = if sequence_file.try_exists()? {
            let mut bytes = Vec::new();
            private_storage::open_private_read(&sequence_file)?
                .take(48)
                .read_to_end(&mut bytes)?;
            serde_json::from_slice(&bytes)?
        } else {
            0
        };
        // Never regress below a receipt even if recovering a
        // trusted backup of the clock file.
        let sequence = records
            .values()
            .flat_map(|record| [record.order, record.undo_order])
            .flatten()
            .fold(sequence, u64::max);
        let preferences_path = directory.join("file-preferences.json");
        let settings = if preferences_path.try_exists()? {
            let mut bytes = Vec::new();
            private_storage::open_private_read(&preferences_path)?
                .take(MAX_FILE_PREFERENCES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_FILE_PREFERENCES {
                return Err(io::Error::other(
                    "Saved SSH file preferences exceed the size limit",
                ));
            }
            serde_json::from_slice::<FileOperationPreferences>(&bytes)?
        } else {
            FileOperationPreferences::default()
        };
        let file_model = ModelPolicy::default();
        settings.configure_model(&file_model);
        let file_preferences = FilePreferenceRequest {
            settings,
            locked_fields: Vec::new(),
        };
        Ok(Self {
            directory,
            _lease: lease,
            gate: RwLock::new(()),
            records: Mutex::new(records),
            sequence: Mutex::new(sequence),
            file_preferences: Mutex::new(file_preferences),
            file_preferences_epoch: AtomicU64::new(0),
            file_model,
            active: Mutex::new(None),
            redo: Mutex::new(Vec::new()),
        })
    }

    fn save_file(path: &Path, records: &BTreeMap<String, Record>) -> io::Result<()> {
        let bytes = serde_json::to_vec(records)?;
        if bytes.len() as u64 > MAX_LEDGER_BYTES {
            return Err(io::Error::other(
                "Grouped operation storage exceeds its limit",
            ));
        }
        private_storage::write_atomic(path, &bytes)
    }

    fn save(&self, record: &Record) -> Result<()> {
        let mut records = lock(&self.records)?;
        let previous = records.insert(record.operation.clone(), record.clone());
        if let Err(error) = Self::save_file(&self.directory.join("operations.json"), &records) {
            if let Some(previous) = previous {
                records.insert(previous.operation.clone(), previous);
            } else {
                records.remove(&record.operation);
            }
            return Err(write_error(error));
        }
        Ok(())
    }

    fn journal(&self, expected: Option<Identity>) -> Result<(SqliteJournal, Identity)> {
        // A missing or replaced SQLite file is no evidence of rollback.
        let path = self.directory.join("journal.sqlite3");
        let file_identity = || {
            std::fs::File::open(&path)
                .and_then(|file| identity(&file))
                .map_err(write_error)
        };
        if let Some(expected) = expected {
            if file_identity()? != expected {
                return Err(RpcError::unavailable("The grouped write journal changed"));
            }
        }
        let journal = SqliteJournal::open(&path).map_err(write_error)?;
        let current = file_identity()?;
        if expected.is_some_and(|expected| expected != current) {
            return Err(RpcError::unavailable("The grouped write journal changed"));
        }
        Ok((journal, current))
    }

    fn phase(&self, record: &mut Record, phase: Phase) -> Result<()> {
        let previous = std::mem::replace(&mut record.phase, phase);
        if let Err(error) = self.save(record) {
            record.phase = previous;
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn enter_file_model(&self) -> PolicyScope {
        self.file_model.enter()
    }

    pub(super) fn file_model_revision(&self) -> u64 {
        self.file_model.revision()
    }

    pub(super) fn file_preferences(&self) -> Result<(FileOperationPreferences, Vec<String>)> {
        let preferences = lock(&self.file_preferences)?;
        Ok((
            preferences.settings.clone(),
            preferences.locked_fields.clone(),
        ))
    }

    pub(super) fn file_preferences_epoch(&self) -> u64 {
        self.file_preferences_epoch.load(Ordering::Acquire)
    }

    pub(super) fn update_file_preferences(
        &self,
        mut requested: FilePreferenceRequest,
        workspaces: impl FnOnce() -> Result<Vec<Arc<Workspace>>>,
    ) -> Result<FilePreferenceUpdate> {
        requested.locked_fields.sort_unstable();
        requested.locked_fields.dedup();
        let bytes = serde_json::to_vec(&requested.settings).map_err(write_error)?;
        if bytes.len() as u64 > MAX_FILE_PREFERENCES
            || requested.locked_fields.len() > 2048
            || requested
                .locked_fields
                .iter()
                .any(|field| field.len() > 512)
        {
            return Err(RpcError::invalid(
                "SSH file preferences exceed their size limit",
            ));
        }
        let status = |applied, locks_applied| FilePreferenceUpdate {
            applied,
            locks_applied,
            epoch: self.file_preferences_epoch(),
        };
        {
            let current = lock(&self.file_preferences)?;
            if *current == requested {
                return Ok(status(true, true));
            }
        }
        let Ok(_gate) = self.history_gate() else {
            let locks_applied =
                lock(&self.file_preferences)?.locked_fields == requested.locked_fields;
            return Ok(status(false, locks_applied));
        };
        let mut current = lock(&self.file_preferences)?;
        let change_settings = current.settings != requested.settings;
        let change_locks = current.locked_fields != requested.locked_fields;
        let workspaces = workspaces()?;
        if workspaces.iter().any(|workspace| !workspace.writes_idle()) {
            return Ok(status(false, !change_locks));
        }
        // Existing staged values keep their reviewed model and rename
        // decisions. Locks are enforced separately on both preview and Apply.
        let mut defer_settings = false;
        if change_settings {
            for workspace in &workspaces {
                defer_settings |= workspace.has_file_review()?;
            }
            if !defer_settings {
                defer_settings = self.has_closed_review(&workspaces)?;
            }
        }
        let update = (change_settings && !defer_settings).then_some(&requested.settings);
        if let Some(settings) = update {
            private_storage::write_atomic(&self.directory.join("file-preferences.json"), &bytes)?;
            settings.configure_model(&self.file_model);
        }
        if change_locks || update.is_some() {
            for workspace in &workspaces {
                workspace.apply_file_preferences(update, &requested.locked_fields)?;
            }
            self.file_preferences_epoch.fetch_add(1, Ordering::AcqRel);
        }
        current.locked_fields = requested.locked_fields;
        if !defer_settings {
            current.settings = requested.settings;
        }
        Ok(status(!defer_settings, true))
    }

    fn has_closed_review(&self, open: &[Arc<Workspace>]) -> Result<bool> {
        #[derive(Deserialize)]
        struct StagePresence {
            plan: Option<serde::de::IgnoredAny>,
        }
        #[derive(Deserialize)]
        struct ReceiptStatus {
            status: String,
        }

        fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
            match private_storage::open_private_read(path) {
                Ok(file) => serde_json::from_reader(file.take(160 * 1024 * 1024))
                    .map(Some)
                    .map_err(write_error),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.into()),
            }
        }

        let directory = self
            .directory
            .parent()
            .ok_or_else(|| RpcError::unavailable("The workspace directory is unavailable"))?;
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str().and_then(|name| name.strip_prefix("library-")) else {
                continue;
            };
            if name.len() != 64
                || !name.bytes().all(|byte| byte.is_ascii_hexdigit())
                || !entry.file_type()?.is_dir()
            {
                continue;
            }
            let path = entry.path();
            if open.iter().any(|workspace| workspace.profile() == path) {
                continue;
            }
            // Managed roots are opened on demand. Their checkpoints still
            // constrain file interpretation even while their tab is parked.
            if read::<StagePresence>(&path.join("staged.json"))?
                .is_some_and(|state| state.plan.is_some())
                || read::<Vec<ReceiptStatus>>(&path.join("operations.json"))?.is_some_and(
                    |receipts| {
                        receipts.iter().any(|record| {
                            matches!(
                                record.status.as_str(),
                                "queued"
                                    | "preflight"
                                    | "writing"
                                    | "rolling_back"
                                    | "undoing"
                                    | "redoing"
                                    | "recovery_required"
                            )
                        })
                    },
                )
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn reserve_sequence(&self) -> io::Result<u64> {
        let mut sequence = self
            .sequence
            .lock()
            .map_err(|_| io::Error::other("The history clock is unavailable"))?;
        let next = sequence
            .checked_add(1)
            .ok_or_else(|| io::Error::other("The history clock is exhausted"))?;
        private_storage::write_atomic(
            &self.directory.join("sequence"),
            &serde_json::to_vec(&next)?,
        )?;
        *sequence = next;
        Ok(next)
    }

    pub fn latest_order(&self) -> Result<u64> {
        Ok(lock(&self.records)?
            .values()
            .filter(|record| record.batch.is_some() && record.phase == Phase::Succeeded)
            .filter_map(|record| record.order)
            .max()
            .unwrap_or(0))
    }

    pub fn idle(&self) -> bool {
        self.active.lock().is_ok_and(|active| active.is_none())
    }

    pub fn history_gate(&self) -> Result<RwLockWriteGuard<'_, ()>> {
        let guard = self
            .gate
            .try_write()
            .map_err(|_| RpcError::unavailable("Wait for the connection’s current operation"))?;
        if !self.idle()
            || lock(&self.records)?
                .values()
                .any(|record| record.phase.unfinished())
        {
            return Err(RpcError::unavailable(
                "Finish the pending grouped write first",
            ));
        }
        Ok(guard)
    }

    pub fn workspace_gate(&self, tool: &str) -> Result<RwLockReadGuard<'_, ()>> {
        let read = self.gate.try_read().map_err(|_| {
            RpcError::unavailable("Wait for the connection’s grouped write to finish")
        })?;
        let read_only = matches!(
            tool,
            "workspace.tools"
                | "session.status"
                | "desktop.stage"
                | "operations.status"
                | "history.list"
                | "files.read"
                | "staging.get"
        );
        if !read_only
            && lock(&self.records)?
                .values()
                .any(|record| record.phase.unfinished())
        {
            return Err(RpcError::unavailable(
                "The connection has a grouped write waiting to finish or recover",
            ));
        }
        if matches!(
            tool,
            "desktop.apply" | "desktop.quick" | "plan.commit" | "files.write" | "history.redo"
        ) {
            lock(&self.redo)?.clear();
        }
        Ok(read)
    }

    pub fn apply(
        self: &Arc<Self>,
        mut request: ApplyRequest,
        open: impl Fn(&str) -> Result<OpenScope>,
    ) -> Result<Value> {
        if request.idempotency_key.is_empty()
            || request.idempotency_key.len() > 256
            || !(1..=MAX_ROOTS).contains(&request.scopes.len())
            || (request.scopes.len() == 1 && request.quick.is_some())
        {
            return Err(RpcError::invalid(
                "Select approved libraries and provide an Apply key",
            ));
        }
        if request.scopes.iter().all(|scope| scope.paths.is_empty()) {
            return Err(RpcError::invalid("Select files to apply"));
        }
        for scope in &mut request.scopes {
            scope.paths.sort_unstable();
            if (scope.paths.is_empty() && request.quick.is_some())
                || scope.paths.windows(2).any(|pair| pair[0] == pair[1])
            {
                return Err(RpcError::invalid(
                    "Each selected file must appear once within its library",
                ));
            }
        }
        request.scopes.sort_unstable_by(|a, b| a.root.cmp(&b.root));
        if request
            .scopes
            .iter()
            .map(|scope| scope.paths.len())
            .sum::<usize>()
            > MAX_GROUP_FILES
        {
            return Err(RpcError::invalid(
                "The selected files exceed the Apply budget",
            ));
        }

        let quick_digest = request
            .quick
            .as_mut()
            .map(|intents| quick::check_intents(&request.scopes, intents))
            .transpose()?;
        let operation = format!(
            "group_{:x}",
            Sha256::digest(request.idempotency_key.as_bytes())
        );
        let reused = |record: &Record| {
            if record.selection != request.scopes || record.quick_digest != quick_digest {
                return Err(RpcError::invalid(
                    "The Apply key was already used for a different selection",
                ));
            }
            Ok(json!({"operation":operation,"reused":true}))
        };
        if let Some(record) = lock(&self.records)?.get(&operation) {
            return reused(record);
        }
        let _gate = self.gate.try_read().map_err(|_| {
            RpcError::unavailable("Wait for the current connection history action to finish")
        })?;
        let mut active = lock(&self.active)?;
        {
            let records = lock(&self.records)?;
            if let Some(record) = records.get(&operation) {
                return reused(record);
            }
            if active.is_some() || records.values().any(|record| record.phase.unfinished()) {
                return Err(RpcError::unavailable(
                    "Finish the connection’s pending grouped work first",
                ));
            }
            if records.len() >= MAX_GROUPS {
                return Err(RpcError::unavailable("Grouped history storage is full"));
            }
        }
        let mut scopes = request
            .scopes
            .iter()
            .map(|scope| open(&scope.root))
            .collect::<Result<Vec<_>>>()?;
        scopes.sort_unstable_by(|(a, _), (b, _)| a.path().cmp(b.path()));
        // Lock ordering is based on actual server paths on every platform.
        if scopes.iter().enumerate().any(|(index, (root, _))| {
            scopes[index + 1..].iter().any(|(other, _)| {
                other.identity() == root.identity() || other.path() == root.path()
            })
        }) {
            return Err(RpcError::invalid(
                "The same library cannot participate twice in a grouped write",
            ));
        }
        let mut record = Record {
            operation: operation.clone(),
            selection: request.scopes,
            prepared: BTreeMap::new(),
            journal_identity: None,
            order: None,
            undo_order: None,
            phase: Phase::Queued,
            batch: None,
            error: None,
            history_rebases: BTreeMap::new(),
            redone_from: None,
            quick_digest,
            quick_paths: None,
            move_targets: BTreeMap::new(),
            move_pairs: BTreeMap::new(),
            prune_sources: None,
        };
        self.save(&record)?;
        let job = Arc::new(Active {
            operation: operation.clone(),
            processed: AtomicUsize::new(0),
            cancel: AtomicBool::new(false),
        });
        *active = Some(Arc::clone(&job));
        let group = Arc::clone(self);
        let startup_failure = record.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("tagnetic-grouped-apply".into())
            .spawn(move || {
                let _active = ActiveGuard(&group);
                let outcome = match request.quick {
                    Some(intents) => group.execute_quick(&mut record, &job, &scopes, &intents),
                    None => group.execute(&mut record, &job, &scopes),
                };
                if let Err(error) = outcome {
                    // After entry into the native write phase, only its journal
                    // can prove that replay is safe. Preserve the phase fence.
                    if record.phase == Phase::Queued {
                        record.phase = Phase::Failed;
                    }
                    record.error = Some(error.message);
                    if let Err(error) = group.save(&record) {
                        eprintln!(
                            "TAGnetic grouped write receipt could not be stored: {}",
                            error.message
                        );
                    }
                }
            })
        {
            *active = None;
            let mut failed = startup_failure;
            failed.phase = Phase::Failed;
            failed.error = Some(error.to_string());
            self.save(&failed)?;
        }
        Ok(json!({"operation":operation,"reused":false}))
    }

    fn execute(&self, record: &mut Record, job: &Active, scopes: &[OpenScope]) -> Result<()> {
        let _gate = self.gate.write().map_err(write_error)?;
        if lock(&self.records)?
            .values()
            .any(|other| other.operation != record.operation && other.phase.unfinished())
        {
            return Err(RpcError::unavailable(
                "Resolve pending connection history before writing",
            ));
        }
        let mut preparations = Vec::with_capacity(scopes.len());
        let mut destinations = Vec::new();
        for (root, workspace) in scopes {
            root.recheck()?;
            if !workspace.writes_idle() {
                return Err(RpcError::unavailable(
                    "Wait for active writes and exports in the selected libraries",
                ));
            }
            let selection = record
                .selection
                .iter()
                .find(|selected| Path::new(&selected.root) == root.path())
                .ok_or_else(|| RpcError::denied("A reviewed library scope changed"))?;
            if selection.paths.is_empty() {
                destinations.push(workspace.group_history_recovery()?);
                record.prepared.insert(
                    selection.root.clone(),
                    PreparedScope {
                        identity: root.identity(),
                        plan_digest: String::new(),
                    },
                );
                continue;
            }
            let prepared = workspace.prepare_group(selection.revision, &selection.paths)?;
            if prepared.plan().changes.iter().any(|change| {
                !Self::path_owner(scopes, Path::new(&change.path))
                    .is_some_and(|owner| owner.path() == root.path())
            }) {
                return Err(RpcError::denied("A staged file belongs to a more specific approved library. Review it in that library."));
            }
            record.prepared.insert(
                selection.root.clone(),
                PreparedScope {
                    identity: root.identity(),
                    plan_digest: prepared.plan_digest().map_err(service_error)?,
                },
            );
            preparations.push(prepared);
        }
        reorganize::review_targets(record, scopes, &preparations)?;
        let merged = merge_ssh_group_plans(preparations.iter().map(|scope| scope.plan().clone()))
            .map_err(service_error)?;
        let mut plan = merged.validated_change_plan().map_err(write_error)?;
        plan.description = record.marker();
        plan.prune_empty_dirs = record
            .prune_sources
            .as_ref()
            .is_some_and(|paths| !paths.is_empty());
        let roots: Vec<_> = scopes
            .iter()
            .map(|(root, _)| root.path().to_owned())
            .collect();
        let (mut journal, journal_identity) = self.journal(None)?;
        record.journal_identity = Some(journal_identity);
        for prepared in &preparations {
            prepared.verify_current().map_err(service_error)?;
        }
        record.order = Some(self.reserve_sequence()?);
        self.phase(record, Phase::Writing)?;
        let selected = plan
            .changes
            .iter()
            .map(|change| change.path.as_path())
            .collect::<BTreeSet<_>>();
        let mut processed = BTreeSet::new();
        let mut progress = |step: &tagrex_core::plan::ApplyProgress| {
            if step.completed.is_some()
                && selected.contains(step.path.as_path())
                && processed.insert(step.path.clone())
            {
                job.processed.store(processed.len(), Ordering::Release);
            }
        };
        let root_verifier =
            |path: &Path, file: &std::fs::File| Self::verify_root(scopes, path, file);
        let verify_source = |path: &Path, file: &std::fs::File| {
            let scope = preparations
                .iter()
                .filter(|prepared| path.starts_with(prepared.root()))
                .max_by_key(|prepared| prepared.root().components().count())
                .ok_or_else(|| {
                    io::Error::other("The opened source is outside the reviewed libraries")
                })?;
            scope.verify_open_source(path, file)
        };
        let _file_policy = self.enter_file_model();

        let batch = match reorganize::with_transfer_review(record, false, |review| {
            Executor::apply_grouped_with_transfers(
                &plan,
                &mut journal,
                &roots,
                &root_verifier,
                &verify_source,
                None,
                review,
                &mut progress,
                &job.cancel,
            )
        }) {
            Ok(batch) => batch,
            Err(error) => {
                record.phase = match error {
                    PlanError::Cancelled => Phase::Cancelled,
                    PlanError::RecoveryRequired { .. }
                    | PlanError::RollbackIncomplete { .. }
                    | PlanError::Journal(_) => Phase::Writing,
                    _ => Phase::Failed,
                };
                return Err(write_error(error));
            }
        };
        lock(&self.redo)?.clear();
        record.batch = Some(BatchDto::from(&batch));
        self.phase(record, Phase::Settling)?;
        for prepared in preparations {
            prepared.settle(&record.operation).map_err(service_error)?;
        }
        for destination in destinations {
            destination
                .finish_history(None, &HistoryFileVersions::new(), &record.operation)
                .map_err(service_error)?;
        }
        self.phase(record, Phase::Succeeded)
    }

    pub fn cancel(&self, operation: &str) -> Result<Value> {
        let active = lock(&self.active)?;
        let accepted = active.as_ref().is_some_and(|job| {
            if job.operation == operation {
                job.cancel.store(true, Ordering::Release);
                true
            } else {
                false
            }
        });
        Ok(json!({"cancelled":accepted}))
    }

    pub fn status(&self, operation: &str) -> Result<Value> {
        let active = lock(&self.active)?;
        let records = lock(&self.records)?;
        let record = records
            .get(operation)
            .ok_or_else(|| RpcError::invalid("Unknown grouped operation"))?;
        let job = active.as_ref().filter(|job| job.operation == operation);
        let busy_in_history = matches!(
            record.phase,
            Phase::Undoing | Phase::Redoing | Phase::Restoring
        ) && self.gate.try_read().is_err();
        let status = if job.is_none() && !busy_in_history && record.phase.unfinished() {
            json!("recovery_required")
        } else if job.is_some() && record.phase == Phase::Succeeded {
            json!("settling")
        } else {
            serde_json::to_value(record.phase).map_err(write_error)?
        };
        Ok(json!({
            "operation": operation, "status":status,
            "processed":job.map_or_else(
                || if matches!(record.phase, Phase::Succeeded | Phase::Undone) { record.total() } else { 0 },
                |job| job.processed.load(Ordering::Acquire),
            ),
            "total":record.total(),
            "result":record.batch.as_ref().map(|batch| json!({"batch":batch,"files":record.total()})),
            "error":record.error,
        }))
    }

    pub fn history(&self) -> Result<Value> {
        let redo = lock(&self.redo)?
            .last()
            .map(|entry| entry.operation.clone());
        let records = lock(&self.records)?;
        let entries = records.values().filter(|record| matches!(record.phase, Phase::Succeeded | Phase::Undone))
            .filter_map(|record| record.batch.as_ref().map(|batch| {
                json!({"id":record.operation,"result":{"batch":batch,"files":record.total(),"undone":record.phase == Phase::Undone,"connection_order":record.order,"undo_order":record.undo_order}})
            })).collect::<Vec<_>>();
        let pending = records
            .values()
            .filter(|record| record.phase.unfinished())
            .map(|record| record.operation.as_str())
            .collect::<Vec<_>>();
        Ok(json!({"entries":entries,"pending":pending,"redo":redo}))
    }

    pub fn recover(&self, operation: &str, open: impl Fn(&str) -> Result<OpenScope>) -> Result<()> {
        let _gate = self.gate.try_write().map_err(write_error)?;
        if !self.idle() {
            return Err(RpcError::unavailable("The grouped write is still active"));
        }
        let mut record = lock(&self.records)?
            .get(operation)
            .cloned()
            .ok_or_else(|| RpcError::invalid("Unknown grouped operation"))?;
        if !record.phase.unfinished() {
            return Ok(());
        }
        let scopes = self.reopen(&record, open)?;
        let expected = record.journal_identity.ok_or_else(|| {
            RpcError::unavailable("Grouped recovery is missing the original journal identity")
        })?;
        let (mut journal, _) = self.journal(Some(expected))?;
        if record.phase == Phase::Restoring {
            return self.restore_interrupted(&mut record, &scopes, &mut journal);
        }
        if record.phase == Phase::Undoing {
            let batch = record
                .batch
                .as_ref()
                .ok_or_else(|| RpcError::unavailable("Missing grouped Undo proof"))?;
            let key = record.undo_key(batch.id);
            if !journal
                .undo_completed(tagrex_core::journal::BatchId(batch.id), &key)
                .map_err(write_error)?
            {
                return Err(RpcError::unavailable(
                    "Grouped Undo’s journal requires inspection before retry",
                ));
            }
            let outcomes = journal
                .history_undo_outcomes(tagrex_core::journal::BatchId(batch.id), &key)
                .map_err(write_error)?;
            Self::recover_history_stage(&scopes, &record, &outcomes, &key)?;
            record.history_rebases.clear();
            record.error = None;
            return self.phase(&mut record, Phase::Undone);
        }
        let mut headers = journal
            .headers_by_description(&record.marker())
            .map_err(write_error)?
            .into_iter();
        let Some(completed) = headers.next() else {
            if record.phase == Phase::Writing && record.batch.is_none() {
                // The exact journal persists a pending batch before every
                // file write. Absence proves no write or a completed rollback.
                // No staged identity is updated without a committed witness.
                // Rolled-back or externally changed files must be reviewed
                // again if their original Stage identity no longer matches.
                record.history_rebases.clear();
                record.error = Some(if record.quick_digest.is_some() {
                    "The interrupted Quick Write made no lasting changes. Preview the files again."
                } else {
                    "The interrupted Apply made no lasting changes. Review and Apply again."
                }.into());
                return self.phase(&mut record, Phase::Failed);
            }
            if record.phase == Phase::Redoing {
                record.history_rebases.clear();
                record.error = None;
                return self.phase(&mut record, Phase::Undone);
            }
            return Err(RpcError::unavailable(
                "The recorded grouped batch is missing",
            ));
        };
        let expected: BTreeSet<_> = record.paths().into_iter().collect();
        let stored: BTreeSet<_> = completed.paths.iter().map(PathBuf::as_path).collect();
        if headers.next().is_some() || expected != stored || stored.len() != completed.paths.len() {
            return Err(RpcError::unavailable(
                "Grouped Apply’s journal requires inspection before retry",
            ));
        }
        if completed.interrupted && record.phase == Phase::Writing {
            record.batch = Some(BatchDto::from(&completed));
            self.phase(&mut record, Phase::Restoring)?;
            return self.restore_interrupted(&mut record, &scopes, &mut journal);
        }
        if completed.interrupted {
            return Err(RpcError::unavailable(
                "The interrupted history change requires inspection before retry",
            ));
        }
        if record.phase == Phase::Redoing {
            let original = record
                .batch
                .as_ref()
                .filter(|batch| batch.id != completed.id.0)
                .ok_or_else(|| RpcError::unavailable("Grouped Redo’s original batch is missing"))?;
            // The prior batch with this marker was atomically removed by Undo.
            // A different, completed batch with the exact selection proves Redo.
            let key = record.redo_key(completed.id.0);
            let outcomes = journal
                .history_apply_outcomes(completed.id)
                .map_err(write_error)?;
            Self::recover_history_stage(&scopes, &record, &outcomes, &key)?;
            record.redone_from = Some(original.id);
            record.batch = Some(BatchDto::from(&completed));
            record.history_rebases.clear();
            record.error = None;
            self.phase(&mut record, Phase::Succeeded)?;
            let mut redo = lock(&self.redo)?;
            if redo
                .last()
                .is_some_and(|entry| entry.operation == record.operation)
            {
                redo.pop();
            }
            return Ok(());
        }
        record.batch = Some(BatchDto::from(&completed));
        record.phase = Phase::Settling;
        self.save(&record)?;
        if record.quick_digest.is_some() {
            let outcomes = journal
                .history_apply_outcomes(completed.id)
                .map_err(write_error)?;
            Self::recover_history_stage(&scopes, &record, &outcomes, &record.operation)?;
            record.history_rebases.clear();
            record.error = None;
            return self.phase(&mut record, Phase::Succeeded);
        }
        for ((_, workspace), selection) in scopes.iter().zip(&record.selection) {
            if selection.paths.is_empty() {
                workspace
                    .group_history_recovery()?
                    .finish_history(None, &HistoryFileVersions::new(), &record.operation)
                    .map_err(service_error)?;
                continue;
            }
            let prepared = &record.prepared[&selection.root];
            workspace.settle_group_recovery(
                selection.revision,
                &selection.paths,
                &prepared.plan_digest,
                &record.operation,
            )?;
        }
        record.phase = Phase::Succeeded;
        record.error = None;
        self.save(&record)
    }

    fn restore_interrupted(
        &self,
        record: &mut Record,
        scopes: &[OpenScope],
        journal: &mut SqliteJournal,
    ) -> Result<()> {
        let batch = record.batch.as_ref().ok_or_else(|| {
            RpcError::unavailable("Grouped rollback is missing its native batch ID")
        })?;
        let batch_id = tagrex_core::journal::BatchId(batch.id);
        let undo_key = format!("group-rollback:{}:{}", record.operation, batch.id);
        if record.quick_digest.is_some() {
            return self.restore_interrupted_quick(record, scopes, journal, batch_id, &undo_key);
        }
        let permits = scopes
            .iter()
            .zip(&record.selection)
            .map(|((_, workspace), selection)| {
                if selection.paths.is_empty() {
                    return workspace.group_history_recovery();
                }
                let prepared = &record.prepared[&selection.root];
                workspace.group_restore(
                    selection.revision,
                    &selection.paths,
                    &prepared.plan_digest,
                    &undo_key,
                )
            })
            .collect::<Result<Vec<_>>>()?;
        if !journal
            .undo_completed(batch_id, &undo_key)
            .map_err(write_error)?
        {
            let current = journal
                .batch(batch_id)
                .map_err(write_error)?
                .filter(|batch| batch.interrupted && batch.description == record.marker())
                .ok_or_else(|| {
                    RpcError::unavailable("Cannot prove the interrupted native batch")
                })?;
            let roots = scopes
                .iter()
                .map(|(root, _)| root.path().to_owned())
                .collect::<Vec<_>>();
            if current.allowed_roots.iter().any(|root| {
                !roots.iter().any(|allowed| {
                    std::fs::canonicalize(allowed).is_ok_and(|allowed| allowed == *root)
                })
            }) {
                return Err(RpcError::denied(
                    "The original libraries are required for rollback",
                ));
            }
            let verify_root =
                |path: &Path, file: &std::fs::File| Self::verify_root(scopes, path, file);
            let _file_policy = self.enter_file_model();

            reorganize::with_transfer_review(record, true, |review| {
                Executor::undo_grouped_with_transfers(
                    journal,
                    batch_id,
                    &roots,
                    &undo_key,
                    UndoMode::Strict,
                    &verify_root,
                    None,
                    review,
                    &mut |_| {},
                )
            })
            .map_err(write_error)?;
        }
        for (permit, selection) in permits.into_iter().zip(&record.selection) {
            if selection.paths.is_empty() {
                permit
                    .finish_history(None, &HistoryFileVersions::new(), &undo_key)
                    .map_err(service_error)?;
            } else {
                permit
                    .finish_restore(&selection.paths, &undo_key)
                    .map_err(service_error)?;
            }
        }
        record.batch = None;
        record.error = Some(
            "The interrupted Apply was rolled back. The original edits are still staged.".into(),
        );
        self.phase(record, Phase::Failed)
    }

    fn reopen(
        &self,
        record: &Record,
        open: impl Fn(&str) -> Result<OpenScope>,
    ) -> Result<Vec<OpenScope>> {
        if record.prepared.len() != record.selection.len() {
            return Err(RpcError::unavailable(
                "Grouped history is missing a prepared scope",
            ));
        }
        let scopes = record
            .selection
            .iter()
            .map(|selection| {
                let prepared = record.prepared.get(&selection.root).ok_or_else(|| {
                    RpcError::unavailable("Grouped history is missing a prepared library")
                })?;
                let scope = open(&selection.root)?;
                scope.0.recheck()?;
                if scope.0.identity() != prepared.identity {
                    return Err(RpcError::denied("The original library identity changed"));
                }
                Ok(scope)
            })
            .collect::<Result<Vec<_>>>()?;
        reorganize::verify_targets(record, &scopes)?;
        Ok(scopes)
    }

    pub fn undo(
        &self,
        operation: &str,
        mode: UndoMode,
        expected_batch: Option<i64>,
        latest_root: impl FnOnce() -> Result<u64>,
        open: impl Fn(&str) -> Result<OpenScope>,
    ) -> Result<Value> {
        let _gate = self.gate.try_write().map_err(write_error)?;
        if !self.idle() {
            return Err(RpcError::unavailable(
                "Wait for the connection’s grouped write to finish",
            ));
        }
        let mut record = {
            let records = lock(&self.records)?;
            if records.values().any(|record| record.phase.unfinished()) {
                return Err(RpcError::unavailable(
                    "Resolve the pending grouped write first",
                ));
            }
            records
                .get(operation)
                .cloned()
                .ok_or_else(|| RpcError::invalid("Unknown grouped operation"))?
        };
        if expected_batch.is_some_and(|id| record.batch.as_ref().map(|batch| batch.id) != Some(id))
        {
            return Err(RpcError::invalid(
                "Grouped history changed. Select the current Undo entry.",
            ));
        }
        if record.phase == Phase::Undone {
            return Ok(json!({"reused":true}));
        }
        if record.order.unwrap_or(0) < latest_root()?.max(self.latest_order()?) {
            return Err(RpcError::invalid(
                "Undo the connection’s latest batch first",
            ));
        }
        let batch_id = tagrex_core::journal::BatchId(
            record
                .batch
                .as_ref()
                .filter(|_| record.phase == Phase::Succeeded)
                .ok_or_else(|| RpcError::invalid("Select completed grouped history"))?
                .id,
        );
        let (mut journal, _) = self.journal(record.journal_identity)?;
        let scopes = self.reopen(&record, open)?;
        let roots = scopes
            .iter()
            .map(|(root, _)| root.path().to_owned())
            .collect::<Vec<_>>();
        let batch = journal
            .batch(batch_id)
            .map_err(write_error)?
            .ok_or_else(|| RpcError::unavailable("Grouped Undo’s original batch is missing"))?;
        if batch.allowed_roots.iter().any(|root| {
            !roots.iter().any(|approved| {
                std::fs::canonicalize(approved).is_ok_and(|approved| approved == *root)
            })
        }) {
            return Err(RpcError::denied(
                "Grouped Undo requires all original approved libraries",
            ));
        }
        let permits = Self::own_history(&scopes, &batch.plan)?;
        record.history_rebases = Self::history_rebases(&record.selection, &permits);
        let reviewed = Self::reviewed_history_versions(&record);
        let key = record.undo_key(batch_id.0);
        record.undo_order = Some(self.reserve_sequence()?);
        self.phase(&mut record, Phase::Undoing)?;
        let verify_root =
            |path: &Path, file: &std::fs::File| Self::verify_root(&scopes, path, file);
        let _file_policy = self.enter_file_model();

        let report = match reorganize::with_transfer_review(&record, true, |review| {
            Executor::undo_grouped_with_transfers(
                &mut journal,
                batch_id,
                &roots,
                &key,
                mode,
                &verify_root,
                Some(&reviewed),
                review,
                &mut |_| {},
            )
        }) {
            Ok(report) => report,
            Err(PlanError::UndoPreflightConflict(path)) => {
                record.history_rebases.clear();
                self.phase(&mut record, Phase::Succeeded)?;
                return Err(RpcError::workspace(
                    "undo_conflict".to_owned(),
                    path.to_string_lossy().into_owned(),
                ));
            }
            Err(error) => return Err(write_error(error)),
        };
        let sources = batch
            .plan
            .changes
            .iter()
            .flat_map(|change| {
                std::iter::once(change.path.clone()).chain(
                    change
                        .sidecar_renames
                        .iter()
                        .map(|(source, _)| source.clone()),
                )
            })
            .collect::<Vec<_>>();
        let reviews = permits
            .iter()
            .map(|permit| permit.review_redo_sources(&sources))
            .collect::<std::result::Result<Vec<_>, _>>();
        let outcomes = journal
            .history_undo_outcomes(batch_id, &key)
            .map_err(write_error)?;
        Self::finish_history_stage(permits, &record, &outcomes, &key)?;
        record.history_rebases.clear();
        record.phase = Phase::Undone;
        record.error = None;
        self.save(&record)?;
        if let (true, Ok(reviews)) = (report.kept.is_empty(), reviews) {
            lock(&self.redo)?.push(Arc::new(Redo {
                operation: operation.to_owned(),
                plan: batch.plan,
                reviews,
            }));
        }
        Ok(json!({"undone":batch_id.0,"report":UndoReportDto::from(&report)}))
    }

    pub fn redo(
        &self,
        operation: &str,
        expected_batch: Option<i64>,
        latest_root: impl FnOnce() -> Result<u64>,
        open: impl Fn(&str) -> Result<OpenScope>,
    ) -> Result<Value> {
        let _gate = self.gate.try_write().map_err(write_error)?;
        if !self.idle() {
            return Err(RpcError::unavailable(
                "Wait for the connection’s grouped write to finish",
            ));
        }
        let mut record = {
            let records = lock(&self.records)?;
            if records.values().any(|record| record.phase.unfinished()) {
                return Err(RpcError::unavailable(
                    "Resolve the pending grouped write first",
                ));
            }
            records
                .get(operation)
                .cloned()
                .ok_or_else(|| RpcError::invalid("Unknown grouped Redo operation"))?
        };
        if record.phase == Phase::Succeeded
            && record.redone_from.is_some()
            && expected_batch.is_none_or(|id| record.redone_from == Some(id))
        {
            return Ok(json!({"batch":record.batch,"reused":true}));
        }
        let original = record
            .batch
            .as_ref()
            .filter(|batch| {
                record.phase == Phase::Undone && expected_batch.is_none_or(|id| batch.id == id)
            })
            .ok_or_else(|| {
                RpcError::invalid("Grouped history changed. Select the current Redo entry.")
            })?
            .id;
        let redo = lock(&self.redo)?
            .last()
            .filter(|entry| entry.operation == operation)
            .cloned()
            .ok_or_else(|| RpcError::invalid("Select the latest undone grouped operation"))?;
        if record.undo_order.unwrap_or(0) < latest_root()?.max(self.latest_order()?) {
            return Err(RpcError::invalid(
                "Redo history was superseded by a newer write",
            ));
        }
        let scopes = self.reopen(&record, open)?;
        let roots = scopes
            .iter()
            .map(|(root, _)| root.path().to_owned())
            .collect::<Vec<_>>();
        let permits = Self::own_history(&scopes, &redo.plan)?;
        record.history_rebases = Self::history_rebases(&record.selection, &permits);
        let reviewed = Self::reviewed_history_versions(&record);
        let (mut journal, _) = self.journal(record.journal_identity)?;
        let previous_order = record.order;
        record.order = Some(self.reserve_sequence()?);
        self.phase(&mut record, Phase::Redoing)?;
        let verify_root =
            |path: &Path, file: &std::fs::File| Self::verify_root(&scopes, path, file);
        let verify_source = |path: &Path, file: &std::fs::File| {
            let owner = Self::path_owner(&scopes, path).ok_or_else(|| {
                io::Error::other("The Redo source is outside the original libraries")
            })?;
            let review = scopes
                .iter()
                .zip(&redo.reviews)
                .find(|((root, _), _)| root.path() == owner.path())
                .map(|(_, review)| review)
                .ok_or_else(|| io::Error::other("The original Redo source evidence is missing"))?;
            review.verify_open_source(path, file)
        };
        let _file_policy = self.enter_file_model();

        let batch = match reorganize::with_transfer_review(&record, false, |review| {
            Executor::apply_grouped_with_transfers(
                &redo.plan,
                &mut journal,
                &roots,
                &verify_root,
                &verify_source,
                Some(&reviewed),
                review,
                &mut |_| {},
                &AtomicBool::new(false),
            )
        }) {
            Ok(batch) => batch,
            Err(error) => {
                if !matches!(
                    error,
                    PlanError::RecoveryRequired { .. }
                        | PlanError::RollbackIncomplete { .. }
                        | PlanError::Journal(_)
                ) {
                    record.order = previous_order;
                    record.history_rebases.clear();
                    self.phase(&mut record, Phase::Undone)?;
                }
                return Err(write_error(error));
            }
        };
        let key = record.redo_key(batch.id.0);
        let outcomes = journal
            .history_apply_outcomes(batch.id)
            .map_err(write_error)?;
        Self::finish_history_stage(permits, &record, &outcomes, &key)?;
        record.history_rebases.clear();
        record.redone_from = Some(original);
        record.batch = Some(BatchDto::from(&batch));
        record.phase = Phase::Succeeded;
        record.error = None;
        self.save(&record)?;
        lock(&self.redo)?.pop();
        Ok(json!({"batch":record.batch}))
    }

    fn verify_root(scopes: &[OpenScope], path: &Path, file: &std::fs::File) -> io::Result<()> {
        let root = scopes
            .iter()
            .map(|(root, _)| root)
            .find(|root| root.path() == path)
            .ok_or_else(|| {
                io::Error::other("The native write is outside the approved libraries")
            })?;
        if identity(file)? != root.identity() {
            return Err(io::Error::other("The approved library has changed"));
        }
        root.check_held()
    }

    fn path_owner<'a>(scopes: &'a [OpenScope], path: &Path) -> Option<&'a Root> {
        scopes
            .iter()
            .map(|(root, _)| root.as_ref())
            .filter(|root| path.starts_with(root.path()))
            .max_by_key(|root| root.path().components().count())
    }

    fn history_rebases(
        selection: &[ReviewedScope],
        permits: &[SshGroupHistory<'_>],
    ) -> BTreeMap<String, SshHistoryRebase> {
        selection
            .iter()
            .zip(permits)
            .filter_map(|(scope, permit)| {
                Some((scope.root.clone(), permit.history_rebase()?.clone()))
            })
            .collect()
    }

    fn reviewed_history_versions(record: &Record) -> HistoryFileVersions {
        record
            .history_rebases
            .values()
            .flat_map(|rebase| rebase.reviewed_versions().iter())
            .map(|(path, version)| (path.clone(), version.clone()))
            .collect()
    }

    fn finish_history_stage(
        permits: Vec<SshGroupHistory<'_>>,
        record: &Record,
        outcomes: &HistoryFileVersions,
        key: &str,
    ) -> Result<()> {
        let rebase = |scope: &ReviewedScope| record.history_rebases.get(&scope.root);
        if record
            .selection
            .iter()
            .filter(|scope| rebase(scope).is_some())
            .count()
            != record.history_rebases.len()
        {
            return Err(RpcError::unavailable(
                "Grouped history has an unknown stage scope",
            ));
        }
        for (scope, permit) in record.selection.iter().zip(&permits) {
            if let Some(rebase) = rebase(scope) {
                permit
                    .verify_history_outcome(rebase, outcomes, key)
                    .map_err(service_error)?;
            }
        }
        for (scope, permit) in record.selection.iter().zip(permits) {
            permit
                .finish_history(rebase(scope), outcomes, key)
                .map_err(service_error)?;
        }
        Ok(())
    }

    fn recover_history_stage(
        scopes: &[OpenScope],
        record: &Record,
        outcomes: &HistoryFileVersions,
        key: &str,
    ) -> Result<()> {
        let permits = scopes
            .iter()
            .map(|(_, workspace)| workspace.group_history_recovery())
            .collect::<Result<Vec<_>>>()?;
        Self::finish_history_stage(permits, record, outcomes, key)
    }

    fn own_history<'a>(
        scopes: &'a [OpenScope],
        plan: &ChangePlan,
    ) -> Result<Vec<tagrex_service::SshGroupHistory<'a>>> {
        let mut permits = Vec::new();
        let moving = plan
            .changes
            .iter()
            .any(|change| change.rename_to.is_some() || !change.sidecar_renames.is_empty());
        for (root, workspace) in scopes {
            if !workspace.writes_idle() {
                return Err(RpcError::unavailable(
                    "Wait for active writes and exports in the selected libraries",
                ));
            }
            let paths = plan
                .changes
                .iter()
                .flat_map(|change| {
                    std::iter::once(&change.path)
                        .chain(change.rename_to.iter())
                        .chain(
                            change
                                .sidecar_renames
                                .iter()
                                .flat_map(|(from, to)| [from, to]),
                        )
                })
                .filter(|path| {
                    Self::path_owner(scopes, path).is_some_and(|owner| owner.path() == root.path())
                })
                .cloned()
                .collect::<Vec<_>>();
            permits.push(workspace.group_history(&paths, moving)?);
        }
        Ok(permits)
    }
}
