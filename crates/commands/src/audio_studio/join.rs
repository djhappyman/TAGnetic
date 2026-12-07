use super::*;
use std::fs::OpenOptions;
use std::io::{Read, Write};

const SCRATCH_PREFIX: &str = "studio-join-";
const SCRATCH_AUDIO: &str = "Joined recording.wav";
const SCRATCH_MARKER: &str = ".lease";
pub(super) const SCRATCH_SIGNATURE: &[u8] = b"TAGnetic Studio Join v1\n";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinClip {
    path: String,
    start_frame: u64,
    end_frame: u64,
    source_stamp: Option<String>,
    #[serde(default)]
    gain_db: f32,
    #[serde(default)]
    fade_in: audio::JoinBlend,
    #[serde(default)]
    fade_start_ms: u32,
    #[serde(default)]
    fade_end_ms: u32,
    #[serde(default)]
    fade_start_tension: f64,
    #[serde(default)]
    fade_end_tension: f64,
}

impl JoinClip {
    fn range(&self) -> Result<FrameRange> {
        if self.start_frame >= self.end_frame {
            return Err(StudioError::new("Every clip needs a nonempty audio range"));
        }
        Ok(FrameRange {
            start: self.start_frame,
            end: self.end_frame,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinRecording {
    path: String,
    frames: u64,
    sample_rate: u32,
    channels: u16,
    source_stamp: String,
    tags: Values,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClipWaveform {
    overview: Vec<f32>,
    overview_rms: Vec<f32>,
    stereo_overview: Option<Vec<f32>>,
    stereo_overview_rms: Option<Vec<f32>>,
}

pub type JoinFileAccess = Arc<dyn Fn(&Path) -> std::io::Result<File> + Send + Sync>;

struct JoinOrigin {
    path: PathBuf,
    key: String,
    access: Option<JoinFileAccess>,
}

impl JoinOrigin {
    fn open(path: &Path, access: Option<&JoinFileAccess>) -> Result<(Self, File)> {
        let (path, file) = if let Some(open) = access {
            (path.to_owned(), open(path).map_err(StudioError::new)?)
        } else {
            let path = path.canonicalize().map_err(StudioError::new)?;
            let file = open_regular(&path)?;
            (path, file)
        };
        let stamp = Stamp::of(&file)?;
        let identity = same_file::Handle::from_file(file.try_clone().map_err(StudioError::new)?)
            .map_err(StudioError::new)?;
        let key = stamp_key(&identity, &stamp);
        Ok((
            Self {
                path,
                key,
                access: access.cloned(),
            },
            file,
        ))
    }

    fn tags(&self) -> Result<tagrex_core::model::TrackFile> {
        if let Some(open) = &self.access {
            let name = self
                .path
                .file_name()
                .ok_or_else(|| StudioError::new("Expected an audio clip"))?;
            let file = open(&self.path).map_err(StudioError::new)?;
            TagEngine::read_with_props_file(file, Path::new(name))
                .map(|read| read.file)
                .map_err(StudioError::new)
        } else {
            TagEngine::read(&self.path).map_err(StudioError::new)
        }
    }

    fn covers(&self) -> Result<Vec<CoverArt>> {
        if let Some(open) = &self.access {
            let name = self
                .path
                .file_name()
                .ok_or_else(|| StudioError::new("Expected an audio clip"))?;
            let file = open(&self.path).map_err(StudioError::new)?;
            TagEngine::read_covers_file(file, Path::new(name)).map_err(StudioError::new)
        } else {
            TagEngine::read_covers(&self.path).map_err(StudioError::new)
        }
    }

    fn check(&self) -> Result<()> {
        if Self::open(&self.path, self.access.as_ref())
            .is_ok_and(|(current, _)| current.key == self.key)
        {
            return Ok(());
        }
        Err(StudioError::new(format!(
            "A source recording changed or moved. Add it again before saving: {}",
            self.path.display()
        )))
    }
}

pub(super) struct JoinedTimeline {
    _lease: File,
    _scratch: tempfile::TempDir,
    origins: Vec<JoinOrigin>,
    prepared: BTreeMap<ClipCacheKey, Arc<audio::PreparedJoinClip>>,
    pub(super) clip_order: Vec<Arc<audio::PreparedJoinClip>>,
    pub(super) warnings: Vec<String>,
    pub(super) has_mp3: bool,
}

type ClipCacheKey = (String, u64, u64, u32, u16, u32);

impl JoinedTimeline {
    pub(super) fn first_covers(&self) -> Result<Vec<CoverArt>> {
        self.origins[0].covers()
    }

    pub(super) fn check_confined_origins(&self) -> Result<()> {
        if self.origins.is_empty() || self.origins.iter().any(|origin| origin.access.is_none()) {
            return Err(StudioError::new(
                "The joined recording has an unapproved source",
            ));
        }
        self.check_origins()
    }

    pub(super) fn check_origins(&self) -> Result<()> {
        for origin in &self.origins {
            origin.check()?;
        }
        Ok(())
    }
}

fn check_count(len: usize) -> Result<()> {
    if len != 0 && len <= MAX_TRACKS {
        Ok(())
    } else {
        Err(StudioError::new("Choose between 1 and 200 clips"))
    }
}

fn check_cancelled(cancelled: &mut impl FnMut() -> bool) -> Result<()> {
    if cancelled() {
        Err(StudioError::new("Opening the joined recording was stopped"))
    } else {
        Ok(())
    }
}

fn read_clip(
    clip: &JoinClip,
    access: Option<&JoinFileAccess>,
) -> Result<(JoinOrigin, File, FrameRange)> {
    let range = clip.range()?;
    let (origin, file) = JoinOrigin::open(Path::new(&clip.path), access)?;
    if clip
        .source_stamp
        .as_ref()
        .is_some_and(|key| *key != origin.key)
    {
        return Err(StudioError::new(format!(
            "The recording changed. Add it again: {}",
            origin.path.display()
        )));
    }
    Ok((origin, file, range))
}

impl Studio {
    /// Reclaim only tagged, unlocked Join scratch with no unexpected files.
    pub fn clean_join_cache(&self, cache: &Path) {
        let Ok(entries) = std::fs::read_dir(cache) else {
            return;
        };
        for entry in entries.flatten() {
            if !entry
                .file_name()
                .to_string_lossy()
                .starts_with(SCRATCH_PREFIX)
                || !entry.file_type().is_ok_and(|kind| kind.is_dir())
            {
                continue;
            }
            clean_scratch(&entry.path());
        }
    }

    pub fn inspect_join(
        &self,
        paths: Vec<String>,
        cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<JoinRecording>> {
        self.inspect_join_with_access(paths, None, cancelled)
    }

    pub fn inspect_join_with_access(
        &self,
        paths: Vec<String>,
        access: Option<&JoinFileAccess>,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<JoinRecording>> {
        check_count(paths.len())?;
        let _policy = self.policy.enter();
        paths
            .into_iter()
            .map(|path| {
                check_cancelled(&mut cancelled)?;
                let (origin, file) = JoinOrigin::open(Path::new(&path), access)?;
                let probe = audio::probe_file(file.try_clone().map_err(StudioError::new)?)
                    .map_err(StudioError::new)?;
                let info = if probe.frame_count == audio::FrameCount::Declared {
                    // Assembly verifies that the declared extent can be decoded.
                    probe.source
                } else {
                    audio::inspect_file(file, 1, &mut cancelled)
                        .map_err(StudioError::new)?
                        .source
                };
                let tagged = origin.tags()?;
                origin.check()?;
                check_cancelled(&mut cancelled)?;
                Ok(JoinRecording {
                    path,
                    frames: info.frames,
                    sample_rate: info.sample_rate,
                    channels: info.channels,
                    source_stamp: origin.key,
                    tags: public_tags(&tagged.tags),
                })
            })
            .collect()
    }

    pub fn trim_join(
        &self,
        clips: Vec<JoinClip>,
        cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<Option<FrameRange>>> {
        self.trim_join_with_access(clips, None, cancelled)
    }

    pub fn trim_join_with_access(
        &self,
        clips: Vec<JoinClip>,
        access: Option<&JoinFileAccess>,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<Option<FrameRange>>> {
        check_count(clips.len())?;
        clips
            .iter()
            .map(|clip| {
                check_cancelled(&mut cancelled)?;
                let (origin, file, range) = read_clip(clip, access)?;
                let remaining = audio::join_edge_silence(file, range, &mut cancelled)
                    .map_err(StudioError::new)?;
                origin.check()?;
                Ok(remaining.filter(|remaining| *remaining != range))
            })
            .collect()
    }

    pub fn measure_join(
        &self,
        clips: Vec<JoinClip>,
        cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<JoinLoudness>> {
        self.measure_join_with_access(clips, None, cancelled)
    }

    pub fn measure_join_with_access(
        &self,
        clips: Vec<JoinClip>,
        access: Option<&JoinFileAccess>,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<JoinLoudness>> {
        check_count(clips.len())?;
        clips
            .iter()
            .map(|clip| {
                check_cancelled(&mut cancelled)?;
                let (origin, file, range) = read_clip(clip, access)?;
                let measured = audio::join_clip_loudness(file, range, &mut cancelled)
                    .map_err(StudioError::new)?;
                origin.check()?;
                Ok(measured)
            })
            .collect()
    }

    pub fn open_join(
        &self,
        clips: Vec<JoinClip>,
        cache: &Path,
        sample_rate: Option<u32>,
        channels: Option<u16>,
        cancelled: impl FnMut() -> bool,
        progress: impl FnMut(RecordingProgress),
    ) -> Result<OpenedRecording> {
        self.open_join_with_access(
            clips,
            cache,
            (sample_rate, channels),
            None,
            cancelled,
            progress,
        )
    }

    pub fn open_join_with_access(
        &self,
        clips: Vec<JoinClip>,
        cache: &Path,
        (sample_rate, channels): (Option<u32>, Option<u16>),
        access: Option<&JoinFileAccess>,
        mut cancelled: impl FnMut() -> bool,
        mut progress: impl FnMut(RecordingProgress),
    ) -> Result<OpenedRecording> {
        check_count(clips.len())?;
        if lock(&self.state)?.sources.len() >= MAX_SESSIONS {
            return Err(StudioError::new(
                "Close an audio studio session before opening another",
            ));
        }
        let warm: BTreeMap<_, _> = lock(&self.state)?
            .sources
            .values()
            .filter_map(|source| source.joined.as_ref())
            .flat_map(|joined| {
                joined
                    .prepared
                    .iter()
                    .map(|(key, clip)| (key.clone(), clip.clone()))
            })
            .collect();
        let _policy = self.policy.enter();
        let mut inputs = Vec::with_capacity(clips.len());
        let mut origins = Vec::<JoinOrigin>::with_capacity(clips.len());
        let mut tags = None::<TagMap>;
        let mut layouts = Vec::new();
        let mut has_mp3 = false;
        for clip in &clips {
            check_cancelled(&mut cancelled)?;
            let (origin, file, range) = read_clip(clip, access)?;
            let key = origin.key.clone();
            if !origins.iter().any(|known| known.path == origin.path) {
                let tagged = origin.tags()?;
                has_mp3 |= tagged.format == AudioFormat::Mp3;
                let next = tagged.tags;
                layouts.push(
                    audio::probe_file(file.try_clone().map_err(StudioError::new)?)
                        .map_err(StudioError::new)?
                        .source,
                );
                match &mut tags {
                    Some(common) => common.retain(|key, value| next.get(key) == Some(value)),
                    None => tags = Some(next),
                }
                origins.push(origin);
            }
            inputs.push((
                key,
                audio::JoinInput {
                    file,
                    range,
                    gain_db: clip.gain_db,
                },
                audio::JoinBlend {
                    fade_start_ms: clip.fade_start_ms,
                    fade_end_ms: clip.fade_end_ms,
                    fade_start_tension: clip.fade_start_tension,
                    fade_end_tension: clip.fade_end_tension,
                    ..clip.fade_in
                },
            ));
        }
        check_cancelled(&mut cancelled)?;
        std::fs::create_dir_all(cache).map_err(StudioError::new)?;
        let scratch = tempfile::Builder::new()
            .prefix(SCRATCH_PREFIX)
            .tempdir_in(cache)
            .map_err(StudioError::new)?;
        let mut lease = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(scratch.path().join(SCRATCH_MARKER))
            .map_err(StudioError::new)?;
        lease.try_lock().map_err(StudioError::new)?;
        lease
            .write_all(SCRATCH_SIGNATURE)
            .map_err(StudioError::new)?;
        let path = scratch.path().join(SCRATCH_AUDIO);
        let output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(StudioError::new)?;
        let rate = sample_rate.unwrap_or(layouts[0].sample_rate);
        let channel_count = channels.unwrap_or(1).max(
            layouts
                .iter()
                .map(|layout| layout.channels)
                .max()
                .unwrap_or(1),
        );
        let mut prepared = BTreeMap::<ClipCacheKey, Arc<audio::PreparedJoinClip>>::new();
        let mut rendered = Vec::with_capacity(inputs.len());
        let clip_count = inputs.len();
        for (index, (stamp, input, blend)) in inputs.into_iter().enumerate() {
            check_cancelled(&mut cancelled)?;
            let key = (
                stamp,
                input.range.start,
                input.range.end,
                rate,
                channel_count,
                input.gain_db.to_bits(),
            );
            let cached = match prepared.get(&key).or_else(|| warm.get(&key)) {
                Some(cached) => cached.clone(),
                None => {
                    progress(RecordingProgress {
                        frames: 0,
                        sample_rate: rate,
                        scanned_frames: 0,
                        overview: Vec::new(),
                        overview_rms: Vec::new(),
                        stereo_overview: None,
                        stereo_overview_rms: None,
                        join_preparing: Some([index + 1, clip_count]),
                    });
                    Arc::new(
                        audio::prepare_join_clip(
                            input,
                            tempfile::tempfile_in(cache).map_err(StudioError::new)?,
                            rate,
                            channel_count,
                            &mut cancelled,
                        )
                        .map_err(StudioError::new)?,
                    )
                }
            };
            prepared.insert(key, cached.clone());
            rendered.push((cached, blend));
        }
        let analysis = audio::assemble_prepared_join(
            &rendered,
            output,
            OVERVIEW_BINS,
            &mut cancelled,
            |part: audio::AnalysisProgress| {
                progress(RecordingProgress {
                    frames: part.source.source.frames,
                    sample_rate: part.source.source.sample_rate,
                    scanned_frames: part.scanned_frames,
                    join_preparing: None,
                    overview: flat_peaks(part.peaks),
                    overview_rms: part.rms,
                    stereo_overview: part.stereo_peaks.map(flat_stereo),
                    stereo_overview_rms: part
                        .stereo_rms
                        .map(|values| values.into_iter().flatten().collect()),
                });
            },
        )
        .map_err(StudioError::new)?;
        let info = analysis.source;
        let bins = (12_288 / rendered.len()).clamp(48, 768);
        let clip_waveforms = rendered
            .iter()
            .map(|(clip, _)| {
                check_cancelled(&mut cancelled)?;
                let wave = clip.peaks(bins).map_err(StudioError::new)?;
                Ok(ClipWaveform {
                    overview: flat_peaks(wave.combined),
                    overview_rms: wave.rms,
                    stereo_overview: wave.stereo.map(flat_stereo),
                    stereo_overview_rms: wave
                        .stereo_rms
                        .map(|values| values.into_iter().flatten().collect()),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut warnings = Vec::new();
        if layouts
            .iter()
            .any(|input| input.sample_rate != info.sample_rate)
        {
            warnings.push(format!(
                "Some clips were resampled to {} Hz for the joined timeline.",
                info.sample_rate
            ));
        }
        if info.channels == 2 && layouts.iter().any(|input| input.channels == 1) {
            warnings.push("Mono clips play through both channels in the joined recording.".into());
        }
        let timeline = JoinedTimeline {
            _lease: lease,
            _scratch: scratch,
            origins,
            prepared,
            clip_order: rendered.into_iter().map(|(clip, _)| clip).collect(),
            warnings,
            has_mp3,
        };
        timeline.check_origins()?;
        check_cancelled(&mut cancelled)?;
        let mut tags = tags.unwrap_or_default();
        tags.remove(&TagField::TrackNumber);
        tags.remove(&TagField::TrackTotal);
        let path = path.canonicalize().map_err(StudioError::new)?;
        let file = open_regular(&path)?;
        let stamp = Stamp::of(&file)?;
        let identity = same_file::Handle::from_file(file).map_err(StudioError::new)?;
        let source = Source {
            path,
            reopen: None,
            identity: Mutex::new(Some(identity)),
            stamp,
            info,
            overview_level: overview_level(&analysis),
            analysis: Some(Arc::new(analysis)),
            format: AudioFormat::Wav,
            frame_index: OnceLock::new(),
            treatments: Mutex::new(VecDeque::new()),
            tags,
            tag_policy: tagrex_core::model::read_policy_revision(),
            replaceable: false,
            joined: Some(Arc::new(timeline)),
        };
        let mut state = lock(&self.state)?;
        if state.sources.len() >= MAX_SESSIONS {
            return Err(StudioError::new(
                "Close an audio studio session before opening another",
            ));
        }
        let mut opened = self.register_recording(&mut state, Arc::new(source))?;
        opened.clip_waveforms = Some(clip_waveforms);
        opened.join_clip_detail = Some(true);
        Ok(opened)
    }
}

fn clean_scratch(path: &Path) {
    let marker = path.join(SCRATCH_MARKER);
    let Ok(kind) = std::fs::symlink_metadata(&marker) else {
        return;
    };
    if !kind.is_file() || kind.len() != SCRATCH_SIGNATURE.len() as u64 {
        return;
    }
    let Ok(mut lease) = OpenOptions::new().read(true).write(true).open(&marker) else {
        return;
    };
    let mut signature = [0; SCRATCH_SIGNATURE.len()];
    if lease.try_lock().is_err()
        || lease.read_exact(&mut signature).is_err()
        || signature != SCRATCH_SIGNATURE
    {
        return;
    }
    let Ok(children) = std::fs::read_dir(path) else {
        return;
    };
    if !children.into_iter().all(|child| {
        child.is_ok_and(|child| {
            let name = child.file_name();
            (name == SCRATCH_MARKER || name == SCRATCH_AUDIO)
                && child.file_type().is_ok_and(|kind| kind.is_file())
        })
    }) {
        return;
    }
    let audio = path.join(SCRATCH_AUDIO);
    match std::fs::remove_file(audio) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return,
    }
    drop(lease);
    if std::fs::remove_file(marker).is_ok() {
        let _ = std::fs::remove_dir(path);
    }
}
