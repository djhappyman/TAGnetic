//! Builds a seekable Studio source without altering the input recordings.

use super::{
    check_cancelled, decode, peaks, probe_file, Analysis, AnalysisProgress, FrameCount, MediaError,
    PreviewDecoder, ProbedSource, SourceInfo, WaveformIndex,
};
use crate::FrameRange;
use std::collections::VecDeque;
use std::f64::consts::PI;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MAX_CLIPS: usize = 1_000;
const MIN_RATE: u32 = 8_000;
const MAX_RATE: u32 = 96_000;
const WAVE_HEADER: u32 = 44;
const PHASES: usize = 256;
const FILTER_RADIUS: f64 = 24.0;
// -60 dBFS relative to signed full-scale PCM, with five milliseconds left at
// either side of the detected content. Both channels can keep a frame.
const SILENCE_PEAK: u32 = 2_147_484;
const EDGE_MARGIN_MS: u64 = 5;

/// One source range in a Join request. The caller owns source identity checks.
pub struct JoinInput {
    pub file: File,
    pub range: FrameRange,
    pub gain_db: f32,
}

#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JoinCurve {
    #[default]
    Linear,
    EqualPower,
}

#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JoinBlend {
    pub duration_ms: u32,
    pub curve: JoinCurve,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinLoudness {
    pub lufs: Option<f64>,
    pub gain_db: f32,
}

pub struct PreparedJoinClip {
    pcm: Mutex<File>,
    info: SourceInfo,
    waveform: Arc<WaveformIndex>,
}

impl PreparedJoinClip {
    pub fn peaks(&self, bins: usize) -> Result<super::WaveformPeaks, MediaError> {
        self.waveform.channel_peaks(
            FrameRange {
                start: 0,
                end: self.info.frames,
            },
            bins,
        )
    }

    fn pcm(&self) -> Result<MutexGuard<'_, File>, MediaError> {
        self.pcm
            .lock()
            .map_err(|_| MediaError::Decode("Join clip cache is unavailable".into()))
    }
}

fn validate_range(range: FrameRange, source: super::ProbedSource) -> Result<(), MediaError> {
    if range.start >= range.end
        || range.end > decode::MAX_FRAMES
        || (source.frame_count == FrameCount::Declared && range.end > source.source.frames)
    {
        return Err(MediaError::Range(
            "Join clip ranges must be nonempty and inside their recordings",
        ));
    }
    Ok(())
}

fn scaled_frames(frames: u64, input_rate: u32, output_rate: u32) -> u64 {
    ((frames * u64::from(output_rate) + u64::from(input_rate / 2)) / u64::from(input_rate)).max(1)
}

fn wave_data_size(frames: u64, channels: u16) -> Result<u32, MediaError> {
    let bytes = frames * u64::from(channels) * 3;
    let riff_size = bytes + (bytes & 1) + u64::from(WAVE_HEADER - 8);
    if riff_size > u64::from(u32::MAX) {
        return Err(MediaError::Unsupported(
            "The joined timeline exceeds the 4 GiB WAV limit. Join a shorter range",
        ));
    }
    Ok(bytes as u32)
}

