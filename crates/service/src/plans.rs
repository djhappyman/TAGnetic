use super::*;
use std::collections::HashSet;
use tagrex_commands::{ActionGroupDto, ImportSelectionDto, TagEditDto, TransformRuleDto};

#[cfg(windows)]
mod windows_identity;

/// Native progress counts preflight/write/transfer steps. The service exposes
/// completed media files instead, and keeps UI notifications bounded independently
/// of cancellation/authorization checks and the current operation counter.
struct FileProgress<'a> {
    expected: HashMap<&'a Path, (tagrex_core::plan::ApplyStep, bool)>,
    processed: usize,
    total: usize,
    last_emitted: Option<std::time::Duration>,
}
struct FileProgressUpdate {
    processed: usize,
    total: usize,
    changed: bool,
    emit: bool,
}
impl<'a> FileProgress<'a> {
    fn new(plan: &'a PlanDto) -> Self {
        use tagrex_core::plan::ApplyStep;
        let expected = plan
            .changes
            .iter()
            .map(|change| {
                let transfer = change
                    .rename_to
                    .as_deref()
                    .is_some_and(|target| target != change.path);
                let metadata = !change.tag_changes.is_empty()
                    || change.cover_change.is_some()
                    || !change.block_changes.is_empty();
                // Copies receive their tags after the transfer; a move receives its
                // tags before it. Each media path therefore has one final signal.
                let step = if transfer && !(change.copy && metadata) {
                    ApplyStep::Transfer
                } else {
                    ApplyStep::Tags
                };
                (Path::new(&change.path), (step, false))
            })
            .collect();
        Self {
            expected,
            processed: 0,
            total: plan.changes.len(),
            last_emitted: None,
        }
    }
    fn observe(
        &mut self,
        progress: &tagrex_core::plan::ApplyProgress,
        now: std::time::Duration,
    ) -> FileProgressUpdate {
        let previous = self.processed;
        if let Some(step) = progress.completed {
            if let Some((expected, completed)) = self.expected.get_mut(progress.path.as_path()) {
                if *expected == step && !*completed {
                    *completed = true;
                    self.processed += 1;
                }
            }
        }
        let changed = self.processed != previous;
        let first_confirmed = previous == 0 && self.processed > 0;
        let last_confirmed = changed && self.processed == self.total;
        let elapsed = self
            .last_emitted
            .is_none_or(|last| now.saturating_sub(last) >= std::time::Duration::from_millis(50));
        let emit = first_confirmed || last_confirmed || elapsed;
        if emit {
            self.last_emitted = Some(now);
        }
        FileProgressUpdate {
            processed: self.processed,
            total: self.total,
            changed,
            emit,
        }
    }
}

#[derive(Clone)]
pub(super) struct SealedPlan {
    pub owner: String,
    pub id: String,
    pub digest: String,
    pub plan: PlanDto,
    pub(super) identities: BTreeMap<String, Identity>,
    created_at: u64,
    size_bytes: usize,
    library_root: PathBuf,
    pub(super) live: bool,
    pub(super) scope: BTreeSet<super::staging::StageKey>,
}
impl SealedPlan {
    pub(super) fn verify_stage_identities(&self) -> ServiceResult<()> {
        for (path, expected) in &self.identities {
            if Identity::read(Path::new(path))? != *expected {
                return Err(ServiceError::new(
                    "stale_file",
                    "An SSH file changed while the grouped draft was being prepared.",
                ));
            }
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Identity {
    canonical: PathBuf,
    size: u64,
    modified_nanos: u128,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(windows)]
    file_id: windows_identity::WindowsIdentity,
}
impl Identity {
    pub(super) fn read(path: &Path) -> ServiceResult<Self> {
        let canonical = fs::canonicalize(path)?;
        let file = fs::File::open(&canonical)?;
        Ok(Self::from_file(canonical, &file)?)
    }

    pub(super) fn from_file(canonical: PathBuf, file: &fs::File) -> std::io::Result<Self> {
        let metadata = file.metadata()?;
        #[cfg(windows)]
        let file_id = windows_identity::from_file(file)?;
        Ok(Self {
            canonical,
            size: metadata.len(),
            modified_nanos: metadata
                .modified()?
                .duration_since(UNIX_EPOCH)
                .map(|t| t.as_nanos())
                .unwrap_or(0),
            #[cfg(unix)]
            device: {
                use std::os::unix::fs::MetadataExt;
                metadata.dev()
            },
            #[cfg(unix)]
            inode: {
                use std::os::unix::fs::MetadataExt;
                metadata.ino()
            },
            #[cfg(unix)]
            changed: {
                use std::os::unix::fs::MetadataExt;
                (metadata.ctime(), metadata.ctime_nsec())
            },
            #[cfg(windows)]
            file_id,
        })
    }

    pub(super) fn matches_open_file(&self, file: &fs::File) -> std::io::Result<bool> {
        Ok(Self::from_file(self.canonical.clone(), file)? == *self)
    }
}
/// Stable approved directory evidence for recovery across worker restarts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct SshRootIdentity {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    created: Option<SystemTime>,
    #[cfg(windows)]
    file_id: windows_identity::WindowsIdentity,
}

impl SshRootIdentity {
    pub(super) fn read(root: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            };
            fs::OpenOptions::new()
                .read(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(root)?
        };
        #[cfg(unix)]
        let file = File::open(root)?;
        Self::from_file(&file)
    }

    pub(super) fn from_file(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(io::Error::other(
                "The approved SSH library is not a directory",
            ));
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
            created: metadata.created().ok(),
            #[cfg(windows)]
            file_id: windows_identity::from_file(file)?,
        })
    }

    pub(super) fn same_volume(&self, other: &Identity) -> bool {
        #[cfg(unix)]
        {
            self.device == other.device
        }
        #[cfg(windows)]
        {
            self.file_id.volume() == other.file_id.volume()
        }
    }
}

#[derive(Default)]
struct PlanIntent {
    tags: HashMap<String, BTreeSet<String>>,
    all_tags: BTreeSet<String>,
    artwork: BTreeSet<String>,
    renames: BTreeSet<String>,
    blocks: HashMap<String, BTreeSet<String>>,
}
impl PlanIntent {
    fn tag(&mut self, path: &str, field: &str) {
        self.tags
            .entry(path.into())
            .or_default()
            .insert(tagrex_core::model::TagField::from_storage_key(field).to_storage_key());
    }
    fn clear_previous(&self, plan: &mut PlanDto) {
        for change in &mut plan.changes {
            if self.all_tags.contains(&change.path) {
                change.tag_changes.clear();
            } else if let Some(fields) = self.tags.get(&change.path) {
                change
                    .tag_changes
                    .retain(|field| !fields.contains(&field.field));
            }
            if self.artwork.contains(&change.path) {
                change.cover_change = None;
            }
            if self.renames.contains(&change.path) {
                change.rename_to = None;
                change.copy = false;
                change.rename_root = None;
                change.creates_folder = false;
                change.sidecar_renames.clear();
                change.folder_extras.clear();
            }
            if let Some(kinds) = self.blocks.get(&change.path) {
                change
                    .block_changes
                    .retain(|block| !kinds.contains(&block.kind));
            }
        }
    }
}
fn release_disc(track: &tagrex_commands::ReleaseTrackDto) -> Option<u32> {
    track.disc.filter(|disc| *disc > 0).or_else(|| {
        let (prefix, suffix) = track.position.trim().split_once(['.', '-'])?;
        if prefix.is_empty() || suffix.is_empty() || !suffix.as_bytes()[0].is_ascii_digit() {
            return None;
        }
        prefix.parse::<u32>().ok().filter(|disc| *disc > 0)
    })
}
fn release_track_totals(release: &ReleaseDto, indices: &[usize]) -> Vec<Option<usize>> {
    let single = release.disc_total.is_none_or(|discs| discs <= 1)
        && release
            .tracks
            .iter()
            .all(|track| release_disc(track).is_none());
    let disc =
        |track: &tagrex_commands::ReleaseTrackDto| release_disc(track).or(single.then_some(1));
    let mut counts = HashMap::new();
    for track in &release.tracks {
        if let Some(disc) = disc(track) {
            *counts.entry(disc).or_insert(0usize) += 1;
        }
    }
    indices
        .iter()
        .map(|index| {
            release
                .tracks
                .get(*index)
                .and_then(&disc)
                .and_then(|disc| counts.get(&disc).copied())
        })
        .collect()
}

fn project_release_import(
    receipt: &ReleaseReceipt,
    track_indices: Option<&[usize]>,
    files: usize,
) -> ServiceResult<PreparedFolderImport> {
    let release = &receipt.release;
    let default_indices;
    let indices = if let Some(indices) = track_indices {
        if indices.len() != files {
            return Err(ServiceError::invalid(
                "Provide one release-track index per selected file, in selection order",
            ));
        }
        indices
    } else {
        if files > release.tracks.len() {
            return Err(ServiceError::invalid(
                "Release track index outside fetched release",
            ));
        }
        default_indices = (0..files).collect::<Vec<_>>();
        &default_indices
    };
    let tracks = indices
        .iter()
        .map(|index| {
            let t = release.tracks.get(*index).ok_or_else(|| {
                ServiceError::invalid("Release track index outside fetched release")
            })?;
            Ok(tagrex_commands::ImportTrackDto {
                position: t.position.clone(),
                disc: t.disc,
                artist: t.artist.clone().unwrap_or_else(|| release.artist.clone()),
                title: t.title.clone(),
                duration_secs: t.duration_secs,
                isrc: t.isrc.clone(),
                bpm: t.bpm,
                key: t.key.clone(),
            })
        })
        .collect::<ServiceResult<Vec<_>>>()?;
    let label = release.labels.first();
    let selection = ImportSelectionDto {
        album: Some(release.title.clone()),
        album_artist: Some(release.artist.clone()),
        year: release.year.map(|year| year.to_string()),
        genre: Some(if release.styles.is_empty() {
            release.genres.join("; ")
        } else {
            release.styles.join("; ")
        }),
        tracks,
        release_id: Some(release.id.clone()),
        source: Some(receipt.source.clone()),
        label: label.map(|label| label.name.clone()),
        catalog_number: label.and_then(|label| label.catalog_number.clone()),
        country: release.country.clone(),
        track_total: None,
        url: release.url.clone(),
        media_type: release.format.clone(),
        disc_total: release.disc_total.map(|total| total.to_string()),
    };
    Ok(PreparedFolderImport {
        selection,
        track_totals: release_track_totals(release, indices),
        skip_fields: BTreeSet::new(),
    })
}

pub(super) fn check_locked_fields(app: &App, plan: &PlanDto) -> ServiceResult<()> {
    let locked = app.locked_fields().into_iter().collect::<BTreeSet<_>>();
    if plan.changes.iter().any(|change| {
        change
            .tag_changes
            .iter()
            .any(|field| locked.contains(&field.field))
            || change.block_changes.iter().any(|block| {
                block
                    .old
                    .iter()
                    .chain(&block.new)
                    .any(|content| content.tags.keys().any(|field| locked.contains(field)))
            })
    }) {
        return Err(ServiceError::new("field_locked","A field touched by this prepared plan is now locked; prepare it again respecting the current locks"));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum PlanMode {
    Stage,
    Detached,
    Quick,
}

pub(super) struct GroupPlanInput {
    pub(super) working: Option<PlanDto>,
    pub(super) previous: Option<SealedPlan>,
}

pub(super) struct PreparedDraft {
    pub(super) plan: PlanDto,
    pub(super) library_root: PathBuf,
    pub(super) scope: BTreeSet<super::staging::StageKey>,
    pub(super) parent: Option<String>,
}

/// A server-built folder artwork proposal. Hold each workspace's review
/// while the helper prepares every other workspace in the same selection.
pub struct SshFolderCoverReview<'a> {
    service: &'a Service,
    plan: PlanDto,
    revision: u64,
    touches: Vec<StageFieldRef>,
    _mutation: MutexGuard<'a, ()>,
}

impl SshFolderCoverReview<'_> {
    pub fn stage(self) -> ServiceResult<Value> {
        let matched = self.plan.changes.len();
        let result = self.service.publish_manual_plan_with_intents(
            Some(self.plan),
            self.revision,
            self.touches,
        )?;
        if !result.accepted {
            return Err(ServiceError::conflict(
                "The stage changed. Choose the folder artwork again.",
            ));
        }
        self.service.checkpoint_ssh_stage()?;
        Ok(json!({"matched": matched}))
    }
}

