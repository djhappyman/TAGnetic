//! Confined outputs and bounded, scan-scoped read-only analysis.
use super::*;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tagrex_commands::query::{QueryIndex, QueryRow};
use tagrex_core::export::{self, CueTrack, PlaylistTrack};
use tagrex_core::mask::{FileContext, Mask};
use tagrex_core::model::{AudioFormat, AudioProps, TagEngine, TagField, TrackFile};
use tagrex_core::resources::Budget;

const MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_ANALYSIS_PATH_BYTES: usize = 64 * 1024 * 1024;
const MAX_ANALYSIS_JOBS: usize = 32;
const MAX_RUNNING_ANALYSIS: usize = 2;
const SSH_DUPLICATE_RESULT_IDLE: Duration = Duration::from_secs(120);

type ApprovedTrackReader = dyn Fn(&Path) -> io::Result<File> + Send;
type ApprovedRowReader = dyn Fn(&Path) -> ServiceResult<TrackDto> + Send;

#[derive(Clone, Copy)]
enum ExportReader<'a> {
    Local(&'a App),
    Connection(&'a ApprovedTrackReaderRef<'a>),
}

type ApprovedTrackReaderRef<'a> = dyn Fn(&Path) -> io::Result<File> + 'a;

struct ExportSelection<'a> {
    paths: &'a [PathBuf],
    rows: &'a [TrackDto],
}

struct SshDuplicateInput {
    paths: Vec<PathBuf>,
    read_row: Box<ApprovedRowReader>,
    open_track: Box<ApprovedTrackReader>,
}

struct ScanJob {
    owner: String,
    epoch: String,
    kind: String,
    cancel: AtomicBool,
    discard: AtomicBool,
    paths: Vec<String>,
    status: Mutex<ScanStatus>,
}
struct ScanStatus {
    last_observed_at: Instant,
    phase: String,
    status: String,
    processed: usize,
    skipped: usize,
    errors: usize,
    groups: Vec<tagrex_commands::query::DuplicateQueryGroup>,
    detected: Vec<Value>,
    no_tempo: usize,
}
enum AnalysisResult {
    Duplicates(tagrex_commands::query::DuplicateResults),
    Bpm {
        values: Vec<Value>,
        skipped: usize,
        failed: usize,
        no_tempo: usize,
    },
}
static SCANS: LazyLock<Mutex<HashMap<String, Arc<ScanJob>>>> = LazyLock::new(Mutex::default);

fn make_room_for_scan(
    scans: &mut HashMap<String, Arc<ScanJob>>,
    path_bytes: usize,
    now: Instant,
) -> bool {
    let running = scans
        .values()
        .filter(|job| {
            job.status
                .lock()
                .is_ok_and(|state| state.status == "running")
        })
        .count();
    if running >= MAX_RUNNING_ANALYSIS {
        return false;
    }

    let has_room = |scans: &HashMap<String, Arc<ScanJob>>| {
        scans.len() < MAX_ANALYSIS_JOBS
            && scans
                .values()
                .map(|job| retained_path_bytes(&job.paths))
                .sum::<usize>()
                .saturating_add(path_bytes)
                <= MAX_ANALYSIS_PATH_BYTES
    };
    if has_room(scans) {
        return true;
    }

    // A lost SSH reply may strand a job ID. Only reclaim idle terminal SSH
    // duplicate results, and only when a new scan needs the space.
    scans.retain(|_, job| {
        job.owner != SSH_OWNER_ID
            || job.kind == "bpm"
            || !job.status.lock().is_ok_and(|state| {
                state.status != "running"
                    && now.saturating_duration_since(state.last_observed_at)
                        >= SSH_DUPLICATE_RESULT_IDLE
            })
    });
    has_room(scans)
}

fn ssh_duplicate_index(
    paths: &[PathBuf],
    read_row: &ApprovedRowReader,
    budget: &Budget,
    cancelled: impl Fn() -> bool,
) -> ServiceResult<QueryIndex> {
    let rows = paths
        .iter()
        .map(|path| {
            if cancelled() {
                return Err(ServiceError::new("cancelled", "Scan cancelled"));
            }
            // Admit the indexed metadata while each decoded track is still
            // local to this iteration. No batch of unaccounted DTOs can build up.
            let track = read_row(path)?;
            QueryRow::try_from_track_in(&track, budget)
                .map_err(|error| ServiceError::from(tagrex_commands::AppError::Resource(error)))
        })
        .collect::<ServiceResult<Vec<_>>>()?;
    Ok(QueryIndex::from_rows(rows))
}

pub(super) fn retire_analysis(epoch: &str) {
    if let Ok(mut scans) = SCANS.lock() {
        scans.retain(|_, job| {
            if job.epoch == epoch {
                job.cancel.store(true, Ordering::Release);
                false
            } else {
                true
            }
        });
    }
}

impl Service {
    pub(super) fn output_call(
        &self,
        principal: &Principal,
        tool: &str,
        args: &Value,
    ) -> ServiceResult<Value> {
        match tool {
            "exports.create" => self.export_files(principal, args),
            "artwork.export" => self.export_artwork(principal, args),
            "analysis.duplicates" => self.duplicate_analysis(principal, args, false, None),
            "analysis.bpm" => self.duplicate_analysis(principal, args, true, None),
            _ => Err(ServiceError::new(
                "unknown_tool",
                "Unknown output or analysis tool",
            )),
        }
    }

    pub fn stop_analysis(&self) -> ServiceResult<()> {
        for job in lock(&SCANS)?
            .values()
            .filter(|job| job.epoch == self.0.epoch)
        {
            job.cancel.store(true, Ordering::Release);
        }
        Ok(())
    }

    pub fn cancel_analysis_for(&self, principal_id: &str) -> ServiceResult<()> {
        for job in lock(&SCANS)?
            .values()
            .filter(|job| job.epoch == self.0.epoch && job.owner == principal_id)
        {
            job.cancel.store(true, Ordering::Release);
        }
        Ok(())
    }

    /// Trusted desktop status. External callers use their owned tool handles.
    pub fn analysis_jobs(&self) -> ServiceResult<Value> {
        let jobs = lock(&SCANS)?
            .iter()
            .filter(|(_, job)| job.epoch == self.0.epoch)
            .map(|(id, job)| (id.clone(), job.clone()))
            .collect::<Vec<_>>();
        let mut values = Vec::new();
        for (id, job) in jobs {
            let status = lock(&job.status)?;
            values.push(
                json!({"id":id,"owner":job.owner,"kind":job.kind,"status":status.status,
                "phase":status.phase,"processed":status.processed,"total":job.paths.len()}),
            );
        }
        Ok(json!({"jobs":values}))
    }

    pub fn cancel_analysis_job(&self, id: &str) -> ServiceResult<()> {
        let job = lock(&SCANS)?
            .get(id)
            .filter(|job| job.epoch == self.0.epoch)
            .cloned()
            .ok_or_else(missing_handle)?;
        job.cancel.store(true, Ordering::Release);
        Ok(())
    }

    fn export_files(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let grant = self.grant(principal, "outputs")?;
        let paths = self.paths(principal, args, "read")?;
        let _mutation = lock(&self.0.mutation)?;
        self.grant(principal, "outputs")?;
        let app_guard = lock(&self.0.app)?;
        let app = app_guard.as_ref().ok_or_else(no_library)?;
        let rows = app.read_track_rows(&paths)?;
        let root = output_root(&grant, args, app.library_root())?;
        self.render_export_files(
            principal,
            args,
            &grant,
            &root,
            ExportSelection {
                paths: &paths,
                rows: &rows,
            },
            ExportReader::Local(app),
        )
    }