fn wave_header(sample_rate: u32, channels: u16, data_bytes: u32) -> [u8; WAVE_HEADER as usize] {
    let mut header = [0; WAVE_HEADER as usize];
    let block_align = channels * 3;
    header[..4].copy_from_slice(b"RIFF");
    header[4..8]
        .copy_from_slice(&(data_bytes + (data_bytes & 1) + (WAVE_HEADER - 8)).to_le_bytes());
    header[8..16].copy_from_slice(b"WAVEfmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&channels.to_le_bytes());
    header[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    header[28..32].copy_from_slice(&(sample_rate * u32::from(block_align)).to_le_bytes());
    header[32..34].copy_from_slice(&block_align.to_le_bytes());
    header[34..36].copy_from_slice(&24u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    header
}

fn quantize(sample: i32) -> i32 {
    ((i64::from(sample) + 128) >> 8).clamp(-8_388_608, 8_388_607) as i32
}

struct JoinWaveform {
    source: SourceInfo,
    bins: usize,
    index: WaveformIndex,
    frames: u64,
    last_report: Instant,
}

impl JoinWaveform {
    fn report(&self, progress: &mut impl FnMut(AnalysisProgress)) -> Result<(), MediaError> {
        let source = ProbedSource {
            source: self.source,
            frame_count: FrameCount::Declared,
        };
        if self.frames == 0 {
            progress(AnalysisProgress {
                source,
                scanned_frames: 0,
                peaks: Vec::new(),
                rms: Vec::new(),
                stereo_peaks: None,
                stereo_rms: None,
            });
        } else {
            let peaks = self.index.channel_peaks(
                FrameRange {
                    start: 0,
                    end: self.frames,
                },
                self.bins,
            )?;
            progress(AnalysisProgress {
                source,
                scanned_frames: self.frames,
                peaks: peaks.combined,
                rms: peaks.rms,
                stereo_peaks: peaks.stereo,
                stereo_rms: peaks.stereo_rms,
            });
        }
        Ok(())
    }

    /// Index the same rounded samples written to the PCM file.
    fn write_block(
        &mut self,
        writer: &mut impl Write,
        samples: &mut Vec<i32>,
        bytes: &mut Vec<u8>,
        progress: &mut impl FnMut(AnalysisProgress),
    ) -> Result<(), MediaError> {
        bytes.clear();
        bytes.reserve(samples.len() * 3);
        for sample in samples.iter_mut() {
            let quantized = quantize(*sample);
            bytes.extend_from_slice(&quantized.to_le_bytes()[..3]);
            *sample = quantized << 8;
        }
        writer.write_all(bytes)?;
        let channels = usize::from(self.source.channels);
        self.index.push(samples, channels);
        self.frames += (samples.len() / channels) as u64;
        samples.clear();
        if self.last_report.elapsed() >= Duration::from_millis(250) {
            self.report(progress)?;
            self.last_report = Instant::now();
        }
        Ok(())
    }
}

fn read_range<C>(
    file: File,
    range: FrameRange,
    channels: usize,
    verify_end: bool,
    cancelled: &mut C,
    mut consume: impl FnMut(&[i32], &mut C) -> Result<(), MediaError>,
) -> Result<(), MediaError>
where
    C: FnMut() -> bool,
{
    let mut decoder = PreviewDecoder::open(file, range.start, &mut *cancelled)?;
    let mut remaining = range.end - range.start;
    while remaining != 0 {
        let samples = decoder
            .next_block(&mut *cancelled)?
            .ok_or(MediaError::Range("A join clip ends after its recording"))?;
        let frames = (samples.len() / channels) as u64;
        if verify_end && frames > remaining {
            return Err(MediaError::Decode(
                "Audio extends beyond its declared length".into(),
            ));
        }
        let take = frames.min(remaining);
        consume(&samples[..take as usize * channels], cancelled)?;
        remaining -= take;
    }
    if verify_end && decoder.next_block(&mut *cancelled)?.is_some() {
        return Err(MediaError::Decode(
            "Audio extends beyond its declared length".into(),
        ));
    }
    Ok(())
}

/// Assemble held mono/stereo source ranges into one seekable 24-bit PCM WAV.
/// The first clip chooses the output rate unless a project rate is supplied.
/// Stereo clips or a stereo project produce stereo output, with mono clips
/// duplicated into both channels. Matching integer PCM up to 24 bits is
/// copied sample-for-sample. Other rates are converted with a low-pass filter,
/// and each segment is rounded independently to the nearest output frame.
/// Build the waveform as samples are written. The caller owns the empty output
/// file and removes it on cancellation/error.
pub fn assemble_join(
    inputs: Vec<JoinInput>,
    mut output: File,
    sample_rate: Option<u32>,
    channels: Option<u16>,
    bins: usize,
    mut cancelled: impl FnMut() -> bool,
    mut progress: impl FnMut(AnalysisProgress),
) -> Result<Analysis, MediaError> {
    if inputs.is_empty() || inputs.len() > MAX_CLIPS {
        return Err(MediaError::Range("Choose from 1 to 1,000 join clips"));
    }

    let sources: Vec<ProbedSource> = inputs
        .iter()
        .map(|input| {
            check_cancelled(&mut cancelled)?;
            if !input.gain_db.is_finite() || !(-24.0..=12.0).contains(&input.gain_db) {
                return Err(MediaError::Range(
                    "Clip gain must be between -24 and +12 dB",
                ));
            }
            let source = probe_file(input.file.try_clone()?)?;
            validate_range(input.range, source)?;
            let info = source.source;
            if !(MIN_RATE..=MAX_RATE).contains(&info.sample_rate) || info.channels > 2 {
                return Err(MediaError::Unsupported(
                    "Join supports mono or stereo sources from 8 to 96 kHz",
                ));
            }
            if info.bits_per_sample.is_some_and(|bits| bits > 24) {
                return Err(MediaError::Unsupported(
                    "Join preserves integer source precision up to 24 bits",
                ));
            }
            Ok(source)
        })
        .collect::<Result<_, MediaError>>()?;
    let output_rate = sample_rate.unwrap_or(sources[0].source.sample_rate);
    if !(MIN_RATE..=MAX_RATE).contains(&output_rate)
        || channels.is_some_and(|channels| !(1..=2).contains(&channels))
    {
        return Err(MediaError::Unsupported(
            "Join output must use mono or stereo from 8 to 96 kHz",
        ));
    }
    let output_channels =
        if channels == Some(2) || sources.iter().any(|source| source.source.channels == 2) {
            2
        } else {
            1
        };
    let output_lengths: Vec<u64> = inputs
        .iter()
        .zip(&sources)
        .map(|(input, source)| {
            scaled_frames(
                input.range.end - input.range.start,
                source.source.sample_rate,
                output_rate,
            )
        })
        .collect();
    let output_frames = output_lengths.iter().sum();
    let data_bytes = wave_data_size(output_frames, output_channels)?;
    peaks::validate_bin_count(bins)?;

    if output.metadata()?.len() != 0 {
        return Err(MediaError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "The join intermediate must start empty",
        )));
    }
    check_cancelled(&mut cancelled)?;
    output.rewind()?;
    let mut writer = BufWriter::with_capacity(64 * 1024, output);
    writer.write_all(&wave_header(output_rate, output_channels, data_bytes))?;

    let mut waveform = JoinWaveform {
        source: SourceInfo {
            sample_rate: output_rate,
            channels: output_channels,
            frames: output_frames,
            bits_per_sample: Some(24),
        },
        bins,
        index: WaveformIndex::default(),
        frames: 0,
        last_report: Instant::now(),
    };
    waveform.report(&mut progress)?;
    let mut bytes = Vec::new();
    let mut joined_pcm = Vec::new();
    for ((input, probe), length) in inputs.into_iter().zip(sources).zip(output_lengths) {
        check_cancelled(&mut cancelled)?;
        let source = probe.source;
        let gain = 10_f64.powf(f64::from(input.gain_db) / 20.0);
        let verify_end =
            probe.frame_count == FrameCount::Declared && input.range.end == source.frames;
        let channels = usize::from(source.channels);
        if source.sample_rate == output_rate {
            let duplicate = source.channels != output_channels;
            read_range(
                input.file,
                input.range,
                channels,
                verify_end,
                &mut cancelled,
                |samples, _| {
                    if duplicate {
                        joined_pcm.reserve(samples.len() * 2);
                        for &sample in samples {
                            joined_pcm.extend_from_slice(&[sample, sample]);
                        }
                    } else {
                        joined_pcm.extend_from_slice(samples);
                    }
                    apply_clip_gain(&mut joined_pcm, gain);
                    waveform.write_block(&mut writer, &mut joined_pcm, &mut bytes, &mut progress)
                },
            )?;
        } else {
            let mut resampler = Resampler::new(
                source.sample_rate,
                output_rate,
                input.range.end - input.range.start,
                length,
            );
            read_range(
                input.file,
                input.range,
                channels,
                verify_end,
                &mut cancelled,
                |samples, cancelled| {
                    for frame in samples.chunks_exact(channels) {
                        resampler.push([frame[0], frame[channels - 1]]);
                    }
                    while let Some(frame) = resampler.next() {
                        joined_pcm.extend_from_slice(&frame[..usize::from(output_channels)]);
                        if joined_pcm.len() >= 8 * 1024 {
                            check_cancelled(cancelled)?;
                            apply_clip_gain(&mut joined_pcm, gain);
                            waveform.write_block(
                                &mut writer,
                                &mut joined_pcm,
                                &mut bytes,
                                &mut progress,
                            )?;
                        }
                    }
                    Ok(())
                },
            )?;
            if !joined_pcm.is_empty() {
                apply_clip_gain(&mut joined_pcm, gain);
                waveform.write_block(&mut writer, &mut joined_pcm, &mut bytes, &mut progress)?;
            }
            if resampler.written != length {
                return Err(MediaError::Encode(
                    "The join sample-rate conversion stopped early".into(),
                ));
            }
        }
    }
    if data_bytes % 2 != 0 {
        writer.write_all(&[0])?;
    }
    check_cancelled(&mut cancelled)?;
    writer.flush()?;
    let peaks = waveform.index.channel_peaks(
        FrameRange {
            start: 0,
            end: output_frames,
        },
        bins,
    )?;
    progress(AnalysisProgress {
        source: ProbedSource {
            source: waveform.source,
            frame_count: FrameCount::Declared,
        },
        scanned_frames: waveform.frames,
        peaks: peaks.combined.clone(),
        rms: peaks.rms.clone(),
        stereo_peaks: peaks.stereo.clone(),
        stereo_rms: peaks.stereo_rms.clone(),
    });
    Ok(Analysis {
        source: waveform.source,
        peaks: peaks.combined,
        rms: peaks.rms,
        stereo_peaks: peaks.stereo,
        stereo_rms: peaks.stereo_rms,
        waveform: waveform.index,
        seek_index: None,
    })
}

fn apply_clip_gain(samples: &mut [i32], gain: f64) {
    if gain != 1.0 {
        for sample in samples {
            *sample = (f64::from(*sample) * gain).round() as i32;
        }
    }
}

/// Decode, convert and index a clip once for reuse across edits.
pub fn prepare_join_clip(
    input: JoinInput,
    output: File,
    rate: u32,
    channels: u16,
    cancelled: impl FnMut() -> bool,
) -> Result<PreparedJoinClip, MediaError> {
    let mut analysis = assemble_join(
        vec![input],
        output.try_clone()?,
        Some(rate),
        Some(channels),
        1,
        cancelled,
        |_| {},
    )?;
    analysis.waveform.prepare_summaries();
    Ok(PreparedJoinClip {
        pcm: Mutex::new(output),
        info: analysis.source,
        waveform: Arc::new(analysis.waveform),
    })
}

/// Reuse rendered PCM and peak indices for unchanged clips. Only overlap
/// samples are decoded and mixed when assembling a new timeline.
pub fn assemble_prepared_join(
    clips: &[(Arc<PreparedJoinClip>, JoinBlend)],
    mut output: File,
    bins: usize,
    mut cancelled: impl FnMut() -> bool,
    mut progress: impl FnMut(AnalysisProgress),
) -> Result<Analysis, MediaError> {
    let first = clips
        .first()
        .ok_or(MediaError::Range("Choose at least one join clip"))?
        .0
        .info;
    if clips.iter().any(|(clip, _)| {
        clip.info.channels != first.channels || clip.info.sample_rate != first.sample_rate
    }) {
        return Err(MediaError::Range("Join clip formats must agree"));
    }
    if output.metadata()?.len() != 0 {
        return Err(MediaError::Range("The join intermediate must start empty"));
    }
    peaks::validate_bin_count(bins)?;
    let fades: Vec<u64> = clips
        .iter()
        .enumerate()
        .map(|(i, (present, blend))| {
            if i == 0 {
                return 0;
            }
            (u64::from(blend.duration_ms.min(5000)) * u64::from(first.sample_rate) / 1000)
                .min(present.info.frames / 2)
                .min(clips[i - 1].0.info.frames / 2)
        })
        .collect();
    let frames =
        clips.iter().map(|(clip, _)| clip.info.frames).sum::<u64>() - fades.iter().sum::<u64>();
    let data_bytes = wave_data_size(frames, first.channels)?;
    let channels = usize::from(first.channels);
    let frame_bytes = channels * 3;
    output.rewind()?;
    let mut writer = BufWriter::with_capacity(64 * 1024, output);
    writer.write_all(&wave_header(first.sample_rate, first.channels, data_bytes))?;
    let mut waveform = JoinWaveform {
        source: SourceInfo { frames, ..first },
        bins,
        index: WaveformIndex::default(),
        frames: 0,
        last_report: Instant::now(),
    };
    waveform.report(&mut progress)?;
    let mut block = vec![0_u8; 64 * 1024 / frame_bytes * frame_bytes];
    for (i, (clip, blend)) in clips.iter().enumerate() {
        check_cancelled(&mut cancelled)?;
        let overlap = fades[i];
        if overlap != 0 {
            let prev = &clips[i - 1].0;
            let left = read_cached_pcm(prev, prev.info.frames - overlap, overlap, frame_bytes)?;
            let right = read_cached_pcm(clip, 0, overlap, frame_bytes)?;
            let mut index = WaveformIndex::default();
            let mut mixed = vec![0_i32; block.len() / 3];
            let mut frame = 0;
            for (lhs, rhs) in left
                .chunks_exact(block.len())
                .zip(right.chunks_exact(block.len()))
            {
                write_blend(
                    lhs,
                    rhs,
                    &mut block,
                    &mut mixed,
                    &mut index,
                    &mut frame,
                    overlap,
                    channels,
                    blend.curve,
                );
                writer.write_all(&block[..lhs.len()])?;
                check_cancelled(&mut cancelled)?;
            }
            let tail = left.len() % block.len();
            if tail != 0 {
                let start = left.len() - tail;
                write_blend(
                    &left[start..],
                    &right[start..],
                    &mut block,
                    &mut mixed,
                    &mut index,
                    &mut frame,
                    overlap,
                    channels,
                    blend.curve,
                );
                writer.write_all(&block[..tail])?;
            }
            index.prepare_summaries();
            waveform.index.append(
                Arc::new(index),
                FrameRange {
                    start: 0,
                    end: overlap,
                },
            );
            waveform.frames += overlap;
        }
        let end = clip.info.frames - fades.get(i + 1).copied().unwrap_or_default();
        waveform.index.append(
            clip.waveform.clone(),
            FrameRange {
                start: overlap,
                end,
            },
        );
        let mut pcm = clip.pcm()?;
        pcm.seek(SeekFrom::Start(
            u64::from(WAVE_HEADER) + overlap * frame_bytes as u64,
        ))?;
        let mut remaining = (end - overlap) * frame_bytes as u64;
        while remaining != 0 {
            check_cancelled(&mut cancelled)?;
            let count = remaining.min(block.len() as u64) as usize;
            pcm.read_exact(&mut block[..count])?;
            writer.write_all(&block[..count])?;
            remaining -= count as u64;
            waveform.frames += (count / frame_bytes) as u64;
            if waveform.last_report.elapsed() >= Duration::from_millis(250) {
                waveform.report(&mut progress)?;
                waveform.last_report = Instant::now();
            }
        }
    }
    if data_bytes % 2 != 0 {
        writer.write_all(&[0])?;
    }
    check_cancelled(&mut cancelled)?;
    writer.flush()?;
    waveform.report(&mut progress)?;
    let peaks = waveform.index.channel_peaks(
        FrameRange {
            start: 0,
            end: frames,
        },
        bins,
    )?;
    Ok(Analysis {
        source: waveform.source,
        peaks: peaks.combined,
        rms: peaks.rms,
        stereo_peaks: peaks.stereo,
        stereo_rms: peaks.stereo_rms,
        waveform: waveform.index,
        seek_index: None,
    })
}

fn read_cached_pcm(
    clip: &PreparedJoinClip,
    start: u64,
    frames: u64,
    frame_bytes: usize,
) -> Result<Vec<u8>, MediaError> {
    let mut pcm = clip.pcm()?;
    pcm.seek(SeekFrom::Start(
        u64::from(WAVE_HEADER) + start * frame_bytes as u64,
    ))?;
    let mut data = vec![0; frames as usize * frame_bytes];
    pcm.read_exact(&mut data)?;
    Ok(data)
}

#[expect(
    clippy::too_many_arguments,
    reason = "overlap block buffers are reused without allocation"
)]
fn write_blend(
    left: &[u8],
    right: &[u8],
    bytes: &mut [u8],
    mixed: &mut [i32],
    index: &mut WaveformIndex,
    frame: &mut u64,
    frames: u64,
    channels: usize,
    curve: JoinCurve,
) {
    let left_samples = left.as_chunks::<3>().0;
    let right_samples = right.as_chunks::<3>().0;
    for (i, (lhs, rhs)) in left_samples.iter().zip(right_samples).enumerate() {
        let t = (*frame + (i / channels) as u64) as f64 / frames.saturating_sub(1).max(1) as f64;
        let (a, b) = match curve {
            JoinCurve::Linear => (1.0 - t, t),
            JoinCurve::EqualPower => ((t * PI / 2.0).cos(), (t * PI / 2.0).sin()),
        };
        let decode = |s: &[u8]| f64::from(i32::from_le_bytes([0, s[0], s[1], s[2]]));
        let sample = quantize((decode(lhs) * a + decode(rhs) * b).round() as i32);
        bytes[3 * i..3 * i + 3].copy_from_slice(&sample.to_le_bytes()[..3]);
        mixed[i] = sample << 8;
    }
    index.push(&mixed[..left.len() / 3], channels);
    *frame += (left.len() / 3 / channels) as u64;
}