impl Service {
    pub fn drafts(&self) -> ServiceResult<Value> {
        let state = lock(&self.0.state)?;
        Ok(
            json!({"drafts":state.plans.values().map(|p|json!({"id":p.id,"principal_id":p.owner,"description":p.plan.description,"files":p.plan.changes.len(),"digest":p.digest,"created_at":p.created_at})).collect::<Vec<_>>()}),
        )
    }
    pub fn cancel_operation(&self, id: &str) -> ServiceResult<Value> {
        let operation = lock(&self.0.state)?
            .operations
            .get(id)
            .cloned()
            .ok_or_else(missing_handle)?;
        operation.cancel.store(true, Ordering::Release);
        Ok(json!({"operation":id,"cancel_requested":true}))
    }
    pub(super) fn plan_call(
        &self,
        principal: &Principal,
        tool: &str,
        args: &Value,
    ) -> ServiceResult<Value> {
        match tool {
            "draft.get" => {
                let state = lock(&self.0.state)?;
                let plan = state
                    .plans
                    .get(required(args, "draft")?)
                    .filter(|p| p.owner == principal.id)
                    .ok_or_else(missing_handle)?;
                Ok(describe_live(
                    &state,
                    plan,
                    number(args, "offset", 0),
                    number(args, "limit", 100).clamp(1, MAX_PAGE),
                ))
            }
            "draft.discard" => {
                let mut state = lock(&self.0.state)?;
                let id = required(args, "draft")?;
                if !state.plans.get(id).is_some_and(|p| p.owner == principal.id) {
                    return Err(missing_handle());
                }
                state.plans.remove(id);
                drop(state);
                self.discard_stage_contribution(id)?;
                Ok(json!({"discarded":id}))
            }
            "plan.commit" => self.commit(principal, args, None, false),
            "files.write" => {
                self.grant(principal, "write")?;
                let mut intent = args.clone();
                intent
                    .as_object_mut()
                    .ok_or_else(|| ServiceError::invalid("Arguments must be an object"))?
                    .remove("idempotency_key");
                // A retry of the same direct intent is resolved before creating a
                // new snapshot/plan (which would otherwise change its digest).
                let key = required(args, "idempotency_key")?;
                let intent_digest = super::json_accounting::digest(&intent)?;
                if let Some(existing) = self.find_operation(principal, key, &intent_digest)? {
                    return Ok(existing);
                }
                let mut created =
                    self.create_plan(principal, "draft.create", args, PlanMode::Detached)?;
                created["idempotency_key"] = json!(key);
                self.commit(principal, &created, Some(&intent_digest), false)
            }
            "operations.status" => {
                let operations: Vec<_> =
                    lock(&self.0.state)?.operations.values().cloned().collect();
                let id = args.get("operation").and_then(Value::as_str);
                let mut records = Vec::new();
                for operation in operations {
                    let record = lock(&operation.record)?;
                    if record.owner == principal.id && id.is_none_or(|id| record.id == id) {
                        records.push(record.clone());
                    }
                }
                if id.is_some() && records.is_empty() {
                    return Err(missing_handle());
                }
                Ok(json!({"operations":records}))
            }
            "operations.cancel" => {
                let id = required(args, "operation")?;
                let operation = lock(&self.0.state)?
                    .operations
                    .get(id)
                    .cloned()
                    .ok_or_else(missing_handle)?;
                if lock(&operation.record)?.owner != principal.id {
                    return Err(missing_handle());
                }
                self.cancel_operation(id)
            }
            "history.list" => {
                self.grant(principal, "history")?;
                let app = lock(&self.0.app)?;
                let app = app.as_ref().ok_or_else(no_library)?;
                let state = lock(&self.0.state)?;
                let own_batches: BTreeSet<i64> = state
                    .operations
                    .values()
                    .filter_map(|o| {
                        let r = o.record.lock().ok()?;
                        (r.owner == principal.id)
                            .then(|| r.result.as_ref()?.get("batch")?.get("id")?.as_i64())
                            .flatten()
                    })
                    .collect();
                Ok(
                    json!({"batches":app.history()?.into_iter().filter(|b|own_batches.contains(&b.id)).collect::<Vec<_>>(),"redo_count":app.redo_count(),"redo_revision":app.redo_revision(),"redo_token":app.redo_token(),"redo_session_only":true}),
                )
            }
            "history.undo" | "history.redo" => self.history_mutation(principal, tool, args),
            _ => self.create_plan(principal, tool, args, PlanMode::Stage),
        }
    }
    /// Use the desktop release matching engines against the approved SSH
    /// selection. Provider credentials and provider HTTP remain on the client.
    pub fn match_ssh_release(
        &self,
        principal: &Principal,
        args: &Value,
        suggest_order: bool,
    ) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let paths = self.paths(principal, args, "read")?;
        let tracks = serde_json::from_value::<Vec<tagrex_commands::ImportTrackDto>>(
            args.get("tracks")
                .cloned()
                .ok_or_else(|| ServiceError::invalid("Release tracks are required"))?,
        )?;
        let state = lock(&self.0.app)?;
        let app = state.as_ref().ok_or_else(no_library)?;
        app.read_track_rows(&paths)?;
        if suggest_order {
            let release = serde_json::from_value::<Vec<tagrex_commands::ImportTrackDto>>(
                args.get("release_tracks")
                    .cloned()
                    .ok_or_else(|| ServiceError::invalid("Full track list is required"))?,
            )?;
            Ok(serde_json::to_value(
                app.check_import_order(&paths, &tracks, &release)?,
            )?)
        } else {
            Ok(serde_json::to_value(app.auto_align(&paths, &tracks)?)?)
        }
    }

    pub fn preview_ssh_tool(
        &self,
        principal: &Principal,
        tool: &str,
        args: &Value,
    ) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let command = args.get("command").and_then(Value::as_str).unwrap_or("");
        let scoped_args = if command == "preview_transform_over_plan" {
            let plan: PlanDto = serde_json::from_value(args["plan"].clone())?;
            self.validate_plan(principal, &self.grant(principal, "read")?, &plan, false)?;
            json!({"paths":plan.changes.iter().map(|change| &change.path).collect::<Vec<_>>()})
        } else if command == "probe_tags_from_name" {
            json!({"paths":[args["path"]]})
        } else {
            args.clone()
        };
        // Editing a custom column validates its mask before any rows are
        // requested. All file-bearing invocations retain normal membership checks.
        let paths = if tool == "desktop.preview_mask"
            && matches!(command, "render_column" | "render_columns")
            && scoped_args["paths"].as_array().is_some_and(Vec::is_empty)
        {
            self.check_grant(principal, "read")?;
            Vec::new()
        } else {
            self.paths(principal, &scoped_args, "read")?
        };
        let working = self.manual_plan()?;
        let guard = lock(&self.0.app)?;
        let app = guard.as_ref().ok_or_else(no_library)?;
        app.read_track_rows(&paths)?;
        let field = |key: &str| {
            args.get(key)
                .cloned()
                .ok_or_else(|| ServiceError::invalid(format!("{key} is required")))
        };
        match tool {
            "desktop.preview_numbers" => {
                let groups = serde_json::from_value::<Vec<String>>(field("groups")?)?;
                let options = serde_json::from_value(field("options")?)?;
                Ok(serde_json::to_value(
                    app.preview_numbering_dialog_with_cancel(
                        &paths,
                        &groups,
                        &options,
                        working.as_ref(),
                        || false,
                    )?,
                )?)
            }
            "desktop.preview_fields" => {
                let operations = serde_json::from_value::<Vec<tagrex_commands::FieldOperation>>(
                    field("operations")?,
                )?;
                let mut plan =
                    app.preview_field_operations(&paths, &operations, working.as_ref())?;
                if flag(args, "fresh_warnings") {
                    let inherited = working.as_ref().map_or(0, |base| base.unrendered.len());
                    plan.unrendered
                        .drain(..inherited.min(plan.unrendered.len()));
                }
                Ok(serde_json::to_value(plan)?)
            }
            "desktop.preview_mask" => {
                let mask = || required(args, "mask");
                let text = || required(args, "text");
                let output = match command {
                    "render_column" => serde_json::to_value(
                        app.render_column(required(args, "pattern")?, &paths)?,
                    )?,
                    "render_columns" => {
                        let patterns = serde_json::from_value::<Vec<String>>(field("patterns")?)?;
                        serde_json::to_value(app.render_columns(&patterns, &paths)?)?
                    }
                    "probe_tags_from_name" => {
                        serde_json::to_value(app.probe_tags_from_name(mask()?, &paths[0])?)?
                    }
                    "probe_tags_from_names" => {
                        serde_json::to_value(app.probe_tags_from_names(mask()?, &paths)?)?
                    }
                    "probe_text_lines" => {
                        serde_json::to_value(app.probe_text_lines(mask()?, text()?, &paths)?)?
                    }
                    "preview_tags_from_name" => {
                        serde_json::to_value(app.preview_tags_from_name(mask()?, &paths)?)?
                    }
                    "preview_tags_from_text" => serde_json::to_value(app.preview_tags_from_text(
                        mask()?,
                        text()?,
                        &paths,
                    )?)?,
                    "preview_rename" => serde_json::to_value(app.preview_rename(mask()?, &paths)?)?,
                    "preview_move" => {
                        let target = args
                            .get("destination")
                            .and_then(Value::as_str)
                            .map(Path::new);
                        if let Some(target) = target {
                            permitted(&self.grant(principal, "read")?, target, false)?;
                        }
                        serde_json::to_value(app.preview_move(
                            mask()?,
                            &paths,
                            target,
                            flag(args, "copy"),
                            flag(args, "pruneEmptyDirs"),
                        )?)?
                    }
                    "tag_block_targets" => serde_json::to_value(app.tag_block_targets(&paths)?)?,
                    "preview_remove_tag_block"
                    | "preview_convert_tag_block"
                    | "preview_fix_encoding" => {
                        let plan = match command {
                            "preview_remove_tag_block" => {
                                app.preview_remove_tag_block(&paths, required(args, "kind")?)?
                            }
                            "preview_convert_tag_block" => app.preview_convert_tag_block(
                                &paths,
                                required(args, "from")?,
                                required(args, "to")?,
                                args.get("revision").and_then(Value::as_str),
                            )?,
                            _ => app.preview_fix_encoding(&paths)?,
                        };
                        let mut value = serde_json::to_value(&plan)?;
                        value["ssh_review"] = Value::String(super::json_accounting::digest(&plan)?);
                        value
                    }
                    "preview_transform_over_plan" => {
                        let plan: PlanDto = serde_json::from_value(field("plan")?)?;
                        let groups =
                            serde_json::from_value::<Vec<ActionGroupDto>>(field("groups")?)?;
                        serde_json::to_value(app.preview_transform_over_plan(&plan, &groups)?)?
                    }
                    _ => return Err(ServiceError::invalid("Unknown mask command")),
                };
                Ok(output)
            }
            _ => Err(ServiceError::invalid("Unknown desktop preview")),
        }
    }

    pub fn ssh_artwork_optimiser(
        &self,
        principal: &Principal,
        action: &str,
        args: &Value,
        progress: impl Fn(tagrex_commands::artwork_optimiser::Progress),
        cancelled: impl Fn() -> bool,
    ) -> ServiceResult<Value> {
        use tagrex_commands::artwork_optimiser::{self as optimiser, Settings, Target};
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let grant = self.grant(principal, "stage")?;
        let targets: Vec<Target> = match action {
            "thumbnail" => vec![serde_json::from_value(args["target"].clone())?],
            "prepare" => serde_json::from_value(args["targets"].clone())?,
            "scan" => Vec::new(),
            _ => return Err(ServiceError::invalid("Unknown artwork operation")),
        };
        let paths = if action == "scan" {
            self.paths(principal, args, "read")?
        } else {
            let paths = targets
                .iter()
                .map(|target| target.path.clone())
                .collect::<Vec<_>>();
            check_paths(&grant, &paths, false)?;
            paths
        };
        let policy = lock(&self.0.app)?
            .as_ref()
            .ok_or_else(no_library)?
            .artwork_optimiser_policy(&paths)?;
        match action {
            "scan" => Ok(serde_json::to_value(optimiser::scan(
                policy, &paths, progress, cancelled,
            )?)?),
            "thumbnail" => Ok(json!(optimiser::thumbnail(policy, &targets[0], cancelled)?)),
            _ => {
                let revision = lock(&self.0.state)?.manual_revision;
                let settings: Settings = serde_json::from_value(args["settings"].clone())?;
                settings.validate()?;
                let prepared =
                    optimiser::prepare(policy, &targets, settings, progress, &cancelled)?;
                if cancelled() {
                    return Err(ServiceError::new(
                        "cancelled",
                        "Artwork optimisation was cancelled.",
                    ));
                }
                let prepared = lock(&self.0.app)?
                    .as_ref()
                    .ok_or_else(no_library)?
                    .preview_optimised_artwork(&paths, prepared)?;
                let plan = prepared.plan();
                let scope = super::staging::atoms(plan)?.into_keys().collect();
                let sealed = self.seal(
                    principal,
                    plan.clone(),
                    grant.roots[0].clone(),
                    scope,
                    None,
                    false,
                )?;
                let mut value = serde_json::to_value(&prepared)?;
                value["plan"]["sshArtworkReview"] =
                    json!({"draft":sealed["draft"],"revision":revision});
                Ok(value)
            }
        }
    }

    pub fn stage_ssh_optimised_artwork(
        &self,
        principal: &Principal,
        args: &Value,
    ) -> ServiceResult<()> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let grant = self.grant(principal, "stage")?;
        let revision = args["revision"]
            .as_u64()
            .ok_or_else(|| ServiceError::invalid("A reviewed stage revision is required"))?;
        let id = required(args, "draft")?;
        let paths: BTreeSet<String> = serde_json::from_value(args["paths"].clone())?;
        let _mutation = lock(&self.0.mutation)?;
        let plan = {
            let state = lock(&self.0.state)?;
            if state.manual_revision != revision {
                return Err(ServiceError::conflict(
                    "The stage changed. Reopen the artwork optimiser.",
                ));
            }
            state
                .plans
                .get(id)
                .filter(|plan| plan.owner == principal.id && !plan.live)
                .cloned()
                .ok_or_else(missing_handle)?
        };
        let plan = super::staging::filtered(&plan.plan, |key| {
            paths.contains(key.path.as_ref()) && key.field == "artwork"
        });
        self.validate_plan(principal, &grant, &plan, false)?;
        if plan.changes.len() != paths.len() {
            return Err(ServiceError::invalid(
                "The review contains a different selection",
            ));
        }
        // Rechecking each old image is done by the native metadata transaction
        // as well. Here we also protect the artwork since the review was built.
        let state = lock(&self.0.state)?;
        let approved = state.plans.get(id).ok_or_else(missing_handle)?;
        for path in &paths {
            if approved.identities.get(path) != Some(&Identity::read(Path::new(path))?) {
                return Err(ServiceError::new(
                    "stale_file",
                    "The artwork changed after it was reviewed.",
                ));
            }
        }
        drop(state);
        let touches = paths
            .into_iter()
            .map(|path| StageFieldRef {
                path,
                field: "artwork".into(),
            })
            .collect();
        let result = self.publish_manual_plan_with_intents(Some(plan), revision, touches)?;
        if !result.accepted {
            return Err(ServiceError::conflict(
                "The stage changed. Reopen the artwork optimiser.",
            ));
        }
        lock(&self.0.state)?.plans.remove(id);
        self.checkpoint_ssh_stage()?;
        Ok(())
    }

    /// Resolve a desktop-owned provider receipt for a scoped SSH import. The
    /// helper receives only the projected metadata, never the provider handle.
    pub fn prepare_open_folder_import(
        &self,
        principal_id: &str,
        release: &str,
        track_indices: Option<&[usize]>,
        files: usize,
    ) -> ServiceResult<PreparedFolderImport> {
        self.open_folder_author(principal_id)?;
        if files == 0 || files > Grant::default().max_files {
            return Err(ServiceError::invalid(
                "Choose a nonempty selection within this folder's file budget.",
            ));
        }
        let mut prepared =
            self.owned_release_import(release, principal_id, None, track_indices, files)?;
        prepared.skip_fields = self.import_skip_fields()?;
        if json_accounting::size(&prepared)? > MAX_ARGUMENT_BYTES {
            return Err(ServiceError::invalid(
                "The release import exceeds the SSH request budget. Use a smaller selection.",
            ));
        }
        Ok(prepared)
    }

    fn owned_release_import(
        &self,
        release: &str,
        owner: &str,
        paired_owner: Option<&str>,
        track_indices: Option<&[usize]>,
        files: usize,
    ) -> ServiceResult<PreparedFolderImport> {
        let state = lock(&self.0.state)?;
        let receipt = state
            .releases
            .get(release)
            .filter(|receipt| {
                receipt.owner == owner || paired_owner == Some(receipt.owner.as_str())
            })
            .ok_or_else(missing_handle)?;
        project_release_import(receipt, track_indices, files)
    }

    fn import_skip_fields(&self) -> ServiceResult<BTreeSet<String>> {
        let backend = lock(&self.0.settings)?.clone();
        let Some(settings) = backend else {
            return Ok(BTreeSet::new());
        };
        let value = settings.read()?;
        Ok(value
            .get("import_skip_fields")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()?
            .unwrap_or_default())
    }

    fn create_plan(
        &self,
        principal: &Principal,
        tool: &str,
        args: &Value,
        mode: PlanMode,
    ) -> ServiceResult<Value> {
        let prepared = self.prepare_plan(principal, tool, args, mode, None)?;
        self.seal(
            principal,
            prepared.plan,
            prepared.library_root,
            prepared.scope,
            prepared.parent.as_deref(),
            matches!(mode, PlanMode::Stage),
        )
    }

    pub(super) fn prepare_ssh_folder_plan(
        &self,
        principal: &Principal,
        tool: &str,
        args: &Value,
        input: GroupPlanInput,
    ) -> ServiceResult<PreparedDraft> {
        self.prepare_plan(principal, tool, args, PlanMode::Stage, Some(input))
    }

    fn prepare_plan(
        &self,
        principal: &Principal,
        tool: &str,
        args: &Value,
        mode: PlanMode,
        group: Option<GroupPlanInput>,
    ) -> ServiceResult<PreparedDraft> {
        let grant = self.grant(principal, "stage")?;
        let paths = self.paths(principal, args, "stage")?;
        let (previous, working_override) = if let Some(group) = group {
            (group.previous, Some(group.working))
        } else if let Some(id) = args.get("draft").and_then(Value::as_str) {
            let mut previous = lock(&self.0.state)?
                .plans
                .get(id)
                .filter(|p| p.owner == principal.id)
                .cloned()
                .ok_or_else(missing_handle)?;
            if previous.live {
                previous.plan = self
                    .live_projection(&previous.scope)?
                    .unwrap_or_else(|| super::staging::filtered(&previous.plan, |_| false));
            }
            (Some(previous), None)
        } else {
            (None, None)
        };
        let prepared_import = principal
            .folder
            .as_ref()
            .and_then(|folder| folder.prepared_import.as_ref());
        let mut import_skip = if tool == "draft.import" {
            self.import_skip_fields()?
        } else {
            BTreeSet::new()
        };
        if let Some(prepared) = prepared_import {
            import_skip.extend(prepared.skip_fields.iter().cloned());
        }
        let ssh_import = tool == "draft.import" && principal.id == SSH_OWNER_ID;
        if ssh_import {
            if let Some(skip) = args.get("skip_fields") {
                import_skip.extend(serde_json::from_value::<Vec<String>>(skip.clone())?);
            }
        }
        let mut intent = PlanIntent::default();
        let app_guard = lock(&self.0.app)?;
        let app = app_guard.as_ref().ok_or_else(no_library)?;
        // Membership validation is explicit even for legacy preview producers
        // which predate file-set sessions and read a supplied path directly.
        let rows = app.read_track_rows(&paths)?;
        let import_cover_mode = app.import_cover_mode();
        let saved_covers = if ssh_import
            && args.get("asset").is_some()
            && import_cover_mode == tagrex_commands::ImportCover::IfMissing
        {
            rows.into_iter()
                .filter(|row| row.has_cover)
                .map(|row| row.path)
                .collect::<BTreeSet<_>>()
        } else {
            BTreeSet::new()
        };
        let working = if let Some(working) = working_override {
            working
        } else if matches!(mode, PlanMode::Quick) {
            None
        } else {
            let selected = paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect::<BTreeSet<_>>();
            let state = lock(&self.0.state)?;
            state.manual_plan.as_ref().map(|plan| {
                super::staging::filtered(plan, |key| selected.contains(key.path.as_ref()))
            })
        };
        let empty_working = app.preview_tag_edits(&[])?;
        let plan = match tool {
            "draft.create" => {
                let mut edits: Vec<TagEditDto> = args
                    .get("edits")
                    .map(|v| serde_json::from_value(v.clone()))
                    .transpose()?
                    .unwrap_or_default();
                if let Some(values) = args.get("values").and_then(Value::as_object) {
                    for path in &paths {
                        for (field, value) in values {
                            edits.push(TagEditDto {
                                path: path.to_string_lossy().into_owned(),
                                field: field.clone(),
                                value: if value.is_null() {
                                    None
                                } else {
                                    Some(
                                        value
                                            .as_str()
                                            .ok_or_else(|| {
                                                ServiceError::invalid(
                                                    "Tag values must be strings or null",
                                                )
                                            })?
                                            .into(),
                                    )
                                },
                            });
                        }
                    }
                }
                let scope: BTreeSet<_> = paths
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                if edits.iter().any(|e| !scope.contains(&e.path)) {
                    return Err(ServiceError::invalid(
                        "Every edit must be in the explicit selection",
                    ));
                }
                for edit in &edits {
                    intent.tag(&edit.path, &edit.field);
                }
                app.preview_tag_edits(&edits)?
            }
            "draft.transform" => {
                let groups: Vec<ActionGroupDto> = if let Some(groups) = args.get("groups") {
                    serde_json::from_value(groups.clone())?
                } else {
                    let rules: Vec<TransformRuleDto> =
                        serde_json::from_value(args.get("rules").cloned().ok_or_else(|| {
                            ServiceError::invalid("rules or groups is required")
                        })?)?;
                    vec![ActionGroupDto {
                        name: "Agent transformations".into(),
                        scope: args
                            .get("scope")
                            .and_then(Value::as_str)
                            .unwrap_or("tags")
                            .into(),
                        rules,
                        note: String::new(),
                    }]
                };
                let mut plan = if tagrex_commands::has_field_rules(&groups) {
                    app.preview_field_groups(
                        &paths,
                        &groups,
                        previous.as_ref().map(|p| &p.plan).or(working.as_ref()),
                    )?
                } else if let Some(previous) = &previous {
                    app.preview_transform_over_plan(&previous.plan, &groups)?
                } else {
                    let saved = app.preview_transform_groups(&paths, &groups)?;
                    if let Some(working) = &working {
                        let working = super::staging::filtered(working, |key| {
                            groups.iter().any(|group| {
                                if let Some(field) = key.field.strip_prefix("tag:") {
                                    group.scope == "tags" || group.scope == field
                                } else {
                                    key.field == "filename"
                                        && (group.scope == "filename" || group.scope == "extension")
                                }
                            })
                        });
                        let keys = super::staging::atoms(&working)?
                            .into_keys()
                            .collect::<BTreeSet<_>>();
                        for key in &keys {
                            if let Some(field) = key.field.strip_prefix("tag:") {
                                intent.tag(&key.path, field);
                            } else if key.field == "filename" {
                                intent.renames.insert(key.path.to_string());
                            }
                        }
                        let current = app.preview_transform_over_plan(&working, &groups)?;
                        merge(
                            super::staging::filtered(&saved, |key| !keys.contains(key)),
                            current,
                        )?
                    } else {
                        saved
                    }
                };
                plan.description = format!(
                    "Transform: {}",
                    groups
                        .iter()
                        .map(|group| group.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                plan.message = None;
                plan
            }
            "draft.rename" => {
                intent
                    .renames
                    .extend(paths.iter().map(|p| p.to_string_lossy().into_owned()));
                app.preview_rename_over_plan(
                    required(args, "mask")?,
                    &paths,
                    working.as_ref().unwrap_or(&empty_working),
                )?
            }
            "draft.move" => {
                intent
                    .renames
                    .extend(paths.iter().map(|p| p.to_string_lossy().into_owned()));
                let destination = args
                    .get("destination")
                    .and_then(Value::as_str)
                    .map(Path::new);
                if let Some(destination) = destination {
                    permitted(&grant, destination, false)?;
                }
                app.preview_move_over_plan(
                    required(args, "mask")?,
                    &paths,
                    destination,
                    flag(args, "copy"),
                    principal.id == SSH_OWNER_ID && flag(args, "prune_empty_dirs"),
                    working.as_ref().unwrap_or(&empty_working),
                )?
            }
            "draft.from_name" => {
                let mask = required(args, "mask")?;
                let probes = app.probe_tags_from_names(mask, &paths)?;
                for (path, probe) in paths.iter().zip(probes.files) {
                    if probe.matched {
                        for (field, value) in probe.fields {
                            if !value.is_empty() {
                                intent.tag(&path.to_string_lossy(), &field);
                            }
                        }
                    }
                }
                app.preview_tags_from_name_over_plan(
                    mask,
                    &paths,
                    working.as_ref().unwrap_or(&empty_working),
                )?
            }
            "draft.from_text" | "draft.from_table" => {
                let result = if tool == "draft.from_table" {
                    use base64::Engine as _;
                    let options: tagrex_commands::TabularImportOptions =
                        serde_json::from_value(args.get("table").cloned().ok_or_else(|| {
                            ServiceError::invalid("Supply table options and mappings")
                        })?)?;
                    let bytes = match (args.get("text"), args.get("data_base64")) {
                        (Some(text), None) => {
                            if tagrex_core::text_codec::TextEncoding::from_label(&options.encoding)
                                .map_err(|error| ServiceError::invalid(error.to_string()))?
                                != tagrex_core::text_codec::TextEncoding::Utf8
                            {
                                return Err(ServiceError::invalid(
                                    "text is UTF-8; use data_base64 for other declared encodings",
                                ));
                            }
                            text.as_str()
                                .ok_or_else(|| ServiceError::invalid("text must be a string"))?
                                .as_bytes()
                                .to_vec()
                        }
                        (None, Some(data)) => base64::engine::general_purpose::STANDARD
                            .decode(data.as_str().ok_or_else(|| {
                                ServiceError::invalid("data_base64 must be a string")
                            })?)
                            .map_err(|_| ServiceError::invalid("Invalid table base64"))?,
                        _ => {
                            return Err(ServiceError::invalid(
                                "Supply exactly one of text or data_base64",
                            ))
                        }
                    };
                    app.preview_tabular_import(
                        &paths,
                        &bytes,
                        &options,
                        previous.as_ref().map(|p| &p.plan).or(working.as_ref()),
                    )
                    .map_err(|error| match error {
                        tagrex_commands::TabularImportError::Native(error) => {
                            ServiceError::from(error)
                        }
                        tagrex_commands::TabularImportError::Resource(error) => {
                            ServiceError::from(tagrex_commands::AppError::Resource(error))
                        }
                        error => ServiceError::new("invalid_table", error.to_string()),
                    })?
                } else {
                    let mode = args
                        .get("mode")
                        .cloned()
                        .map(serde_json::from_value)
                        .transpose()?
                        .unwrap_or_default();
                    app.preview_text_import(
                        &paths,
                        required(args, "text")?,
                        &tagrex_commands::TextImportOptions {
                            pattern: required(args, "mask")?.into(),
                            mode,
                        },
                        previous.as_ref().map(|p| &p.plan).or(working.as_ref()),
                    )?
                };
                for row in &result.rows {
                    if let Some(path) = &row.path {
                        for field in &row.fields {
                            intent.tag(path, field);
                        }
                    }
                }
                // Native row diagnostics remain visible to clients in the plan.
                let mut plan = result.plan;
                if !result.unmatched_files.is_empty() {
                    plan.unrendered.push(tagrex_commands::UnrenderedDto {
                        field: "text import: no matching row".into(),
                        files: result.unmatched_files.len(),
                        paths: result.unmatched_files,
                    });
                }
                for row in result
                    .rows
                    .iter()
                    .filter(|row| row.status != tagrex_commands::TextImportStatus::Matched)
                {
                    plan.unrendered.push(tagrex_commands::UnrenderedDto {
                        field: format!("text row {}: {:?}", row.line, row.status),
                        files: 0,
                        paths: Vec::new(),
                    });
                }
                plan
            }
            "draft.from_sidecars" => {
                let read_grant = self.grant(principal, "read")?;
                for path in &paths {
                    permitted(
                        &read_grant,
                        path.parent().ok_or_else(|| {
                            ServiceError::invalid("Audio file has no parent folder")
                        })?,
                        false,
                    )?;
                }
                let field = required(args, "field")?;
                let plan = app.preview_text_sidecars(
                    &paths,
                    &tagrex_commands::TextSidecarOptions {
                        field: field.into(),
                        filename: required(args, "pattern")?.into(),
                        skip_missing: flag(args, "skip_missing"),
                    },
                    previous.as_ref().map(|p| &p.plan).or(working.as_ref()),
                )?;
                let missing: HashSet<&str> = plan
                    .unrendered
                    .iter()
                    .filter(|row| row.field == "text sidecar")
                    .flat_map(|row| row.paths.iter().map(String::as_str))
                    .collect();
                let target = tagrex_core::model::TagField::from_name(field)
                    .ok_or_else(|| ServiceError::invalid("Expected a tag field"))?
                    .to_storage_key();
                for path in &paths {
                    if !missing.contains(path.to_string_lossy().as_ref()) {
                        intent.tag(&path.to_string_lossy(), &target);
                    }
                }
                plan
            }
            "draft.clear_tags" => {
                intent
                    .all_tags
                    .extend(paths.iter().map(|p| p.to_string_lossy().into_owned()));
                app.preview_clear_tags(&paths)?
            }
            "draft.remove_block" => {
                for path in &paths {
                    intent
                        .blocks
                        .entry(path.to_string_lossy().into_owned())
                        .or_default()
                        .insert(required(args, "kind")?.into());
                }
                app.preview_remove_tag_block(&paths, required(args, "kind")?)?
            }
            "draft.convert_block" => {
                for path in &paths {
                    intent
                        .blocks
                        .entry(path.to_string_lossy().into_owned())
                        .or_default()
                        .extend([required(args, "from")?.into(), required(args, "to")?.into()]);
                }
                app.preview_convert_tag_block(
                    &paths,
                    required(args, "from")?,
                    required(args, "to")?,
                    args.get("revision").and_then(Value::as_str),
                )?
            }
            "draft.fix_encoding" => app.preview_fix_encoding(&paths)?,
            "draft.number" => {
                let names = [
                    "start",
                    "step",
                    "total",
                    "width",
                    "write_total",
                    "disc",
                    "disc_width",
                    "disc_total",
                    "write_disc_total",
                    "next_disc_on",
                    "reset_disc_on",
                    "reset_track_on",
                    "reset_track_on_disc",
                    "keep_vinyl",
                ];
                let values = names
                    .into_iter()
                    .filter_map(|name| {
                        args.get(name)
                            .map(|value| (name.to_string(), value.clone()))
                    })
                    .collect::<serde_json::Map<_, _>>();
                let options: tagrex_commands::NumberingOptions =
                    serde_json::from_value(Value::Object(values))?;
                let plan = app.preview_numbering(
                    &paths,
                    &options,
                    previous.as_ref().map(|p| &p.plan).or(working.as_ref()),
                )?;
                let skipped: HashSet<&str> = plan
                    .unrendered
                    .iter()
                    .filter(|row| row.field == "preserved vinyl position")
                    .flat_map(|row| row.paths.iter().map(String::as_str))
                    .collect();
                for path in &paths {
                    if skipped.contains(path.to_string_lossy().as_ref()) {
                        continue;
                    }
                    let path = path.to_string_lossy();
                    intent.tag(&path, "track");
                    if options.write_total {
                        intent.tag(&path, "tracktotal");
                    }
                    if options.disc.is_some() {
                        intent.tag(&path, "disc");
                        if options.write_disc_total || options.disc_total.is_some() {
                            intent.tag(&path, "disctotal");
                        }
                    }
                }
                plan
            }
            "draft.import" => {
                let local_import = args["release"]
                    .as_str()
                    .map(|release| {
                        let track_indices: Option<Vec<usize>> = args
                            .get("track_indices")
                            .cloned()
                            .map(serde_json::from_value)
                            .transpose()?;
                        let paired_owner = principal
                            .folder
                            .as_ref()
                            .and_then(|scope| scope.client.as_ref())
                            .map(|client| client.id());
                        self.owned_release_import(
                            release,
                            principal.id(),
                            paired_owner,
                            track_indices.as_deref(),
                            paths.len(),
                        )
                    })
                    .transpose()?;
                let projection = prepared_import.or(local_import.as_ref());
                let (selection, per_file_totals) = if let Some(projection) = projection {
                    if projection.selection.tracks.len() != paths.len()
                        || projection.track_totals.len() != paths.len()
                    {
                        return Err(ServiceError::invalid(
                            "The prepared release does not match the selected files.",
                        ));
                    }
                    (
                        std::borrow::Cow::Borrowed(&projection.selection),
                        Some(projection.track_totals.as_slice()),
                    )
                } else {
                    (
                        std::borrow::Cow::Owned(serde_json::from_value(
                            args.get("import").cloned().ok_or_else(|| {
                                ServiceError::invalid(
                                    "A fetched release handle with explicit track mapping, or typed import values, is required",
                                )
                            })?,
                        )?),
                        None,
                    )
                };
                let indices: Option<Vec<usize>> = if ssh_import && args.get("release").is_none() {
                    args.get("import_indices")
                        .cloned()
                        .map(serde_json::from_value)
                        .transpose()?
                } else {
                    None
                };
                let mut plan = app.preview_import_at(
                    &paths,
                    &selection,
                    flag(args, "vinyl_sides_to_disc"),
                    indices.as_deref(),
                )?;
                for (index, path) in paths.iter().enumerate() {
                    let index = indices.as_ref().map_or(index, |indices| indices[index]);
                    if !selection.tracks.is_empty() && index >= selection.tracks.len() {
                        continue;
                    }
                    let path = path.to_string_lossy();
                    let release_key = match selection.source.as_deref() {
                        Some("musicbrainz") => "custom:MUSICBRAINZ_ALBUMID",
                        Some("beatport") => "custom:BEATPORT_RELEASE_ID",
                        Some("bandcamp") => "custom:BANDCAMP_ALBUM_URL",
                        Some("soundeo") => "custom:SOUNDEO_RELEASE_URL",
                        _ => "custom:DISCOGS_RELEASE_ID",
                    };
                    for (field, value) in [
                        ("album", selection.album.as_ref()),
                        ("albumartist", selection.album_artist.as_ref()),
                        ("year", selection.year.as_ref()),
                        ("genre", selection.genre.as_ref()),
                        (release_key, selection.release_id.as_ref()),
                        ("publisher", selection.label.as_ref()),
                        ("catalognumber", selection.catalog_number.as_ref()),
                        ("custom:RELEASECOUNTRY", selection.country.as_ref()),
                        ("url", selection.url.as_ref()),
                        ("media", selection.media_type.as_ref()),
                        ("tracktotal", selection.track_total.as_ref()),
                    ] {
                        if value.is_some_and(|v| !v.is_empty()) && !import_skip.contains(field) {
                            intent.tag(&path, field);
                        }
                    }
                    if let Some(track) = selection.tracks.get(index) {
                        for (field, present) in [
                            ("title", !track.title.is_empty()),
                            (
                                "artist",
                                !track.artist.is_empty()
                                    || selection
                                        .album_artist
                                        .as_ref()
                                        .is_some_and(|value| !value.is_empty()),
                            ),
                            ("track", !track.position.is_empty()),
                            ("disc", track.disc.is_some()),
                            ("disctotal", selection.disc_total.is_some()),
                            ("isrc", track.isrc.as_ref().is_some_and(|v| !v.is_empty())),
                            ("bpm", track.bpm.is_some()),
                            ("key", track.key.as_ref().is_some_and(|v| !v.is_empty())),
                        ] {
                            if present && !import_skip.contains(field) {
                                intent.tag(&path, field);
                            }
                        }
                    }
                }
                if let Some(totals) = per_file_totals {
                    for (index, total) in totals.iter().copied().enumerate() {
                        if let Some(total) = total {
                            if import_skip.contains("tracktotal") {
                                continue;
                            }
                            let mut one = selection.as_ref().clone();
                            one.tracks = selection.tracks.get(index).cloned().into_iter().collect();
                            one.track_total = Some(total.to_string());
                            let mut overlay = app.preview_import(
                                &paths[index..index + 1],
                                &one,
                                flag(args, "vinyl_sides_to_disc"),
                            )?;
                            for change in &mut overlay.changes {
                                change
                                    .tag_changes
                                    .retain(|field| field.field == "tracktotal");
                            }
                            prune_empty_changes(&mut overlay);
                            intent.tag(&paths[index].to_string_lossy(), "tracktotal");
                            plan = merge(plan, overlay)?;
                        }
                    }
                }
                if ssh_import || prepared_import.is_some() {
                    for change in &mut plan.changes {
                        change
                            .tag_changes
                            .retain(|edit| !import_skip.contains(&edit.field));
                    }
                    prune_empty_changes(&mut plan);
                }
                if ssh_import {
                    if let Some(asset) = args
                        .get("asset")
                        .and_then(Value::as_str)
                        .filter(|_| import_cover_mode != tagrex_commands::ImportCover::Never)
                    {
                        let target_count = if selection.tracks.is_empty() {
                            paths.len()
                        } else {
                            paths.len().min(selection.tracks.len())
                        };
                        let targets = paths[..target_count]
                            .iter()
                            .filter(|path| !saved_covers.contains(path.to_string_lossy().as_ref()))
                            .cloned()
                            .collect::<Vec<_>>();
                        if !targets.is_empty() {
                            let covers = self.preview_artwork(
                                principal,
                                &json!({"asset":asset}),
                                &targets,
                                app,
                                working.as_ref(),
                            )?;
                            intent.artwork.extend(
                                targets
                                    .iter()
                                    .map(|path| path.to_string_lossy().into_owned()),
                            );
                            plan = merge(plan, covers)?;
                        }
                    }
                }
                plan
            }
            "draft.artwork" => {
                intent
                    .artwork
                    .extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
                self.preview_artwork(principal, args, &paths, app, working.as_ref())?
            }
            _ => return Err(ServiceError::new("unknown_tool", "Tool is not implemented")),
        };
        let plan = if principal.id == SSH_OWNER_ID && matches!(tool, "draft.rename" | "draft.move")
        {
            let groups = args
                .get("groups")
                .cloned()
                .map(serde_json::from_value::<Vec<ActionGroupDto>>)
                .transpose()?
                .unwrap_or_default();
            if groups.is_empty() {
                plan
            } else {
                app.preview_transform_over_plan(&plan, &groups)
                    .unwrap_or(plan)
            }
        } else {
            plan
        };
        if matches!(mode, PlanMode::Quick) && tool == "draft.create" {
            if let Some(expected) = args.get("expected") {
                let expected: Vec<TagEditDto> = serde_json::from_value(expected.clone())?;
                let mut current =
                    plan.changes
                        .iter()
                        .flat_map(|change| {
                            change.tag_changes.iter().map(|field| {
                                ((change.path.as_str(), field.field.as_str()), &field.old)
                            })
                        })
                        .collect::<BTreeMap<_, _>>();
                if expected.len() != current.len()
                    || expected.iter().any(|edit| {
                        current.remove(&(edit.path.as_str(), edit.field.as_str()))
                            != Some(&edit.value)
                    })
                {
                    return Err(ServiceError::new(
                        "stale_review",
                        "The saved tags changed after preview. Preview the files again.",
                    ));
                }
            }
        }
        if principal.id == SSH_OWNER_ID
            && matches!(
                tool,
                "draft.remove_block" | "draft.convert_block" | "draft.fix_encoding"
            )
        {
            if let Some(review) = args.get("ssh_review").and_then(Value::as_str) {
                if super::json_accounting::digest(&plan)? != review {
                    return Err(ServiceError::new(
                        "stale_review",
                        "The file tags changed during review. Preview the change again.",
                    ));
                }
            }
        }
        let library_root = if self.0.ssh_owner.is_some() {
            app.library_root().to_owned()
        } else {
            fs::canonicalize(app.library_root())?
        };
        drop(app_guard);
        let parent = previous.as_ref().map(|previous| previous.id.clone());
        let mut scope = previous
            .as_ref()
            .map(|previous| previous.scope.clone())
            .unwrap_or_default();
        let scoped_agent = principal.folder.is_some();
        let input_atoms = if scoped_agent {
            working
                .as_ref()
                .map(super::staging::atoms)
                .transpose()?
                .unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        scope.extend(
            super::staging::atoms(&plan)?
                .into_iter()
                .filter_map(|(key, value)| (input_atoms.get(&key) != Some(&value)).then_some(key)),
        );
        for (path, fields) in &intent.tags {
            for field in fields {
                scope.insert(super::staging::StageKey::tag(path, field));
            }
        }
        for path in &intent.artwork {
            scope.insert(super::staging::StageKey::special(path, "artwork"));
        }
        for path in &intent.renames {
            scope.insert(super::staging::StageKey::special(path, "filename"));
        }
        for (path, blocks) in &intent.blocks {
            for block in blocks {
                scope.insert(super::staging::StageKey::special(
                    path,
                    &format!("block:{block}"),
                ));
            }
        }
        for path in &intent.all_tags {
            for source in previous
                .as_ref()
                .map(|p| &p.plan)
                .into_iter()
                .chain(working.as_ref())
            {
                scope.extend(
                    super::staging::atoms(source)?
                        .into_keys()
                        .filter(|key| key.path.as_ref() == path && key.field.starts_with("tag:")),
                );
            }
        }
        let plan = if matches!(
            tool,
            "draft.transform"
                | "draft.from_text"
                | "draft.from_table"
                | "draft.from_sidecars"
                | "draft.number"
        ) && previous.is_some()
        {
            plan
        } else if let Some(mut previous) = previous {
            intent.clear_previous(&mut previous.plan);
            merge(previous.plan, plan)?
        } else {
            plan
        };
        let plan = if scoped_agent && working.is_some() {
            // A preview can carry all of its working fields forward, including
            // unrelated human edits used only to calculate the new values.
            // An open-folder agent owns only changed or explicitly targeted
            // fields. Existing service callers review the full overlay.
            let mut scoped = super::staging::filtered(&plan, |key| scope.contains(key));
            scoped.locked_skipped = plan.locked_skipped;
            scoped.unrendered = plan.unrendered;
            scoped
        } else {
            plan
        };
        Ok(PreparedDraft {
            plan,
            library_root,
            scope,
            parent,
        })
    }
    fn seal(
        &self,
        principal: &Principal,
        plan: PlanDto,
        library_root: PathBuf,
        scope: BTreeSet<super::staging::StageKey>,
        parent: Option<&str>,
        publish: bool,
    ) -> ServiceResult<Value> {
        let id = opaque("draft")?;
        let sealed = self.prepare_sealed(principal, plan, library_root, scope, id, publish)?;
        let mut state = lock(&self.0.state)?;
        let (result, event) = self.publish_sealed_locked(&mut state, principal, sealed, parent)?;
        drop(state);
        if let Some(event) = event {
            self.emit("shared_stage_changed", event);
        }
        self.emit("service_changed", json!({"drafts_changed":true}));
        Ok(result)
    }

    pub(super) fn prepare_sealed(
        &self,
        principal: &Principal,
        mut plan: PlanDto,
        library_root: PathBuf,
        scope: BTreeSet<super::staging::StageKey>,
        id: String,
        publish: bool,
    ) -> ServiceResult<SealedPlan> {
        let grant = self.grant(principal, "stage")?;
        self.validate_plan(principal, &grant, &plan, false)?;
        let mut identities = BTreeMap::new();
        for change in &plan.changes {
            identities.insert(
                change.path.clone(),
                Identity::read(Path::new(&change.path))?,
            );
            for (from, _) in &change.sidecar_renames {
                identities.insert(from.clone(), Identity::read(Path::new(from))?);
            }
        }
        for key in &scope {
            if !identities.contains_key(key.path.as_ref()) {
                identities.insert(
                    key.path.to_string(),
                    Identity::read(Path::new(key.path.as_ref()))?,
                );
            }
        }
        plan.description = format!("{} · MCP draft {id}", plan.description);
        let scope_fields = scope
            .iter()
            .map(|key| json!({"path":key.path,"field":key.field}))
            .collect::<Vec<_>>();
        // The budget covers what the sealed draft retains, not just the JSON
        // plan: the identity map and scope keys are owned and can outlive an
        // almost-empty live projection.
        let overhead = retained_overhead(
            identities
                .iter()
                .map(|(key, identity)| (key.as_str(), identity.canonical.as_path())),
            &scope,
        );
        let size_bytes = super::json_accounting::size(&plan)?.saturating_add(overhead);
        let digest = if publish {
            super::json_accounting::digest(
                &json!({"intent":"apply_current_shared_stage","scope":scope_fields,"root":library_root,"principal":principal.id,"epoch":self.0.epoch}),
            )?
        } else {
            // Borrow every authorization input instead of constructing a second
            // owned JSON tree. Digests are opaque, server-created handles.
            #[derive(Serialize)]
            struct DraftDigest<'a> {
                epoch: &'a str,
                identities: &'a BTreeMap<String, Identity>,
                plan: &'a PlanDto,
                principal: &'a str,
            }
            super::json_accounting::digest(&DraftDigest {
                epoch: &self.0.epoch,
                identities: &identities,
                plan: &plan,
                principal: &principal.id,
            })?
        };
        Ok(SealedPlan {
            owner: principal.id.clone(),
            id,
            digest,
            plan,
            identities,
            created_at: now(),
            size_bytes,
            library_root,
            live: publish,
            scope,
        })
    }

    pub(super) fn check_plan_capacity(
        &self,
        state: &State,
        sealed: &SealedPlan,
    ) -> ServiceResult<()> {
        quota(state.plans.len())?;
        let retained_bytes: usize = state.plans.values().map(|p| p.size_bytes).sum();
        let new_bytes = sealed.size_bytes;
        if retained_bytes.saturating_add(new_bytes) > super::json_accounting::MAX_DRAFT_BYTES {
            return Err(ServiceError::new(
                "quota",
                "Sealed draft budget is 128 MiB; discard unused drafts",
            ));
        }
        Ok(())
    }

    pub(super) fn publish_sealed_locked(
        &self,
        state: &mut State,
        principal: &Principal,
        mut sealed: SealedPlan,
        parent: Option<&str>,
    ) -> ServiceResult<(Value, Option<Value>)> {
        self.grant_in_state(state, principal, "stage")?;
        self.check_plan_capacity(state, &sealed)?;
        let (excluded, event) = if sealed.live {
            let (excluded, changed) = Self::stage_agent_locked(
                state,
                &sealed.id,
                parent,
                &sealed.plan,
                &sealed.scope,
                principal,
            )?;
            (excluded, Some(super::staging::event(state, &changed)))
        } else {
            (Vec::new(), None)
        };
        let mut result = if sealed.live {
            describe_live(state, &sealed, 0, 100)
        } else {
            describe(&sealed, 0, 100)
        };
        result["protected_fields"] = json!(excluded);
        if sealed.live {
            let locked_skipped = std::mem::take(&mut sealed.plan.locked_skipped);
            let unrendered = std::mem::take(&mut sealed.plan.unrendered);
            sealed.plan = super::staging::filtered(&sealed.plan, |_| false);
            sealed.plan.locked_skipped = locked_skipped;
            sealed.plan.unrendered = unrendered;
            let retained = retained_overhead(
                sealed
                    .identities
                    .iter()
                    .map(|(key, identity)| (key.as_str(), identity.canonical.as_path())),
                &sealed.scope,
            );
            sealed.size_bytes =
                super::json_accounting::size(&sealed.plan)?.saturating_add(retained);
        }
        state.plans.insert(sealed.id.clone(), sealed);
        Ok((result, event))
    }
    fn find_operation(
        &self,
        principal: &Principal,
        key: &str,
        digest: &str,
    ) -> ServiceResult<Option<Value>> {
        if key.is_empty() || key.len() > 256 {
            return Err(ServiceError::invalid(
                "Idempotency key must have 1..256 bytes",
            ));
        }
        let key_hash = hash(format!("{}:{key}", principal.id).as_bytes());
        let state = lock(&self.0.state)?;
        for operation in state.operations.values() {
            let record = lock(&operation.record)?;
            if record.owner == principal.id && record.key_hash == key_hash {
                if record.digest != digest {
                    return Err(ServiceError::conflict(
                        "Idempotency key was already used for different intent",
                    ));
                }
                return Ok(Some(
                    json!({"operation":record.id,"status":record.status,"reused":true}),
                ));
            }
        }
        Ok(None)
    }
    pub fn stage_ssh_intents(
        &self,
        principal: &Principal,
        edits: Vec<StageIntent>,
        revision: u64,
    ) -> ServiceResult<()> {
        self.stage_ssh_intents_in_folders(principal, edits, revision, BTreeMap::new())
    }

    pub fn stage_ssh_intents_in_folders(
        &self,
        principal: &Principal,
        edits: Vec<StageIntent>,
        revision: u64,
        folder_origins: BTreeMap<String, String>,
    ) -> ServiceResult<()> {
        let owner = self
            .0
            .ssh_owner
            .as_ref()
            .filter(|_| principal.id == SSH_OWNER_ID)
            .ok_or_else(denied)?;
        let _mutation = lock(&self.0.mutation)?;
        let grant = self.grant(principal, "stage")?;
        let paths: BTreeSet<_> = edits.iter().map(|edit| edit.path.as_str()).collect();
        let before = paths
            .into_iter()
            .map(|name| {
                let path = Path::new(name);
                if permitted(&grant, path, false)? != path {
                    return Err(denied());
                }
                Ok((name.to_owned(), Identity::read(path)?))
            })
            .collect::<ServiceResult<BTreeMap<_, _>>>()?;
        let mut reviewed = lock(&owner.reviewed_files)?;
        self.retain_ssh_reviewed_sources(&mut reviewed)?;
        if before.iter().any(|(path, evidence)| {
            reviewed
                .get(path)
                .is_some_and(|expected| expected != evidence)
        }) {
            return Err(ServiceError::new(
                "stale_file",
                "A staged track changed on the server",
            ));
        }
        self.publish_human_intents_in_folders(
            super::staging::StageIntentRequest {
                intents: edits,
                expected_revision: revision,
                groups: Vec::new(),
                scope: Vec::new(),
                recompute: false,
                session: None,
            },
            folder_origins,
        )?;
        reviewed.extend(before);
        self.retain_ssh_reviewed_sources(&mut reviewed)?;
        Ok(())
    }

    fn retain_ssh_reviewed_sources(
        &self,
        reviewed: &mut BTreeMap<String, Identity>,
    ) -> ServiceResult<()> {
        let state = lock(&self.0.state)?;
        let paths = state
            .manual_plan
            .as_ref()
            .into_iter()
            .flat_map(super::ssh_group_scope::source_paths)
            .collect::<BTreeSet<_>>();
        reviewed.retain(|path, _| paths.contains(path.as_str()));
        Ok(())
    }

    pub fn clear_ssh_stage(&self, principal: &Principal, revision: u64) -> ServiceResult<()> {
        let owner = self
            .0
            .ssh_owner
            .as_ref()
            .filter(|_| principal.id == SSH_OWNER_ID)
            .ok_or_else(denied)?;
        self.check_grant(principal, "stage")?;
        let mut approved = lock(&owner.reviewed_files)?;
        let snapshot = self.clear_shared_stage(revision)?;
        if !snapshot.accepted {
            return Err(ServiceError::conflict(
                "The stage changed before it could be cleared",
            ));
        }
        approved.clear();
        Ok(())
    }

    /// Apply exactly the checked rows from the SSH desktop's reviewed stage.
    /// The request's key and revision cover the selected paths as well as the
    /// stage version so a lost reply can be retried without widening its scope.
    pub fn commit_ssh_stage(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let owner = self
            .0
            .ssh_owner
            .as_ref()
            .filter(|_| principal.id == SSH_OWNER_ID)
            .ok_or_else(denied)?;
        let key = required(args, "idempotency_key")?;
        let revision = args
            .get("revision")
            .and_then(Value::as_u64)
            .ok_or_else(|| ServiceError::invalid("A reviewed stage revision is required"))?;
        let paths: BTreeSet<String> = serde_json::from_value(
            args.get("paths")
                .cloned()
                .ok_or_else(|| ServiceError::invalid("Select specific rows to apply"))?,
        )?;
        let intent = super::json_accounting::digest(&json!({"stage":revision, "paths": paths}))?;
        if let Some(receipt) = self.find_operation(principal, key, &intent)? {
            return Ok(receipt);
        }
        let (root, plan) = {
            let state = lock(&self.0.state)?;
            let grant = self.grant_in_state(&state, principal, "write")?;
            if state.manual_revision != revision {
                return Err(ServiceError::conflict("The stage changed after review"));
            }
            let stage = state
                .manual_plan
                .as_ref()
                .ok_or_else(|| ServiceError::invalid("There are no staged edits"))?;
            let plan = super::staging::filtered(stage, |field| paths.contains(field.path.as_ref()));
            if plan.changes.is_empty() || plan.changes.len() != paths.len() {
                return Err(ServiceError::invalid(
                    "Some selected rows are no longer staged",
                ));
            }
            (grant.roots[0].clone(), plan)
        };
        if !self.group_move_targets(&plan)?.is_empty() {
            return Err(ServiceError::conflict(
                "Use connection Apply for reviewed Reorganize",
            ));
        }
        let scope = super::staging::atoms(&plan)?.into_keys().collect();
        let sealed = self.seal(principal, plan, root, scope, None, false)?;
        let id = required(&sealed, "draft")?.to_owned();
        {
            let reviewed = lock(&owner.reviewed_files)?;
            let mut state = lock(&self.0.state)?;
            let captured = state.plans.get(&id).ok_or_else(missing_handle)?;
            if captured
                .identities
                .iter()
                .any(|(path, now)| reviewed.get(path).is_some_and(|before| before != now))
            {
                state.plans.remove(&id);
                return Err(ServiceError::new(
                    "stale_file",
                    "A staged track was changed or replaced on the server",
                ));
            }
        }
        let request = json!({"draft": id, "digest": sealed["digest"], "idempotency_key": key});
        let result = self.commit(principal, &request, Some(&intent), false);
        // execute() owns the accepted frozen plan for this desktop operation.
        // Keep the receipt for retries and release the original temporary plan.
        lock(&self.0.state)?.plans.remove(&id);
        result
    }

    fn check_ssh_quick(
        &self,
        principal: &Principal,
        tool: &str,
        request: &Value,
    ) -> ServiceResult<()> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        if !matches!(
            tool,
            "draft.create" | "draft.clear_tags" | "draft.remove_block" | "draft.artwork"
        ) {
            return Err(ServiceError::invalid(
                "Quick Write requires a metadata-only operation",
            ));
        }
        if request.get("draft").is_some() {
            return Err(ServiceError::invalid(
                "Quick Write cannot consume existing staged work",
            ));
        }
        Ok(())
    }

    pub fn commit_ssh_quick(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let tool = required(args, "tool")?;
        let request = args
            .get("args")
            .ok_or_else(|| ServiceError::invalid("A command scope is required"))?;
        self.check_ssh_quick(principal, tool, request)?;
        let key = required(args, "idempotency_key")?;
        let intent = super::json_accounting::digest(&json!({"quick":tool, "args":request}))?;
        if let Some(receipt) = self.find_operation(principal, key, &intent)? {
            return Ok(receipt);
        }
        let sealed = self.create_plan(principal, tool, request, PlanMode::Quick)?;
        self.commit_ssh_quick_sealed(principal, &sealed, key, &intent)
    }

    /// Build a metadata-only Quick Write under the connection's exclusive
    /// transaction gate. Return the sealed file evidence without staging it.
    pub(super) fn prepare_grouped_quick_plan(
        &self,
        principal: &Principal,
        tool: &str,
        request: &Value,
        open_image: impl Fn(&Path) -> std::io::Result<std::fs::File>,
    ) -> ServiceResult<(PlanDto, BTreeMap<String, Identity>)> {
        let grant = self.grant(principal, "write")?;
        let sealed = if tool == "draft.artwork_import" {
            let (plan, root, _) = self.plan_sibling_artwork(principal, request, open_image)?;
            let scope = super::staging::atoms(&plan)?.into_keys().collect();
            self.seal(principal, plan, root, scope, None, false)?
        } else {
            self.check_ssh_quick(principal, tool, request)?;
            self.create_plan(principal, tool, request, PlanMode::Quick)?
        };
        let id = required(&sealed, "draft")?;
        let plan = lock(&self.0.state)?
            .plans
            .remove(id)
            .ok_or_else(missing_handle)?;
        self.validate_plan(principal, &grant, &plan.plan, true)?;
        let guard = lock(&self.0.app)?;
        check_locked_fields(guard.as_ref().ok_or_else(no_library)?, &plan.plan)?;
        Ok((plan.plan, plan.identities))
    }

    pub(super) fn prepare_ssh_online_import(
        &self,
        principal: &Principal,
        args: &Value,
    ) -> ServiceResult<PlanDto> {
        // Use the saved artwork and tag baseline. The import layer below, not
        // the preview builder, decides which pending contributions can change.
        let draft = self.create_plan(principal, "draft.import", args, PlanMode::Quick)?;
        let id = required(&draft, "draft")?;
        let plan = lock(&self.0.state)?
            .plans
            .remove(id)
            .ok_or_else(missing_handle)?
            .plan;
        let guard = lock(&self.0.app)?;
        check_locked_fields(guard.as_ref().ok_or_else(no_library)?, &plan)?;
        Ok(plan)
    }

    /// Resolve the Inspector's folder cover through the helper's held files.
    /// Probe only for availability. Reading the cover and staging it requires
    /// the user's explicit action.
    pub fn ssh_folder_artwork(
        &self,
        principal: &Principal,
        args: &Value,
        stage: bool,
        find_image: impl FnOnce(&[PathBuf]) -> std::io::Result<Option<(PathBuf, std::fs::File)>>,
        read_covers: impl Fn(
            &Path,
        )
            -> Result<Vec<tagrex_core::model::CoverArt>, tagrex_commands::AppError>,
    ) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let paths = self.paths(principal, args, if stage { "stage" } else { "read" })?;
        if !stage {
            return Ok(json!(find_image(&paths)?.is_some()));
        }

        let (image, file) = find_image(&paths)?.ok_or_else(|| {
            ServiceError::invalid("The selected tracks no longer have folder artwork")
        })?;
        let cover = tagrex_commands::read_cover_image_held(&image, file, MAX_IMAGE_BYTES as u64)?;
        self.review_folder_cover(principal, paths, &cover, read_covers)?
            .stage()
    }

    /// Apply a single held image chosen across the connection to these targets.
    pub fn review_ssh_folder_cover<'a>(
        &'a self,
        principal: &Principal,
        args: &Value,
        cover: &tagrex_commands::CoverArtDto,
        read_covers: impl Fn(
            &Path,
        )
            -> Result<Vec<tagrex_core::model::CoverArt>, tagrex_commands::AppError>,
    ) -> ServiceResult<SshFolderCoverReview<'a>> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let paths = self.paths(principal, args, "stage")?;
        self.review_folder_cover(principal, paths, cover, read_covers)
    }

    fn review_folder_cover(
        &self,
        principal: &Principal,
        paths: Vec<PathBuf>,
        cover: &tagrex_commands::CoverArtDto,
        read_covers: impl Fn(
            &Path,
        )
            -> Result<Vec<tagrex_core::model::CoverArt>, tagrex_commands::AppError>,
    ) -> ServiceResult<SshFolderCoverReview<'_>> {
        let mutation = lock(&self.0.mutation)?;
        let revision = self.shared_stage()?.revision;
        let guard = lock(&self.0.app)?;
        let app = guard.as_ref().ok_or_else(no_library)?;
        let plan = app.preview_cover_embed_with(&paths, cover, read_covers)?;
        drop(guard);
        self.validate_plan(principal, &self.grant(principal, "stage")?, &plan, false)?;
        // The file may already have this cover on disk. The explicit choice
        // still clears any superseded staged cover for the selected track.
        let touches = paths
            .into_iter()
            .map(|path| StageFieldRef {
                path: path.to_string_lossy().into_owned(),
                field: "artwork".into(),
            })
            .collect();
        Ok(SshFolderCoverReview {
            service: self,
            plan,
            revision,
            touches,
            _mutation: mutation,
        })
    }

    pub fn ssh_import_sibling_artwork(
        &self,
        principal: &Principal,
        request: &Value,
        key: Option<&str>,
        open_image: impl Fn(&Path) -> std::io::Result<std::fs::File>,
    ) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let intent = super::json_accounting::digest(
            &json!({"quick":"draft.artwork_import","args":request}),
        )?;
        if let Some(key) = key {
            if let Some(receipt) = self.find_operation(principal, key, &intent)? {
                return Ok(receipt);
            }
        }
        let stage_revision = self.shared_stage()?.revision;
        let (plan, root, report) = self.plan_sibling_artwork(principal, request, open_image)?;
        if let Some(key) = key {
            let scope = super::staging::atoms(&plan)?.into_keys().collect();
            let sealed = self.seal(principal, plan, root, scope, None, false)?;
            return self.commit_ssh_quick_sealed(principal, &sealed, key, &intent);
        }
        if !plan.changes.is_empty() {
            self.validate_plan(principal, &self.grant(principal, "stage")?, &plan, false)?;
            let touches = plan
                .changes
                .iter()
                .map(|change| StageFieldRef {
                    path: change.path.clone(),
                    field: "artwork".into(),
                })
                .collect();
            let stage =
                self.publish_manual_plan_with_intents(Some(plan), stage_revision, touches)?;
            if !stage.accepted {
                return Err(ServiceError::conflict(
                    "The stage changed. Preview the artwork again.",
                ));
            }
            self.checkpoint_ssh_stage()?;
        }
        Ok(report)
    }

    fn plan_sibling_artwork(
        &self,
        principal: &Principal,
        request: &Value,
        open_image: impl Fn(&Path) -> std::io::Result<std::fs::File>,
    ) -> ServiceResult<(PlanDto, PathBuf, Value)> {
        let paths = self.paths(principal, request, "stage")?;
        let guard = lock(&self.0.app)?;
        let app = guard.as_ref().ok_or_else(no_library)?;
        let sources = app.artwork_import_sources_with(
            &paths,
            required(request, "pattern")?,
            flag(request, "first_image"),
            flag(request, "replace_existing"),
            |image| {
                tagrex_commands::read_cover_image_held(image, open_image(image)?, 16 * 1024 * 1024)
            },
        )?;
        let report = json!({
            "matched":sources.assignments.iter().map(|assignment| assignment.paths.len()).sum::<usize>(),
            "missing":sources.missing.len(),
            "skipped_existing":sources.skipped_existing.len(),
        });
        let mut plan = app.preview_tag_edits(&[])?;
        for assignment in sources.assignments {
            let paths = assignment
                .paths
                .iter()
                .map(PathBuf::from)
                .collect::<Vec<_>>();
            plan = merge(plan, app.preview_cover_embed(&paths, &assignment.cover)?)?;
        }
        let root = app.library_root().to_owned();
        Ok((plan, root, report))
    }

    fn commit_ssh_quick_sealed(
        &self,
        principal: &Principal,
        sealed: &Value,
        key: &str,
        intent: &str,
    ) -> ServiceResult<Value> {
        let draft = required(sealed, "draft")?.to_owned();
        let args = json!({"draft":draft, "digest":sealed["digest"], "idempotency_key":key});
        let result = self.commit(principal, &args, Some(intent), true);
        lock(&self.0.state)?.plans.remove(&draft);
        result
    }

    fn commit(
        &self,
        principal: &Principal,
        args: &Value,
        direct_intent_digest: Option<&str>,
        preserve_stage: bool,
    ) -> ServiceResult<Value> {
        let grant = self.grant(principal, "write")?;
        let plan_id = required(args, "draft")?;
        let expected = args
            .get("scope_digest")
            .and_then(Value::as_str)
            .or_else(|| args.get("digest").and_then(Value::as_str))
            .ok_or_else(|| ServiceError::invalid("scope_digest is required"))?;
        let key = required(args, "idempotency_key")?;
        let intent_digest = direct_intent_digest.unwrap_or(expected);
        if let Some(existing) = self.find_operation(principal, key, intent_digest)? {
            return Ok(existing);
        }
        if lock(&self.0.state)?.recovery_required {
            return Err(ServiceError::new(
                "recovery_required",
                "Resolve the interrupted operation before preparing a new write",
            ));
        }
        let current_locks = match self.0.app.try_lock() {
            Ok(app) => app.as_ref().map(|app| app.locked_fields()),
            Err(std::sync::TryLockError::WouldBlock) => None,
            Err(_) => {
                return Err(ServiceError::new(
                    "service_unavailable",
                    "Application session lock is poisoned",
                ))
            }
        };
        let mut state = lock(&self.0.state)?;
        self.grant_in_state(&state, principal, "write")?;
        // Atomic acceptance: a simultaneous retry can create a different
        // temporary plan but must reserve exactly one caller intent.
        let key_hash = hash(format!("{}:{key}", principal.id).as_bytes());
        for operation in state.operations.values() {
            let record = lock(&operation.record)?;
            if record.owner == principal.id && record.key_hash == key_hash {
                if record.digest != intent_digest {
                    return Err(ServiceError::conflict(
                        "Idempotency key was already used for different intent",
                    ));
                }
                return Ok(json!({"operation":record.id,"status":record.status,"reused":true}));
            }
        }
        if state.operations.len() >= 10_000 {
            return Err(ServiceError::new("quota","Durable operation receipt budget is full; retain recovery evidence and use trusted maintenance"));
        }
        if state.recovery_required {
            return Err(ServiceError::new("recovery_required","Resolve the interrupted service operation against journal evidence before new writes"));
        }
        let plan = state
            .plans
            .get(plan_id)
            .filter(|p| p.owner == principal.id)
            .cloned()
            .ok_or_else(missing_handle)?;
        if !constant_eq(plan.digest.as_bytes(), expected.as_bytes()) {
            return Err(ServiceError::new(
                "digest_mismatch",
                "Prepared plan digest does not match",
            ));
        }
        if now().saturating_sub(plan.created_at) > 24 * 60 * 60 {
            return Err(ServiceError::new(
                "expired_plan",
                "Prepare a new plan; this plan's 24-hour write window expired",
            ));
        }
        let preview = if plan.live {
            state
                .manual_plan
                .as_ref()
                .map(|current| super::staging::filtered(current, |key| plan.scope.contains(key)))
                .unwrap_or_else(|| super::staging::filtered(&plan.plan, |_| false))
        } else {
            plan.plan.clone()
        };
        self.validate_plan(principal, &grant, &preview, true)?;
        if let Some(locks) = current_locks {
            let locked = locks.into_iter().collect::<BTreeSet<_>>();
            if preview.changes.iter().any(|change| {
                change
                    .tag_changes
                    .iter()
                    .any(|field| locked.contains(&field.field))
                    || change.block_changes.iter().any(|block| {
                        block
                            .old
                            .iter()
                            .chain(&block.new)
                            .any(|content| content.tags.keys().any(|field| locked.contains(field)))
                    })
            }) {
                return Err(ServiceError::new(
                    "field_locked",
                    "A prepared field is now locked; prepare the draft again",
                ));
            }
        }
        let running = state
            .operations
            .values()
            .filter(|operation| {
                operation.record.lock().is_ok_and(|record| {
                    matches!(
                        record.status.as_str(),
                        "queued" | "preflight" | "writing" | "rolling_back"
                    )
                })
            })
            .count();
        if running >= 8 {
            return Err(ServiceError::new(
                "busy",
                "Mutation queue is full; inspect existing operations before retrying",
            ));
        }
        let id = opaque("operation")?;
        let operation = Arc::new(Operation {
            record: Mutex::new(OperationRecord {
                id: id.clone(),
                owner: principal.id.clone(),
                key_hash: hash(format!("{}:{key}", principal.id).as_bytes()),
                digest: intent_digest.into(),
                plan_id: opaque("accepted_write")?,
                status: "queued".into(),
                processed: 0,
                total: preview.changes.len(),
                result: None,
                error: None,
                interrupted_phase: None,
                library_root: Some(plan.library_root.clone()),
                accepted_digest: None,
                scope_digest: plan.live.then(|| plan.digest.clone()),
                scope_id: Some(plan_id.into()),
            }),
            cancel: AtomicBool::new(false),
        });
        state.operations.insert(id.clone(), operation.clone());
        if let Err(error) = persist_operations(&self.0.directory, &state) {
            // No worker or receipt has been published yet. Retaining this
            // in-memory queued entry would make the same-key retry reuse an
            // operation that can never run. Leave uncertain on-disk evidence
            // untouched: reopening still follows normal recovery checks.
            state.operations.remove(&id);
            drop(state);
            return Err(error);
        }
        drop(state);
        self.emit(
            "operation_changed",
            json!({"operation":id,"status":"queued"}),
        );
        let service = self.clone();
        let principal = principal.clone();
        let worker_operation = operation.clone();
        #[cfg(test)]
        let refuse_spawn = self.0.fail_next_spawn.swap(false, Ordering::AcqRel);
        #[cfg(not(test))]
        let refuse_spawn = false;
        let spawned = if refuse_spawn {
            Err(std::io::Error::other("injected spawn failure"))
        } else {
            struct WorkerLease(Service);
            impl Drop for WorkerLease {
                fn drop(&mut self) {
                    self.0 .0.write_workers.fetch_sub(1, Ordering::Release);
                }
            }
            self.0.write_workers.fetch_add(1, Ordering::Relaxed);
            let lease = WorkerLease(service.clone());
            std::thread::Builder::new()
                .name("tagnetic-agent-write".into())
                .spawn(move || {
                    let _lease = lease;
                    let completed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        service.execute(principal, plan, worker_operation.clone(), preserve_stage)
                    }));
                    if completed.is_err() {
                        service.worker_failed(&worker_operation, true);
                    }
                })
        };
        if spawned.is_err() {
            self.worker_failed(&operation, false);
            return Ok(json!({"operation":id,"status":"failed_before_write"}));
        }
        Ok(json!({"operation":id,"status":"queued"}))
    }
    fn worker_failed(&self, operation: &Operation, uncertain: bool) {
        // This path also handles poisoned guards after unwinding. It never
        // claims rollback or replays the accepted intent automatically.
        let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        {
            let mut record = operation.record.lock().unwrap_or_else(|p| p.into_inner());
            record.interrupted_phase = Some(record.status.clone());
            record.status = if uncertain {
                "recovery_required"
            } else {
                "failed_before_write"
            }
            .into();
            record.error = Some(ServiceError::new(
                if uncertain {
                    "worker_panicked"
                } else {
                    "worker_unavailable"
                },
                if uncertain {
                    "The write worker panicked; inspect the journal and affected files before new writes"
                } else {
                    "The worker could not start; no files were written"
                },
            ));
        }
        if uncertain {
            state.recovery_required = true;
        }
        if persist_operations(&self.0.directory, &state).is_err() {
            state.recovery_required = true;
            let mut record = operation.record.lock().unwrap_or_else(|p| p.into_inner());
            record.status = "recovery_required".into();
        }
        drop(state);
        let mut terminal=operation.record.lock().ok().map(|record|json!({"completed":true,"operation":record.id,"status":record.status,"processed":record.processed,"total":record.total,"recovery_required":record.status=="recovery_required"})).unwrap_or_else(||json!({"completed":true,"recovery_required":true}));
        terminal["worker_failed"] = json!(true);
        self.emit("operation_changed", terminal);
    }
    fn execute(
        &self,
        principal: Principal,
        plan: SealedPlan,
        operation: Arc<Operation>,
        preserve_stage: bool,
    ) {
        let mutation_permit = lock(&self.0.mutation);
        let result = (|| -> ServiceResult<Value> {
            if let Err(error) = &mutation_permit {
                return Err(error.clone());
            }
            if lock(&self.0.state)?.recovery_required {
                return Err(ServiceError::new(
                    "recovery_required",
                    "A prior operation requires recovery before queued writes may start",
                ));
            }
            self.grant(&principal, "write")?;
            if operation.cancel.load(Ordering::Acquire) {
                return Err(ServiceError::new("cancelled", "Cancelled before mutation"));
            }
            {
                let mut record = lock(&operation.record)?;
                record.status = "preflight".into();
            }
            let grant = self.grant(&principal, "write")?;
            let mut app_guard = lock(&self.0.app)?;
            let app = app_guard.as_mut().ok_or_else(no_library)?;
            let (descriptor, mut accepted, manual, manual_revision) = {
                let state = lock(&self.0.state)?;
                self.grant_in_state(&state, &principal, "write")?;
                let descriptor = if plan.live {
                    state
                        .plans
                        .get(&plan.id)
                        .filter(|p| p.owner == principal.id)
                        .cloned()
                        .ok_or_else(missing_handle)?
                } else {
                    plan.clone()
                };
                let accepted = if descriptor.live {
                    state
                        .manual_plan
                        .as_ref()
                        .map(|current| {
                            super::staging::filtered(current, |key| descriptor.scope.contains(key))
                        })
                        .unwrap_or_else(|| super::staging::filtered(&descriptor.plan, |_| false))
                } else {
                    descriptor.plan.clone()
                };
                (
                    descriptor,
                    accepted,
                    state.manual_plan.clone(),
                    state.manual_revision,
                )
            };
            self.validate_plan(&principal, &grant, &accepted, true)?;
            check_locked_fields(app, &accepted)?;
            for change in &accepted.changes {
                for path in std::iter::once(change.path.as_str())
                    .chain(change.sidecar_renames.iter().map(|(from, _)| from.as_str()))
                {
                    let expected=descriptor.identities.get(path).ok_or_else(||ServiceError::new("scope_changed","Current effects require an identity outside the original authorized scope"))?;
                    if &Identity::read(Path::new(path))? != expected {
                        return Err(ServiceError::new("stale_file","An authorized file changed or was replaced outside a known application write"));
                    }
                }
            }
            let stable_paths = accepted
                .changes
                .iter()
                .all(|change| change.rename_to.is_none() && change.sidecar_renames.is_empty());
            if preserve_stage && !stable_paths {
                return Err(ServiceError::invalid(
                    "Quick Write requires unchanged paths",
                ));
            }
            let applied_atoms = super::staging::atoms(&accepted)?;
            if !stable_paths {
                let remaining = manual.as_ref().map(|current| {
                    super::staging::filtered(current, |key| !applied_atoms.contains_key(key))
                });
                if accepted
                    .changes
                    .iter()
                    .filter(|change| change.rename_to.is_some() && !change.copy)
                    .any(|moved| {
                        remaining.as_ref().is_some_and(|other| {
                            other.changes.iter().any(|change| change.path == moved.path)
                        })
                    })
                {
                    return Err(ServiceError::conflict("This move would orphan other pending fields on the same file; include those fields in the shared scope or apply them first"));
                }
            }
            #[derive(Serialize)]
            struct AcceptedDigest<'a> {
                identities: &'a BTreeMap<String, Identity>,
                plan: &'a PlanDto,
                scope_digest: &'a str,
            }
            let accepted_digest = super::json_accounting::digest(&AcceptedDigest {
                identities: &descriptor.identities,
                plan: &accepted,
                scope_digest: &descriptor.digest,
            })?;
            let (operation_id, mut accepted_id) = {
                let record = lock(&operation.record)?;
                (record.id.clone(), record.plan_id.clone())
            };
            let written = accepted
                .changes
                .iter()
                .map(|change| PathBuf::from(&change.path))
                .collect::<Vec<_>>();
            let saved_atoms = if preserve_stage {
                BTreeMap::new()
            } else {
                applied_atoms
            };
            let ssh = self.0.ssh_owner.is_some();
            let mut connection_order = None;
            if ssh && !accepted.changes.is_empty() {
                connection_order = self.reserve_ssh_history_order()?;
                self.checkpoint_ssh_stage()?;
                let manifest = super::recovery::SshApplyManifest::new(
                    (&operation_id, &accepted_id),
                    &accepted_digest,
                    app.library_root(),
                    (manual_revision, manual.as_ref()),
                    &written,
                    &saved_atoms,
                    connection_order,
                )?;
                accepted_id = manifest.persist(&self.0.directory)?;
            }
            accepted.description = format!(
                "{} · MCP draft {}",
                accepted
                    .description
                    .split(" · MCP draft ")
                    .next()
                    .unwrap_or("Staged edits"),
                accepted_id
            );
            {
                let mut record = lock(&operation.record)?;
                record.accepted_digest = Some(accepted_digest.clone());
                record.total = accepted.changes.len();
            }
            if accepted.changes.is_empty() {
                return Ok(json!({"files":0,"no_changes":true,"accepted_digest":accepted_digest}));
            }
            {
                let mut record = lock(&operation.record)?;
                record.plan_id = accepted_id;
                record.status = "writing".into();
            }
            self.persist_operations()?;
            let mut files = FileProgress::new(&accepted);
            let started = std::time::Instant::now();
            let mut progress = |progress: &tagrex_core::plan::ApplyProgress| {
                if self.write_is_authorized(&principal).is_err() {
                    operation.cancel.store(true, Ordering::Release);
                }
                let update = files.observe(progress, started.elapsed());
                if update.changed {
                    if let Ok(mut record) = operation.record.lock() {
                        record.processed = update.processed;
                    }
                }
                if update.emit {
                    self.emit("operation_changed",json!({"operation":operation_id,"processed":update.processed,"total":update.total}));
                }
            };
            let (batch, tracks) = if stable_paths {
                let written = app.with_write_scope(&grant.roots, |app| {
                    app.quick_write_with(&accepted, None, &mut progress, &operation.cancel)
                })?;
                (written.batch, Some(written.tracks))
            } else {
                (
                    app.with_write_scope(&grant.roots, |app| {
                        app.apply_with(&accepted, &mut progress, &operation.cancel)
                    })?,
                    None,
                )
            };
            #[cfg(test)]
            if self.0.panic_after_apply.swap(false, Ordering::AcqRel) {
                panic!("injected panic after native apply before receipt");
            }
            let before_completion = lock(&self.0.state)?.manual_revision;
            let completion = self.complete_shared_apply_with_app(
                app,
                &saved_atoms,
                &written,
                Some(manual_revision),
            );
            if ssh {
                completion.and_then(|_| self.checkpoint_ssh_stage_for_group(Some(&operation_id)))
                    .map_err(|error| ServiceError::new(
                        "recovery_required",
                        format!("The media write completed but the server stage could not be checkpointed: {}", error.message),
                    ))?;
            } else if let Err(error) = completion {
                self.emit(
                    "shared_stage_refresh_failed",
                    json!({"message":error.message,"saved":true}),
                );
            }
            lock(&self.0.state)?.redo_revision += 1;
            if let Some(tracks) = tracks {
                self.emit("write_completed",json!({"tracks":tracks,"manual_revision":manual_revision,"manual_rebased":false,"manual_changed":before_completion!=manual_revision,"shared_staging":true,"current_manual_revision":lock(&self.0.state)?.manual_revision}));
            } else {
                self.emit("session_changed", json!({"refresh":true}));
            }
            let mut receipt = json!({"batch":batch,"files":accepted.changes.len(),"accepted_digest":accepted_digest});
            if let Some(order) = connection_order {
                receipt["connection_order"] = json!(order);
            }
            Ok(receipt)
        })();
        let mut requires_recovery = false;
        if let Ok(mut record) = operation.record.lock() {
            match result {
                Ok(value) => {
                    record.status = "succeeded".into();
                    record.processed = record.total;
                    record.result = Some(value);
                }
                Err(error) => {
                    let message = error.message.to_lowercase();
                    let cancelled =
                        error.code == "cancelled" || error.code == "cancelled_and_restored";
                    requires_recovery = error.code == "recovery_required"
                        || (message.contains("rollback of batch") && message.contains("failed"));
                    if requires_recovery {
                        record.interrupted_phase = Some(record.status.clone());
                    }
                    record.status = if requires_recovery {
                        "recovery_required"
                    } else if cancelled {
                        "cancelled_and_restored"
                    } else {
                        "failed"
                    }
                    .into();
                    record.error = Some(error);
                }
            }
        }
        // Never acquire state while holding an operation-record guard: durable
        // persistence deliberately takes those locks in the opposite direction.
        if requires_recovery {
            if let Ok(mut state) = self.0.state.lock() {
                state.recovery_required = true;
            }
        }
        if let Err(error) = self.persist_operations() {
            if let Ok(mut record) = operation.record.lock() {
                if record.owner == SSH_OWNER_ID
                    && record.status == "succeeded"
                    && record
                        .result
                        .as_ref()
                        .is_some_and(|result| result["batch"]["id"].is_i64())
                {
                    record.interrupted_phase = Some("writing".into());
                }
                record.status = "recovery_required".into();
                record.error = Some(error);
            }
            if let Ok(mut state) = self.0.state.lock() {
                state.recovery_required = true;
            }
        }
        let terminal=operation.record.lock().ok().map(|record|json!({"completed":true,"operation":record.id,"status":record.status,"processed":record.processed,"total":record.total})).unwrap_or_else(||json!({"completed":true}));
        self.emit("operation_changed", terminal);
    }
    fn write_is_authorized(&self, principal: &Principal) -> ServiceResult<()> {
        self.check_grant(principal, "write")
    }
    fn persist_operations(&self) -> ServiceResult<()> {
        persist_operations(&self.0.directory, &*lock(&self.0.state)?)
    }
    fn history_mutation(
        &self,
        principal: &Principal,
        tool: &str,
        args: &Value,
    ) -> ServiceResult<Value> {
        self.grant(principal, "history")?;
        let grant = self.grant(principal, "write")?;
        let operation_id = required(args, "operation")?;
        let _mutation = lock(&self.0.mutation)?;
        let operation = lock(&self.0.state)?
            .operations
            .get(operation_id)
            .cloned()
            .ok_or_else(missing_handle)?;
        let (owner, batch, plan_id, undone, redo_token) = {
            let record = lock(&operation.record)?;
            (
                record.owner.clone(),
                record
                    .result
                    .as_ref()
                    .and_then(|v| v.get("batch"))
                    .and_then(|v| v.get("id"))
                    .and_then(Value::as_i64),
                record.plan_id.clone(),
                record
                    .result
                    .as_ref()
                    .and_then(|v| v.get("undone"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                record
                    .result
                    .as_ref()
                    .and_then(|v| v.get("redo_token"))
                    .and_then(Value::as_str)
                    .map(String::from),
            )
        };
        if owner != principal.id {
            return Err(denied());
        }
        let batch =
            batch.ok_or_else(|| ServiceError::invalid("Operation has no committed batch"))?;
        if lock(&self.0.state)?.recovery_required {
            return Err(ServiceError::new(
                "recovery_required",
                "Use the trusted recovery panel before changing history",
            ));
        }
        self.grant(principal, "write")?;
        let mut app_guard = lock(&self.0.app)?;
        let app = app_guard.as_mut().ok_or_else(no_library)?;
        let ssh_owner = principal.id == SSH_OWNER_ID;
        let mut reviewed = self
            .0
            .ssh_owner
            .as_ref()
            .filter(|_| ssh_owner)
            .map(|owner| lock(&owner.reviewed_files))
            .transpose()?;
        let mut state = lock(&self.0.state)?;
        // The App may have been busy since the earlier grant check. History
        // already owns this state lock through mutation, so validate at that
        // actual boundary rather than performing Undo and denying only its result.
        self.grant_in_state(&state, principal, "history")?;
        self.grant_in_state(&state, principal, "write")?;
        let redo = tool == "history.redo";
        let undo_mode = match args.get("mode").and_then(Value::as_str) {
            None | Some("strict") => tagrex_core::plan::UndoMode::Strict,
            Some("keep_changed") if ssh_owner => tagrex_core::plan::UndoMode::KeepChanged,
            Some("overwrite") if ssh_owner => tagrex_core::plan::UndoMode::Overwrite,
            _ => return Err(ServiceError::invalid("Unsupported history conflict action")),
        };
        let expected = args.get("redo_revision").and_then(Value::as_u64);
        if redo
            && (expected != Some(app.redo_revision())
                || !undone
                || redo_token.is_none()
                || redo_token != app.redo_token())
        {
            return Err(ServiceError::conflict(
                "This operation is no longer the current top Redo entry; inspect history again",
            ));
        }
        let mut rebase = Vec::new();
        if let Some(stage) = state
            .manual_plan
            .as_ref()
            .filter(|plan| !plan.changes.is_empty())
        {
            if !ssh_owner {
                return Err(ServiceError::conflict(
                    "Finish the human's staged plan before changing history",
                ));
            }
            if redo || !undone {
                let (paths, moving) = if redo {
                    (app.redo_scope(), app.redo_moves_files())
                } else {
                    app.undo_scope(batch)?
                };
                let touched: BTreeSet<_> = paths.iter().map(PathBuf::as_path).collect();
                for change in &stage.changes {
                    let source = Path::new(&change.path);
                    if moving
                        && (touched.contains(source)
                            || change
                                .rename_to
                                .as_deref()
                                .is_some_and(|target| touched.contains(Path::new(target))))
                    {
                        return Err(ServiceError::conflict("This history entry moves a staged file. Apply or clear that file's edits first."));
                    }
                    if touched.contains(source) {
                        let before = reviewed.as_ref().and_then(|files| files.get(&change.path));
                        if before != Some(&Identity::read(source)?) {
                            return Err(ServiceError::new(
                                "stale_file",
                                "A staged track changed before this history action.",
                            ));
                        }
                        rebase.push(source.to_owned());
                    }
                }
            }
        }
        if ssh_owner && !redo && undone {
            return Ok(json!({"undone":batch,"reused":true}));
        }
        if redo {
            for path in app.redo_scope() {
                destination(&grant, &path)?;
            }
        } else if let Some(plan) = state.plans.get(&plan_id) {
            for change in &plan.plan.changes {
                destination(&grant, Path::new(&change.path))?;
                if let Some(target) = &change.rename_to {
                    destination(&grant, Path::new(target))?;
                }
            }
        } else {
            let (damaged, batches) = app.recovery_batches(&plan_id)?;
            let evidence = batches.iter().find(|b| b.id == batch).ok_or_else(|| {
                ServiceError::new(
                    "expired_plan",
                    "The native journal cannot prove this receipt's exact batch",
                )
            })?;
            if damaged {
                return Err(ServiceError::new(
                    "recovery_required",
                    "Inspect the replaced journal before Undo",
                ));
            }
            for path in &evidence.paths {
                destination(&grant, path)?;
            }
        }
        if tool == "history.undo" && undone {
            return Ok(json!({"undone":batch,"reused":true}));
        }
        let action_order = if ssh_owner {
            self.reserve_ssh_history_order()?
        } else {
            None
        };
        {
            let mut record = lock(&operation.record)?;
            record.status = if redo { "redoing" } else { "undoing" }.into();
            if ssh_owner && !redo {
                if let Some(saved) = record.result.as_mut() {
                    saved["undo_rebase_pending"] = json!(!rebase.is_empty());
                    saved["undo_order"] = json!(action_order);
                }
            }
        }
        persist_operations(&self.0.directory, &state)?;
        let outcome: ServiceResult<Value> = if tool == "history.undo" {
            app.with_write_scope(&grant.roots, |app| {
                if ssh_owner {
                    app.undo_keyed(batch, &format!("{operation_id}:{batch}"), undo_mode)
                } else {
                    app.undo(batch)
                }
            })
            .map(|report| json!({"undone":batch,"report":report}))
            .map_err(ServiceError::from)
        } else {
            app.with_write_scope(&grant.roots, |app| app.redo_with(&mut |_| {}))
                .map(|batch| json!({"batch":batch}))
                .map_err(ServiceError::from)
        };
        let result = match outcome {
            Ok(value) => value,
            Err(error) => {
                {
                    let mut record = lock(&operation.record)?;
                    let preflight = if ssh_owner {
                        error.code == "undo_conflict"
                    } else {
                        matches!(
                            error.code.as_str(),
                            "stale_file" | "permission_denied" | "collision"
                        )
                    };
                    if !preflight {
                        record.interrupted_phase = Some(record.status.clone());
                    }
                    record.status = if preflight {
                        "history_refused"
                    } else {
                        "recovery_required"
                    }
                    .into();
                    record.error = Some(error.clone());
                    if !preflight {
                        state.recovery_required = true;
                    }
                }
                persist_operations(&self.0.directory, &state)?;
                return Err(error);
            }
        };
        if !rebase.is_empty() {
            drop(state);
            drop(reviewed.take());
            let refreshed = self
                .complete_shared_apply_with_app(app, &BTreeMap::new(), &rebase, None)
                .and_then(|_| self.checkpoint_ssh_stage());
            state = lock(&self.0.state)?;
            if let Err(error) = refreshed {
                state.recovery_required = true;
                let error = ServiceError::new(
                    "recovery_required",
                    format!(
                        "History changed on disk but staging could not be refreshed: {}",
                        error.message
                    ),
                );
                {
                    let mut record = lock(&operation.record)?;
                    record.interrupted_phase = Some(record.status.clone());
                    record.status = "recovery_required".into();
                    record.error = Some(error.clone());
                }
                persist_operations(&self.0.directory, &state)?;
                return Err(error);
            }
        }
        state.redo_revision += 1;
        {
            let mut record = lock(&operation.record)?;
            record.status = "succeeded".into();
            if let Some(saved) = record.result.as_mut() {
                saved["undone"] = json!(!redo);
                if let Some(values) = saved.as_object_mut() {
                    values.remove("undo_rebase_pending");
                }
                saved["redo_token"] = json!(app.redo_token());
                if redo {
                    if let Some(order) = action_order {
                        saved["connection_order"] = json!(order);
                    }
                    if let Some(batch) = result.get("batch") {
                        saved["batch"] = batch.clone();
                    }
                }
            }
        }
        persist_operations(&self.0.directory, &state)?;
        drop(state);
        drop(app_guard);
        self.emit("session_changed", json!({"refresh":true}));
        Ok(result)
    }
}
/// Conservative retained-memory estimate for the identity map and live scope a
/// sealed draft keeps alongside its serialized plan. Both are owned per key and
/// survive even when a live projection's plan is filtered to nothing, so the
/// 128 MiB draft budget would otherwise miss them.
fn retained_overhead<'a>(
    identity_paths: impl Iterator<Item = (&'a str, &'a Path)>,
    scope: &BTreeSet<super::staging::StageKey>,
) -> usize {
    let identities = identity_paths.fold(0usize, |total, (key, canonical)| {
        total
            .saturating_add(key.len())
            .saturating_add(canonical.as_os_str().len())
            .saturating_add(std::mem::size_of::<Identity>())
            .saturating_add(64)
    });
    let scoped = scope.iter().fold(0usize, |total, key| {
        total
            .saturating_add(key.path.len())
            .saturating_add(key.field.len())
            .saturating_add(64)
    });
    identities.saturating_add(scoped)
}
fn persist_operations(directory: &Path, state: &State) -> ServiceResult<()> {
    let records = state
        .operations
        .values()
        .map(|op| lock(&op.record).map(|r| r.clone()))
        .collect::<ServiceResult<Vec<_>>>()?;
    write_json(&directory.join("operations.json"), &records)
}
impl Service {
    pub(super) fn validate_plan(
        &self,
        principal: &Principal,
        grant: &Grant,
        plan: &PlanDto,
        mutation: bool,
    ) -> ServiceResult<()> {
        if plan.prune_empty_dirs && (self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID) {
            return Err(ServiceError::new(
                "permission_denied",
                "Directory pruning is not an implicit part of an agent move",
            ));
        }
        validate_plan_paths(grant, plan, mutation)
    }
}

