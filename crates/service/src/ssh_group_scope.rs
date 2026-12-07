//! A constituent workspace in a reviewed, connection-wide SSH operation.

use super::{
    denied, destination, json_accounting, lock, no_library, permitted, plans,
    ssh_reorganize::SshReviewedMove, staging, Principal, Service, ServiceError, ServiceResult,
    SshMoveTarget, SshOwner, SSH_OWNER_ID,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    sync::MutexGuard,
};
use tagrex_commands::PlanDto;
use tagrex_core::journal::{HistoryFileVersion, HistoryFileVersions};

pub struct SshGroupScope<'a> {
    service: &'a Service,
    principal: &'a Principal,
    root: &'a Path,
    revision: u64,
    plan: PlanDto,
    identities: BTreeMap<String, plans::Identity>,
    move_targets: BTreeMap<String, SshReviewedMove>,
    _mutation: MutexGuard<'a, ()>,
}

pub struct SshGroupQuick<'a> {
    history: SshGroupHistory<'a>,
    plan: PlanDto,
    identities: BTreeMap<String, plans::Identity>,
}

impl<'a> SshGroupQuick<'a> {
    pub fn plan(&self) -> &PlanDto {
        &self.plan
    }

    pub fn history(&self) -> &SshGroupHistory<'a> {
        &self.history
    }

    pub fn into_history(self) -> SshGroupHistory<'a> {
        self.history
    }

    pub fn verify_open_source(&self, path: &Path, file: &fs::File) -> std::io::Result<()> {
        verify_open_source(&self.identities, path, file)
    }
}

pub struct SshGroupHistory<'a> {
    service: &'a Service,
    root: &'a Path,
    rebase: Option<SshHistoryRebase>,
    _mutation: MutexGuard<'a, ()>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct SshHistoryRebase {
    revision: u64,
    paths: Vec<PathBuf>,
    #[serde(skip)]
    before: HistoryFileVersions,
}

impl SshHistoryRebase {
    pub fn reviewed_versions(&self) -> &HistoryFileVersions {
        &self.before
    }
}

/// Merge the plans only after each constituent has checked its own authority.
pub fn merge_ssh_group_plans(plans: impl IntoIterator<Item = PlanDto>) -> ServiceResult<PlanDto> {
    let mut plans = plans.into_iter();
    let first = plans
        .next()
        .ok_or_else(|| ServiceError::invalid("Select files to apply"))?;
    let plan = plans.try_fold(first, plans::merge)?;
    json_accounting::size(&plan)?;
    Ok(plan)
}

pub(super) fn source_paths(plan: &PlanDto) -> impl Iterator<Item = &str> {
    plan.changes.iter().flat_map(|change| {
        std::iter::once(change.path.as_str()).chain(
            change
                .sidecar_renames
                .iter()
                .map(|(source, _)| source.as_str()),
        )
    })
}

impl Service {
    /// Attach the clock shared by all of this helper's approved roots.
    pub fn set_ssh_history_clock(
        &self,
        next: impl Fn() -> std::io::Result<u64> + Send + Sync + 'static,
    ) -> ServiceResult<()> {
        let owner = self.0.ssh_owner.as_ref().ok_or_else(denied)?;
        *lock(&owner.history_clock)? = Some(Box::new(next));
        Ok(())
    }

    pub(super) fn reserve_ssh_history_order(&self) -> ServiceResult<Option<u64>> {
        let Some(owner) = &self.0.ssh_owner else {
            return Ok(None);
        };
        lock(&owner.history_clock)?
            .as_ref()
            .map(|next| next().map_err(ServiceError::from))
            .transpose()
    }

    pub fn latest_ssh_history_order(&self, principal: &Principal) -> ServiceResult<u64> {
        self.ssh_group_owner(principal)?;
        let state = lock(&self.0.state)?;
        let mut latest = 0;
        for operation in state.operations.values() {
            let record = lock(&operation.record)?;
            if record.owner == SSH_OWNER_ID {
                if let Some(result) = record.result.as_ref() {
                    if result["batch"]["id"].is_i64() && result["undone"] != true {
                        latest = latest.max(result["connection_order"].as_u64().unwrap_or(0));
                    }
                }
            }
        }
        Ok(latest)
    }