// Polyphase windowed sinc. Samples are produced at rational positions so long
// clips cannot drift. A wider kernel at lower rates avoids aliasing while
// memory stays bounded by one decoder block and kernel overlap.
struct Resampler {
    input_rate: u64,
    output_rate: u64,
    input_frames: u64,
    output_frames: u64,
    radius: usize,
    weights: Vec<f64>,
    queued: VecDeque<[i32; 2]>,
    first: u64,
    received: u64,
    written: u64,
}

impl Resampler {
    fn new(input_rate: u32, output_rate: u32, input_frames: u64, output_frames: u64) -> Self {
        let ratio = (f64::from(output_rate) / f64::from(input_rate)).min(1.0);
        let radius = (FILTER_RADIUS / ratio).ceil() as usize;
        let taps = radius * 2;
        let cutoff = 0.93 * ratio;
        let mut weights = Vec::with_capacity(PHASES * taps);
        for phase in 0..PHASES {
            let fraction = phase as f64 / PHASES as f64;
            let start = weights.len();
            for tap in 0..taps {
                let times = tap as f64 - (radius - 1) as f64 - fraction;
                let distance = times / radius as f64;
                let angle = PI * times * cutoff;
                let sinc = if angle.abs() < 1e-12 {
                    1.0
                } else {
                    angle.sin() / angle
                };
                let blackman =
                    0.42 + 0.5 * (PI * distance).cos() + 0.08 * (2.0 * PI * distance).cos();
                weights.push(sinc * blackman);
            }
            let sum: f64 = weights[start..].iter().sum();
            for weight in &mut weights[start..] {
                *weight /= sum;
            }
        }
        Self {
            input_rate: u64::from(input_rate),
            output_rate: u64::from(output_rate),
            input_frames,
            output_frames,
            radius,
            weights,
            queued: VecDeque::new(),
            first: 0,
            received: 0,
            written: 0,
        }
    }