    /// The SSH helper supplies ordered metadata through the connection's held
    /// read authority. Output permission remains tied to this one workspace.
    pub fn export_ssh_connection(
        &self,
        principal: &Principal,
        args: &Value,
        paths: &[PathBuf],
        rows: &[TrackDto],
        open_track: impl Fn(&Path) -> io::Result<File>,
    ) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let _mutation = lock(&self.0.mutation)?;
        let grant = self.grant(principal, "outputs")?;
        let app = lock(&self.0.app)?;
        let app = app.as_ref().ok_or_else(no_library)?;
        let root = output_root(&grant, &Value::Null, app.library_root())?;
        self.render_export_files(
            principal,
            args,
            &grant,
            &root,
            ExportSelection { paths, rows },
            ExportReader::Connection(&open_track),
        )
    }

    fn render_export_files(
        &self,
        principal: &Principal,
        args: &Value,
        grant: &Grant,
        root: &Path,
        ExportSelection { paths, rows }: ExportSelection<'_>,
        reader: ExportReader<'_>,
    ) -> ServiceResult<Value> {
        let kind = required(args, "format")?;
        if rows.len() != paths.len() || rows.iter().any(|row| row.unreadable) {
            return Err(ServiceError::new(
                "read_failed",
                "A selected track cannot be read",
            ));
        }
        // The rows already carry the same tag snapshot the native exporter
        // needs, keyed by storage key. Reuse it instead of reading every file a
        // second time through `TagEngine::read`; playlist formats never need a
        // `TrackFile` at all.
        let tracks = || tracks_from_rows(paths, rows);
        let split = args.get("split").and_then(Value::as_str).unwrap_or("none");
        if split != "none" {
            if !["playlist", "m3u"].contains(&kind) || !["album", "folder"].contains(&split) {
                return Err(ServiceError::invalid(
                    "Split exports require playlist/m3u format and album or folder grouping",
                ));
            }
            let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
            let mut group_indices = HashMap::new();
            for (index, row) in rows.iter().enumerate() {
                let key = if split == "album" {
                    row.tags.get("album").cloned().unwrap_or_default()
                } else {
                    Path::new(&row.path)
                        .parent()
                        .unwrap_or(Path::new(""))
                        .to_string_lossy()
                        .into_owned()
                };
                if let Some(group_index) = group_indices.get(&key).copied() {
                    let (_, members): &mut (String, Vec<usize>) = &mut groups[group_index];
                    members.push(index);
                } else {
                    group_indices.insert(key.clone(), groups.len());
                    groups.push((key, vec![index]));
                }
            }
            let mut outputs = Vec::new();
            let mut taken = BTreeSet::new();
            let mut budget = 0usize;
            let pattern = args
                .get("pattern")
                .and_then(Value::as_str)
                .unwrap_or("%album%");
            for (_, indices) in groups {
                let first = indices[0];
                let name = match reader {
                    ExportReader::Local(app) => app
                        .render_column(pattern, std::slice::from_ref(&paths[first]))?
                        .into_iter()
                        .next()
                        .unwrap_or_default(),
                    ExportReader::Connection(open_track) => {
                        let mask = Mask::parse(pattern)
                            .map_err(|_| ServiceError::invalid("Invalid playlist mask"))?;
                        let track = export_track(&paths[first], &rows[first])?;
                        let context =
                            scoped_export_context(&track, &rows[first], &mask, open_track)?;
                        mask.render_with(&export::lenient_tags(&track.tags), &context)
                            .unwrap_or_default()
                    }
                };
                let stem = tagrex_core::mask::portable_file_name(&name, true);
                let stem = if stem.trim().is_empty() {
                    "Playlist"
                } else {
                    stem.trim()
                };
                let stem = stem.strip_suffix(".m3u").unwrap_or(stem);
                let mut suffix = 1usize;
                let mut name = format!("{stem}.m3u");
                while !taken.insert(name.to_lowercase()) {
                    suffix += 1;
                    name = format!("{stem} ({suffix}).m3u");
                }
                let target = root.join(safe_name(&name)?);
                destination(grant, &target)?;
                let members = indices.into_iter().map(|i| (paths[i].as_path(), &rows[i]));
                let text = playlist(root, members, MAX_OUTPUT_BYTES - budget)?;
                budget = budget.saturating_add(text.len());
                if budget > MAX_OUTPUT_BYTES {
                    return Err(ServiceError::new(
                        "quota",
                        "Export exceeds the 64 MiB output budget",
                    ));
                }
                outputs.push((target, text.into_bytes()));
            }
            return self.publish_outputs(principal, args, root, outputs);
        }
        let name = args
            .get("filename")
            .or_else(|| args.get("name"))
            .and_then(Value::as_str)
            .ok_or_else(|| ServiceError::invalid("filename is required"))?;
        let target = root.join(safe_name(name)?);
        destination(grant, &target)?;
        // Playlist rendering comes from the row snapshot above; only the
        // tag-table/report formats need the full native file view. An unknown
        // format still reports its own choice error below.
        let tracks = if matches!(kind, "csv" | "html" | "xml" | "report" | "cue") {
            tracks()?
        } else {
            Vec::new()
        };
        let text = match kind {
            "csv" => export::Format::Csv(&tracks)
                .render_bounded(MAX_OUTPUT_BYTES)
                .map_err(export_limit)?,
            "html" => export::Format::Html(&tracks)
                .render_bounded(MAX_OUTPUT_BYTES)
                .map_err(export_limit)?,
            "xml" => export::Format::Xml(&tracks)
                .render_bounded(MAX_OUTPUT_BYTES)
                .map_err(export_limit)?,
            "report" => {
                let mask = Mask::parse(required(args, "mask")?)
                    .map_err(|_| ServiceError::invalid("Invalid report mask"))?;
                match reader {
                    ExportReader::Local(_) => {
                        export::Format::Report(&tracks, &mask).render_bounded(MAX_OUTPUT_BYTES)
                    }
                    ExportReader::Connection(open_track) => {
                        let prepared = tracks
                            .iter()
                            .zip(rows)
                            .map(|(track, row)| {
                                Ok((track, scoped_export_context(track, row, &mask, open_track)?))
                            })
                            .collect::<ServiceResult<Vec<_>>>()?;
                        export::Format::ReportWithContext(&prepared, &mask)
                            .render_bounded(MAX_OUTPUT_BYTES)
                    }
                }
                .map_err(export_limit)?
            }
            "playlist" | "m3u" => playlist(
                root,
                paths.iter().map(PathBuf::as_path).zip(rows),
                MAX_OUTPUT_BYTES,
            )?,
            "cue" => export::Format::Cue(
                &tracks
                    .iter()
                    .map(|track| CueTrack {
                        path: portable_path(root, &track.path),
                        tags: track.tags.clone(),
                    })
                    .collect::<Vec<_>>(),
            )
            .render_bounded(MAX_OUTPUT_BYTES)
            .map_err(export_limit)?,
            _ => {
                return Err(ServiceError::invalid(
                    "Choose csv, html, xml, report, m3u or cue",
                ))
            }
        };
        if text.len() > MAX_OUTPUT_BYTES {
            return Err(ServiceError::new(
                "quota",
                "Export exceeds the 64 MiB output budget",
            ));
        }
        self.publish_outputs(principal, args, root, vec![(target, text.into_bytes())])
    }

    fn publish_outputs(
        &self,
        principal: &Principal,
        args: &Value,
        root: &Path,
        outputs: Vec<(PathBuf, Vec<u8>)>,
    ) -> ServiceResult<Value> {
        let manifests = outputs.iter().map(|(path, bytes)| json!({"path":path,"bytes":bytes.len(),"sha256":hash(bytes),"overwrite":flag(args,"overwrite")})).collect::<Vec<_>>();
        if !flag(args, "preview") {
            if lock(&self.0.state)?.recovery_required {
                return Err(ServiceError::new(
                    "recovery_required",
                    "Resolve the interrupted operation before publishing new output files",
                ));
            }
            let grant = self.grant(principal, "outputs")?;
            for (target, _) in &outputs {
                destination(&grant, target)?;
            }
            // Existing publisher pins directories and restores previous outputs
            // on a failed batch. These files are outside the music Undo journal.
            tagrex_commands::publish_confined_outputs(root, &outputs, flag(args, "overwrite"))
                .map_err(output_error)?;
        }
        let offset = number(args, "offset", 0);
        let limit = number(args, "limit", 100).clamp(1, MAX_PAGE);
        let count = manifests.len();
        Ok(
            json!({"outputs":manifests.into_iter().skip(offset).take(limit).collect::<Vec<_>>(),"output_count":count,
            "next_offset":(offset.saturating_add(limit)<count).then_some(offset.saturating_add(limit)),"written":!flag(args,"preview"),"journal_undo":false}),
        )
    }

    fn export_artwork(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        let grant = self.grant(principal, "outputs")?;
        if let Some(id) = args.get("asset").and_then(Value::as_str) {
            let asset = lock(&self.0.state)?
                .assets
                .get(id)
                .filter(|asset| asset.owner == principal.id)
                .cloned()
                .ok_or_else(missing_handle)?;
            let root = args.get("root").and_then(Value::as_str).ok_or_else(|| {
                ServiceError::invalid("root is required when exporting an artwork asset")
            })?;
            let root = output_root(&grant, args, Path::new(root))?;
            let extension = match asset.cover.mime.as_str() {
                "image/jpeg" => "jpg",
                "image/png" => "png",
                "image/webp" => "webp",
                _ => return Err(ServiceError::invalid("Unsupported artwork type")),
            };
            let filename = args
                .get("filename")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("cover.{extension}"));
            let target = root.join(safe_name(&filename)?);
            destination(&grant, &target)?;
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(asset.cover.data_base64.as_bytes())
                .map_err(|_| ServiceError::invalid("Invalid prepared artwork encoding"))?;
            let _mutation = lock(&self.0.mutation)?;
            return self.publish_outputs(principal, args, &root, vec![(target, bytes)]);
        }
        let paths = self.paths(principal, args, "read")?;
        let basename = safe_name(
            args.get("basename")
                .or_else(|| args.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("cover"),
        )?;
        let _mutation = lock(&self.0.mutation)?;
        self.grant(principal, "outputs")?;
        let app_guard = lock(&self.0.app)?;
        let app = app_guard.as_ref().ok_or_else(no_library)?;
        app.read_track_rows(&paths)?;
        let root = output_root(&grant, args, app.library_root())?;
        let mut seen = BTreeSet::new();
        let mut outputs = Vec::new();
        let mut skipped = 0;
        let mut bytes = 0usize;
        for path in paths {
            self.grant(principal, "outputs")?;
            let Some(cover) = TagEngine::read_cover(&path)
                .map_err(|_| ServiceError::new("read_failed", "Artwork could not be read"))?
            else {
                skipped += 1;
                continue;
            };
            let extension = tagrex_commands::extension_for_mime(&cover.mime);
            let parent = if args.get("root").is_some() {
                root.clone()
            } else {
                permitted(
                    &grant,
                    path.parent()
                        .ok_or_else(|| ServiceError::invalid("Missing source directory"))?,
                    false,
                )?
            };
            let target = parent.join(format!("{basename}.{extension}"));
            destination(&grant, &target)?;
            if !seen.insert(target.clone()) {
                continue;
            }
            bytes = bytes
                .checked_add(cover.data.len())
                .ok_or_else(|| ServiceError::new("quota", "Output budget exceeded"))?;
            if bytes > MAX_OUTPUT_BYTES {
                return Err(ServiceError::new(
                    "quota",
                    "Artwork export exceeds the 64 MiB output budget",
                ));
            }
            outputs.push((target, cover.data.to_vec()));
        }
        let mut result = self.publish_outputs(principal, args, &root, outputs)?;
        result["skipped_no_cover"] = json!(skipped);
        Ok(result)
    }

    pub(super) fn save_ssh_release_images(
        &self,
        principal: &Principal,
        args: &Value,
    ) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let _mutation = lock(&self.0.mutation)?;
        let grant = self.grant(principal, "outputs")?;
        let track = Path::new(required(args, "path")?);
        if permitted(&grant, track, false)? != track || !track.is_file() {
            return Err(denied());
        }
        let images = if let Some(raw) = args.get("images") {
            self.ssh_release_image_bytes(track, raw)?
        } else {
            self.ssh_release_artwork_assets(principal, args)?
        };
        let guard = lock(&self.0.app)?;
        let app = guard.as_ref().ok_or_else(no_library)?;
        self.check_grant(principal, "outputs")?;
        Ok(serde_json::to_value(app.save_fetched_release_images(
            track,
            &images,
            flag(args, "overwrite"),
        )?)?)
    }

    pub(super) fn ssh_release_image_bytes(
        &self,
        track: &Path,
        raw: &Value,
    ) -> ServiceResult<Vec<tagrex_core::provider::FetchedImage>> {
        let handles = raw
            .as_array()
            .filter(|handles| !handles.is_empty() && handles.len() <= MAX_HANDLES)
            .ok_or_else(|| ServiceError::invalid("Choose the prepared release images"))?;
        let mut state = lock(&self.0.state)?;
        let mut total = 0;
        let mut images = Vec::with_capacity(handles.len());
        for handle in handles {
            let image = handle
                .as_str()
                .and_then(|name| state.ssh_release_images.get_mut(name))
                .filter(|image| {
                    image.track == track && image.touched.elapsed() < SSH_RELEASE_IMAGE_TTL
                })
                .ok_or_else(missing_handle)?;
            if image.data.len() != image.length {
                return Err(ServiceError::invalid("A release image is still loading"));
            }
            total += image.length;
            if total > MAX_OUTPUT_BYTES {
                return Err(ServiceError::new(
                    "quota",
                    "Release images exceed the 64 MiB output budget",
                ));
            }
            image.touched = std::time::Instant::now();
            images.push(tagrex_core::provider::FetchedImage {
                mime: image.mime.clone(),
                data: image.data.clone(),
            });
        }
        Ok(images)
    }

    fn ssh_release_artwork_assets(
        &self,
        principal: &Principal,
        args: &Value,
    ) -> ServiceResult<Vec<tagrex_core::provider::FetchedImage>> {
        let assets = args
            .get("assets")
            .and_then(Value::as_array)
            .filter(|assets| !assets.is_empty() && assets.len() <= 512)
            .ok_or_else(|| ServiceError::invalid("Choose the prepared release images"))?;
        let prepared = {
            let state = lock(&self.0.state)?;
            let mut total = 0;
            assets
                .iter()
                .map(|id| {
                    let asset = id
                        .as_str()
                        .and_then(|id| state.assets.get(id))
                        .filter(|asset| asset.owner == principal.id)
                        .ok_or_else(missing_handle)?;
                    total += asset.bytes;
                    if total > MAX_OUTPUT_BYTES {
                        return Err(ServiceError::new(
                            "quota",
                            "Artwork exceeds the 64 MiB output budget",
                        ));
                    }
                    Ok((asset.cover.mime.clone(), asset.cover.data_base64.clone()))
                })
                .collect::<ServiceResult<Vec<_>>>()?
        };
        use base64::Engine as _;
        prepared
            .into_iter()
            .map(|(mime, bytes)| {
                let data = base64::engine::general_purpose::STANDARD
                    .decode(bytes.as_bytes())
                    .map_err(|_| ServiceError::invalid("A prepared image is invalid"))?;
                Ok(tagrex_core::provider::FetchedImage { mime, data })
            })
            .collect()
    }

    /// Admit a read-only selection gathered by the SSH helper across approved
    /// scopes. The helper supplies an opener for only those explicit paths.
    pub fn scan_ssh_duplicates(
        &self,
        principal: &Principal,
        args: &Value,
        paths: Vec<PathBuf>,
        read_row: impl Fn(&Path) -> ServiceResult<TrackDto> + Send + 'static,
        open_track: impl Fn(&Path) -> io::Result<File> + Send + 'static,
    ) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        self.duplicate_analysis(
            principal,
            args,
            false,
            Some(SshDuplicateInput {
                paths,
                read_row: Box::new(read_row),
                open_track: Box::new(open_track),
            }),
        )
    }

    fn duplicate_analysis(
        &self,
        principal: &Principal,
        args: &Value,
        bpm: bool,
        mut selection: Option<SshDuplicateInput>,
    ) -> ServiceResult<Value> {
        self.grant(principal, "read")?;
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("start");
        if action != "start" {
            let id = required(args, "job")?;
            let job = {
                let scans = lock(&SCANS)?;
                let job = scans
                    .get(id)
                    .filter(|job| {
                        job.owner == principal.id
                            && job.epoch == self.0.epoch
                            && (job.kind == "bpm") == bpm
                    })
                    .ok_or_else(missing_handle)?;
                if action == "status" && principal.id == SSH_OWNER_ID && !bpm {
                    // Observe under the registry lock so pressure cannot
                    // reclaim the result between lookup and renewal.
                    lock(&job.status)?.last_observed_at = Instant::now();
                }
                Arc::clone(job)
            };
            match action {
                "cancel" => {
                    job.cancel.store(true, Ordering::Release);
                    return Ok(json!({"job":id,"cancel_requested":true}));
                }
                "discard" if principal.id == SSH_OWNER_ID => {
                    job.discard.store(true, Ordering::Release);
                    job.cancel.store(true, Ordering::Release);
                    let terminal = lock(&job.status)?.status != "running";
                    if terminal {
                        lock(&SCANS)?.remove(id);
                    }
                    return Ok(json!({"job":id,"cancel_requested":true}));
                }
                "release" => {
                    if lock(&job.status)?.status == "running" {
                        return Err(ServiceError::conflict(
                            "Cancel and await completion before releasing a scan",
                        ));
                    }
                    lock(&SCANS)?.remove(id);
                    return Ok(json!({"released":id}));
                }
                "status" => return scan_page(id, &job, args),
                _ => {
                    return Err(ServiceError::invalid(
                        "Choose start, status, cancel or release",
                    ))
                }
            }
        }
        let paths = if let Some(selection) = &mut selection {
            let paths = std::mem::take(&mut selection.paths);
            if paths.is_empty() || paths.len() > self.grant(principal, "read")?.max_files {
                return Err(ServiceError::invalid(
                    "Select a bounded set of approved SSH tracks",
                ));
            }
            paths
        } else {
            self.paths(principal, args, "read")?
        };
        let bpm_options = if bpm && principal.id == SSH_OWNER_ID {
            args.get("options")
                .map(|options| serde_json::from_value(options.clone()))
                .transpose()?
                .unwrap_or_default()
        } else {
            BpmAnalysisOptions::default()
        };
        let kind = if bpm {
            "bpm"
        } else {
            args.get("kind").and_then(Value::as_str).unwrap_or("exact")
        };
        if !bpm && !["exact", "same_audio", "likely"].contains(&kind) {
            return Err(ServiceError::invalid("Unsupported duplicate matching kind"));
        }
        let (job_paths, path_bytes) = retained_paths(&paths, MAX_ANALYSIS_PATH_BYTES)?;
        let mut scans = lock(&SCANS)?;
        if !make_room_for_scan(&mut scans, path_bytes, Instant::now()) {
            return Err(ServiceError::new(
                "busy",
                "Analysis capacity is full; release completed scans or await an active scan",
            ));
        }
        // Reserve before releasing the registry lock, so concurrent starts
        // cannot exceed admission. Metadata loading takes place in the worker.
        let id = opaque("scan")?;
        let job = Arc::new(ScanJob {
            owner: principal.id.clone(),
            epoch: self.0.epoch.clone(),
            kind: kind.into(),
            cancel: AtomicBool::new(false),
            discard: AtomicBool::new(false),
            paths: job_paths,
            status: Mutex::new(ScanStatus {
                last_observed_at: Instant::now(),
                phase: "queued".into(),
                status: "running".into(),
                processed: 0,
                skipped: 0,
                errors: 0,
                groups: Vec::new(),
                detected: Vec::new(),
                no_tempo: 0,
            }),
        });
        scans.insert(id.clone(), job.clone());
        drop(scans);
        let total = paths.len();
        let service = self.clone();
        let actor = principal.clone();
        let kind = kind.to_owned();
        let task_id = id.clone();
        let result = std::thread::Builder::new()
            .name("tagnetic-agent-analysis".into())
            .spawn(move || {
                let cancelled =
                    || job.cancel.load(Ordering::Acquire) || service.grant(&actor, "read").is_err();
                let run = || -> ServiceResult<AnalysisResult> {
                    if cancelled() {
                        return Err(ServiceError::new("cancelled", "Scan cancelled"));
                    }
                    let local_rows = || -> ServiceResult<Vec<TrackDto>> {
                        let app_guard = lock(&service.0.app)?;
                        app_guard
                            .as_ref()
                            .ok_or_else(no_library)?
                            .read_track_rows(&paths)
                            .map_err(ServiceError::from)
                    };
                    if bpm {
                        local_rows()?;
                        let backend = lock(&service.0.desktop)?.clone().ok_or_else(|| {
                            ServiceError::new(
                                "unavailable",
                                "Desktop analysis adapter is unavailable",
                            )
                        })?;
                        let mut progress = |done: usize, total: usize| {
                            if cancelled() {
                                job.cancel.store(true, Ordering::Release);
                            }
                            if let Ok(mut status) = job.status.lock() {
                                status.phase = "detecting".into();
                                status.processed = done.min(total);
                            }
                        };
                        let value = backend.bpm_with_options(
                            &paths,
                            &job.cancel,
                            &mut progress,
                            bpm_options,
                        )?;
                        let detected = value
                            .get("detected")
                            .and_then(Value::as_array)
                            .cloned()
                            .ok_or_else(|| {
                                ServiceError::new(
                                    "analysis_failed",
                                    "Invalid tempo-analysis response",
                                )
                            })?;
                        let allowed = job
                            .paths
                            .iter()
                            .map(String::as_str)
                            .collect::<BTreeSet<_>>();
                        if detected.iter().any(|v| {
                            !v.get("path")
                                .and_then(Value::as_str)
                                .is_some_and(|p| allowed.contains(p))
                        }) {
                            return Err(ServiceError::new(
                                "analysis_failed",
                                "Tempo analysis returned a file outside its selection",
                            ));
                        }
                        return Ok(AnalysisResult::Bpm {
                            values: detected,
                            skipped: number(&value, "skipped", 0),
                            failed: value
                                .get("failed")
                                .and_then(Value::as_array)
                                .map_or(0, Vec::len),
                            no_tempo: number(&value, "no_tempo", 0),
                        });
                    }
                    let index = if let Some(selection) = &selection {
                        ssh_duplicate_index(
                            &paths,
                            &*selection.read_row,
                            &Budget::process(),
                            cancelled,
                        )?
                    } else {
                        QueryIndex::try_from_tracks(&local_rows()?).map_err(|error| {
                            ServiceError::from(tagrex_commands::AppError::Resource(error))
                        })?
                    };
                    let cache = Mutex::new(tagrex_commands::duplicates::AnalysisCache::default());
                    use tagrex_commands::duplicates::{
                        scan_approved, scan_with_updates, ScanProgress,
                    };
                    let update = |update: ScanProgress| {
                        if let Ok(mut status) = job.status.lock() {
                            status.phase = update.phase.into();
                            status.processed = update.processed;
                            status.skipped = update.skipped;
                            status.errors = update.errors;
                            if let Some(groups) = update.groups {
                                status.groups = groups;
                            }
                        }
                    };
                    let result = match &selection {
                        Some(selection) => scan_approved(
                            &index,
                            &kind,
                            &cache,
                            &*selection.open_track,
                            cancelled,
                            update,
                        ),
                        None => scan_with_updates(&index, &kind, &cache, cancelled, update),
                    };
                    result.map(AnalysisResult::Duplicates).map_err(|_| {
                        ServiceError::new(
                            if cancelled() {
                                "cancelled"
                            } else {
                                "analysis_failed"
                            },
                            "Duplicate scan did not complete",
                        )
                    })
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                    .unwrap_or_else(|_| {
                        Err(ServiceError::new(
                            "analysis_failed",
                            "Analysis worker stopped unexpectedly",
                        ))
                    });
                let was_cancelled = cancelled();
                if let Ok(mut status) = job.status.lock() {
                    status.last_observed_at = Instant::now();
                    match result {
                        Ok(AnalysisResult::Duplicates(results)) if !was_cancelled => {
                            status.status = "complete".into();
                            status.phase = "complete".into();
                            status.groups = results.groups;
                            status.skipped = results.skipped;
                            status.errors = results.errors;
                            status.processed = job.paths.len();
                        }
                        Ok(AnalysisResult::Bpm {
                            values,
                            skipped,
                            failed,
                            no_tempo,
                        }) if !was_cancelled || actor.id == SSH_OWNER_ID => {
                            status.status = if was_cancelled {
                                "cancelled"
                            } else {
                                "complete"
                            }
                            .into();
                            status.phase = status.status.clone();
                            if !was_cancelled {
                                status.processed = job.paths.len();
                            }
                            status.skipped = skipped;
                            status.errors = failed;
                            status.no_tempo = no_tempo;
                            status.detected = values;
                        }
                        Ok(_) => {
                            status.status = "cancelled".into();
                            status.groups.clear();
                        }
                        Err(error) => {
                            status.status = if error.code == "cancelled" {
                                "cancelled"
                            } else {
                                "failed"
                            }
                            .into();
                            status.groups.clear();
                        }
                    }
                }
                if job.discard.load(Ordering::Acquire) {
                    if let Ok(mut scans) = SCANS.lock() {
                        scans.remove(&task_id);
                    }
                }
                service.emit("analysis_changed", json!({"job":task_id,"complete":true}));
            });
        if result.is_err() {
            lock(&SCANS)?.remove(&id);
            return Err(ServiceError::new(
                "worker_unavailable",
                "Analysis worker could not start",
            ));
        }
        Ok(json!({"job":id,"status":"running","total":total}))
    }
}