    pub fn ssh_history_order(
        &self,
        principal: &Principal,
        operation: &str,
        redo: bool,
    ) -> ServiceResult<Option<u64>> {
        self.ssh_group_owner(principal)?;
        let state = lock(&self.0.state)?;
        let operation = state
            .operations
            .get(operation)
            .ok_or_else(super::missing_handle)?;
        let record = lock(&operation.record)?;
        let result = record.result.as_ref().ok_or_else(super::missing_handle)?;
        if !redo && result["undone"] == true {
            return Ok(None);
        }
        Ok(Some(
            result[if redo {
                "undo_order"
            } else {
                "connection_order"
            }]
            .as_u64()
            .unwrap_or(0),
        ))
    }

    pub fn prepare_ssh_group_scope<'a>(
        &'a self,
        principal: &'a Principal,
        revision: u64,
        paths: &[String],
    ) -> ServiceResult<SshGroupScope<'a>> {
        let owner = self.ssh_group_owner(principal)?;
        let mutation = lock(&self.0.mutation)?;
        self.check_grant(principal, "write")?;
        let root = owner.grant.roots.first().ok_or_else(denied)?.as_path();
        let plan = self.reviewed_group_plan(revision, paths)?;
        let move_targets = self.group_move_targets(&plan)?;
        let mut identities = BTreeMap::new();
        let reviewed = lock(&owner.reviewed_files)?;
        for path in source_paths(&plan) {
            let expected = reviewed.get(path).ok_or_else(|| {
                ServiceError::new("stale_file", "A selected file has no saved review evidence")
            })?;
            if identities
                .insert(path.to_owned(), expected.clone())
                .is_some()
            {
                return Err(ServiceError::invalid(
                    "The reviewed plan repeats a source path",
                ));
            }
        }
        drop(reviewed);
        let scope = SshGroupScope {
            service: self,
            principal,
            root,
            revision,
            plan,
            identities,
            move_targets,
            _mutation: mutation,
        };
        scope.verify_current()?;
        Ok(scope)
    }

    pub fn prepare_ssh_group_quick<'a>(
        &'a self,
        principal: &'a Principal,
        revision: u64,
        paths: &[String],
        tool: &str,
        request: &serde_json::Value,
        open_image: impl Fn(&Path) -> std::io::Result<std::fs::File>,
    ) -> ServiceResult<SshGroupQuick<'a>> {
        self.ssh_group_owner(principal)?;
        // The helper holds the connection's exclusive write gate while
        // generating this draft, then its constituent mutation permits.
        if self.shared_stage()?.revision != revision {
            return Err(ServiceError::conflict("The stage changed after review"));
        }
        let (plan, identities) =
            self.prepare_grouped_quick_plan(principal, tool, request, open_image)?;
        let selected = paths.iter().map(String::as_str).collect::<BTreeSet<_>>();
        if plan
            .changes
            .iter()
            .any(|change| !selected.contains(change.path.as_str()))
        {
            return Err(denied());
        }
        let affected = plan
            .changes
            .iter()
            .map(|change| PathBuf::from(&change.path))
            .collect::<Vec<_>>();
        let history = self.lock_ssh_group_history(principal, &affected, false)?;
        if self.shared_stage()?.revision != revision {
            return Err(ServiceError::conflict("The stage changed after review"));
        }
        Ok(SshGroupQuick {
            history,
            plan,
            identities,
        })
    }

    pub fn ssh_group_settled(&self, principal: &Principal, operation: &str) -> ServiceResult<bool> {
        let owner = self.ssh_group_owner(principal)?;
        self.check_grant(principal, "read")?;
        Ok(lock(&owner.checkpoint)?.settled_group.as_deref() == Some(operation))
    }

    /// Finish stage settlement for a group whose native commit the caller has
    /// proved. The manifest identifies the exact pre-Apply stage and subset.
    pub fn settle_recovered_ssh_group_scope(
        &self,
        principal: &Principal,
        revision: u64,
        paths: &[String],
        expected_plan_digest: &str,
        operation: &str,
    ) -> ServiceResult<()> {
        check_operation_key(operation)?;
        let owner = self.ssh_group_owner(principal)?;
        let _mutation = lock(&self.0.mutation)?;
        self.check_grant(principal, "write")?;
        let checkpoint = lock(&owner.checkpoint)?;
        if checkpoint.settled_group.as_deref() == Some(operation) {
            return Ok(());
        }
        let needs_checkpoint = checkpoint.pending_group.as_deref() == Some(operation);
        drop(checkpoint);
        if needs_checkpoint {
            return self.checkpoint_ssh_stage_for_group(Some(operation));
        }

        let plan = self.reviewed_group_plan(revision, paths)?;
        if json_accounting::digest(&plan)? != expected_plan_digest {
            return Err(ServiceError::conflict(
                "The saved stage does not match the reviewed grouped operation",
            ));
        }
        self.settle_group_plan(&plan, revision, operation)
    }

    /// Own the workspace while grouped history rebases uniquely identified
    /// staged tracks. A transfer that touches staging requires human review.
    pub fn lock_ssh_group_history(
        &self,
        principal: &Principal,
        paths: &[PathBuf],
        moving: bool,
    ) -> ServiceResult<SshGroupHistory<'_>> {
        let permit = self.lock_ssh_group_history_recovery(principal)?;
        let owner = self.ssh_group_owner(principal)?;
        for path in paths {
            require_scoped_path(permit.root, path)?;
            destination(&owner.grant, path)?;
            if path.exists() {
                permitted(&owner.grant, path, true)?;
            }
        }
        let reviewed = lock(&owner.reviewed_files)?;
        let state = lock(&self.0.state)?;
        let affected: BTreeSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let mut rebase = HistoryFileVersions::new();
        if let Some(plan) = &state.manual_plan {
            for change in &plan.changes {
                let source = Path::new(&change.path);
                let source_affected = affected.contains(source);
                let secondary_affected = change
                    .rename_to
                    .as_deref()
                    .is_some_and(|path| affected.contains(Path::new(path)))
                    || change.sidecar_renames.iter().any(|(from, to)| {
                        affected.contains(Path::new(from)) || affected.contains(Path::new(to))
                    });
                if secondary_affected || (moving && source_affected) {
                    return Err(ServiceError::conflict(
                        "This history entry overlaps a staged move. Apply or clear that file's edits first.",
                    ));
                }
                if source_affected {
                    let canonical = fs::canonicalize(source)?;
                    let file = fs::File::open(&canonical)?;
                    let version = HistoryFileVersion::capture(&file)?;
                    let reviewed_identity = plans::Identity::from_file(canonical, &file)?;
                    if reviewed.get(&change.path) != Some(&reviewed_identity)
                        || HistoryFileVersion::capture(&file)? != version
                    {
                        return Err(ServiceError::new(
                            "stale_file",
                            format!(
                                "A staged track changed before this history action: {}",
                                source.display()
                            ),
                        ));
                    }
                    rebase.insert(source.to_owned(), version);
                }
            }
        }
        Ok(SshGroupHistory {
            rebase: (!rebase.is_empty()).then_some(SshHistoryRebase {
                revision: state.manual_revision,
                paths: rebase.keys().cloned().collect(),
                before: rebase,
            }),
            ..permit
        })
    }

    pub fn lock_ssh_group_history_recovery(
        &self,
        principal: &Principal,
    ) -> ServiceResult<SshGroupHistory<'_>> {
        let owner = self.ssh_group_owner(principal)?;
        let mutation = lock(&self.0.mutation)?;
        let state = lock(&self.0.state)?;
        self.grant_in_state(&state, principal, "history")?;
        self.grant_in_state(&state, principal, "write")?;
        if state.recovery_required {
            return Err(recovery_required());
        }
        let root = owner.grant.roots.first().ok_or_else(denied)?;
        Ok(SshGroupHistory {
            service: self,
            root,
            rebase: None,
            _mutation: mutation,
        })
    }

    /// Lock a group constituent while the recovery coordinator restores an
    /// interrupted batch. The reviewed stage owns these exact pending paths.
    pub fn lock_group_restore<'a>(
        &'a self,
        principal: &Principal,
        revision: u64,
        selected: &[String],
        plan_digest: &str,
        operation: &str,
    ) -> ServiceResult<SshGroupHistory<'a>> {
        let owner = self.ssh_group_owner(principal)?;
        let mutation = lock(&self.0.mutation)?;
        self.check_grant(principal, "history")?;
        self.check_grant(principal, "write")?;
        let root = owner.grant.roots.first().ok_or_else(denied)?;
        let checkpoint = lock(&owner.checkpoint)?;
        let settled = checkpoint.settled_group.as_deref() == Some(operation)
            || checkpoint.pending_group.as_deref() == Some(operation);
        drop(checkpoint);
        if !settled {
            let plan = self.reviewed_group_plan(revision, selected)?;
            if json_accounting::digest(&plan)? != plan_digest {
                return Err(ServiceError::conflict(
                    "The interrupted batch no longer matches the saved stage",
                ));
            }
        }
        Ok(SshGroupHistory {
            service: self,
            root,
            rebase: None,
            _mutation: mutation,
        })
    }

    fn ssh_group_owner(&self, principal: &Principal) -> ServiceResult<&SshOwner> {
        self.0
            .ssh_owner
            .as_ref()
            .filter(|_| principal.id == SSH_OWNER_ID)
            .ok_or_else(denied)
    }

    fn reviewed_group_plan(&self, revision: u64, paths: &[String]) -> ServiceResult<PlanDto> {
        let selected: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
        if selected.is_empty() || selected.len() != paths.len() {
            return Err(ServiceError::invalid(
                "Select distinct staged rows to apply",
            ));
        }
        let state = lock(&self.0.state)?;
        if state.recovery_required {
            return Err(recovery_required());
        }
        if state.manual_revision != revision {
            return Err(ServiceError::conflict("The stage changed after review"));
        }
        let stage = state
            .manual_plan
            .as_ref()
            .ok_or_else(|| ServiceError::invalid("There are no staged edits"))?;
        let plan = staging::filtered(stage, |key| selected.contains(key.path.as_ref()));
        if plan.changes.len() != selected.len() {
            return Err(ServiceError::invalid(
                "Some selected rows are no longer staged",
            ));
        }
        Ok(plan)
    }

    fn settle_group_plan(
        &self,
        plan: &PlanDto,
        revision: u64,
        operation: &str,
    ) -> ServiceResult<()> {
        let applied = staging::atoms(plan)?;
        let written = plan
            .changes
            .iter()
            .map(|change| PathBuf::from(&change.path))
            .collect::<Vec<_>>();
        {
            let mut guard = lock(&self.0.app)?;
            let app = guard.as_mut().ok_or_else(no_library)?;
            app.invalidate_after_external_commit();
            self.complete_shared_apply_with_app(app, &applied, &written, Some(revision))?;
        }
        self.checkpoint_ssh_stage_for_group(Some(operation))
    }
}