    fn push(&mut self, frame: [i32; 2]) {
        self.queued.push_back(frame);
        self.received += 1;
    }

    fn next(&mut self) -> Option<[i32; 2]> {
        if self.written >= self.output_frames {
            return None;
        }
        let position = self.written * self.input_rate;
        let center = position / self.output_rate;
        let maximum = self.input_frames - 1;
        if (center + self.radius as u64).min(maximum) >= self.received {
            return None;
        }
        // Extend each clip's nearest edge sample for the filter only. This
        // keeps the configured length without smearing a clip into its neighbor.
        let phase = ((position % self.output_rate) * PHASES as u64 / self.output_rate) as usize;
        let taps = self.radius * 2;
        let beginning = center as i64 - (self.radius as i64 - 1);
        let mut sums = [0.0; 2];
        for (tap, weight) in self.weights[phase * taps..(phase + 1) * taps]
            .iter()
            .enumerate()
        {
            let index = (beginning + tap as i64).clamp(0, maximum as i64) as u64;
            let frame = self.queued[(index - self.first) as usize];
            sums[0] += f64::from(frame[0]) * weight;
            sums[1] += f64::from(frame[1]) * weight;
        }
        self.written += 1;
        let oldest = (self.written * self.input_rate / self.output_rate)
            .saturating_sub(self.radius as u64 - 1)
            .min(self.received);
        self.queued.drain(..(oldest - self.first) as usize);
        self.first = oldest;
        Some(sums.map(|sample| sample.round() as i32))
    }
}

