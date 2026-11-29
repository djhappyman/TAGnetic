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

struct JoinOrigin {
    path: PathBuf,
    key: String,
}

impl JoinOrigin {
    fn open(path: &Path) -> Result<(Self, File)> {
        let path = path.canonicalize().map_err(StudioError::new)?;
        let file = open_regular(&path)?;
        let stamp = Stamp::of(&file)?;
        let identity = same_file::Handle::from_file(file.try_clone().map_err(StudioError::new)?)
            .map_err(StudioError::new)?;
        let key = stamp_key(&identity, &stamp);
        Ok((Self { path, key }, file))
    }

    fn check(&self) -> Result<()> {
        if Self::open(&self.path).is_ok_and(|(current, _)| current.key == self.key) {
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
    pub(super) warnings: Vec<String>,
    pub(super) has_mp3: bool,
}

impl JoinedTimeline {
    pub(super) fn first_path(&self) -> &Path {
        &self.origins[0].path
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

fn read_clip(clip: &JoinClip) -> Result<(JoinOrigin, File, FrameRange)> {
    let range = clip.range()?;
    let (origin, file) = JoinOrigin::open(Path::new(&clip.path))?;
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
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<JoinRecording>> {
        check_count(paths.len())?;
        let _policy = self.policy.enter();
        paths
            .into_iter()
            .map(|path| {
                check_cancelled(&mut cancelled)?;
                let (origin, file) = JoinOrigin::open(Path::new(&path))?;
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
                let tagged = TagEngine::read(&origin.path).map_err(StudioError::new)?;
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
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<Option<FrameRange>>> {
        check_count(clips.len())?;
        clips
            .iter()
            .map(|clip| {
                check_cancelled(&mut cancelled)?;
                let (origin, file, range) = read_clip(clip)?;
                let remaining = audio::join_edge_silence(file, range, &mut cancelled)
                    .map_err(StudioError::new)?;
                origin.check()?;
                Ok(remaining.filter(|remaining| *remaining != range))
            })
            .collect()
    }

    pub fn open_join(
        &self,
        clips: Vec<JoinClip>,
        cache: &Path,
        sample_rate: Option<u32>,
        channels: Option<u16>,
        mut cancelled: impl FnMut() -> bool,
        mut progress: impl FnMut(RecordingProgress),
    ) -> Result<OpenedRecording> {
        check_count(clips.len())?;
        if lock(&self.state)?.sources.len() >= MAX_SESSIONS {
            return Err(StudioError::new(
                "Close an audio studio session before opening another",
            ));
        }
        let _policy = self.policy.enter();
        let mut inputs = Vec::with_capacity(clips.len());
        let mut origins = Vec::<JoinOrigin>::with_capacity(clips.len());
        let mut tags = None::<TagMap>;
        let mut layouts = Vec::new();
        let mut has_mp3 = false;
        for clip in &clips {
            check_cancelled(&mut cancelled)?;
            let (origin, file, range) = read_clip(clip)?;
            if !origins.iter().any(|known| known.path == origin.path) {
                let tagged = TagEngine::read(&origin.path).map_err(StudioError::new)?;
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
            inputs.push(audio::JoinInput { file, range });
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
        let analysis = audio::assemble_join(
            inputs,
            output,
            sample_rate,
            channels,
            OVERVIEW_BINS,
            &mut cancelled,
            |part: audio::AnalysisProgress| {
                progress(RecordingProgress {
                    frames: part.source.source.frames,
                    sample_rate: part.source.source.sample_rate,
                    scanned_frames: part.scanned_frames,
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
        self.register_recording(&mut state, Arc::new(source))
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