fn output_root(grant: &Grant, args: &Value, default: &Path) -> ServiceResult<PathBuf> {
    let root = args
        .get("root")
        .and_then(Value::as_str)
        .map(Path::new)
        .unwrap_or(default);
    let root = permitted(grant, root, false)?;
    if !root.is_dir() {
        return Err(ServiceError::invalid(
            "Output root must be an existing directory",
        ));
    }
    Ok(root)
}

fn playlist<'a>(
    root: &Path,
    rows: impl Iterator<Item = (&'a Path, &'a TrackDto)>,
    limit: usize,
) -> ServiceResult<String> {
    export::Format::M3u(
        &rows
            .map(|(path, row)| PlaylistTrack {
                path: portable_path(root, path),
                artist: row.tags.get("artist").cloned().unwrap_or_default(),
                title: row.tags.get("title").cloned().unwrap_or_else(|| {
                    Path::new(&row.path)
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                }),
                duration_secs: row
                    .duration_secs
                    .and_then(|v| i64::try_from(v).ok())
                    .unwrap_or(-1),
            })
            .collect::<Vec<_>>(),
    )
    .render_bounded(limit)
    .map_err(export_limit)
}

/// Build the native export view from the row snapshot already read for library
/// membership. `TrackDto` stores tags by the reversible storage key
/// (`TagField::to_storage_key`), and the real `PathBuf` is kept alongside those
/// rows so file placeholders still work for non-UTF-8 names.
fn tracks_from_rows(paths: &[PathBuf], rows: &[TrackDto]) -> ServiceResult<Vec<TrackFile>> {
    if rows.len() != paths.len() {
        return Err(ServiceError::new(
            "read_failed",
            "A selected track cannot be read",
        ));
    }
    paths
        .iter()
        .zip(rows)
        .map(|(path, row)| export_track(path, row))
        .collect()
}

