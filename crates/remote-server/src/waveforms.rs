//! Server-local waveform analysis. Polling returns bounded peak snapshots;
//! compressed audio never crosses SSH for a waveform.
use crate::{library::Root, media::Stamp, protocol::RpcError};
use serde_json::{json, Value};
use std::{
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
};
use tagrex_audio_workbench::{self as audio, Analysis, FrameRange};

const MAX_BINS: usize = 1024;
const MAX_WORKERS: usize = 4;
static ACTIVE_WORKERS: AtomicUsize = AtomicUsize::new(0);

struct Permit;
impl Permit {
    #[allow(deprecated, reason = "maintain workspace MSRV")]
    fn start() -> Result<Self, RpcError> {
        ACTIVE_WORKERS
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < MAX_WORKERS).then_some(active + 1)
            })
            .map_err(|_| RpcError::unavailable("The server is already analysing audio"))?;
        Ok(Self)
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE_WORKERS.fetch_sub(1, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Waveforms {
    generation: u32,
    job: Option<Job>,
}

struct Job {
    root: usize,
    path: PathBuf,
    stamp: Stamp,
    state: Arc<Work>,
}

#[derive(Default)]
struct Work {
    cancel: AtomicBool,
    progress: Mutex<Progress>,
}

#[derive(Default)]
enum Progress {
    #[default]
    Starting,
    Analysing(audio::AnalysisProgress),
    Complete(Arc<Analysis>),
    Failed(String),
}

impl Drop for Job {
    fn drop(&mut self) {
        self.state.cancel.store(true, Ordering::Release);
    }
}

impl Waveforms {
    pub(super) fn start(
        &mut self,
        roots: &[Root],
        root: usize,
        path: PathBuf,
        bins: usize,
    ) -> Result<u32, RpcError> {
        if !(1..=MAX_BINS).contains(&bins) {
            return Err(RpcError::invalid(
                "Waveforms support 1 to 1024 bins per request",
            ));
        }
        let file = roots[root].open_track_file(&path)?;
        let stamp = Stamp::read(&file)?;
        let permit = Permit::start()?;
        let generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| RpcError::unavailable("Reconnect to start more waveform jobs"))?;
        let state = Arc::new(Work::default());
        let worker = state.clone();
        thread::Builder::new()
            .name("tagnetic-remote-waveform".into())
            .spawn(move || {
                let _permit = permit;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    audio::inspect_file_with_progress(
                        file,
                        bins,
                        || worker.cancel.load(Ordering::Acquire),
                        |update| {
                            *worker
                                .progress
                                .lock()
                                .unwrap_or_else(|error| error.into_inner()) =
                                Progress::Analysing(update)
                        },
                    )
                }));
                let finished = match result {
                    Ok(Ok(analysis)) => Progress::Complete(Arc::new(analysis)),
                    Ok(Err(error)) => Progress::Failed(error.to_string()),
                    Err(_) => Progress::Failed("The audio decoder failed on this recording".into()),
                };
                *worker
                    .progress
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = finished;
            })?;
        self.generation = generation;
        self.job = Some(Job {
            root,
            path,
            stamp,
            state,
        });
        Ok(generation)
    }

    pub(super) fn status(&self, roots: &[Root], generation: u32) -> Result<Value, RpcError> {
        let job = self.verified(roots, generation)?;
        let progress = job
            .state
            .progress
            .lock()
            .map_err(|_| io::Error::other("Waveform state is unavailable"))?;
        Ok(match &*progress {
            Progress::Starting => json!({"status":"starting"}),
            Progress::Analysing(update) => json!({"status":"analysing", "progress":update}),
            Progress::Complete(analysis) => json!({
                "status":"complete", "source":analysis.source, "peaks":analysis.peaks, "rms":analysis.rms,
                "stereoPeaks":analysis.stereo_peaks, "stereoRms":analysis.stereo_rms,
            }),
            Progress::Failed(error) => json!({"status":"failed", "message":error}),
        })
    }

    pub(super) fn peaks(
        &self,
        roots: &[Root],
        generation: u32,
        range: FrameRange,
        bins: usize,
    ) -> Result<Value, RpcError> {
        if !(1..=MAX_BINS).contains(&bins) {
            return Err(RpcError::invalid(
                "Waveforms support 1 to 1024 bins per request",
            ));
        }
        let job = self.verified(roots, generation)?;
        let analysis = {
            let progress = job
                .state
                .progress
                .lock()
                .map_err(|_| io::Error::other("Waveform state is unavailable"))?;
            let Progress::Complete(analysis) = &*progress else {
                return Err(RpcError::unavailable(
                    "The waveform is still being analysed",
                ));
            };
            analysis.clone()
        };
        if range.start >= range.end || range.end > analysis.source.frames {
            return Err(RpcError::invalid(
                "The waveform range must be inside the recording",
            ));
        }
        let peaks =
            if (range.end - range.start) / bins as u64 >= analysis.waveform.frames_per_bucket() {
                analysis.waveform.channel_peaks(range, bins)
            } else {
                let file = roots[job.root]
                    .open_track_file(&job.path)
                    .map_err(|_| RpcError::stale())?;
                if Stamp::read(&file)? != job.stamp {
                    return Err(RpcError::stale());
                }
                tagrex_audio_workbench::waveform_channels_file_indexed(
                    file,
                    range,
                    bins,
                    analysis.seek_index.as_deref(),
                    || false,
                )
            }
            .map_err(|error| RpcError::unavailable(error.to_string()))?;
        self.verified(roots, generation)?;
        Ok(
            json!({"peaks":peaks.combined,"rms":peaks.rms,"stereoPeaks":peaks.stereo,"stereoRms":peaks.stereo_rms}),
        )
    }

    pub(super) fn cancel(&mut self, generation: u32) -> bool {
        generation == self.generation && self.job.take().is_some()
    }

    fn verified(&self, roots: &[Root], generation: u32) -> Result<&Job, RpcError> {
        let job = self
            .job
            .as_ref()
            .filter(|_| generation == self.generation)
            .ok_or_else(|| RpcError::invalid("This waveform request is closed"))?;
        let root = &roots[job.root];
        root.recheck()?;
        let file = root
            .open_track_file(&job.path)
            .map_err(|_| RpcError::stale())?;
        if Stamp::read(&file)? != job.stamp {
            return Err(RpcError::stale());
        }
        Ok(job)
    }
}