fn validate_plan_paths(grant: &Grant, plan: &PlanDto, mutation: bool) -> ServiceResult<()> {
    if plan.changes.len() > grant.max_files {
        return Err(ServiceError::new(
            "quota",
            "Plan exceeds granted file budget",
        ));
    }
    for change in &plan.changes {
        permitted(grant, Path::new(&change.path), mutation)?;
        if change.tag_changes.iter().any(|c| c.invalid) {
            return Err(ServiceError::invalid("Plan includes invalid tag values"));
        }
        if !grant.fields.is_empty() {
            for change in &change.tag_changes {
                if !grant.fields.contains(&change.field) {
                    return Err(denied());
                }
            }
            if change.cover_change.is_some() && !grant.fields.contains("artwork") {
                return Err(denied());
            }
            if change.rename_to.is_some() && !grant.fields.contains("filename") {
                return Err(denied());
            }
            if !change.block_changes.is_empty() {
                return Err(ServiceError::new(
                    "permission_denied",
                    "Whole tag-block changes require an unrestricted field grant",
                ));
            }
        }
        if mutation && !grant.write_files.is_empty() && change.rename_to.is_some() {
            return Err(ServiceError::new("permission_denied","Path-changing writes require a root workflow grant, not an exact-file metadata grant"));
        }
        if let Some(target) = &change.rename_to {
            destination(grant, Path::new(target))?;
        }
        for (source, target) in &change.sidecar_renames {
            permitted(grant, Path::new(source), mutation)?;
            destination(grant, Path::new(target))?;
        }
    }
    Ok(())
}
pub(super) fn describe_live(
    state: &State,
    scope: &SealedPlan,
    offset: usize,
    limit: usize,
) -> Value {
    if !scope.live {
        return describe(scope, offset, limit);
    }
    let mut current = scope.clone();
    current.plan = state
        .manual_plan
        .as_ref()
        .map(|plan| super::staging::filtered(plan, |key| scope.scope.contains(key)))
        .unwrap_or_else(|| super::staging::filtered(&scope.plan, |_| false));
    current.plan.description = scope.plan.description.clone();
    current.plan.locked_skipped = scope.plan.locked_skipped.clone();
    current.plan.unrendered = scope.plan.unrendered.clone();
    let mut result = describe(&current, offset, limit);
    result["scope_digest"] = json!(scope.digest);
    result["live_revision"] = json!(state.manual_revision);
    result["live"] = json!(true);
    result
}
impl Service {
    pub(super) fn refresh_live_identities(&self, paths: &[PathBuf]) -> ServiceResult<()> {
        let identities = paths
            .iter()
            .filter(|path| path.exists())
            .map(|path| {
                Identity::read(path).map(|identity| (path.to_string_lossy().into_owned(), identity))
            })
            .collect::<ServiceResult<BTreeMap<_, _>>>()?;
        self.update_live_identities(&identities)
    }