fn export_track(path: &Path, row: &TrackDto) -> ServiceResult<TrackFile> {
    let format = audio_format(&row.format)
        .filter(|_| !row.unreadable)
        .ok_or_else(|| ServiceError::new("read_failed", "A selected track cannot be read"))?;
    Ok(TrackFile {
        path: path.to_owned(),
        format,
        tags: row
            .tags
            .iter()
            .map(|(key, value)| (TagField::from_storage_key(key), value.clone()))
            .collect(),
    })
}

fn scoped_export_context<'a>(
    track: &'a TrackFile,
    row: &TrackDto,
    mask: &Mask,
    open_track: &ApprovedTrackReaderRef<'_>,
) -> ServiceResult<FileContext<'a>> {
    let metadata = mask
        .needs_metadata()
        .then(|| open_track(&track.path)?.metadata())
        .transpose()?;
    Ok(FileContext {
        path: Some(&track.path),
        format: Some(track.format),
        props: row.duration_secs.map(|duration_secs| AudioProps {
            duration_secs,
            bitrate_kbps: row.bitrate_kbps,
            sample_rate_hz: row.sample_rate_hz,
            channels: row.channels,
        }),
        size_bytes: metadata.as_ref().map(|metadata| metadata.len()),
        modified: metadata.and_then(|metadata| metadata.modified().ok()),
    })
}

