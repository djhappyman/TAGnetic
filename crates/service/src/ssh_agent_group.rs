//! Agent staging across writer workspaces belonging to one open SSH folder.
use super::{
    open_folders::validate_prepared_folder_import,
    plans::{describe, GroupPlanInput, Identity, SealedPlan},
    staging::{filtered, AgentStageRollback, SshCheckpointState, STAGE_BUDGET},
    *,
};

use std::io;

pub struct SshAgentStageScope<'a> {
    pub service: &'a Service,
    pub paths: &'a [PathBuf],
}

pub struct SshAgentGroupRequest<'a> {
    pub client: &'a str,
    pub origin: FolderEditOrigin,
    pub root: &'a Path,
    pub tool: &'a str,
    pub args: Value,
    pub prepared_import: Option<PreparedFolderImport>,
    pub scopes: &'a [SshAgentStageScope<'a>],
}

struct Participant<'a> {
    service: &'a Service,
    root: &'a Path,
    paths: &'a [PathBuf],
    principal: Principal,
    revision: u64,
}

impl Service {
    /// The helper holds its connection-wide gate for the entire call. No
    /// media write or history mutation is authorized by this operation.
    pub fn stage_ssh_open_folder_group(
        &self,
        request: SshAgentGroupRequest<'_>,
    ) -> ServiceResult<Value> {
        let SshAgentGroupRequest {
            client,
            origin,
            root,
            tool,
            args,
            prepared_import,
            scopes,
        } = request;
        if !tool.starts_with("draft.")
            || tool == "draft.list"
            || open_folder_tool(tool) != Some(tool)
            || !args.is_object()
            || !(1..=32).contains(&scopes.len())
            || !json_accounting::fits_wire_cap(&args)?
        {
            return Err(ServiceError::invalid(
                "Choose an open-folder draft and approved SSH scopes.",
            ));
        }
        validate_prepared_folder_import(tool, &args, prepared_import.as_ref())?;
        let source =
            self.ssh_open_folder_principal(client, origin.clone(), Some(root), prepared_import)?;
        let mut peers = scopes
            .iter()
            .map(|scope| {
                let owner = scope.service.0.ssh_owner.as_ref().ok_or_else(denied)?;
                let writer_root = owner.grant.roots.first().ok_or_else(denied)?.as_path();
                let principal = scope.service.ssh_open_folder_principal(
                    client,
                    origin.clone(),
                    Some(root),
                    None,
                )?;
                scope.service.check_grant(&principal, "stage")?;
                let state = lock(&scope.service.0.state)?;
                if state.recovery_required && tool != "draft.get" {
                    return Err(ServiceError::conflict(
                        "Resolve the pending SSH recovery before staging.",
                    ));
                }
                Ok(Participant {
                    service: scope.service,
                    root: writer_root,
                    paths: scope.paths,
                    principal,
                    revision: state.manual_revision,
                })
            })
            .collect::<ServiceResult<Vec<_>>>()?;
        peers.sort_unstable_by(|left, right| {
            left.service.0.directory.cmp(&right.service.0.directory)
        });
        if peers
            .windows(2)
            .any(|pair| pair[0].service.0.directory == pair[1].service.0.directory)
        {
            return Err(ServiceError::invalid(
                "An SSH writer workspace was selected twice.",
            ));
        }
        let _mutations = peers
            .iter()
            .map(|peer| lock(&peer.service.0.mutation))
            .collect::<ServiceResult<Vec<_>>>()?;
        let draft = args.get("draft").and_then(Value::as_str);
        let mut path_owners = BTreeMap::new();
        let mut draft_peers = Vec::new();
        let mut previous = None;
        if let Some(id) = draft {
            for (index, peer) in peers.iter().enumerate() {
                let state = lock(&peer.service.0.state)?;
                need_revision(peer, &state)?;
                if let Some(sealed) = state.plans.get(id) {
                    if sealed.owner != peer.principal.id {
                        return Err(missing_handle());
                    }
                    let grant = peer
                        .service
                        .grant_in_state(&state, &peer.principal, "read")?;
                    for key in &sealed.scope {
                        permitted(grant, Path::new(key.path.as_ref()), false)?;
                        remember_owner(&mut path_owners, Path::new(key.path.as_ref()), index)?;
                    }
                    let part = projected_draft(&state, sealed);
                    previous = Some(merge_draft(previous, part)?);
                    draft_peers.push(index);
                }
            }
            if previous.is_none() {
                return Err(missing_handle());
            }
        }
        if tool == "draft.get" {
            let previous = previous.ok_or_else(missing_handle)?;
            let reply = describe_group(
                &previous,
                number(&args, "offset", 0),
                number(&args, "limit", 100).clamp(1, MAX_PAGE),
            );
            json_accounting::check_response(&reply)?;
            return Ok(reply);
        }
        if tool == "draft.discard" {
            let id = draft.ok_or_else(missing_handle)?;
            return transact(&peers, &draft_peers, id, || {
                for &index in &draft_peers {
                    let peer = &peers[index];
                    let mut state = lock(&peer.service.0.state)?;
                    need_revision(peer, &state)?;
                    state.plans.remove(id).ok_or_else(missing_handle)?;
                    Self::discard_stage_contribution_locked(&mut state, id);
                }
                Ok(json!({"discarded":id}))
            });
        }

        let paths = self.paths(&source, &args, "stage")?;
        let selected = paths.iter().map(PathBuf::as_path).collect::<BTreeSet<_>>();
        let mut assigned = BTreeSet::new();
        let mut working = None;
        for (index, peer) in peers.iter().enumerate() {
            if !peer.paths.is_empty() {
                let grant = peer.service.grant(&peer.principal, "stage")?;
                check_paths(&grant, peer.paths, false)?;
            }
            for path in peer.paths {
                if !selected.contains(path.as_path()) || !assigned.insert(path.as_path()) {
                    return Err(ServiceError::invalid(
                        "SSH workspaces do not match the selected files.",
                    ));
                }
                if path_writer(&peers, path) != Some(index) {
                    return Err(denied());
                }
                remember_owner(&mut path_owners, path, index)?;
            }
            let selected_here = peer
                .paths
                .iter()
                .map(PathBuf::as_path)
                .collect::<BTreeSet<_>>();
            let state = lock(&peer.service.0.state)?;
            need_revision(peer, &state)?;
            if let Some(plan) = &state.manual_plan {
                if plan.changes.iter().any(|change| {
                    let path = Path::new(&change.path);
                    selected.contains(path) && path_writer(&peers, path) != Some(index)
                }) {
                    return Err(ServiceError::conflict(
                        "A selected track already has changes staged in another SSH workspace. Review those changes before staging it here.",
                    ));
                }
                if selected_here.is_empty() {
                    continue;
                }
                let plan = filtered(plan, |key| {
                    selected_here.contains(Path::new(key.path.as_ref()))
                });
                working = Some(match working {
                    Some(previous) => plans::merge(previous, plan)?,
                    None => plan,
                });
            }
        }
        if assigned != selected {
            return Err(ServiceError::invalid(
                "SSH workspaces do not match the selected files.",
            ));
        }
        let prepared = self.with_folder_artwork(&source, tool, args, |args| {
            self.prepare_ssh_folder_plan(&source, tool, &args, GroupPlanInput { working, previous })
        })?;
        self.validate_plan(
            &source,
            &self.grant(&source, "stage")?,
            &prepared.plan,
            false,
        )?;
        for change in &prepared.plan.changes {
            let index = path_owners
                .get(Path::new(&change.path))
                .copied()
                .ok_or_else(denied)?;
            let moved_paths = change.rename_to.iter().chain(
                change
                    .sidecar_renames
                    .iter()
                    .flat_map(|(from, to)| [from, to]),
            );
            if moved_paths
                .into_iter()
                .any(|path| path_writer(&peers, Path::new(path)) != Some(index))
            {
                return Err(ServiceError::invalid(
                    "Choose a destination within the same approved SSH workspace.",
                ));
            }
        }
        let mut keys = vec![BTreeSet::new(); peers.len()];
        for key in prepared.scope {
            let index = path_owners
                .get(Path::new(key.path.as_ref()))
                .copied()
                .ok_or_else(denied)?;
            keys[index].insert(key);
        }
        let id = opaque("draft")?;
        let mut seals = Vec::new();
        for (index, scope) in keys.into_iter().enumerate() {
            let peer = &peers[index];
            if scope.is_empty() && peer.paths.is_empty() && !draft_peers.contains(&index) {
                continue;
            }
            let mut part = filtered(&prepared.plan, |key| scope.contains(key));
            if seals.is_empty() {
                part.locked_skipped
                    .clone_from(&prepared.plan.locked_skipped);
                part.unrendered.clone_from(&prepared.plan.unrendered);
            } else {
                part.notes.clear();
            }
            let sealed = peer.service.prepare_sealed(
                &peer.principal,
                part,
                peer.root.to_owned(),
                scope,
                id.clone(),
                true,
            )?;
            let state = lock(&peer.service.0.state)?;
            need_revision(peer, &state)?;
            peer.service.check_plan_capacity(&state, &sealed)?;
            seals.push((index, sealed));
        }
        let affected = seals.iter().map(|(index, _)| *index).collect::<Vec<_>>();
        transact(&peers, &affected, &id, || {
            let mut projected = None;
            for (index, sealed) in seals {
                let peer = &peers[index];
                sealed.verify_stage_identities()?;
                retain_reviewed_identities(peer, &sealed)?;
                let mut state = lock(&peer.service.0.state)?;
                need_revision(peer, &state)?;
                peer.service.publish_sealed_locked(
                    &mut state,
                    &peer.principal,
                    sealed,
                    prepared.parent.as_deref(),
                )?;
                let sealed = state.plans.get(&id).ok_or_else(missing_handle)?;
                projected = Some(merge_draft(projected, projected_draft(&state, sealed))?);
            }
            let mut projected = projected.ok_or_else(missing_handle)?;
            let positions = paths
                .iter()
                .enumerate()
                .map(|(index, path)| (path.as_path(), index))
                .collect::<BTreeMap<_, _>>();
            projected.plan.changes.sort_by_key(|entry| {
                positions
                    .get(Path::new(&entry.path))
                    .copied()
                    .unwrap_or(usize::MAX)
            });
            let mut reply = describe_group(&projected, 0, 100);
            reply["protected_fields"] = json!([]);
            json_accounting::check_response(&reply)?;
            Ok(reply)
        })
    }
}