/// Return a source range with quiet leading/trailing edges removed. The
/// result remains inside the requested span and retains a five-ms margin.
/// An entirely quiet selection returns `None`, so callers can leave it intact.
pub fn join_edge_silence(
    file: File,
    range: FrameRange,
    mut cancelled: impl FnMut() -> bool,
) -> Result<Option<FrameRange>, MediaError> {
    check_cancelled(&mut cancelled)?;
    let source = probe_file(file.try_clone()?)?;
    validate_range(range, source)?;
    let channels = usize::from(source.source.channels);
    let mut first = None;
    let mut last = range.start;
    let mut current = range.start;
    read_range(
        file,
        range,
        channels,
        false,
        &mut cancelled,
        |samples, _| {
            for frame in samples.chunks_exact(channels) {
                if frame
                    .iter()
                    .any(|sample| sample.unsigned_abs() >= SILENCE_PEAK)
                {
                    first.get_or_insert(current);
                    last = current;
                }
                current += 1;
            }
            Ok(())
        },
    )?;
    let margin = (u64::from(source.source.sample_rate) * EDGE_MARGIN_MS).div_ceil(1_000);
    Ok(first.map(|start| FrameRange {
        start: start.saturating_sub(margin).max(range.start),
        end: (last + 1 + margin).min(range.end),
    }))
}