/// Inverse of the debug spelling `TrackDto::from` stores for `AudioFormat`.
fn audio_format(name: &str) -> Option<AudioFormat> {
    Some(match name {
        "Mp3" => AudioFormat::Mp3,
        "Flac" => AudioFormat::Flac,
        "OggVorbis" => AudioFormat::OggVorbis,
        "M4a" => AudioFormat::M4a,
        "Aac" => AudioFormat::Aac,
        "Aiff" => AudioFormat::Aiff,
        "Wav" => AudioFormat::Wav,
        "Opus" => AudioFormat::Opus,
        "Speex" => AudioFormat::Speex,
        "Musepack" => AudioFormat::Musepack,
        "MonkeysAudio" => AudioFormat::MonkeysAudio,
        "WavPack" => AudioFormat::WavPack,
        _ => return None,
    })
}

fn scan_page(id: &str, job: &ScanJob, args: &Value) -> ServiceResult<Value> {
    let status = lock(&job.status)?;
    let offset = number(args, "offset", 0);
    let limit = number(args, "limit", 100).clamp(1, MAX_PAGE);
    let mut response = json!({"job":id,"status":status.status,"phase":status.phase,
        "processed":status.processed,"total":job.paths.len(),"skipped":status.skipped,
        "errors":status.errors,"group_count":status.groups.len()});
    if job.kind == "bpm" {
        response["no_tempo"] = json!(status.no_tempo);
        let detected = status
            .detected
            .iter()
            .skip(offset)
            .take(limit)
            .collect::<Vec<_>>();
        response["detected"] = json!(detected);
        response["next_offset"] = json!((offset.saturating_add(detected.len())
            < status.detected.len())
        .then_some(offset.saturating_add(detected.len())));
        return Ok(response);
    }
    if let Some(group) = args.get("group").and_then(Value::as_u64) {
        let group = status
            .groups
            .get(group as usize)
            .ok_or_else(|| ServiceError::invalid("Group is outside scan results"))?;
        let mut paths = Vec::new();
        let mut max_bytes = 768 * 1024usize;
        for index in group.indices.iter().skip(offset).take(limit) {
            let path = job.paths.get(*index).ok_or_else(missing_handle)?;
            let wire_bytes = path.len().saturating_mul(6).saturating_add(3);
            if !paths.is_empty() && wire_bytes > max_bytes {
                break;
            }
            max_bytes = max_bytes.saturating_sub(wire_bytes);
            paths.push(path);
        }
        response["group"] = json!({"id":group.id,"label":group.label,"reason":group.reason,"confidence":group.confidence,"member_count":group.indices.len()});
        response["members"] = json!(paths);
        response["next_offset"] = json!((offset.saturating_add(paths.len()) < group.indices.len())
            .then_some(offset.saturating_add(paths.len())));
    } else {
        let include_members = job.owner == SSH_OWNER_ID && flag(args, "include_members");
        let paged_members = include_members && flag(args, "paged_members");
        let mut groups = Vec::new();
        let mut remaining = 768 * 1024usize;
        for (i, group) in status.groups.iter().enumerate().skip(offset).take(limit) {
            let mut value = json!({"index":i,"id":group.id,"label":group.label,"reason":group.reason,"confidence":group.confidence,"member_count":group.indices.len()});
            let bytes = json_accounting::size(&value)? + 1;
            if bytes > remaining && !groups.is_empty() {
                break;
            }
            remaining = remaining.saturating_sub(bytes);
            if include_members {
                let paths = group
                    .indices
                    .iter()
                    .filter_map(|index| job.paths.get(*index));
                if !paged_members {
                    value["paths"] = json!(paths.collect::<Vec<_>>());
                } else {
                    let mut available = remaining.saturating_sub(12);
                    let fits = paths.clone().all(|path| {
                        let bytes = path.len().saturating_mul(6).saturating_add(3);
                        let fits = bytes <= available;
                        available = available.saturating_sub(bytes);
                        fits
                    });
                    if fits {
                        remaining = available;
                        value["paths"] = json!(paths.collect::<Vec<_>>());
                    }
                }
            }
            groups.push(value);
        }
        response["next_offset"] = json!((offset.saturating_add(groups.len())
            < status.groups.len())
        .then_some(offset.saturating_add(groups.len())));
        response["groups"] = json!(groups);
    }
    Ok(response)
}