fn retain_reviewed_identities(peer: &Participant<'_>, sealed: &SealedPlan) -> ServiceResult<()> {
    let owner = peer.service.0.ssh_owner.as_ref().ok_or_else(denied)?;
    let mut reviewed = lock(&owner.reviewed_files)?;
    for (path, identity) in &sealed.identities {
        if let Some(expected) = reviewed.get(path) {
            if expected != identity {
                return Err(ServiceError::new(
                    "stale_file",
                    "An SSH file changed after it was staged.",
                ));
            }
        } else {
            reviewed.insert(path.clone(), identity.clone());
        }
    }
    Ok(())
}

fn need_revision(peer: &Participant<'_>, state: &State) -> ServiceResult<()> {
    if peer.revision != state.manual_revision {
        return Err(ServiceError::conflict(
            "An SSH stage changed while the grouped draft was being prepared.",
        ));
    }
    Ok(())
}

fn path_writer(peers: &[Participant<'_>], path: &Path) -> Option<usize> {
    peers
        .iter()
        .enumerate()
        .filter(|(_, peer)| path.starts_with(peer.root))
        .max_by_key(|(_, peer)| peer.root.as_os_str().len())
        .map(|(index, _)| index)
}

fn remember_owner(
    owners: &mut BTreeMap<PathBuf, usize>,
    path: &Path,
    peer: usize,
) -> ServiceResult<()> {
    if let Some(previous) = owners.insert(path.to_owned(), peer) {
        if previous != peer {
            return Err(ServiceError::conflict(
                "A previous draft uses a different SSH writer for this track.",
            ));
        }
    }
    Ok(())
}

fn projected_draft(state: &State, sealed: &SealedPlan) -> SealedPlan {
    let mut part = sealed.clone();
    if sealed.live {
        part.plan = state
            .manual_plan
            .as_ref()
            .map(|plan| filtered(plan, |key| sealed.scope.contains(key)))
            .unwrap_or_else(|| filtered(&sealed.plan, |_| false));
        part.plan.description = sealed.plan.description.clone();
        part.plan
            .locked_skipped
            .clone_from(&sealed.plan.locked_skipped);
        part.plan.unrendered.clone_from(&sealed.plan.unrendered);
    }
    part
}

fn merge_draft(previous: Option<SealedPlan>, mut part: SealedPlan) -> ServiceResult<SealedPlan> {
    if let Some(previous) = previous {
        part.digest = combine_ssh_agent_draft_digest(&part.id, &previous.digest, &part.digest)?;
        for (path, identity) in previous.identities {
            if let Some(own) = part.identities.get(&path) {
                if *own != identity {
                    return Err(ServiceError::conflict(
                        "SSH workspaces have different file evidence for this draft.",
                    ));
                }
            } else {
                part.identities.insert(path, identity);
            }
        }
        part.scope.extend(previous.scope);
        part.plan = merge_ssh_group_plans([previous.plan, part.plan])?;
    }
    Ok(part)
}

/// Fold constituent scope digests in the same profile order as grouped reads.
pub fn combine_ssh_agent_draft_digest(id: &str, left: &str, right: &str) -> ServiceResult<String> {
    json_accounting::digest(&json!({"grouped_ssh_draft":id,"left":left,"right":right}))
}

fn describe_group(draft: &SealedPlan, offset: usize, limit: usize) -> Value {
    let mut reply = describe(draft, offset, limit);
    reply["scope_digest"] = json!(draft.digest);
    reply["live"] = json!(true);
    reply
}

struct MemoryBackup {
    stage: AgentStageRollback,
    checkpoint: SshCheckpointState,
    reviewed: BTreeMap<String, Identity>,
    draft: Option<SealedPlan>,
}

impl MemoryBackup {
    fn capture(peer: &Participant<'_>, id: &str) -> ServiceResult<Self> {
        let owner = peer.service.0.ssh_owner.as_ref().ok_or_else(denied)?;
        let checkpoint = lock(&owner.checkpoint)?.clone();
        let reviewed = lock(&owner.reviewed_files)?.clone();
        let state = lock(&peer.service.0.state)?;
        need_revision(peer, &state)?;
        Ok(Self {
            stage: AgentStageRollback::capture(&state),
            checkpoint,
            reviewed,
            draft: state.plans.get(id).cloned(),
        })
    }

    fn restore(self, service: &Service, id: &str) -> ServiceResult<()> {
        let owner = service.0.ssh_owner.as_ref().ok_or_else(denied)?;
        *lock(&owner.checkpoint)? = self.checkpoint;
        *lock(&owner.reviewed_files)? = self.reviewed;
        let mut state = lock(&service.0.state)?;
        self.stage.restore(&mut state);
        if let Some(draft) = self.draft {
            state.plans.insert(id.to_owned(), draft);
        } else {
            state.plans.remove(id);
        }
        Ok(())
    }
}

fn transact<T>(
    peers: &[Participant<'_>],
    affected: &[usize],
    id: &str,
    edit: impl FnOnce() -> ServiceResult<T>,
) -> ServiceResult<T> {
    let mut old_bytes = 0usize;
    let services = affected
        .iter()
        .map(|index| peers[*index].service)
        .collect::<Vec<_>>();
    let parent = services
        .first()
        .and_then(|service| service.0.directory.parent())
        .ok_or_else(denied)?;
    if services
        .iter()
        .any(|service| service.0.directory.parent() != Some(parent))
    {
        return Err(ServiceError::invalid(
            "Grouped staging needs workspaces from the same SSH helper.",
        ));
    }
    let nonce = opaque("stage_group")?;
    let marker = commit_path(parent, &nonce);
    private_storage::ensure_private_dir(marker.parent().ok_or_else(denied)?)?;
    #[cfg(unix)]
    fs::File::open(parent)?.sync_all()?;
    let mut backups = Vec::with_capacity(services.len());
    for (&index, service) in affected.iter().zip(&services) {
        let path = &service.0.directory;
        if read_optional(&path.join(PENDING), 1024)?.is_some() {
            return Err(ServiceError::conflict(
                "The SSH stage has a pending grouped checkpoint.",
            ));
        }
        let bytes = read_optional(&path.join("staged.json"), CHECKPOINT_BUDGET)?;
        old_bytes = old_bytes.saturating_add(bytes.as_ref().map_or(0, Vec::len));
        if old_bytes > CHECKPOINT_BUDGET {
            return Err(ServiceError::new(
                "quota",
                "Grouped staging recovery exceeds its checkpoint budget.",
            ));
        }
        backups.push((MemoryBackup::capture(&peers[index], id)?, bytes));
    }

    let mut published = false;
    let result = (|| {
        let result = edit()?;
        for (service, (_, bytes)) in services.iter().zip(&backups) {
            prepare_stage_checkpoint(&service.0.directory, &nonce, bytes.as_deref())?;
        }
        for service in &services {
            service.checkpoint_ssh_stage()?;
        }
        private_storage::write_atomic_with_publication(&marker, nonce.as_bytes(), || {
            published = true
        })?;
        Ok(result)
    })();

    if result.is_err() && !published {
        let mut needs_recovery = false;
        for (service, (backup, _)) in services.iter().zip(backups) {
            let restored = backup.restore(service, id);
            let recovered = recover_stage_checkpoint(&service.0.directory);
            needs_recovery |= restored.is_err() || recovered.is_err();
        }
        if needs_recovery {
            for service in &services {
                if let Ok(mut state) = service.0.state.lock() {
                    state.recovery_required = true;
                }
            }
            return Err(ServiceError::conflict("Grouped staging could not finish recovery. Reconnect the SSH helper before applying."));
        }
    } else if result.is_ok() {
        let mut clean = true;
        for service in &services {
            clean &= recover_stage_checkpoint(&service.0.directory).is_ok();
        }
        if clean {
            let _ = remove_private_file(&marker);
        }
    } else {
        for service in &services {
            if let Ok(mut state) = service.0.state.lock() {
                state.recovery_required = true;
            }
        }
    }
    result
}

const CHECKPOINT_BUDGET: usize = STAGE_BUDGET + 32 * 1024 * 1024;
const PENDING: &str = "mcp-group-stage.pending";
const PREVIOUS: &str = "mcp-group-stage.before";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PendingCheckpoint {
    nonce: String,
    before_digest: Option<String>,
}

fn commit_path(parent: &Path, nonce: &str) -> PathBuf {
    parent
        .join("mcp-group-stage")
        .join(format!("{nonce}.commit"))
}

fn read_optional(path: &Path, bytes: usize) -> ServiceResult<Option<Vec<u8>>> {
    match private_storage::read_bounded(path, bytes) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn remove_private_file(path: &Path) -> ServiceResult<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            private_storage::verify_private(path, false)?;
            fs::remove_file(path)?;
            #[cfg(unix)]
            fs::File::open(path.parent().ok_or_else(denied)?)?.sync_all()?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn prepare_stage_checkpoint(
    directory: &Path,
    nonce: &str,
    before: Option<&[u8]>,
) -> ServiceResult<()> {
    if read_optional(&directory.join(PENDING), 1024)?.is_some() {
        return Err(ServiceError::conflict(
            "The SSH stage has a pending grouped checkpoint.",
        ));
    }
    let before_digest = if let Some(bytes) = before {
        private_storage::write_atomic(&directory.join(PREVIOUS), bytes)?;
        Some(hash(bytes))
    } else {
        None
    };
    let pending = PendingCheckpoint {
        nonce: nonce.to_owned(),
        before_digest,
    };
    private_storage::write_atomic(&directory.join(PENDING), &serde_json::to_vec(&pending)?)?;
    Ok(())
}

/// Startup can recover each workspace independently. Every participant's old
/// checkpoint is present before any is replaced, and only one durable commit
/// marker decides the outcome for all of them.
pub(super) fn recover_stage_checkpoint(directory: &Path) -> ServiceResult<()> {
    let pending_path = directory.join(PENDING);
    let Some(bytes) = read_optional(&pending_path, 1024)? else {
        return remove_private_file(&directory.join(PREVIOUS));
    };
    let pending: PendingCheckpoint = serde_json::from_slice(&bytes)?;
    let valid = pending
        .nonce
        .strip_prefix("stage_group_")
        .is_some_and(|suffix| {
            suffix.len() == 48 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
    if !valid {
        return Err(ServiceError::new(
            "storage_error",
            "The grouped SSH stage marker is invalid.",
        ));
    }
    let marker = commit_path(directory.parent().ok_or_else(denied)?, &pending.nonce);
    let previous = directory.join(PREVIOUS);
    let checkpoint = directory.join("staged.json");
    match read_optional(&marker, 1024)? {
        Some(marker) if marker == pending.nonce.as_bytes() => {
            if read_optional(&checkpoint, CHECKPOINT_BUDGET)?.is_none() {
                return Err(ServiceError::new(
                    "storage_error",
                    "The committed SSH stage checkpoint is missing.",
                ));
            }
        }
        Some(_) => {
            return Err(ServiceError::new(
                "storage_error",
                "The grouped SSH stage commit marker is invalid.",
            ))
        }
        None => {
            if let Some(digest) = pending.before_digest {
                let bytes = read_optional(&previous, CHECKPOINT_BUDGET)?.ok_or_else(|| {
                    ServiceError::new(
                        "storage_error",
                        "The grouped SSH stage recovery copy is missing.",
                    )
                })?;
                if hash(&bytes) != digest {
                    return Err(ServiceError::new(
                        "storage_error",
                        "The grouped SSH stage recovery copy changed.",
                    ));
                }
                private_storage::write_atomic(&checkpoint, &bytes)?;
            } else {
                remove_private_file(&checkpoint)?;
            }
        }
    }
    remove_private_file(&pending_path)?;
    remove_private_file(&previous)?;
    Ok(())
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn interrupted_grouped_stage_restores_old_and_absent_checkpoints() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("private");
        let first = parent.join("first");
        let second = parent.join("second");
        private_storage::ensure_private_dir(&first).unwrap();
        private_storage::ensure_private_dir(&second).unwrap();
        let nonce = opaque("stage_group").unwrap();
        private_storage::write_atomic(&first.join("staged.json"), b"old first").unwrap();
        prepare_stage_checkpoint(&first, &nonce, Some(b"old first")).unwrap();
        prepare_stage_checkpoint(&second, &nonce, None).unwrap();

        // The worker stopped after writing the first scope.
        private_storage::write_atomic(&first.join("staged.json"), b"new first").unwrap();
        recover_stage_checkpoint(&second).unwrap();
        recover_stage_checkpoint(&first).unwrap();
        assert_eq!(
            private_storage::read_bounded(&first.join("staged.json"), 64).unwrap(),
            b"old first"
        );
        assert!(!second.join("staged.json").exists());
        assert!(!first.join(PREVIOUS).exists());
        assert!(!second.join(PENDING).exists());
    }

    #[test]
    fn committed_grouped_stage_is_retained_during_startup_cleanup() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("private");
        let first = parent.join("first");
        let second = parent.join("second");
        private_storage::ensure_private_dir(&first).unwrap();
        private_storage::ensure_private_dir(&second).unwrap();
        let nonce = opaque("stage_group").unwrap();
        prepare_stage_checkpoint(&first, &nonce, Some(b"old first")).unwrap();
        prepare_stage_checkpoint(&second, &nonce, None).unwrap();
        private_storage::write_atomic(&first.join("staged.json"), b"new first").unwrap();
        private_storage::write_atomic(&second.join("staged.json"), b"new second").unwrap();
        let marker = commit_path(&parent, &nonce);
        private_storage::ensure_private_dir(marker.parent().unwrap()).unwrap();
        private_storage::write_atomic(&marker, nonce.as_bytes()).unwrap();

        recover_stage_checkpoint(&first).unwrap();
        recover_stage_checkpoint(&second).unwrap();
        for (scope, data) in [
            (first, b"new first".as_slice()),
            (second, b"new second".as_slice()),
        ] {
            assert_eq!(
                private_storage::read_bounded(&scope.join("staged.json"), 64).unwrap(),
                data
            );
            assert!(!scope.join(PENDING).exists());
            assert!(!scope.join(PREVIOUS).exists());
        }
    }

    #[test]
    fn missing_rollback_copy_preserves_recovery_evidence_and_refuses_to_open() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("private");
        private_storage::ensure_private_dir(&directory).unwrap();
        let nonce = opaque("stage_group").unwrap();
        prepare_stage_checkpoint(&directory, &nonce, Some(b"old stage")).unwrap();
        private_storage::write_atomic(&directory.join("staged.json"), b"new stage").unwrap();
        remove_private_file(&directory.join(PREVIOUS)).unwrap();

        let error = recover_stage_checkpoint(&directory).unwrap_err();
        assert_eq!(error.code, "storage_error");
        assert!(directory.join(PENDING).is_file());
        assert_eq!(
            private_storage::read_bounded(&directory.join("staged.json"), 64).unwrap(),
            b"new stage"
        );
    }
}