pub fn join_clip_loudness(
    file: File,
    range: FrameRange,
    mut cancelled: impl FnMut() -> bool,
) -> Result<JoinLoudness, MediaError> {
    use ebur128::{EbuR128, Mode};
    let source = probe_file(file.try_clone()?)?;
    validate_range(range, source)?;
    let channels = u32::from(source.source.channels);
    let measurement_error =
        |error| MediaError::Decode(format!("Could not measure clip loudness: {error}"));
    let mut meter = EbuR128::new(
        channels,
        source.source.sample_rate,
        Mode::I | Mode::TRUE_PEAK | Mode::HISTOGRAM,
    )
    .map_err(measurement_error)?;
    read_range(
        file,
        range,
        channels as usize,
        false,
        &mut cancelled,
        |samples, _| meter.add_frames_i32(samples).map_err(measurement_error),
    )?;
    let loudness = meter.loudness_global().map_err(measurement_error)?;
    let peak = (0..channels)
        .map(|channel| meter.true_peak(channel))
        .try_fold(0.0_f64, |max, peak| peak.map(|peak| peak.max(max)))
        .map_err(measurement_error)?;
    let lufs = loudness.is_finite().then_some(loudness);
    let gain_db = lufs.map_or(0.0, |lufs| {
        (-18.0 - lufs)
            .min(-1.0 - 20.0 * peak.max(1e-10).log10())
            .clamp(-24.0, 12.0)
    });
    Ok(JoinLoudness {
        lufs,
        gain_db: (gain_db * 10.0).round() as f32 / 10.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn assemble_join(
        inputs: Vec<JoinInput>,
        output: File,
        rate: Option<u32>,
        channels: Option<u16>,
        cancelled: impl FnMut() -> bool,
    ) -> Result<Analysis, MediaError> {
        super::assemble_join(inputs, output, rate, channels, 1024, cancelled, |_| {})
    }

    fn pcm(rate: u32, channels: u16, samples: &[i32]) -> File {
        let mut file = tempfile::tempfile().unwrap();
        let mut bytes = Vec::new();
        for &sample in samples {
            bytes.extend_from_slice(&quantize(sample).to_le_bytes()[..3]);
        }
        file.write_all(&wave_header(rate, channels, bytes.len() as u32))
            .unwrap();
        file.write_all(&bytes).unwrap();
        if bytes.len() % 2 != 0 {
            file.write_all(&[0]).unwrap();
        }
        file
    }

    fn read(file: File) -> (SourceInfo, Vec<i32>) {
        let mut decoder = PreviewDecoder::open(file, 0, || false).unwrap();
        let info = decoder.source_info();
        let mut samples = Vec::new();
        while let Some(block) = decoder.next_block(|| false).unwrap() {
            samples.extend_from_slice(block);
        }
        (info, samples)
    }

    #[test]
    fn matching_pcm_ranges_are_joined_exactly_in_order() {
        let l = -2_147_483_648;
        let r = 2_147_483_392;
        let frames = [l, r, 1_280, -2_560, 512, -768];
        let source = pcm(48_000, 2, &frames);
        let snapshot = |file: &File| {
            let mut file = file.try_clone().unwrap();
            file.rewind().unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            bytes
        };
        let before = snapshot(&source);
        let output = tempfile::tempfile().unwrap();
        assemble_join(
            vec![
                JoinInput {
                    gain_db: 0.0,
                    file: source.try_clone().unwrap(),
                    range: FrameRange { start: 1, end: 3 },
                },
                JoinInput {
                    gain_db: 0.0,
                    file: source.try_clone().unwrap(),
                    range: FrameRange { start: 0, end: 1 },
                },
            ],
            output.try_clone().unwrap(),
            None,
            None,
            || false,
        )
        .unwrap();
        let (info, samples) = read(output);
        assert_eq!(info.frames, 3);
        assert_eq!(info.sample_rate, 48_000);
        assert_eq!(info.channels, 2);
        assert_eq!(samples, [1_280, -2_560, 512, -768, l, r]);
        assert_eq!(snapshot(&source), before);
    }

    #[test]
    fn a_prepared_linear_crossfade_is_frame_accurate_and_keeps_channels_separate() {
        let first = [-8_192, 12_288].repeat(40);
        let second = [16_384, -24_576].repeat(40);
        let clip = |samples| {
            Arc::new(
                prepare_join_clip(
                    JoinInput {
                        file: pcm(8_000, 2, samples),
                        range: FrameRange { start: 0, end: 40 },
                        gain_db: 0.0,
                    },
                    tempfile::tempfile().unwrap(),
                    8_000,
                    2,
                    || false,
                )
                .unwrap(),
            )
        };
        let output = tempfile::tempfile().unwrap();
        let analysis = assemble_prepared_join(
            &[
                (clip(&first), JoinBlend::default()),
                (
                    clip(&second),
                    JoinBlend {
                        duration_ms: 2,
                        curve: JoinCurve::Linear,
                    },
                ),
            ],
            output.try_clone().unwrap(),
            12,
            || false,
            |_| {},
        )
        .unwrap();
        let (_, pcm) = read(output);
        assert_eq!(analysis.source.frames, 64);
        assert_eq!(&pcm[..48], &first[..48]);
        assert_eq!(&pcm[80..], &second[32..]);
        assert_eq!(&pcm[48..50], &first[0..2]);
        assert_eq!(&pcm[78..80], &second[0..2]);
        for neighbours in pcm[48..80].as_chunks::<2>().0.windows(2) {
            assert!(neighbours[0][0] < neighbours[1][0]);
            assert!(neighbours[0][1] > neighbours[1][1]);
        }
    }

    #[test]
    fn mixed_rates_round_each_clip_and_duplicate_mono_without_crossfeed() {
        let output = tempfile::tempfile().unwrap();
        let analysis = assemble_join(
            vec![
                JoinInput {
                    gain_db: 0.0,
                    file: pcm(44_100, 1, &[390_400; 97]),
                    range: FrameRange { start: 1, end: 96 },
                },
                JoinInput {
                    gain_db: 0.0,
                    file: pcm(48_000, 2, &[512, -1_536]),
                    range: FrameRange { start: 0, end: 1 },
                },
            ],
            output.try_clone().unwrap(),
            Some(48_000),
            None,
            || false,
        )
        .unwrap();
        let decoded =
            super::super::inspect_file(output.try_clone().unwrap(), 1024, || false).unwrap();
        assert_eq!(analysis.source, decoded.source);
        assert_eq!(analysis.peaks, decoded.peaks);
        assert_eq!(analysis.rms, decoded.rms);
        assert_eq!(analysis.stereo_peaks, decoded.stereo_peaks);
        assert_eq!(analysis.stereo_rms, decoded.stereo_rms);
        let (info, samples) = read(output);
        assert_eq!(info.channels, 2);
        assert_eq!(info.sample_rate, 48_000);
        assert_eq!(info.frames, 104); // round(95 × 48_000 / 44_100) + 1
        assert!(samples[..206].iter().all(|sample| *sample == 390_400));
        assert_eq!(samples[206..], [512, -1_536]);
    }

    #[test]
    fn project_keeps_stereo_for_a_mono_timeline() {
        let output = tempfile::tempfile().unwrap();
        assemble_join(
            vec![JoinInput {
                gain_db: 0.0,
                file: pcm(48_000, 1, &[-1_280]),
                range: FrameRange { start: 0, end: 1 },
            }],
            output.try_clone().unwrap(),
            None,
            Some(2),
            || false,
        )
        .unwrap();
        assert_eq!(read(output).1, [-1_280, -1_280]);
    }

    #[test]
    fn downsampling_filters_a_tone_above_the_new_nyquist_limit() {
        let generate = |hz| {
            (0..4_800)
                .map(|n| (f64::sin(2.0 * PI * hz * f64::from(n) / 48_000.0) * 100_000_000.0) as i32)
                .collect::<Vec<_>>()
        };
        let resample = |samples: &[i32]| {
            let output = tempfile::tempfile().unwrap();
            assemble_join(
                vec![JoinInput {
                    gain_db: 0.0,
                    file: pcm(48_000, 1, samples),
                    range: FrameRange {
                        start: 0,
                        end: samples.len() as u64,
                    },
                }],
                output.try_clone().unwrap(),
                Some(16_000),
                None,
                || false,
            )
            .unwrap();
            read(output).1
        };
        let audible = resample(&generate(2_000.0));
        let aliased = resample(&generate(12_000.0));
        assert_eq!(audible.len(), 1_600);
        assert!(audible[32..1568]
            .iter()
            .any(|sample| sample.unsigned_abs() > 95_000_000));
        assert!(aliased[32..1568]
            .iter()
            .all(|sample| sample.unsigned_abs() < 200_000));
    }

    #[test]
    fn edge_silence_detects_either_channel_and_keeps_the_inner_gap() {
        let mut frames = vec![0; 4_000];
        frames[600 * 2 + 1] = 64_000_000;
        frames[1_400 * 2] = -64_000_000;
        let range = FrameRange {
            start: 100,
            end: 1_900,
        };
        let keep = join_edge_silence(pcm(48_000, 2, &frames), range, || false).unwrap();
        assert_eq!(
            keep,
            Some(FrameRange {
                start: 360,
                end: 1_641
            })
        );
        let quiet = join_edge_silence(pcm(48_000, 2, &[0; 4_000]), range, || false).unwrap();
        assert_eq!(quiet, None);
    }

    #[test]
    fn bad_ranges_and_cancellation_leave_the_output_empty() {
        let output = tempfile::tempfile().unwrap();
        let input = || JoinInput {
            gain_db: 0.0,
            file: pcm(48_000, 2, &[0; 2_048]),
            range: FrameRange {
                start: 0,
                end: 1_025,
            },
        };
        assert!(matches!(
            assemble_join(
                vec![input()],
                output.try_clone().unwrap(),
                None,
                None,
                || false
            ),
            Err(MediaError::Range(_))
        ));
        assert!(matches!(
            assemble_join(
                vec![input()],
                output.try_clone().unwrap(),
                None,
                None,
                || true
            ),
            Err(MediaError::Cancelled)
        ));
        assert_eq!(output.metadata().unwrap().len(), 0);
        assert!(wave_data_size(u64::from(u32::MAX), 2).is_err());
        assert!(wave_data_size(u64::from(u32::MAX - 32) / 6, 2).is_err());
    }
}