impl SshGroupScope<'_> {
    pub fn root(&self) -> &Path {
        self.root
    }

    pub fn plan(&self) -> &PlanDto {
        &self.plan
    }

    pub fn move_target(&self, source: &str) -> Option<&SshMoveTarget> {
        self.move_targets.get(source).map(|review| &review.target)
    }

    pub fn prunes_source(&self, source: &str) -> bool {
        self.move_targets.get(source).map_or_else(
            || self.move_targets.is_empty() && self.plan.prune_empty_dirs,
            |review| review.prune,
        )
    }

    pub fn plan_digest(&self) -> ServiceResult<String> {
        json_accounting::digest(&self.plan)
    }

    /// Recheck approved root, revision and file witnesses just before writing.
    pub fn verify_current(&self) -> ServiceResult<()> {
        let grant = self.service.grant(self.principal, "write")?;
        {
            let state = lock(&self.service.0.state)?;
            if state.recovery_required {
                return Err(recovery_required());
            }
            if state.manual_revision != self.revision {
                return Err(ServiceError::conflict("The stage changed after review"));
            }
        }
        self.service.validate_group_move_targets(
            self.principal,
            &self.plan,
            self.root,
            &self.move_targets,
        )?;
        for (path, expected) in &self.identities {
            let path = Path::new(path);
            require_scoped_path(self.root, path)?;
            if permitted(&grant, path, true)? != path
                || !fs::symlink_metadata(path)?.is_file()
                || &plans::Identity::read(path)? != expected
            {
                return Err(ServiceError::new(
                    "stale_file",
                    "A reviewed file changed or was replaced after staging",
                ));
            }
        }
        let guard = lock(&self.service.0.app)?;
        let app = guard.as_ref().ok_or_else(no_library)?;
        plans::check_locked_fields(app, &self.plan)
    }

    pub fn verify_open_source(&self, path: &Path, file: &fs::File) -> std::io::Result<()> {
        verify_open_source(&self.identities, path, file)
    }

    /// Call exactly once after the combined native transaction commits.
    pub fn settle(self, operation: &str) -> ServiceResult<()> {
        check_operation_key(operation)?;
        self.service
            .settle_group_plan(&self.plan, self.revision, operation)
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct SshRedoReview(BTreeMap<PathBuf, plans::Identity>);

impl SshRedoReview {
    pub fn verify_open_source(&self, path: &Path, file: &fs::File) -> std::io::Result<()> {
        if let Some(expected) = self.0.get(path) {
            if expected.matches_open_file(file)? {
                return Ok(());
            }
        }
        Err(std::io::Error::other("The Undo result changed before Redo"))
    }
}

impl SshGroupHistory<'_> {
    pub fn review_redo_sources(&self, paths: &[PathBuf]) -> ServiceResult<SshRedoReview> {
        let files = paths
            .iter()
            .filter(|path| path.starts_with(self.root))
            .map(|path| {
                require_scoped_path(self.root, path)?;
                Ok((path.clone(), plans::Identity::read(path)?))
            })
            .collect::<ServiceResult<BTreeMap<_, _>>>()?;
        Ok(SshRedoReview(files))
    }

    pub fn finish_restore(self, selected: &[String], operation: &str) -> ServiceResult<()> {
        let owner = self.service.0.ssh_owner.as_ref().ok_or_else(denied)?;
        let checkpoint = lock(&owner.checkpoint)?;
        if checkpoint.settled_group.as_deref() == Some(operation) {
            return Ok(());
        }
        let pending = checkpoint.pending_group.as_deref() == Some(operation);
        drop(checkpoint);
        if !pending {
            let written = selected.iter().map(PathBuf::from).collect::<Vec<_>>();
            let mut guard = lock(&self.service.0.app)?;
            let app = guard.as_mut().ok_or_else(no_library)?;
            app.invalidate_after_external_commit();
            self.service
                .complete_shared_apply_with_app(app, &BTreeMap::new(), &written, None)?;
            // All selected paths were restored by the native journal. Capture
            // fresh playlist/sidecar witnesses for only their retained intents.
            let selected: BTreeSet<_> = selected.iter().map(String::as_str).collect();
            let stage = self.service.manual_plan()?;
            if let Some(stage) = stage {
                let plan = staging::filtered(&stage, |key| selected.contains(key.path.as_ref()));
                let mut reviewed = lock(&owner.reviewed_files)?;
                for path in source_paths(&plan) {
                    reviewed.remove(path);
                }
            }
        }
        self.service.checkpoint_ssh_stage_for_group(Some(operation))
    }

    pub fn history_rebase(&self) -> Option<&SshHistoryRebase> {
        self.rebase.as_ref()
    }

    fn read_history_identities(
        &self,
        rebase: &SshHistoryRebase,
        outcomes: &HistoryFileVersions,
    ) -> ServiceResult<BTreeMap<String, plans::Identity>> {
        let owner = self.service.0.ssh_owner.as_ref().ok_or_else(denied)?;
        rebase.paths.iter().map(|path| {
            require_scoped_path(self.root, path)?;
            permitted(&owner.grant, path, true)?;
            let expected = outcomes.get(path).ok_or_else(|| {
                ServiceError::new(
                    "recovery_required",
                    "History completed without matching native journal evidence. Inspect the affected files before recovering.",
                )
            })?;
            let canonical = fs::canonicalize(path)?;
            let file = fs::File::open(&canonical)?;
            if HistoryFileVersion::capture(&file)? != *expected {
                return Err(ServiceError::new(
                    "stale_file",
                    format!("A staged track changed after this history action: {}", path.display()),
                ));
            }
            let identity = plans::Identity::from_file(canonical, &file)?;
            if HistoryFileVersion::capture(&file)? != *expected {
                return Err(ServiceError::new("stale_file", "The history file changed during readback."));
            }
            Ok((path.to_string_lossy().into_owned(), identity))
        }).collect()
    }

    pub fn verify_history_outcome(
        &self,
        rebase: &SshHistoryRebase,
        outcomes: &HistoryFileVersions,
        operation: &str,
    ) -> ServiceResult<()> {
        check_operation_key(operation)?;
        self.read_history_identities(rebase, outcomes)?;
        let owner = self.service.0.ssh_owner.as_ref().ok_or_else(denied)?;
        let checkpoint = lock(&owner.checkpoint)?;
        if checkpoint.settled_group.as_deref() != Some(operation)
            && checkpoint.pending_group.as_deref() != Some(operation)
            && lock(&self.service.0.state)?.manual_revision != rebase.revision
        {
            return Err(ServiceError::conflict(
                "The saved stage changed after this grouped history action",
            ));
        }
        Ok(())
    }

    pub fn finish_history(
        self,
        rebase: Option<&SshHistoryRebase>,
        outcomes: &HistoryFileVersions,
        operation: &str,
    ) -> ServiceResult<()> {
        if let Some(rebase) = rebase {
            self.verify_history_outcome(rebase, outcomes, operation)?;
        }
        let owner = self.service.0.ssh_owner.as_ref().ok_or_else(denied)?;
        let mut guard = lock(&self.service.0.app)?;
        let app = guard.as_mut().ok_or_else(no_library)?;
        app.invalidate_after_external_commit();
        if let Some(rebase) = rebase {
            let checkpoint = lock(&owner.checkpoint)?;
            if checkpoint.settled_group.as_deref() == Some(operation) {
                return Ok(());
            }
            let pending = checkpoint.pending_group.as_deref() == Some(operation);
            drop(checkpoint);
            if !pending {
                let identities = self.read_history_identities(rebase, outcomes)?;
                self.service.complete_shared_apply_with_app_checked(
                    app,
                    &BTreeMap::new(),
                    &rebase.paths,
                    None,
                    Some((&identities, &|| {
                        self.read_history_identities(rebase, outcomes)?;
                        Ok(())
                    })),
                )?;
            }
            self.service
                .checkpoint_ssh_stage_for_group(Some(operation))?;
        }
        Ok(())
    }
}

