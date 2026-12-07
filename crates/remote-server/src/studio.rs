//! Server evaluation of the existing Studio engine. Source opens carry the
//! helper's root authority, and export keeps the engine's reviewed plan.
use crate::protocol::RpcError;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
};
use tagrex_commands::audio_studio::{
    AudioAuthorityCheck, AudioReplacementGate, AudioTreatment, CueEncoding, DraftSegment,
    FrameRange, ImportedCue, JoinClip, JoinFileAccess, OpenedRecording, RecordingProgress,
    RepairChannel, RepairLearnKind, ReviewRequest, Studio, StudioError,
};

const AUDITION_BYTES_MAX: u64 = 16 * 1024 * 1024;

pub(super) struct RemoteStudio {
    cache: PathBuf,
    studio: Arc<Studio>,
    exports: Arc<Mutex<HashMap<String, Value>>>,
    opens: Mutex<HashMap<String, Arc<Opening>>>,
}

#[derive(Default)]
struct Opening {
    cancelled: AtomicBool,
    state: Mutex<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Peaks {
    id: String,
    start: u64,
    end: u64,
    bins: usize,
    #[serde(default)]
    stereo: bool,
    #[serde(default)]
    energy: bool,
    clip_index: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Repair {
    id: String,
    start: u64,
    end: u64,
    kind: RepairLearnKind,
    channel: Option<RepairChannel>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EqThreshold {
    id: String,
    start: u64,
    end: u64,
    settings: AudioTreatment,
    band: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Compare {
    id: String,
    frame: u64,
    settings: [AudioTreatment; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JoinPaths {
    paths: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct JoinClips {
    clips: Vec<JoinClip>,
    sample_rate: Option<u32>,
    channels: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Treatment {
    id: String,
    treatment: AudioTreatment,
}

fn params<T: DeserializeOwned>(value: Value) -> Result<T, RpcError> {
    serde_json::from_value(value).map_err(|error| RpcError::invalid(error.to_string()))
}

fn result<T: Serialize>(value: Result<T, StudioError>) -> Result<Value, RpcError> {
    serde_json::to_value(value.map_err(|error| RpcError::unavailable(error.to_string()))?)
        .map_err(|error| RpcError::unavailable(error.to_string()))
}

impl RemoteStudio {
    pub(super) fn apply_file_preferences(
        &self,
        preferences: &tagrex_commands::FileOperationPreferences,
    ) {
        self.studio.apply_file_preferences(preferences);
    }

    pub(super) fn exports_idle(&self) -> bool {
        self.exports
            .lock()
            .is_ok_and(|jobs| jobs.values().all(|job| !job.is_null()))
    }

    fn convert_audition(&self, id: &str, index: usize) -> Result<Value, RpcError> {
        use tagrex_audio_workbench::{render_treated_file, OutputFormat, RenderSegment};

        let capture = || {
            self.studio
                .with_review_playback(id, index, |owner, source, rate, range, _, treatment| {
                    if owner != id || range.start != 0 {
                        return Err(StudioError::new("Choose an output from a Convert review"));
                    }
                    let end = range.end.min(u64::from(rate) * 4);
                    Ok((source, FrameRange { start: 0, end }, treatment))
                })
                .map_err(|error| RpcError::unavailable(error.to_string()))
        };
        let (source, range, treatment) = capture()?;
        tagrex_service::private_storage::ensure_private_dir(&self.cache)?;
        let mut clip = tempfile::tempfile_in(&self.cache)
            .map_err(|error| RpcError::unavailable(error.to_string()))?;
        // The output opener supplies this private file. No library path is opened for writing.
        render_treated_file(
            source,
            &[RenderSegment {
                range,
                output: PathBuf::from("Preview.flac"),
            }],
            OutputFormat::Flac,
            treatment,
            || false,
            |_| {},
            |_| clip.try_clone(),
        )
        .map_err(|error| RpcError::unavailable(error.to_string()))?;
        // Revalidate the review and held source before returning audible output.
        capture()?;
        clip.rewind()
            .map_err(|error| RpcError::unavailable(error.to_string()))?;
        let mut bytes = Vec::new();
        clip.take(AUDITION_BYTES_MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| RpcError::unavailable(error.to_string()))?;
        if bytes.is_empty() || bytes.len() as u64 > AUDITION_BYTES_MAX {
            return Err(RpcError::unavailable(
                "The Convert audition exceeds the preview size limit",
            ));
        }
        Ok(json!({"offset":0,"bytes":bytes.len(),"data":STANDARD.encode(bytes)}))
    }

    pub(super) fn new(cache: PathBuf) -> Self {
        Self {
            cache,
            studio: Arc::new(Studio::default()),
            exports: Arc::default(),
            opens: Mutex::default(),
        }
    }

    pub(super) fn open(
        &self,
        path: PathBuf,
        opener: impl Fn() -> std::io::Result<std::fs::File> + Send + Sync + 'static,
    ) -> Result<Value, RpcError> {
        result(self.studio.open_confined(path, opener, || false))
    }

    pub(super) fn open_start(
        &self,
        id: String,
        path: PathBuf,
        opener: impl Fn() -> std::io::Result<std::fs::File> + Send + Sync + 'static,
    ) -> Result<Value, RpcError> {
        self.queue_open(id, move |studio, cancelled, progress| {
            studio.open_confined_with_progress(path, opener, cancelled, progress)
        })
    }

    fn queue_open(
        &self,
        id: String,
        open: impl FnOnce(
                &Studio,
                &dyn Fn() -> bool,
                &mut dyn FnMut(RecordingProgress),
            ) -> Result<OpenedRecording, StudioError>
            + Send
            + 'static,
    ) -> Result<Value, RpcError> {
        if id.is_empty() || id.len() > 96 {
            return Err(RpcError::invalid("Invalid audio request ID"));
        }
        let mut opens = self
            .opens
            .lock()
            .map_err(|_| RpcError::unavailable("Opening state unavailable"))?;
        if opens.contains_key(&id) {
            return Ok(json!({"id":id}));
        }
        let pending_count = opens
            .values()
            .filter(|previous| {
                previous
                    .state
                    .lock()
                    .is_ok_and(|state| state["phase"] == "opening")
            })
            .count();
        if pending_count >= 2 || opens.len() >= 16 {
            return Err(RpcError::unavailable(
                "The server already has recordings opening",
            ));
        }
        let job = Arc::new(Opening {
            state: Mutex::new(json!({"phase":"opening"})),
            ..Opening::default()
        });
        let pending = Arc::clone(&job);
        let studio = self.studio.clone();
        thread::Builder::new()
            .name("tagnetic-remote-studio".into())
            .spawn(move || {
                let cancelled = || pending.cancelled.load(Ordering::Acquire);
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    open(&studio, &cancelled, &mut |progress| {
                        if let Ok(mut state) = pending.state.lock() {
                            *state = json!({"phase":"opening","progress":progress});
                        }
                    })
                }));
                let result = match outcome {
                    Ok(Ok(opened)) => json!({"phase":"complete","source":opened}),
                    Ok(Err(_)) if cancelled() => json!({"phase":"cancelled"}),
                    Ok(Err(error)) => json!({"phase":"failed","message":error.to_string()}),
                    Err(_) => {
                        json!({"phase":"failed","message":"The recording could not be opened"})
                    }
                };
                if let Ok(mut state) = pending.state.lock() {
                    if cancelled() {
                        if let Some(id) = result["source"]["id"].as_str() {
                            let _ = studio.close(id);
                        }
                        *state = json!({"phase":"cancelled"});
                    } else {
                        *state = result;
                    }
                }
            })?;
        opens.insert(id.clone(), job);
        Ok(json!({"id":id}))
    }

    pub(super) fn import_cue(
        &self,
        id: &str,
        file: std::fs::File,
        encoding: CueEncoding,
    ) -> Result<Value, RpcError> {
        result::<ImportedCue>(self.studio.import_cue_file(id, file, encoding))
    }

    pub(super) fn call(
        &self,
        root: &Path,
        tool: &str,
        args: Value,
        access: impl Fn(&Path, bool) -> std::io::Result<std::fs::File>,
        track: JoinFileAccess,
        (authority, replacement_gate): (AudioAuthorityCheck, Option<AudioReplacementGate>),
    ) -> Result<Value, RpcError> {
        match tool {
            "studio.open_status" | "studio.open_cancel" => {
                let request: Id = params(args)?;
                let mut opens = self
                    .opens
                    .lock()
                    .map_err(|_| RpcError::unavailable("Opening state unavailable"))?;
                let job = opens
                    .get(&request.id)
                    .cloned()
                    .ok_or_else(|| RpcError::unavailable("The opening request has closed"))?;
                let state = job
                    .state
                    .lock()
                    .map_err(|_| RpcError::unavailable("Opening state unavailable"))?;
                if tool == "studio.open_cancel" {
                    job.cancelled.store(true, Ordering::Release);
                    if let Some(id) = state["source"]["id"].as_str() {
                        let _ = self.studio.close(id);
                    }
                    opens.remove(&request.id);
                    return Ok(json!({"cancelled":true}));
                }
                if state["phase"] != "opening" {
                    opens.remove(&request.id);
                }
                Ok(state.clone())
            }
            "studio.source_bytes" => {
                const BLOCK: u64 = 512 * 1024;
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct SourceBytes {
                    id: String,
                    offset: u64,
                }
                let request: SourceBytes = params(args)?;
                let response = self.studio.with_playback_source(
                    &request.id, AudioTreatment::default(), |mut file, _, _, _, _| {
                        let length = file.metadata().map_err(StudioError::new)?.len();
                        if request.offset > length {
                            return Err(StudioError::new("The preview offset is outside the recording"));
                        }
                        file.seek(SeekFrom::Start(request.offset)).map_err(StudioError::new)?;
                        let mut bytes = vec![0; BLOCK.min(length - request.offset) as usize];
                        file.read_exact(&mut bytes).map_err(StudioError::new)?;
                        Ok(json!({"bytes":length,"offset":request.offset,"data":STANDARD.encode(bytes)}))
                    },
                );
                self.studio
                    .check_source(&request.id)
                    .map_err(|error| RpcError::unavailable(error.to_string()))?;
                result(response)
            }
            "studio.convert_audition" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Audition {
                    id: String,
                    index: usize,
                }
                let request: Audition = params(args)?;
                self.convert_audition(&request.id, request.index)
            }
            "studio.join_inspect" => {
                let request: JoinPaths = params(args)?;
                result(
                    self.studio
                        .inspect_join_with_access(request.paths, Some(&track), || false),
                )
            }
            "studio.join_trim" => {
                let request: JoinClips = params(args)?;
                result(
                    self.studio
                        .trim_join_with_access(request.clips, Some(&track), || false),
                )
            }
            "studio.join_measure" => {
                let request: JoinClips = params(args)?;
                result(
                    self.studio
                        .measure_join_with_access(request.clips, Some(&track), || false),
                )
            }
            "studio.join_open" => {
                let request: JoinClips = params(args)?;
                tagrex_service::private_storage::ensure_private_dir(&self.cache)?;
                self.studio.clean_join_cache(&self.cache);
                result(self.studio.open_join_with_access(
                    request.clips,
                    &self.cache,
                    (request.sample_rate, request.channels),
                    Some(&track),
                    || false,
                    |_| {},
                ))
            }
            "studio.join_start" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields, rename_all = "camelCase")]
                struct JoinOpening {
                    id: String,
                    clips: Vec<JoinClip>,
                    sample_rate: Option<u32>,
                    channels: Option<u16>,
                }
                let request: JoinOpening = params(args)?;
                tagrex_service::private_storage::ensure_private_dir(&self.cache)?;
                let cache = self.cache.clone();
                self.queue_open(request.id, move |studio, cancelled, progress| {
                    studio.clean_join_cache(&cache);
                    studio.open_join_with_access(
                        request.clips,
                        &cache,
                        (request.sample_rate, request.channels),
                        Some(&track),
                        cancelled,
                        progress,
                    )
                })
            }
            "studio.treatment" => {
                let request: Treatment = params(args)?;
                result(
                    self.studio
                        .prepare_treatment(&request.id, request.treatment, || false),
                )
            }
            "studio.close" => {
                let request: Id = params(args)?;
                self.studio
                    .close(&request.id)
                    .map_err(|error| RpcError::unavailable(error.to_string()))?;
                Ok(json!({"closed":true}))
            }
            "studio.peaks" => {
                let request: Peaks = params(args)?;
                let range = FrameRange {
                    start: request.start,
                    end: request.end,
                };
                if let Some(clip) = request.clip_index {
                    result(self.studio.join_clip_peaks(
                        &request.id,
                        clip,
                        range,
                        request.bins,
                        (request.stereo, request.energy),
                        || false,
                    ))
                } else {
                    result(self.studio.peaks(
                        &request.id,
                        range,
                        request.bins,
                        request.stereo,
                        request.energy,
                        || false,
                    ))
                }
            }
            "studio.recovery_location" => {
                Ok(json!({"path":self.cache.with_file_name("audio-recovery")}))
            }
            "studio.write_cue" | "studio.join_write_cue" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct CueWrite {
                    id: String,
                    path: Option<PathBuf>,
                    export_id: Option<String>,
                    segments: Vec<DraftSegment>,
                    tags: std::collections::BTreeMap<String, String>,
                }
                let request: CueWrite = params(args)?;
                match (tool, request.path, request.export_id) {
                    ("studio.write_cue", Some(path), None) => {
                        result(self.studio.save_cue_with_access(
                            &request.id,
                            &path,
                            &request.segments,
                            &request.tags,
                            Some(&access),
                        ))
                    }
                    ("studio.join_write_cue", None, Some(export_id)) => {
                        result(self.studio.save_join_cue_with_access(
                            &request.id,
                            &export_id,
                            &request.segments,
                            &request.tags,
                            Some(&access),
                        ))
                    }
                    _ => Err(RpcError::invalid(
                        "Choose a CUE destination or a completed export",
                    )),
                }
            }
            "studio.preview" => {
                let mut args = args;
                let artwork = args
                    .as_object_mut()
                    .and_then(|request| request.remove("artworkData"));
                let artwork = artwork
                    .map(|value| {
                        let data = value
                            .as_str()
                            .ok_or_else(|| RpcError::invalid("Expected encoded artwork"))?;
                        if data.len() > (32_usize * 1024 * 1024).div_ceil(3) * 4 {
                            return Err(RpcError::invalid("The Studio artwork exceeds 32 MiB"));
                        }
                        STANDARD
                            .decode(data)
                            .map_err(|_| RpcError::invalid("Invalid Studio artwork"))
                    })
                    .transpose()?;
                let recovery = self.cache.with_file_name("audio-recovery");
                let request = params::<ReviewRequest>(args)?;
                if request.needs_recovery() {
                    tagrex_service::private_storage::ensure_private_dir(&recovery)?;
                }
                result(self.studio.preview_confined(
                    request,
                    root,
                    &access,
                    (&track, authority, replacement_gate),
                    &recovery,
                    artwork,
                ))
            }
            "studio.undo_replacement" => {
                let request: Id = params(args)?;
                result(self.studio.undo_replacement(&request.id))
            }
            "studio.published_folder" => {
                let request: Id = params(args)?;
                let folder = self
                    .studio
                    .published_folder(&request.id)
                    .map_err(|error| RpcError::unavailable(error.to_string()))?;
                #[cfg(windows)]
                let folder = PathBuf::from(crate::library::windows_studio_wire_path(&folder));
                access(&folder, true)?;
                Ok(json!({"path":folder}))
            }
            "studio.eq_match" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Match {
                    id: String,
                    range: FrameRange,
                    reference: String,
                }
                let request: Match = params(args)?;
                let reference = track(Path::new(&request.reference))?;
                result(self.studio.match_reference_file(
                    &request.id,
                    request.range,
                    reference,
                    || false,
                ))
            }
            "studio.probe" => {
                use tagrex_audio_workbench::TreatmentProbeOptions;
                #[derive(Default, Deserialize)]
                #[serde(default, rename_all = "camelCase")]
                struct Probe {
                    id: String,
                    frame: u64,
                    treatment: AudioTreatment,
                    spectrum: Option<bool>,
                    spectrum_view: tagrex_audio_workbench::SpectrumView,
                    spectrogram: bool,
                    viewport: Option<FrameRange>,
                    spectrogram_channel: tagrex_audio_workbench::SpectrogramChannel,
                    spectrogram_treated: bool,
                    spectrogram_difference: bool,
                    spectrogram_detail: tagrex_audio_workbench::SpectrogramDetail,
                    spectrogram_focus: Option<tagrex_audio_workbench::SpectrogramFocus>,
                }
                let request: Probe = params(args)?;
                let options = TreatmentProbeOptions {
                    spectrum: request.spectrum.unwrap_or(true),
                    spectrum_view: request.spectrum_view,
                    spectrogram: request.spectrogram,
                    viewport: request.viewport,
                    spectrogram_channel: request.spectrogram_channel,
                    spectrogram_treated: request.spectrogram_treated,
                    spectrogram_difference: request.spectrogram_difference,
                    spectrogram_detail: request.spectrogram_detail,
                    spectrogram_focus: request.spectrogram_focus,
                };
                result(self.studio.treatment_probe(
                    &request.id,
                    request.frame,
                    request.treatment,
                    options,
                    || false,
                ))
            }
            "studio.export" => self.export(root.to_owned(), params::<Id>(args)?.id),
            "studio.progress" => {
                let request: Id = params(args)?;
                let active = self
                    .exports
                    .lock()
                    .map_err(|_| RpcError::unavailable("Studio queue unavailable"))?;
                if let Some(finished) = active.get(&request.id).filter(|value| !value.is_null()) {
                    return Ok(finished.clone());
                }
                match self.studio.progress(&request.id) {
                    Ok(progress) => result(Ok(progress)),
                    Err(_) if active.contains_key(&request.id) => Ok(json!({"phase":"queued"})),
                    Err(error) => Err(RpcError::unavailable(error.to_string())),
                }
            }
            "studio.cancel" => {
                self.studio
                    .cancel(&params::<Id>(args)?.id)
                    .map_err(|error| RpcError::unavailable(error.to_string()))?;
                Ok(json!({"cancelled":true}))
            }
            "studio.compare_levels" => {
                let request: Compare = params(args)?;
                result(self.studio.compare_preview_levels(
                    &request.id,
                    request.frame,
                    request.settings,
                    || false,
                ))
            }
            "studio.learn_repair" => {
                let request: Repair = params(args)?;
                result(self.studio.learn_repair(
                    &request.id,
                    FrameRange {
                        start: request.start,
                        end: request.end,
                    },
                    request.kind,
                    request.channel,
                    || false,
                ))
            }
            "studio.learn_eq_threshold" => {
                let request: EqThreshold = params(args)?;
                result(self.studio.learn_eq_threshold(
                    &request.id,
                    FrameRange {
                        start: request.start,
                        end: request.end,
                    },
                    request.settings,
                    request.band,
                    || false,
                ))
            }
            _ => Err(RpcError::invalid("Unknown server Studio action")),
        }
    }

    fn export(&self, root: PathBuf, id: String) -> Result<Value, RpcError> {
        let mut active = self
            .exports
            .lock()
            .map_err(|_| RpcError::unavailable("Studio queue unavailable"))?;
        if active.contains_key(&id) {
            return Ok(json!({"id":id}));
        }
        if active.values().any(Value::is_null) {
            return Err(RpcError::unavailable("An audio export is already running"));
        }
        // Studio publishes the normal reviewed output and keeps its native
        // result. Here we retain only recent RPC completion receipts.
        if active.len() >= 32 {
            active.retain(|_, value| value.is_null());
        }
        active.insert(id.clone(), Value::Null);
        let studio = self.studio.clone();
        let receipts = self.exports.clone();
        let work_id = id.clone();
        if let Err(error) = thread::Builder::new()
            .name("tagnetic-remote-export".into())
            .spawn(move || {
                let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    studio.export_with_library(&work_id, Some(&root))
                })) {
                    Ok(Ok(export)) => json!({"phase":"complete","result":export}),
                    Ok(Err(error)) => json!({"phase":"failed","message":error.to_string()}),
                    Err(_) => json!({"phase":"failed","message":"The recording export failed"}),
                };
                receipts
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(work_id, outcome);
            })
        {
            active.remove(&id);
            return Err(error.into());
        }
        Ok(json!({"id":id}))
    }
}