/// The owned path strings a scan job retains, and the bytes they actually
/// occupy. `to_string_lossy` can expand one invalid byte to a three-byte
/// replacement character, so the admission budget must use these lengths rather
/// than the source `OsStr` lengths.
fn retained_path_bytes(paths: &Vec<String>) -> usize {
    paths.iter().fold(
        paths
            .capacity()
            .saturating_mul(std::mem::size_of::<String>()),
        |bytes, path| bytes.saturating_add(path.capacity()),
    )
}

fn retained_paths(paths: &[PathBuf], limit: usize) -> ServiceResult<(Vec<String>, usize)> {
    let quota = || ServiceError::new("quota", "Analysis path storage exceeds its budget");
    if paths.len().saturating_mul(std::mem::size_of::<String>()) > limit {
        return Err(quota());
    }
    let mut retained = Vec::new();
    retained
        .try_reserve_exact(paths.len())
        .map_err(|_| quota())?;
    let mut bytes = retained_path_bytes(&retained);
    if bytes > limit {
        return Err(quota());
    }
    for path in paths {
        let value = path.to_string_lossy().into_owned();
        if value.capacity() > limit.saturating_sub(bytes) {
            return Err(quota());
        }
        bytes += value.capacity();
        retained.push(value);
    }
    Ok((retained, bytes))
}

fn safe_name(name: &str) -> ServiceResult<String> {
    let name = name.trim();
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\', '\0', ':'])
        || name.ends_with(['.', ' '])
        || tagrex_core::scanner::is_supported_audio(Path::new(name))
    {
        return Err(ServiceError::invalid(
            "Output name must be a plain non-audio filename",
        ));
    }
    Ok(name.into())
}