fn verify_open_source(
    identities: &BTreeMap<String, plans::Identity>,
    path: &Path,
    file: &fs::File,
) -> std::io::Result<()> {
    let key = path
        .to_str()
        .ok_or_else(|| std::io::Error::other("The reviewed path is not valid UTF-8"))?;
    if let Some(expected) = identities.get(key) {
        if expected.matches_open_file(file)? {
            return Ok(());
        }
    }
    Err(std::io::Error::other(
        "The opened file no longer matches the reviewed source",
    ))
}

fn require_scoped_path(root: &Path, path: &Path) -> ServiceResult<()> {
    let relative = path.strip_prefix(root).map_err(|_| denied())?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(denied());
    }
    Ok(())
}

fn check_operation_key(operation: &str) -> ServiceResult<()> {
    if operation.is_empty() || operation.len() > 256 {
        return Err(ServiceError::invalid("The grouped operation ID is invalid"));
    }
    Ok(())
}

fn recovery_required() -> ServiceError {
    ServiceError::new(
        "recovery_required",
        "Resolve interrupted writes in this SSH workspace before proceeding",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StageIntent;
    use std::sync::{atomic::AtomicBool, Arc, Mutex};
    use tagrex_commands::App;
    use tagrex_core::model::{TagEngine, TagField};

    struct Fixture {
        _directory: tempfile::TempDir,
        root: PathBuf,
        profile: PathBuf,
        tracks: [String; 2],
    }

    impl Fixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let base = directory.path().canonicalize().unwrap();
            let root = base.join("music");
            fs::create_dir(&root).unwrap();
            let tracks = ["selected.wav", "other.wav"].map(|name| {
                let path = root.join(name);
                let mut bytes = Vec::new();
                bytes.extend(b"RIFF");
                bytes.extend(356u32.to_le_bytes());
                bytes.extend(b"WAVEfmt ");
                bytes.extend(16u32.to_le_bytes());
                bytes.extend(1u16.to_le_bytes());
                bytes.extend(1u16.to_le_bytes());
                bytes.extend(8000u32.to_le_bytes());
                bytes.extend(16000u32.to_le_bytes());
                bytes.extend(2u16.to_le_bytes());
                bytes.extend(16u16.to_le_bytes());
                bytes.extend(b"data");
                bytes.extend(320u32.to_le_bytes());
                bytes.extend([0u8; 320]);
                fs::write(&path, bytes).unwrap();
                path.into_os_string().into_string().unwrap()
            });
            Self {
                _directory: directory,
                root,
                profile: base.join("profile"),
                tracks,
            }
        }

        fn open(&self) -> (Service, Principal) {
            let app = App::open(&self.root, &self.root.with_extension("own-journal")).unwrap();
            Service::new_ssh_workspace(
                Arc::new(Mutex::new(Some(app))),
                self.profile.clone(),
                self.root.clone(),
                || Ok(()),
            )
            .unwrap()
        }

        fn stage(&self, service: &Service, principal: &Principal) -> u64 {
            let edits = self
                .tracks
                .iter()
                .map(|path| StageIntent {
                    path: path.clone(),
                    field: "title".to_owned(),
                    value: Some("Reviewed title".to_owned()),
                })
                .collect();
            let revision = service.shared_stage().unwrap().revision;
            service
                .stage_ssh_intents(principal, edits, revision)
                .unwrap();
            service.checkpoint_ssh_stage().unwrap();
            service.shared_stage().unwrap().revision
        }
    }

    #[test]
    fn committed_group_scope_settles_exact_rows_once_after_restart() {
        let fixture = Fixture::new();
        let selected = &fixture.tracks[..1];
        let (service, principal) = fixture.open();
        let revision = fixture.stage(&service, &principal);
        let scope = service
            .prepare_ssh_group_scope(&principal, revision, selected)
            .unwrap();
        let digest = scope.plan_digest().unwrap();

        let mut group_app =
            App::open(&fixture.root, &fixture.root.with_extension("group-journal")).unwrap();
        group_app
            .apply_with(scope.plan(), &mut |_| {}, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(
            TagEngine::read(Path::new(&selected[0])).unwrap().tags[&TagField::Title],
            "Reviewed title"
        );
        assert!(!TagEngine::read(Path::new(&fixture.tracks[1]))
            .unwrap()
            .tags
            .contains_key(&TagField::Title));

        // The helper lost the reply and stage settlement after the native commit.
        drop(scope);
        drop(service);
        let (service, principal) = fixture.open();
        assert!(service
            .settle_recovered_ssh_group_scope(
                &principal,
                revision,
                selected,
                "wrong digest",
                "batch"
            )
            .is_err());
        service
            .settle_recovered_ssh_group_scope(&principal, revision, selected, &digest, "batch")
            .unwrap();
        drop(service);

        let (service, principal) = fixture.open();
        assert!(service.ssh_group_settled(&principal, "batch").unwrap());
        service
            .settle_recovered_ssh_group_scope(&principal, revision, selected, &digest, "batch")
            .unwrap();
        let retained: Vec<_> = service
            .shared_stage()
            .unwrap()
            .plan
            .unwrap()
            .changes
            .into_iter()
            .map(|change| change.path)
            .collect();
        assert_eq!(retained, fixture.tracks[1..]);
    }

    #[test]
    fn grouped_history_refuses_staged_moves_and_missing_recovery_evidence() {
        let fixture = Fixture::new();
        let (service, principal) = fixture.open();
        let revision = fixture.stage(&service, &principal);
        let selected = [PathBuf::from(&fixture.tracks[0])];
        let moves = service.lock_ssh_group_history(&principal, &selected, true);
        let Err(error) = moves else {
            panic!("history must refuse an ambiguous staged move");
        };
        assert!(error.message.contains("staged move"));

        let permit = service
            .lock_ssh_group_history(&principal, &selected, false)
            .unwrap();
        let planned = permit.history_rebase().unwrap().clone();
        assert_eq!(planned.revision, revision);
        assert_eq!(planned.paths, selected);
        assert_eq!(
            permit
                .finish_history(Some(&planned), &HistoryFileVersions::new(), "history-undo")
                .unwrap_err()
                .code,
            "recovery_required",
        );
        assert_eq!(service.shared_stage().unwrap().revision, revision);
        assert!(!service
            .ssh_group_settled(&principal, "history-undo")
            .unwrap());
    }

    #[test]
    fn group_scope_rechecks_file_witness_after_preflight() {
        let fixture = Fixture::new();
        let (service, principal) = fixture.open();
        let revision = fixture.stage(&service, &principal);
        let scope = service
            .prepare_ssh_group_scope(&principal, revision, &fixture.tracks)
            .unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&fixture.tracks[1])
            .unwrap()
            .set_len(42)
            .unwrap();
        assert_eq!(scope.verify_current().unwrap_err().code, "stale_file");
    }
}