    pub(super) fn update_live_identities(
        &self,
        identities: &BTreeMap<String, Identity>,
    ) -> ServiceResult<()> {
        if let Some(owner) = &self.0.ssh_owner {
            let mut reviewed = lock(&owner.reviewed_files)?;
            for (path, identity) in identities {
                if let Some(existing) = reviewed.get_mut(path) {
                    *existing = identity.clone();
                }
            }
        }
        let mut state = lock(&self.0.state)?;
        for plan in state.plans.values_mut().filter(|plan| plan.live) {
            for (path, identity) in identities {
                if plan.identities.contains_key(path) {
                    plan.identities.insert(path.clone(), identity.clone());
                }
            }
        }
        Ok(())
    }
}

pub(super) fn describe(plan: &SealedPlan, offset: usize, limit: usize) -> Value {
    let rows:Vec<_>=plan.plan.changes.iter().skip(offset).take(limit).map(|c|json!({"path":c.path,"rename_to":c.rename_to,"copy":c.copy,"tags":c.tag_changes,"artwork":c.cover_change.as_ref().map(|v|super::artwork_policy::artwork_diff(v,&plan.plan.cover_assets)),"blocks":c.block_changes.iter().map(|b|json!({"kind":b.kind,"lost_fields":b.lost_fields,"lost_pictures":b.lost_pictures,"exact":b.exact})).collect::<Vec<_>>(),"sidecar_renames":c.sidecar_renames})).collect();
    json!({"draft":plan.id,"digest":plan.digest,"description":plan.plan.description,"files":plan.plan.changes.len(),"changes":rows,"offset":offset,"next_offset":(offset+rows.len()<plan.plan.changes.len()).then_some(offset+rows.len()),"locked_skipped":plan.plan.locked_skipped,"unrendered":plan.plan.unrendered})
}
pub(super) fn merge(mut previous: PlanDto, mut next: PlanDto) -> ServiceResult<PlanDto> {
    // Keep shared image buffers shared: JSON roundtrips copied every image and
    // linear row lookup made successive large stages quadratic.
    let mut assets = previous
        .cover_assets
        .iter()
        .enumerate()
        .map(|(i, asset)| (asset.clone(), i))
        .collect::<HashMap<_, _>>();
    let mut remap = Vec::with_capacity(next.cover_assets.len());
    for asset in &next.cover_assets {
        let key = asset.clone();
        let index = *assets.entry(key).or_insert_with(|| {
            previous.cover_assets.push(asset.clone());
            previous.cover_assets.len() - 1
        });
        remap.push(index);
    }
    for change in &mut next.changes {
        let update = |cover: &mut tagrex_commands::CoverArtDto| -> ServiceResult<()> {
            if let Some(index) = cover.data_ref {
                cover.data_ref = Some(
                    *remap
                        .get(index)
                        .ok_or_else(|| ServiceError::invalid("Invalid artwork reference"))?,
                );
            }
            Ok(())
        };
        if let Some(cover) = &mut change.cover_change {
            for cover in cover.old.iter_mut().chain(&mut cover.new) {
                update(cover)?;
            }
        }
        for block in &mut change.block_changes {
            for content in block.old.iter_mut().chain(&mut block.new) {
                for cover in &mut content.covers {
                    update(cover)?;
                }
            }
        }
    }
    let mut positions = previous
        .changes
        .iter()
        .enumerate()
        .map(|(i, change)| (change.path.clone(), i))
        .collect::<HashMap<_, _>>();
    for incoming in next.changes {
        if let Some(index) = positions.get(&incoming.path).copied() {
            let current = &mut previous.changes[index];
            for field in incoming.tag_changes {
                if let Some(old) = current
                    .tag_changes
                    .iter_mut()
                    .find(|f| f.field == field.field)
                {
                    old.new = field.new;
                    old.invalid = field.invalid;
                } else {
                    current.tag_changes.push(field);
                }
            }
            if incoming.cover_change.is_some() {
                current.cover_change = incoming.cover_change;
            }
            if incoming.rename_to.is_some() {
                current.rename_to = incoming.rename_to;
                current.copy = incoming.copy;
                current.rename_root = incoming.rename_root;
                current.sidecar_renames = incoming.sidecar_renames;
                current.folder_extras = incoming.folder_extras;
                current.creates_folder = incoming.creates_folder;
            }
            for block in incoming.block_changes {
                if let Some(old) = current
                    .block_changes
                    .iter_mut()
                    .find(|b| b.kind == block.kind)
                {
                    *old = block;
                } else {
                    current.block_changes.push(block);
                }
            }
        } else {
            positions.insert(incoming.path.clone(), previous.changes.len());
            previous.changes.push(incoming);
        }
    }
    previous.description = next.description;
    previous.message = next.message;
    previous.notes.extend(next.notes);
    previous.locked_skipped.extend(next.locked_skipped);
    previous.unrendered.extend(next.unrendered);
    prune_empty_changes(&mut previous);
    Ok(previous)
}
fn prune_empty_changes(plan: &mut PlanDto) {
    for change in &mut plan.changes {
        change.tag_changes.retain(|field| {
            field.invalid
                || field.old.as_deref().unwrap_or("") != field.new.as_deref().unwrap_or("")
        });
    }
    plan.changes.retain(|change| {
        !change.tag_changes.is_empty()
            || change.rename_to.is_some()
            || change.cover_change.is_some()
            || !change.block_changes.is_empty()
            || !change.sidecar_renames.is_empty()
    });
}