fn portable_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|p| {
            p.components()
                .map(|p| p.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_else(|_| path.to_string_lossy().into_owned())
}

fn output_error(error: tagrex_commands::OutputError) -> ServiceError {
    let code = match &error {
        tagrex_commands::OutputError::RecoveryRequired { .. } => "recovery_required",
        tagrex_commands::OutputError::Resource(tagrex_core::resources::AdmissionError::Busy) => {
            "resource_busy"
        }
        tagrex_commands::OutputError::Resource(
            tagrex_core::resources::AdmissionError::TooLarge,
        ) => "resource_limit",
        tagrex_commands::OutputError::Changed(_) => "stale_file",
        other if other.kind() == std::io::ErrorKind::AlreadyExists => "output_exists",
        _ => "output_failed",
    };
    ServiceError::new(code, error.to_string())
}

fn export_limit(_: export::OutputLimit) -> ServiceError {
    ServiceError::new(
        "quota",
        "Export exceeds the 64 MiB output budget or available memory",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (PathBuf, Service, Principal, Principal, Vec<PathBuf>) {
        let root = std::env::temp_dir().join(opaque("mcp-output-test").unwrap());
        let media = root.join("media");
        fs::create_dir_all(&media).unwrap();
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&116u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&80u32.to_le_bytes());
        wav.extend_from_slice(&[0; 80]);
        let paths = vec![media.join("a.wav"), media.join("b.wav")];
        for path in &paths {
            fs::write(path, &wav).unwrap();
        }
        let app = App::open(&media, &root.join("journal.sqlite")).unwrap();
        let service = Service::new(Arc::new(Mutex::new(Some(app))), root.join("service")).unwrap();
        service.set_enabled(true).unwrap();
        let grant = Grant {
            roots: vec![media],
            actions: ["read".into(), "outputs".into()].into(),
            max_files: 10,
            ..Grant::default()
        };
        let one = service.pair_client("one".into(), grant.clone()).unwrap();
        let two = service.pair_client("two".into(), grant).unwrap();
        let one = service.authenticate(&one.credential).unwrap();
        let two = service.authenticate(&two.credential).unwrap();
        (root, service, one, two, paths)
    }

    #[test]
    fn failed_analysis_worker_finishes_and_can_be_released() {
        struct PanickingBpm;

        impl DesktopBackend for PanickingBpm {
            fn call(&self, _: &str, _: Value) -> ServiceResult<Value> {
                Err(ServiceError::invalid("Unexpected desktop action"))
            }

            fn bpm(
                &self,
                _: &[PathBuf],
                _: &AtomicBool,
                _: &mut dyn FnMut(usize, usize),
            ) -> ServiceResult<Value> {
                panic!("fixture analysis worker panic")
            }
        }

        let (root, service, actor, _, paths) = fixture();
        service.set_desktop_backend(Arc::new(PanickingBpm)).unwrap();
        let (send, received) = std::sync::mpsc::channel();
        service
            .set_event_sink(Arc::new(move |name, payload| {
                if name == "analysis_changed" && payload["complete"] == true {
                    let _ = send.send(payload);
                }
            }))
            .unwrap();
        let original = fs::read(&paths[0]).unwrap();
        let started = service
            .call(&actor, "analysis.bpm", json!({"paths":[paths[0]]}))
            .unwrap();
        let stopped = received.recv_timeout(std::time::Duration::from_secs(2));
        let status = service.call(
            &actor,
            "analysis.bpm",
            json!({"action":"status","job":started["job"]}),
        );
        let released = service.call(
            &actor,
            "analysis.bpm",
            json!({"action":"release","job":started["job"]}),
        );
        let unchanged = fs::read(&paths[0]).unwrap() == original;
        drop(service);
        fs::remove_dir_all(root).unwrap();

        assert_eq!(status.unwrap()["status"], "failed");
        assert_eq!(stopped.unwrap()["job"], started["job"]);
        assert_eq!(released.unwrap()["released"], started["job"]);
        assert!(unchanged);
    }

    #[test]
    fn export_previews_do_not_write_and_publication_never_overwrites_implicitly() {
        let (root, service, one, _, paths) = fixture();
        let original = fs::read(&paths[0]).unwrap();
        let args = json!({"paths":paths,"format":"csv","filename":"report.csv","preview":true});
        let preview = service.call(&one, "exports.create", args.clone()).unwrap();
        let target = root.join("media/report.csv");
        assert!(!target.exists());
        assert_eq!(preview["written"], false);
        let mut args = args;
        args["preview"] = json!(false);
        let written = service.call(&one, "exports.create", args.clone()).unwrap();
        assert_eq!(written["written"], true);
        let report = fs::read(&target).unwrap();
        assert_eq!(
            service
                .call(&one, "exports.create", args.clone())
                .unwrap_err()
                .code,
            "output_exists"
        );
        assert_eq!(fs::read(&target).unwrap(), report);
        assert_eq!(fs::read(&paths[0]).unwrap(), original);
        args["filename"] = json!("a.wav");
        args["overwrite"] = json!(true);
        assert!(service.call(&one, "exports.create", args).is_err());
        assert_eq!(fs::read(&paths[0]).unwrap(), original);
        drop(service);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_scope_and_symlink_targets_are_refused_without_modification() {
        let (root, service, one, _, paths) = fixture();
        let outside = root.join("outside");
        fs::create_dir(&outside).unwrap();
        assert_eq!(
            service
                .call(
                    &one,
                    "exports.create",
                    json!({"paths":paths,"format":"csv","filename":"report.csv","root":outside})
                )
                .unwrap_err()
                .code,
            "permission_denied"
        );
        assert!(!outside.join("report.csv").exists());
        #[cfg(unix)]
        {
            let protected = outside.join("protected.txt");
            fs::write(&protected, b"original").unwrap();
            std::os::unix::fs::symlink(&protected, root.join("media/report.csv")).unwrap();
            assert!(service
                .call(
                    &one,
                    "exports.create",
                    json!({"paths":paths,"format":"csv","filename":"report.csv","overwrite":true})
                )
                .is_err());
            assert_eq!(fs::read(protected).unwrap(), b"original");
        }
        drop(service);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recovery_freeze_refuses_publication_but_allows_read_only_manifests() {
        let (root, service, one, _, paths) = fixture();
        lock(&service.0.state).unwrap().recovery_required = true;
        let args = json!({"paths":paths,"format":"csv","filename":"report.csv"});
        assert_eq!(
            service
                .call(&one, "exports.create", args.clone())
                .unwrap_err()
                .code,
            "recovery_required"
        );
        let mut preview = args;
        preview["preview"] = json!(true);
        assert_eq!(
            service.call(&one, "exports.create", preview).unwrap()["written"],
            false
        );
        assert!(!root.join("media/report.csv").exists());
        drop(service);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn duplicate_jobs_are_private_scoped_read_only_and_releasable() {
        let (root, service, one, two, paths) = fixture();
        let original = paths
            .iter()
            .map(|p| fs::read(p).unwrap())
            .collect::<Vec<_>>();
        let started = service
            .call(
                &one,
                "analysis.duplicates",
                json!({"paths":paths,"kind":"exact"}),
            )
            .unwrap();
        let id = started["job"].as_str().unwrap();
        let args = json!({"action":"status","job":id});
        assert_eq!(
            service
                .call(&two, "analysis.duplicates", args.clone())
                .unwrap_err()
                .code,
            "invalid_handle"
        );
        let mut terminal = None;
        for _ in 0..300 {
            let status = service
                .call(&one, "analysis.duplicates", args.clone())
                .unwrap();
            if status["status"] != "running" {
                terminal = Some(status);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let terminal = terminal.expect("bounded fixture scan did not finish");
        assert_eq!(terminal["status"], "complete");
        assert_eq!(terminal["total"], 2);
        assert_eq!(terminal["group_count"], 1);
        let members = service
            .call(
                &one,
                "analysis.duplicates",
                json!({"action":"status","job":id,"group":0}),
            )
            .unwrap();
        assert_eq!(members["members"].as_array().unwrap().len(), 2);
        for (path, old) in paths.iter().zip(original) {
            assert_eq!(fs::read(path).unwrap(), old);
        }
        service
            .call(
                &one,
                "analysis.duplicates",
                json!({"action":"release","job":id}),
            )
            .unwrap();
        assert_eq!(
            service
                .call(&one, "analysis.duplicates", args)
                .unwrap_err()
                .code,
            "invalid_handle"
        );
        drop(service);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn output_names_cannot_replace_audio_or_escape_roots() {
        for bad in [
            "", ".hidden", "../x.csv", "a/b.csv", "a\\b.csv", "x.FLAC", "x.mp3.", "C:x.csv",
            "x\0.csv",
        ] {
            assert!(safe_name(bad).is_err(), "accepted {bad:?}");
        }
        assert_eq!(safe_name("my report.csv").unwrap(), "my report.csv");
    }
    #[test]
    fn every_text_export_format_uses_the_shared_row_snapshot() {
        let (root, service, one, _, paths) = fixture();
        let cases = [
            ("csv", json!({}), "a.wav"),
            ("html", json!({}), "Tagnetic export"),
            ("xml", json!({}), "<library"),
            (
                "report",
                json!({"mask":"%filenameext%|%_codec%"}),
                "a.wav|WAV",
            ),
            ("playlist", json!({}), "a.wav"),
            ("cue", json!({}), "FILE \""),
        ];
        for (format, extra, expected) in cases {
            let mut args = json!({
                "paths": paths,
                "format": format,
                "filename": format!("out.{format}"),
                "preview": false,
            });
            for (key, value) in extra.as_object().unwrap() {
                args[key] = value.clone();
            }
            service.call(&one, "exports.create", args).unwrap();
            let text = fs::read_to_string(root.join(format!("media/out.{format}"))).unwrap();
            assert!(
                text.contains(expected),
                "{format} missing {expected:?}: {text}"
            );
        }
        drop(service);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_refuses_a_track_the_native_reader_cannot_read() {
        let (root, service, one, _, _) = fixture();
        let broken = root.join("media/broken.wav");
        fs::write(&broken, b"not a wave file").unwrap();
        for format in ["csv", "html", "xml", "report", "cue", "playlist", "m3u"] {
            assert_eq!(
            service
                .call(
                    &one,
                    "exports.create",
                    json!({"paths":[broken],"format":format,"filename":"broken.csv","preview":true})
                )
                .unwrap_err()
                .code,
            "read_failed"
        );
        }
        drop(service);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn analysis_admission_counts_the_retained_lossy_path_bytes() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let raw = OsStr::from_bytes(b"/music/\xff.wav");
        let path = PathBuf::from(raw);
        let (retained, bytes) =
            retained_paths(std::slice::from_ref(&path), MAX_ANALYSIS_PATH_BYTES).unwrap();
        assert_eq!(
            bytes,
            retained[0].capacity() + std::mem::size_of::<String>()
        );
        assert!(retained_paths(std::slice::from_ref(&path), bytes - 1).is_err());
        assert!(
            bytes > raw.len(),
            "an invalid byte expands in the retained string"
        );
    }

    #[test]
    fn ssh_duplicate_index_stops_reading_at_the_metadata_budget() {
        use tagrex_core::resources::Limits;

        let track: TrackDto = serde_json::from_value(json!({
            "path":"/music/one.wav", "format":"WAV", "tags":{"title":"Known title"}
        }))
        .unwrap();
        let budget_for = |retained| {
            Budget::new(Limits {
                retained,
                transient: 0,
                total: retained,
                jobs: 0,
            })
        };
        let probe = budget_for(64 * 1024);
        let admitted = QueryRow::try_from_track_in(&track, &probe).unwrap();
        let single_row_peak = probe.usage().1.retained;
        drop(admitted);
        let budget = budget_for(single_row_peak);
        let paths = ["/music/one.wav", "/music/two.wav", "/music/end.wav"].map(PathBuf::from);
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let read_count = Arc::clone(&reads);
        let read_row = move |path: &Path| {
            read_count.fetch_add(1, Ordering::Relaxed);
            let mut row = track.clone();
            row.path = path.to_string_lossy().into_owned();
            Ok(row)
        };

        assert!(ssh_duplicate_index(&paths, &read_row, &budget, || false).is_err());
        assert_eq!(reads.load(Ordering::Relaxed), 2);
        assert_eq!(
            budget.usage().0.retained,
            0,
            "refusal releases the admitted rows"
        );
    }

    #[test]
    fn registry_pressure_reclaims_an_abandoned_ssh_result_and_keeps_observed_jobs() {
        let before_timeout = Instant::now();
        let now = before_timeout + SSH_DUPLICATE_RESULT_IDLE;
        let fresh = now - Duration::from_secs(1);
        let job = |owner: &str, kind: &str, status: &str, last_observed_at| {
            Arc::new(ScanJob {
                owner: owner.to_owned(),
                epoch: "test".into(),
                kind: kind.to_owned(),
                cancel: AtomicBool::new(false),
                discard: AtomicBool::new(false),
                paths: vec!["/music/one.wav".into(), "/music/two.wav".into()],
                status: Mutex::new(ScanStatus {
                    last_observed_at,
                    phase: status.to_owned(),
                    status: status.to_owned(),
                    processed: 2,
                    skipped: 0,
                    errors: 0,
                    groups: Vec::new(),
                    detected: Vec::new(),
                    no_tempo: 0,
                }),
            })
        };
        let mut scans = HashMap::from([
            (
                "lost-reply".to_owned(),
                job(SSH_OWNER_ID, "exact", "complete", before_timeout),
            ),
            (
                "recent-page".to_owned(),
                job(SSH_OWNER_ID, "exact", "complete", fresh),
            ),
            (
                "active".to_owned(),
                job(SSH_OWNER_ID, "exact", "running", before_timeout),
            ),
            (
                "tempo".to_owned(),
                job(SSH_OWNER_ID, "bpm", "complete", before_timeout),
            ),
        ]);
        assert!(make_room_for_scan(&mut scans, 100, now));
        assert!(
            scans.contains_key("lost-reply"),
            "no eviction without pressure"
        );
        for index in scans.len()..MAX_ANALYSIS_JOBS {
            scans.insert(
                format!("local-{index}"),
                job("local", "exact", "complete", before_timeout),
            );
        }

        assert!(!make_room_for_scan(
            &mut scans,
            100,
            now - Duration::from_secs(1)
        ));
        assert_eq!(scans.len(), MAX_ANALYSIS_JOBS);
        assert!(make_room_for_scan(&mut scans, 100, now));
        assert_eq!(scans.len(), MAX_ANALYSIS_JOBS - 1);
        assert!(!scans.contains_key("lost-reply"));
        let result = scan_page("recent-page", &scans["recent-page"], &json!({})).unwrap();
        assert_eq!(result["status"], "complete");
        assert_eq!(scans["active"].status.lock().unwrap().status, "running");
        assert!(!scans["active"].cancel.load(Ordering::Relaxed));
        assert!(scans.contains_key("tempo"));
    }

    #[test]
    fn result_pages_do_not_expand_large_groups() {
        let job = ScanJob {
            owner: "p".into(),
            epoch: "e".into(),
            kind: "exact".into(),
            cancel: AtomicBool::new(false),
            discard: AtomicBool::new(false),
            paths: (0..20_000).map(|n| format!("/music/{n}.flac")).collect(),
            status: Mutex::new(ScanStatus {
                last_observed_at: Instant::now(),
                phase: "complete".into(),
                status: "complete".into(),
                processed: 20_000,
                skipped: 0,
                errors: 0,
                detected: Vec::new(),
                no_tempo: 0,
                groups: vec![tagrex_commands::query::DuplicateQueryGroup {
                    id: "g".into(),
                    label: "Track".into(),
                    reason: "Exact".into(),
                    confidence: "exact".into(),
                    indices: (0..20_000).collect(),
                }],
            }),
        };
        let headers = scan_page("j", &job, &json!({})).unwrap();
        assert_eq!(headers["groups"][0]["member_count"], 20_000);
        assert!(headers.get("members").is_none());
        let page = scan_page("j", &job, &json!({"group":0,"offset":19_900,"limit":500})).unwrap();
        assert_eq!(page["members"].as_array().unwrap().len(), 100);
        assert!(page["next_offset"].is_null());
        let page = scan_page("j", &job, &json!({"group":0,"limit":100000})).unwrap();
        assert_eq!(page["members"].as_array().unwrap().len(), 500);
    }
}
