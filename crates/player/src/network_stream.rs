//! A seekable decoder and its network I/O live on a producer thread. The
//! output callback only pulls from the bounded PCM queue.
use super::{aiff, controlled::Ticket, fixed::Fixed, mp4, PanicSafe};
use rodio::{ChannelCount, Decoder, SampleRate, Source};
use std::{
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

const BUFFER_BLOCKS: usize = 12;
const FRAMES_PER_BLOCK: usize = 1024;

pub trait StreamReader: Read + Seek + Send + Sync {}
impl<T: Read + Seek + Send + Sync> StreamReader for T {}

/// Encoded data for one track, supplied by an authorized seekable backend.
pub struct StreamTrack {
    pub path: PathBuf,
    pub size: u64,
    pub duration: Duration,
    pub reader: Box<dyn StreamReader>,
    pub read_error: Arc<Mutex<Option<String>>>,
}

struct Block {
    generation: u64,
    samples: std::vec::IntoIter<f32>,
}

struct Request {
    target: Duration,
    receipt: Ticket,
    generation: u64,
}

#[derive(Default)]
pub(super) struct Progress {
    samples_played: AtomicU64,
    buffered_samples: AtomicU64,
    buffering: AtomicBool,
    error: Mutex<Option<Arc<str>>>,
}

#[derive(Default, PartialEq)]
pub(super) struct Snapshot {
    pub position: Duration,
    pub buffered: Duration,
    pub buffering: bool,
    pub error: Option<Arc<str>>,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    ended: AtomicBool,
    generation: AtomicU64,
    seek: Mutex<Option<Request>>,
    progress: Progress,
}

pub(super) struct Control {
    shared: Arc<Shared>,
    samples_per_second: f64,
}

impl Control {
    pub fn seek(&self, target: Duration) -> Ticket {
        let receipt = Ticket::new(target);
        let mut request = self.shared.seek.lock().unwrap_or_else(|p| p.into_inner());
        if self.shared.stop.load(Ordering::Acquire) || self.shared.ended.load(Ordering::Acquire) {
            receipt.finish(Err("This stream has ended".to_owned()));
        } else {
            let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
            *request = Some(Request {
                target,
                receipt: receipt.clone(),
                generation,
            });
        }
        receipt
    }

    pub fn snapshot(&self) -> Snapshot {
        let progress = &self.shared.progress;
        let duration = |count: &AtomicU64| {
            Duration::from_secs_f64(count.load(Ordering::Acquire) as f64 / self.samples_per_second)
        };
        Snapshot {
            position: duration(&progress.samples_played),
            buffered: duration(&progress.buffered_samples),
            buffering: progress.buffering.load(Ordering::Acquire),
            error: progress
                .error
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone(),
        }
    }

    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

pub(super) struct Buffered {
    output: Receiver<Block>,
    shared: Arc<Shared>,
    pause: Arc<AtomicBool>,
    channels: ChannelCount,
    rate: SampleRate,
    duration: Duration,
    block: Option<Block>,
    phase: u16,
    silent: bool,
}

impl Buffered {
    pub fn start(
        track: StreamTrack,
        channels: ChannelCount,
        rate: SampleRate,
        pause: Arc<AtomicBool>,
    ) -> io::Result<(Self, Arc<Control>)> {
        let shared = Arc::new(Shared::default());
        shared.progress.buffering.store(true, Ordering::Release);
        let (send, output) = mpsc::sync_channel(BUFFER_BLOCKS);
        let worker = shared.clone();
        let duration = track.duration;
        thread::Builder::new()
            .name("tagnetic-stream-decode".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    decode(track, &worker, &send, channels, rate)
                }))
                .unwrap_or_else(|_| Err("The audio decoder failed".into()));
                if let Err(error) = result {
                    *worker
                        .progress
                        .error
                        .lock()
                        .unwrap_or_else(|p| p.into_inner()) = Some(error.into());
                }
                worker.ended.store(true, Ordering::Release);
            })?;
        let control = Arc::new(Control {
            shared: shared.clone(),
            samples_per_second: f64::from(channels.get()) * f64::from(rate.get()),
        });
        Ok((
            Self {
                output,
                shared,
                pause,
                channels,
                rate,
                duration,
                block: None,
                phase: 0,
                silent: true,
            },
            control,
        ))
    }
}