// Shared only with the trusted recovery module, never exposed as an MCP tool.
pub(super) fn persist_recovery_operations(directory: &Path, state: &State) -> ServiceResult<()> {
    persist_operations(directory, state)
}

#[cfg(test)]
mod progress_tests {
    use super::*;
    use std::time::{Duration, Instant};
    use tagrex_core::plan::{ApplyProgress, ApplyStep};

    fn sample_plan(changes: Value) -> PlanDto {
        serde_json::from_value(json!({"description":"Progress fixture","message":null,"notes":[],"changes":changes,"locked_skipped":[],"unrendered":[]})).unwrap()
    }
    fn tag_change(path: &str) -> Value {
        json!({"path":path,"rename_to":null,"tag_changes":[{"field":"title","old":null,"new":"Changed","invalid":false}]})
    }
    fn signal(path: &str, done: usize, completed: Option<ApplyStep>) -> ApplyProgress {
        ApplyProgress {
            done,
            total: 100_000,
            path: PathBuf::from(path),
            completed,
        }
    }
    #[test]
    fn preflight_and_sidecars_never_count_as_completed_media_files() {
        let mut moved = tag_change("move.wav");
        moved["rename_to"] = json!("moved.wav");
        moved["sidecar_renames"] = json!([["move.lrc", "moved.lrc"]]);
        let plan = sample_plan(json!([tag_change("tags.wav"), moved]));
        let mut tracker = FileProgress::new(&plan);
        assert_eq!(
            tracker
                .observe(&signal("tags.wav", 8, None), Duration::ZERO)
                .processed,
            0
        );
        assert_eq!(
            tracker
                .observe(
                    &signal("move.wav", 9, Some(ApplyStep::Tags)),
                    Duration::ZERO
                )
                .processed,
            0
        );
        assert_eq!(
            tracker
                .observe(
                    &signal("move.lrc", 10, Some(ApplyStep::Transfer)),
                    Duration::ZERO
                )
                .processed,
            0
        );
        let first = tracker.observe(
            &signal("tags.wav", 11, Some(ApplyStep::Tags)),
            Duration::ZERO,
        );
        assert_eq!(first.processed, 1);
        assert!(
            first.emit,
            "The first confirmed file must bypass throttling"
        );
        let duplicate = tracker.observe(
            &signal("tags.wav", 12, Some(ApplyStep::Tags)),
            Duration::ZERO,
        );
        assert_eq!(duplicate.processed, 1);
        assert!(!duplicate.changed);
        assert!(!duplicate.emit);
        let last = tracker.observe(
            &signal("move.wav", 13, Some(ApplyStep::Transfer)),
            Duration::ZERO,
        );
        assert_eq!(last.processed, 2);
        assert_eq!(last.total, 2);
        assert!(last.emit, "The last confirmed file must bypass throttling");
    }
    #[test]
    fn a_copy_with_metadata_finishes_only_after_its_tags_are_written() {
        let mut copied = tag_change("copy.wav");
        copied["rename_to"] = json!("copied.wav");
        copied["copy"] = json!(true);
        let plan = sample_plan(json!([copied]));
        let mut tracker = FileProgress::new(&plan);
        assert_eq!(
            tracker
                .observe(
                    &signal("copy.wav", 4, Some(ApplyStep::Transfer)),
                    Duration::ZERO
                )
                .processed,
            0
        );
        assert_eq!(
            tracker
                .observe(
                    &signal("copy.wav", 5, Some(ApplyStep::Tags)),
                    Duration::ZERO
                )
                .processed,
            1
        );
    }
    #[test]
    fn a_hundred_thousand_fast_files_emit_a_bounded_time_based_stream() {
        let count = 100_000;
        let changes = (0..count)
            .map(|i| tag_change(&format!("{i}.wav")))
            .collect::<Vec<_>>();
        let plan = sample_plan(json!(changes));
        let mut tracker = FileProgress::new(&plan);
        let mut emitted = Vec::new();
        for (index, change) in plan.changes.iter().enumerate() {
            let now = Duration::from_micros(index as u64 * 10);
            for completed in [None, None, Some(ApplyStep::Tags)] {
                let update = tracker.observe(&signal(&change.path, count + index, completed), now);
                assert!(update.processed <= update.total);
                if update.emit {
                    emitted.push(update.processed);
                }
            }
        }
        assert_eq!(tracker.processed, count);
        assert_eq!(emitted.first(), Some(&0));
        assert_eq!(emitted.get(1), Some(&1));
        assert_eq!(emitted.last(), Some(&count));
        assert!(
            emitted.len() <= 23,
            "{} IPC notifications for a one-second burst",
            emitted.len()
        );
    }
    #[test]
    fn genuine_two_wav_apply_reports_files_instead_of_native_step_counts() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");
        fs::create_dir_all(&media).unwrap();
        let paths = (0..2)
            .map(|index| {
                let path = media.join(format!("{index}.wav"));
                write_wav(&path);
                path
            })
            .collect::<Vec<_>>();
        let mut app = App::open(&media, &dir.path().join("journal.sqlite")).unwrap();
        let edits = paths
            .iter()
            .map(|path| TagEditDto {
                path: path.to_string_lossy().into_owned(),
                field: "title".into(),
                value: Some("Written".into()),
            })
            .collect::<Vec<_>>();
        let plan = app.preview_tag_edits(&edits).unwrap();
        let mut tracker = FileProgress::new(&plan);
        let mut native_max = 0;
        let mut counts = Vec::new();
        app.apply_with(
            &plan,
            &mut |progress| {
                native_max = native_max.max(progress.done);
                let update = tracker.observe(progress, Duration::ZERO);
                counts.push(update.processed);
                assert_eq!(update.total, 2);
                assert!(update.processed <= 2);
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(
            native_max > 2,
            "Fixture must actually reproduce step counts exceeding the file count"
        );
        assert_eq!(counts.first(), Some(&0));
        assert_eq!(counts.last(), Some(&2));
        assert_eq!(
            counts.iter().copied().collect::<BTreeSet<_>>(),
            [0, 1, 2].into()
        );
    }
    fn write_wav(path: &Path) {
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
        fs::write(path, bytes).unwrap();
    }
    #[test]
    fn an_unemitted_progress_callback_still_enforces_expired_authorization() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");
        fs::create_dir_all(&media).unwrap();
        let paths = (0..2)
            .map(|index| {
                let path = media.join(format!("{index}.wav"));
                write_wav(&path);
                path
            })
            .collect::<Vec<_>>();
        let before = paths
            .iter()
            .map(|path| fs::read(path).unwrap())
            .collect::<Vec<_>>();
        let app = App::open(&media, &dir.path().join("journal.sqlite")).unwrap();
        let service =
            Service::new(Arc::new(Mutex::new(Some(app))), dir.path().join("service")).unwrap();
        service.set_enabled(true).unwrap();
        let pairing = service
            .pair_client(
                "Progress expiry fixture".into(),
                Grant {
                    roots: vec![media],
                    actions: ["read", "stage", "write"]
                        .into_iter()
                        .map(String::from)
                        .collect(),
                    ..Grant::default()
                },
            )
            .unwrap();
        let principal = service.authenticate(&pairing.credential).unwrap();
        let (started, ready) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let wait = Mutex::new(wait);
        let blocked = AtomicBool::new(false);
        service
            .set_event_sink(Arc::new(move |event, detail| {
                if event == "operation_changed"
                    && detail.get("processed") == Some(&json!(0))
                    && !blocked.swap(true, Ordering::AcqRel)
                {
                    started.send(()).unwrap();
                    wait.lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap();
                }
            }))
            .unwrap();
        let operation=service.call(&principal,"files.write",json!({"paths":paths,"values":{"title":"Never write"},"idempotency_key":"progress-expiry"})).unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        {
            let mut state = service.0.state.lock().unwrap();
            let client = state
                .security
                .clients
                .iter_mut()
                .find(|c| c.id == principal.id)
                .unwrap();
            client.grant.expires_at = Some(now().saturating_sub(1));
        }
        release.send(()).unwrap();
        let id = operation["operation"].as_str().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let status = service.operations().unwrap();
            let record = status["operations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == id)
                .unwrap();
            if record["status"] == "cancelled_and_restored" {
                assert_eq!(record["processed"], 0);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Operation did not cancel: {record}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        for (path, before) in paths.iter().zip(before) {
            assert_eq!(fs::read(path).unwrap(), before);
        }
    }
    #[test]
    fn service_record_and_terminal_events_never_exceed_the_two_real_files() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");
        fs::create_dir_all(&media).unwrap();
        let paths = (0..2)
            .map(|index| {
                let path = media.join(format!("{index}.wav"));
                write_wav(&path);
                path
            })
            .collect::<Vec<_>>();
        let app = App::open(&media, &dir.path().join("journal.sqlite")).unwrap();
        let service =
            Service::new(Arc::new(Mutex::new(Some(app))), dir.path().join("service")).unwrap();
        service.set_enabled(true).unwrap();
        let pairing = service
            .pair_client(
                "Native progress fixture".into(),
                Grant {
                    roots: vec![media],
                    actions: ["read", "stage", "write"]
                        .into_iter()
                        .map(String::from)
                        .collect(),
                    ..Grant::default()
                },
            )
            .unwrap();
        let principal = service.authenticate(&pairing.credential).unwrap();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let observed_events = observed.clone();
        service
            .set_event_sink(Arc::new(move |event, detail| {
                if event == "operation_changed" {
                    observed_events.lock().unwrap().push(detail);
                }
            }))
            .unwrap();
        let operation=service.call(&principal,"files.write",json!({"paths":paths,"values":{"title":"Native counted write"},"idempotency_key":"two-file-counts"})).unwrap();
        let id = operation["operation"].as_str().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let values = service.operations().unwrap();
            let record = values["operations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|record| record["id"] == id)
                .unwrap();
            assert!(record["processed"].as_u64().unwrap() <= 2);
            if record["status"] == "succeeded"
                && observed
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|e| e.get("completed") == Some(&json!(true)))
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Native write did not complete: {record}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        let events = observed.lock().unwrap();
        let counts = events
            .iter()
            .filter_map(|value| value.get("processed").and_then(Value::as_u64))
            .collect::<Vec<_>>();
        assert!(counts.iter().all(|count| *count <= 2));
        assert!(counts.contains(&0));
        assert!(counts.contains(&1));
        assert_eq!(counts.last(), Some(&2));
        assert_eq!(events.first().unwrap()["status"], "queued");
        let last = events.last().unwrap();
        assert_eq!(last["completed"], true);
        assert_eq!(last["status"], "succeeded");
        assert_eq!(last["processed"], 2);
        assert_eq!(last["total"], 2);
    }
}

#[cfg(test)]
mod composition_tests {
    use super::*;
    use base64::Engine;
    use std::time::{Duration, Instant};
    struct Fixture {
        service: Service,
        principal: Principal,
        paths: Vec<PathBuf>,
        _dir: tempfile::TempDir,
    }
    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let media = dir.path().join("media");
            fs::create_dir_all(&media).unwrap();
            let paths = (0..2)
                .map(|index| {
                    let path = media.join(format!("{index}.wav"));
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
                    path
                })
                .collect::<Vec<_>>();
            let mut app = App::open(&media, &dir.path().join("journal.sqlite")).unwrap();
            let initial = paths
                .iter()
                .flat_map(|path| {
                    [("title", "Saved"), ("track", "1"), ("tracktotal", "12")].map(
                        |(field, value)| TagEditDto {
                            path: path.to_string_lossy().into_owned(),
                            field: field.into(),
                            value: Some(value.into()),
                        },
                    )
                })
                .collect::<Vec<_>>();
            let plan = app.preview_tag_edits(&initial).unwrap();
            app.apply(&plan).unwrap();
            let service =
                Service::new(Arc::new(Mutex::new(Some(app))), dir.path().join("service")).unwrap();
            service.set_enabled(true).unwrap();
            let paired = service
                .pair_client(
                    "Composition fixture".into(),
                    Grant {
                        roots: vec![media],
                        actions: ["read", "stage", "write"]
                            .into_iter()
                            .map(String::from)
                            .collect(),
                        ..Grant::default()
                    },
                )
                .unwrap();
            let principal = service.authenticate(&paired.credential).unwrap();
            Self {
                service,
                principal,
                paths,
                _dir: dir,
            }
        }
        fn call(&self, tool: &str, args: Value) -> Value {
            self.service.call(&self.principal, tool, args).unwrap()
        }
        fn draft(&self, values: Value) -> Value {
            self.call(
                "draft.create",
                json!({"paths":[self.paths[0]],"values":values}),
            )
        }
        fn release(&self, first: usize, second: usize, separator: &str) -> String {
            let tracks=(1..=first).map(|n|json!({"position":format!("1{separator}{n:02}"),"disc":1,"title":format!("Disc1 track{n}")})).chain((1..=second).map(|n|json!({"position":format!("2{separator}{n:02}"),"disc":2,"title":format!("Disc2 track{n}")}))).collect::<Vec<_>>();
            let release:ReleaseDto=serde_json::from_value(json!({"id":"fixture-release","artist":"Various","title":"Fixture Album","year":2004,"genres":[],"styles":[],"tracks":tracks,"disc_total":2})).unwrap();
            let id = opaque("release").unwrap();
            self.service.0.state.lock().unwrap().releases.insert(
                id.clone(),
                ReleaseReceipt {
                    owner: self.principal.id.clone(),
                    source: "discogs".into(),
                    release,
                },
            );
            id
        }
        fn asset(&self, color: [u8; 3]) -> Value {
            let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
                2,
                2,
                image::Rgb(color),
            ));
            let mut cursor = std::io::Cursor::new(Vec::new());
            image
                .write_to(&mut cursor, image::ImageFormat::Png)
                .unwrap();
            self.call("artwork.upload",json!({"data_base64":base64::engine::general_purpose::STANDARD.encode(cursor.into_inner())}))
        }
    }
    fn field<'a>(draft: &'a Value, path: &Path, key: &str) -> Option<&'a Value> {
        draft["changes"]
            .as_array()?
            .iter()
            .find(|change| change["path"].as_str() == path.to_str())?["tags"]
            .as_array()?
            .iter()
            .find(|field| field["field"] == key)
    }
    #[test]
    fn explicit_edit_equal_to_saved_removes_previous_desired_field_and_keeps_other_intent() {
        let f = Fixture::new();
        let draft = f.draft(json!({"tracktotal":"25","custom:KEEP":"Pending"}));
        let restored=f.call("draft.create",json!({"paths":[f.paths[0]],"draft":draft["draft"],"edits":[{"path":f.paths[0],"field":"tracktotal","value":"12"}]}));
        assert!(field(&restored, &f.paths[0], "tracktotal").is_none());
        assert_eq!(
            field(&restored, &f.paths[0], "custom:KEEP").unwrap()["new"],
            "Pending"
        );
    }
    #[test]
    fn clear_tags_discards_newly_staged_custom_fields_that_are_not_on_disk() {
        let f = Fixture::new();
        let draft = f.draft(json!({"custom:NEW":"Remove this"}));
        let cleared = f.call(
            "draft.clear_tags",
            json!({"paths":[f.paths[0]],"draft":draft["draft"]}),
        );
        assert!(field(&cleared, &f.paths[0], "custom:NEW").is_none());
        assert_eq!(
            field(&cleared, &f.paths[0], "title").unwrap()["new"],
            Value::Null
        );
    }
    #[test]
    fn fetched_multidisc_totals_override_saved_equal_previous_wrong_totals() {
        let f = Fixture::new();
        let release = f.release(13, 12, ".");
        let wrong = f.draft(json!({"tracktotal":"25"}));
        let imported=f.call("draft.import",json!({"paths":[f.paths[0]],"draft":wrong["draft"],"release":release,"track_indices":[13]}));
        assert!(field(&imported, &f.paths[0], "tracktotal").is_none());
        assert_eq!(field(&imported, &f.paths[0], "disc").unwrap()["new"], "2");
        assert_eq!(
            field(&imported, &f.paths[0], "title").unwrap()["new"],
            "Disc2 track1"
        );
    }
    #[test]
    fn selection_spanning_discs_receives_each_discs_own_track_total() {
        let f = Fixture::new();
        let release = f.release(13, 12, "-");
        let wrong = f.call(
            "draft.create",
            json!({"paths":f.paths,"values":{"tracktotal":"28"}}),
        );
        let imported=f.call("draft.import",json!({"paths":f.paths,"draft":wrong["draft"],"release":release,"track_indices":[0,13]}));
        assert_eq!(
            field(&imported, &f.paths[0], "tracktotal").unwrap()["new"],
            "13"
        );
        assert!(field(&imported, &f.paths[1], "tracktotal").is_none());
    }
    #[test]
    fn actual_second_release_shape_has_fourteen_tracks_per_disc_not_twenty_eight() {
        let f = Fixture::new();
        let receipt = f.release(14, 14, "-");
        let imported = f.call(
            "draft.import",
            json!({"paths":[f.paths[0]],"release":receipt,"track_indices":[15]}),
        );
        assert_eq!(
            field(&imported, &f.paths[0], "tracktotal").unwrap()["new"],
            "14"
        );
        assert_eq!(field(&imported, &f.paths[0], "track").unwrap()["new"], "2");
    }
    #[test]
    fn artwork_revert_to_saved_drops_only_cover_intent_and_keeps_pending_tags() {
        let f = Fixture::new();
        let saved = f.asset([10, 20, 30]);
        let changed = f.asset([30, 20, 10]);
        {
            let state = f.service.0.state.lock().unwrap();
            let cover = state
                .assets
                .get(saved["asset"].as_str().unwrap())
                .unwrap()
                .cover
                .clone();
            drop(state);
            let mut guard = f.service.0.app.lock().unwrap();
            let app = guard.as_mut().unwrap();
            let plan = app
                .preview_cover_set(&[f.paths[0].clone()], &[cover])
                .unwrap();
            app.apply(&plan).unwrap();
        }
        let tags = f.draft(json!({"comment":"Keep my comment"}));
        let staged=f.call("draft.artwork",json!({"paths":[f.paths[0]],"draft":tags["draft"],"asset":changed["asset"],"mode":"replace_all"}));
        let reverted=f.call("draft.artwork",json!({"paths":[f.paths[0]],"draft":staged["draft"],"asset":saved["asset"],"mode":"replace_all"}));
        assert_eq!(reverted["files"], 1);
        assert_eq!(reverted["changes"][0]["artwork"], Value::Null);
        assert_eq!(
            field(&reverted, &f.paths[0], "comment").unwrap()["new"],
            "Keep my comment"
        );
    }
    #[test]
    fn transform_description_uses_latest_named_operation_without_old_draft_lineage() {
        let f = Fixture::new();
        let pending = f.draft(json!({"title":"Title  Feat. Guest"}));
        let first=f.call("draft.transform",json!({"paths":[f.paths[0]],"draft":pending["draft"],"groups":[{"name":"Normalize feat","scope":"title","rules":[{"kind":"replace","from":"Feat.","to":"feat."}]}]}));
        let second=f.call("draft.transform",json!({"paths":[f.paths[0]],"draft":first["draft"],"groups":[{"name":"Tidy spacing","scope":"title","rules":[{"kind":"replace","from":"  ","to":" "}]}]}));
        assert!(second["description"]
            .as_str()
            .unwrap()
            .contains("Tidy spacing"));
        assert!(!second["description"]
            .as_str()
            .unwrap()
            .contains("Normalize feat"));
        assert_eq!(
            field(&second, &f.paths[0], "title").unwrap()["new"],
            "Title feat. Guest"
        );
    }
    #[test]
    fn a_lock_added_after_preparation_refuses_commit_and_a_queued_write() {
        let f = Fixture::new();
        let draft = f.draft(json!({"title":"Not allowed"}));
        {
            let guard = f.service.0.app.lock().unwrap();
            guard.as_ref().unwrap().set_locked_fields(&["title".into()]);
        }
        let request =
            json!({"draft":draft["draft"],"digest":draft["digest"],"idempotency_key":"new-lock"});
        assert_eq!(
            f.service
                .call(&f.principal, "plan.commit", request)
                .unwrap_err()
                .code,
            "field_locked"
        );
        {
            let guard = f.service.0.app.lock().unwrap();
            guard.as_ref().unwrap().set_locked_fields(&[]);
        }
        let mutation = f.service.0.mutation.lock().unwrap();
        let accepted=f.call("plan.commit",json!({"draft":draft["draft"],"digest":draft["digest"],"idempotency_key":"queued-lock"}));
        {
            let guard = f.service.0.app.lock().unwrap();
            guard.as_ref().unwrap().set_locked_fields(&["title".into()]);
        }
        drop(mutation);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let result = f.call(
                "operations.status",
                json!({"operation":accepted["operation"]}),
            );
            let record = &result["operations"][0];
            if record["status"] == "failed" {
                assert_eq!(record["error"]["code"], "field_locked");
                break;
            }
            assert!(Instant::now() < deadline, "{record}");
            std::thread::sleep(Duration::from_millis(2));
        }
        let guard = f.service.0.app.lock().unwrap();
        assert_eq!(
            guard
                .as_ref()
                .unwrap()
                .read_track(&f.paths[0])
                .unwrap()
                .tags["title"],
            "Saved"
        );
    }
    struct ImportSettings;
    impl SettingsBackend for ImportSettings {
        fn read(&self) -> ServiceResult<Value> {
            Ok(json!({"import_skip_fields":["artist"]}))
        }
        fn compare_and_write(&self, _: &str, _: Value) -> ServiceResult<()> {
            Err(ServiceError::invalid("Unused test writer"))
        }
    }
    #[test]
    fn import_none_and_skipped_fields_preserve_previous_intent_but_saved_equal_provided_fields_replace_it(
    ) {
        let f = Fixture::new();
        {
            let guard = f.service.0.app.lock().unwrap();
            guard
                .as_ref()
                .unwrap()
                .apply_settings(&tagrex_commands::SettingsDto {
                    import_skip_fields: vec!["artist".into()],
                    ..Default::default()
                });
        }
        f.service
            .set_settings_backend(Arc::new(ImportSettings))
            .unwrap();
        let draft=f.draft(json!({"artist":"Keep pending artist","title":"Replace pending title","isrc":"GBAYE0601477","bpm":"174","key":"Am","custom:RELEASECOUNTRY":"Keep pending country"}));
        let imported=f.call("draft.import",json!({"paths":[f.paths[0]],"draft":draft["draft"],"import":{"source":"discogs","country":null,"tracks":[{"position":"1","disc":1,"artist":"Skipped source artist","title":"Saved","isrc":null,"bpm":null,"key":null}]}}));
        assert!(field(&imported, &f.paths[0], "title").is_none());
        for (key, value) in [
            ("artist", "Keep pending artist"),
            ("isrc", "GBAYE0601477"),
            ("bpm", "174"),
            ("key", "Am"),
            ("custom:RELEASECOUNTRY", "Keep pending country"),
        ] {
            assert_eq!(
                field(&imported, &f.paths[0], key).unwrap()["new"],
                value,
                "Import unexpectedly erased {key}"
            );
        }
    }
    #[test]
    fn restoring_the_saved_filename_removes_previous_rename_only() {
        let f = Fixture::new();
        let tags = f.draft(json!({"comment":"Keep"}));
        let renamed = f.call(
            "draft.rename",
            json!({"paths":[f.paths[0]],"draft":tags["draft"],"mask":"Renamed"}),
        );
        let reverted = f.call(
            "draft.rename",
            json!({"paths":[f.paths[0]],"draft":renamed["draft"],"mask":"0"}),
        );
        assert_eq!(reverted["changes"][0]["rename_to"], Value::Null);
        assert_eq!(
            field(&reverted, &f.paths[0], "comment").unwrap()["new"],
            "Keep"
        );
    }
    #[test]
    fn the_catalog_defines_edit_objects_scope_artwork_modes_and_filter_wrappers() {
        let tools = Service::tool_catalog();
        let edit = tools
            .iter()
            .find(|tool| tool.name == "draft.create")
            .unwrap();
        assert_eq!(
            edit.input_schema["properties"]["edits"]["items"]["required"],
            json!(["path", "field", "value"])
        );
        assert!(edit.input_schema["anyOf"].is_array());
        let art = tools
            .iter()
            .find(|tool| tool.name == "draft.artwork")
            .unwrap();
        assert!(art.input_schema["properties"].get("mode").is_some());
        let preset = tools
            .iter()
            .find(|tool| tool.name == "presets.put")
            .unwrap();
        assert!(preset.description.contains("preset={query:"));
        assert!(preset.description.contains("SHARED"));
    }
    #[test]
    fn native_table_import_composes_shared_intent_and_keeps_errors_atomic() {
        let f = Fixture::new();
        let draft = f.draft(json!({"title":"Pending", "comment":"Keep"}));
        let table = json!({"mode":"filename","match_column":{"kind":"header","name":"File"},"mappings":[{"column":{"kind":"header","name":"Title"},"field":"title"}]});
        let imported = f.call("draft.from_table",json!({"paths":[f.paths[0]],"draft":draft["draft"],"text":"File,Title\n0.wav,Saved\nmissing.wav,Ignored","table":table}));
        assert!(field(&imported, &f.paths[0], "title").is_none());
        assert_eq!(
            field(&imported, &f.paths[0], "comment").unwrap()["new"],
            "Keep"
        );
        assert!(!imported["unrendered"].as_array().unwrap().is_empty());
        let before = f.call("staging.get", json!({}));
        let failure = f
            .service
            .call(
                &f.principal,
                "draft.from_table",
                json!({"paths":[f.paths[0]],"table":table,"text":"File,Title\n0.wav,\"unclosed"}),
            )
            .unwrap_err();
        assert_eq!(failure.code, "invalid_table");
        assert_eq!(f.call("staging.get", json!({})), before);
        assert!(f.service.call(&f.principal,"draft.from_table",json!({"paths":[f.paths[0]],"table":table,"text":"File,Title\n0.wav,one\n0.wav,two"})).is_err());
        assert_eq!(f.call("staging.get", json!({})), before);
    }

    #[test]
    fn native_table_import_validates_input_kind_and_supports_explicit_encoded_bytes() {
        use base64::Engine as _;
        let f = Fixture::new();
        let table = json!({"encoding":"utf-16le","mappings":[{"column":{"kind":"header","name":"Title"},"field":"title"}]});
        assert!(f
            .service
            .call(
                &f.principal,
                "draft.from_table",
                json!({"paths":[f.paths[0]],"table":table,"text":"Title\nWrong encoding"})
            )
            .is_err());
        let bytes = tagrex_core::text_codec::encode(
            "Title\nBjörk 🎵",
            tagrex_core::text_codec::TextEncoding::Utf16Le,
            true,
            1024,
        )
        .unwrap();
        let imported=f.call("draft.from_table",json!({"paths":[f.paths[0]],"table":table,"data_base64":base64::engine::general_purpose::STANDARD.encode(bytes)}));
        assert_eq!(
            field(&imported, &f.paths[0], "title").unwrap()["new"],
            "Björk 🎵"
        );
    }

    #[test]
    fn native_table_resource_pressure_preserves_staging_and_retries_with_canonical_error() {
        const ENV: &str = "TAGREX_TABLE_SERVICE_PRESSURE_CHILD";
        if std::env::var_os(ENV).is_none() {
            let module = module_path!().split_once("::").unwrap().1;
            let case = format!("{module}::native_table_resource_pressure_preserves_staging_and_retries_with_canonical_error");
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &case, "--nocapture"])
                .env(ENV, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
                "the isolated pressure regression must execute exactly one test"
            );
            return;
        }
        let f = Fixture::new();
        f.draft(json!({"title":"Pending", "comment":"Keep"}));
        let before = f.call("staging.get", json!({}));
        let bytes = fs::read(&f.paths[0]).unwrap();
        let args = json!({
            "paths":[f.paths[0]],
            "text":"Title\nImported",
            "table":{"mappings":[{"column":{"kind":"header","name":"Title"},"field":"title"}]}
        });
        let budget = tagrex_core::resources::Budget::process();
        let baseline = budget.usage().0;
        let pressure = budget
            .try_acquire(tagrex_core::resources::Charge {
                jobs: 8,
                ..Default::default()
            })
            .unwrap();
        let error = f
            .service
            .call(&f.principal, "draft.from_table", args.clone())
            .unwrap_err();
        assert_eq!(error.code, "resource_busy");
        assert_eq!(f.call("staging.get", json!({})), before);
        assert_eq!(fs::read(&f.paths[0]).unwrap(), bytes);
        assert_eq!(budget.usage().0.transient, baseline.transient);
        drop(pressure);
        let imported = f.call("draft.from_table", args);
        assert_eq!(
            field(&imported, &f.paths[0], "title").unwrap()["new"],
            "Imported"
        );
        assert_eq!(
            field(&imported, &f.paths[0], "comment").unwrap()["new"],
            "Keep"
        );
        assert_eq!(fs::read(&f.paths[0]).unwrap(), bytes);
        assert_eq!(budget.usage().0.transient, baseline.transient);
        assert_eq!(budget.usage().0.jobs, baseline.jobs);
    }

    #[test]
    fn native_field_recipe_uses_shared_working_values_across_different_scopes() {
        let f = Fixture::new();
        f.draft(json!({"title":"Current / 日本語"}));
        let result=f.call("draft.transform",json!({"paths":[f.paths[0]],"groups":[{"name":"Copy current title","scope":"comment","rules":[{"kind":"format","to":"%title%"}]}]}));
        assert_eq!(
            field(&result, &f.paths[0], "comment").unwrap()["new"],
            "Current / 日本語"
        );
        assert_eq!(
            field(&result, &f.paths[0], "title").unwrap()["new"],
            "Current / 日本語"
        );
    }
    #[test]
    fn native_text_import_and_numbering_can_restore_saved_values_without_losing_other_intent() {
        let f = Fixture::new();
        let draft = f.draft(json!({"title":"Pending", "comment":"Keep", "track":"9"}));
        let imported = f.call("draft.from_text", json!({"paths":[f.paths[0]],"draft":draft["draft"],"mask":"%_filename_ext%|%title%","mode":"filename","text":"0.wav|Saved"}));
        assert!(field(&imported, &f.paths[0], "title").is_none());
        assert_eq!(
            field(&imported, &f.paths[0], "comment").unwrap()["new"],
            "Keep"
        );
        let numbered = f.call(
            "draft.number",
            json!({"paths":[f.paths[0]],"draft":imported["draft"],"start":1}),
        );
        assert!(field(&numbered, &f.paths[0], "track").is_none());
        assert_eq!(
            field(&numbered, &f.paths[0], "comment").unwrap()["new"],
            "Keep"
        );
    }
    #[test]
    fn native_import_diagnostics_and_invalid_number_arguments_are_visible() {
        let f = Fixture::new();
        let imported = f.call("draft.from_text",json!({"paths":f.paths,"mode":"filename","mask":"%_filename_ext%|%title%","text":"missing.wav|Skip\n1.wav|Matched\nBad row"}));
        assert_eq!(
            field(&imported, &f.paths[1], "title").unwrap()["new"],
            "Matched"
        );
        assert!(field(&imported, &f.paths[0], "title").is_none());
        assert!(imported["unrendered"].as_array().unwrap().len() >= 3);
        for value in [json!(-1), json!(1.5), json!(4294967296u64), json!("2")] {
            assert!(f
                .service
                .call(
                    &f.principal,
                    "draft.number",
                    json!({"paths":[f.paths[0]],"start":value})
                )
                .is_err());
        }
    }
    #[test]
    fn native_sidecar_import_requires_a_folder_read_grant_and_preserves_other_staging() {
        let f = Fixture::new();
        fs::write(f.paths[0].parent().unwrap().join("0.txt"), "日本語\nNotes").unwrap();
        let draft = f.draft(json!({"comment":"Keep"}));
        let imported=f.call("draft.from_sidecars",json!({"paths":[f.paths[0]],"draft":draft["draft"],"field":"custom:LYRICS","pattern":"%filename%.txt"}));
        assert_eq!(
            field(&imported, &f.paths[0], "custom:LYRICS").unwrap()["new"],
            "日本語\nNotes"
        );
        assert_eq!(
            field(&imported, &f.paths[0], "comment").unwrap()["new"],
            "Keep"
        );
        let pair = f
            .service
            .pair_client(
                "Stage only".into(),
                Grant {
                    roots: vec![f.paths[0].parent().unwrap().to_path_buf()],
                    actions: ["stage"].into_iter().map(String::from).collect(),
                    ..Default::default()
                },
            )
            .unwrap();
        let principal = f.service.authenticate(&pair.credential).unwrap();
        assert!(f
            .service
            .call(
                &principal,
                "draft.from_sidecars",
                json!({"paths":[f.paths[0]],"field":"comment","pattern":"0.txt"})
            )
            .is_err());
    }
    #[test]
    fn native_extract_and_list_rules_run_through_the_shared_service() {
        let f = Fixture::new();
        f.draft(json!({"title":"Björk / 日本語 - Track"}));
        let result=f.call("draft.transform",json!({"paths":[f.paths[0]],"groups":[{"name":"Extract credits","scope":"tags","rules":[{"kind":"extract","from":"%title%","to":"%artist% - %title%"},{"kind":"split_values","scope":"artist","from":" / "},{"kind":"format","scope":"comment","to":"%artist%: %title%"}]}]}));
        assert_eq!(
            field(&result, &f.paths[0], "artist").unwrap()["new"],
            "Björk; 日本語"
        );
        assert_eq!(
            field(&result, &f.paths[0], "comment").unwrap()["new"],
            "Björk; 日本語: Track"
        );
    }
    #[test]
    fn draft_retention_includes_scope_and_identity_overhead() {
        use super::super::staging::StageKey;
        let scope = (0..100)
            .map(|i| StageKey::special(&format!("/music/track-{i}.flac"), "filename"))
            .collect::<BTreeSet<_>>();
        assert!(retained_overhead(std::iter::empty(), &scope) >= 100 * 64);
        let path = "/music/track.flac";
        assert!(
            retained_overhead(std::iter::once((path, Path::new(path))), &BTreeSet::new())
                >= std::mem::size_of::<Identity>() + 2 * path.len()
        );
        assert_eq!(retained_overhead(std::iter::empty(), &BTreeSet::new()), 0);
    }
}