fn decode(
    track: StreamTrack,
    shared: &Shared,
    output: &SyncSender<Block>,
    channels: ChannelCount,
    rate: SampleRate,
) -> Result<(), String> {
    let read_error = track.read_error;
    let mut reader = BufReader::new(track.reader);
    mp4::check(&mut reader, track.size)?;
    reader.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let view = aiff::AudioFile::from_reader(reader, track.size).map_err(|e| e.to_string())?;
    let len = view.len();
    let source = Decoder::builder()
        .with_data(BufReader::new(view))
        .with_byte_len(len)
        .with_seekable(true)
        .build()
        .map_err(|e| e.to_string())?;
    let mut source = Fixed::new(PanicSafe::new(source), channels, rate);
    let block_samples = FRAMES_PER_BLOCK * usize::from(channels.get());
    let sample_rate = f64::from(channels.get()) * f64::from(rate.get());
    let mut generation = 0;
    let mut produced = 0;
    loop {
        if shared.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        let requested = shared.generation.load(Ordering::Acquire);
        if requested != generation {
            let request = shared.seek.lock().unwrap_or_else(|p| p.into_inner()).take();
            if let Some(request) = request {
                let result = source.try_seek(request.target).map_err(|e| e.to_string());
                if result.is_ok() {
                    generation = request.generation;
                    produced = (request.target.as_secs_f64() * sample_rate) as u64;
                    shared
                        .progress
                        .samples_played
                        .store(produced, Ordering::Release);
                    shared
                        .progress
                        .buffered_samples
                        .store(produced, Ordering::Release);
                }
                request.receipt.finish(result.clone());
                result?;
            }
            continue;
        }
        let samples: Vec<_> = source.by_ref().take(block_samples).collect();
        if samples.is_empty() {
            return read_error
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take()
                .map_or(Ok(()), Err);
        }
        let count = samples.len() as u64;
        let mut block = Block {
            generation,
            samples: samples.into_iter(),
        };
        loop {
            if shared.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            if generation != shared.generation.load(Ordering::Acquire) {
                break;
            }
            match output.try_send(block) {
                Ok(()) => {
                    produced += count;
                    shared
                        .progress
                        .buffered_samples
                        .store(produced, Ordering::Release);
                    break;
                }
                Err(TrySendError::Full(pending)) => {
                    block = pending;
                    thread::park_timeout(Duration::from_millis(4));
                }
                Err(TrySendError::Disconnected(_)) => return Ok(()),
            }
        }
    }
}

impl Iterator for Buffered {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.shared.stop.load(Ordering::Acquire) {
            return None;
        }
        let sample = if self.phase == 0 {
            let paused = self.pause.load(Ordering::Acquire);
            if paused {
                self.silent = true;
                0.0
            } else {
                let generation = self.shared.generation.load(Ordering::Acquire);
                let current = self.block.take().filter(|block| {
                    block.generation == generation
                        && block.samples.len() >= usize::from(self.channels.get())
                });
                self.block = if current.is_some() {
                    current
                } else {
                    loop {
                        match self.output.try_recv() {
                            Ok(block) if block.generation == generation => break Some(block),
                            Ok(_) => continue,
                            Err(TryRecvError::Empty) => break None,
                            Err(TryRecvError::Disconnected) => return None,
                        }
                    }
                };
                self.silent = self.block.is_none();
                self.shared
                    .progress
                    .buffering
                    .store(self.silent, Ordering::Release);
                self.block
                    .as_mut()
                    .and_then(|block| block.samples.next())
                    .unwrap_or(0.0)
            }
        } else if self.silent {
            0.0
        } else {
            self.block
                .as_mut()
                .and_then(|block| block.samples.next())
                .unwrap_or(0.0)
        };
        self.phase = (self.phase + 1) % self.channels.get();
        if !self.silent {
            self.shared
                .progress
                .samples_played
                .fetch_add(1, Ordering::Relaxed);
        }
        Some(sample)
    }
}

impl Drop for Buffered {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

impl Source for Buffered {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        self.channels
    }
    fn sample_rate(&self) -> SampleRate {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        (!self.duration.is_zero()).then_some(self.duration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    struct Counting {
        data: Cursor<Vec<u8>>,
        bytes: Arc<AtomicUsize>,
    }
    impl Read for Counting {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            assert_eq!(thread::current().name(), Some("tagnetic-stream-decode"));
            let got = self.data.read(output)?;
            self.bytes.fetch_add(got, Ordering::Relaxed);
            Ok(got)
        }
    }
    impl Seek for Counting {
        fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
            self.data.seek(target)
        }
    }

    #[test]
    fn playback_starts_and_seeks_without_reading_the_full_recording() {
        let data = aiff::tests::aiff(44100 * 60, 2280);
        let size = data.len();
        let bytes = Arc::new(AtomicUsize::new(0));
        let track = StreamTrack {
            path: "server/recording.aiff".into(),
            size: size as u64,
            duration: Duration::from_secs(60),
            reader: Box::new(Counting {
                data: Cursor::new(data),
                bytes: bytes.clone(),
            }),
            read_error: Default::default(),
        };
        let (mut output, control) = Buffered::start(
            track,
            ChannelCount::new(2).unwrap(),
            SampleRate::new(44100).unwrap(),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        let deadlines = Instant::now() + Duration::from_secs(3);
        while control.snapshot().position == Duration::ZERO {
            assert!(Instant::now() < deadlines, "producer did not start");
            assert!(output.next().is_some());
            thread::yield_now();
        }
        assert!(bytes.load(Ordering::Relaxed) < size / 8);

        let target = Duration::from_secs(42);
        let seek = control.seek(target);
        loop {
            if let Some(result) = seek.poll() {
                assert_eq!(result.unwrap().0, target);
                break;
            }
            assert!(Instant::now() < deadlines, "decoder did not seek");
            assert!(output.next().is_some());
            thread::yield_now();
        }
        assert!(control.snapshot().position >= target);
        assert!(bytes.load(Ordering::Relaxed) < size / 4);
        control.stop();
        assert!(output.next().is_none());
    }
}
