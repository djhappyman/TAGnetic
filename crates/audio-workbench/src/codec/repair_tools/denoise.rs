//! Fixed-profile reduction of stationary noise by weighted overlap-add.

use super::{selected, Pcm, SpectralRepair};
use crate::codec::MediaError;
use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use serde::{
    de::{Error, IgnoredAny, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use std::{f32::consts::TAU, fmt, marker::PhantomData, sync::Arc};

const SIZE: usize = 2048;
const HOP: usize = SIZE / 4;
const BINS: usize = SIZE / 2 + 1;
const MAX_CHANNELS: usize = 2;
const MAX_LEARN_WINDOWS: usize = 256;
const QUIETEST_LEVEL: i16 = -1800;
const LOUDEST_LEVEL: i16 = 0;
const PCM_SCALE: f64 = 2_147_483_648.0;
const BIN_POWER_SCALE: f32 = 1.0 / ((SIZE * SIZE) as f32);

/// Per-channel noise-bin power in tenths of a decibel, learned at the source rate.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoiseProfile {
    pub sample_rate: u32,
    pub channels: usize,
    #[serde(deserialize_with = "deserialize_levels")]
    pub levels: Vec<Vec<i16>>,
}

impl NoiseProfile {
    pub fn is_valid_for(&self, sample_rate: u32, channels: usize) -> bool {
        sample_rate != 0
            && self.sample_rate == sample_rate
            && (1..=MAX_CHANNELS).contains(&channels)
            && self.channels == channels
            && self.levels.len() == channels
            && self.levels.iter().all(|bins| {
                bins.len() == BINS
                    && bins
                        .iter()
                        .all(|level| (QUIETEST_LEVEL..=LOUDEST_LEVEL).contains(level))
            })
    }
}

fn deserialize_levels<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<i16>>, D::Error> {
    #[derive(Deserialize)]
    struct Channel(#[serde(deserialize_with = "bounded::<_, _, BINS>")] Vec<i16>);

    bounded::<_, Channel, MAX_CHANNELS>(d)
        .map(|channels| channels.into_iter().map(|channel| channel.0).collect())
}

fn bounded<'de, D, T, const N: usize>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Bounded<T, const N: usize>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for Bounded<T, N> {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "at most {N} learned noise levels or channels")
        }

        fn visit_seq<S: SeqAccess<'de>>(self, mut values: S) -> Result<Self::Value, S::Error> {
            let mut bins = Vec::with_capacity(values.size_hint().unwrap_or_default().min(N));
            for _ in 0..N {
                let Some(value) = values.next_element()? else {
                    return Ok(bins);
                };
                bins.push(value);
            }
            if values.next_element::<IgnoredAny>()?.is_some() {
                return Err(S::Error::invalid_length(N + 1, &self));
            }
            Ok(bins)
        }
    }

    d.deserialize_seq(Bounded::<T, N>(PhantomData))
}

/// Learn a stationary floor from a section that contains only the unwanted sound.
pub(super) fn learn(input: Pcm<'_>) -> Result<NoiseProfile, MediaError> {
    if !(1..=MAX_CHANNELS).contains(&input.channels) || input.rate == 0 {
        return Err(MediaError::Unsupported(
            "Noise learning needs mono or stereo audio",
        ));
    }
    let frames = input.samples.len() / input.channels;
    if frames < SIZE {
        return Err(MediaError::Range("Choose a longer noise-only selection"));
    }
    let windows = ((frames - SIZE) / HOP + 1).min(MAX_LEARN_WINDOWS);
    let stride = (frames - SIZE) / windows.saturating_sub(1).max(1);
    let mut processor = Denoiser::new();
    let mut levels = Vec::with_capacity(input.channels);
    for channel in 0..input.channels {
        let mut power = vec![0.0; BINS];
        for index in 0..windows {
            let start = i128::from(input.first) + (index * stride) as i128;
            processor.analyze(&input, start, channel);
            for (estimate, bin) in power.iter_mut().zip(&processor.bins) {
                *estimate += bin.norm_sqr() * BIN_POWER_SCALE;
            }
        }
        let levels_for_channel = power
            .into_iter()
            .map(|power| {
                let tenths_db = (100.0 * (power / windows as f32).log10()).round();
                tenths_db.clamp(f32::from(QUIETEST_LEVEL), f32::from(LOUDEST_LEVEL)) as i16
            })
            .collect();
        levels.push(levels_for_channel);
    }
    Ok(NoiseProfile {
        sample_rate: input.rate,
        channels: input.channels,
        levels,
    })
}

pub(super) fn has_bin(rate: u32, low: u32, high: u32) -> bool {
    let rate = u64::from(rate);
    (u64::from(low) * SIZE as u64).div_ceil(rate)
        <= (u64::from(high) * SIZE as u64 / rate).min((BINS - 1) as u64)
}

pub(super) const fn context(_rate: u32) -> u64 {
    SIZE as u64
}

pub(super) struct Denoiser {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    bins: Vec<Complex32>,
    scratch: Vec<Complex32>,
    noise: Vec<f32>,
    power: Vec<f32>,
    delta: Vec<f64>,
}

impl Denoiser {
    pub(super) fn new() -> Self {
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(SIZE);
        let inverse = planner.plan_fft_inverse(SIZE);
        let scratch_len = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        Self {
            forward,
            inverse,
            window: (0..SIZE)
                .map(|n| 0.5 - 0.5 * (TAU * n as f32 / SIZE as f32).cos())
                .collect(),
            bins: vec![Complex32::default(); SIZE],
            scratch: vec![Complex32::default(); scratch_len],
            noise: vec![0.0; BINS],
            power: vec![0.0; BINS],
            delta: Vec::new(),
        }
    }

    fn analyze(&mut self, input: &Pcm<'_>, start: i128, channel: usize) {
        let offset = start - i128::from(input.first);
        let prefix = (-offset).clamp(0, SIZE as i128) as usize;
        let input_len = input.samples.len() / input.channels;
        let frame = offset.clamp(0, input_len as i128) as usize;
        let count = (input_len - frame).min(SIZE - prefix);
        self.bins[..prefix].fill(Complex32::default());
        let range = prefix..prefix + count;
        let samples = &input.samples[frame * input.channels..(frame + count) * input.channels];
        for ((bin, weight), samples) in self.bins[range.clone()]
            .iter_mut()
            .zip(&self.window[range.clone()])
            .zip(samples.chunks_exact(input.channels))
        {
            *bin = Complex32::new(samples[channel] as f32 * (*weight / PCM_SCALE as f32), 0.0);
        }
        self.bins[range.end..].fill(Complex32::default());
        self.forward
            .process_with_scratch(&mut self.bins, &mut self.scratch);
    }

    pub(super) fn apply(
        &mut self,
        input: Pcm<'_>,
        first: u64,
        output: &mut [i32],
        edit: &SpectralRepair,
        profile: &NoiseProfile,
        reduction_db: u8,
    ) {
        if reduction_db == 0 || !profile.is_valid_for(input.rate, input.channels) {
            return;
        }
        let start = first.max(edit.start_frame);
        let end = first
            .saturating_add((output.len() / input.channels) as u64)
            .min(edit.end_frame);
        if end <= start {
            return;
        }
        let frequency_step = f64::from(input.rate) / SIZE as f64;
        let low_bin = (f64::from(edit.low_hz) / frequency_step).ceil() as usize;
        let high_bin = ((f64::from(edit.high_hz) / frequency_step).floor() as usize).min(BINS - 1);
        if low_bin > high_bin {
            return;
        }
        let floor = 10.0_f32.powf(-f32::from(reduction_db.min(36)) / 20.0);
        let fade = (u64::from(input.rate) / 200)
            .clamp(1, ((edit.end_frame - edit.start_frame) / 2).max(1));
        let first_window = i128::from(start / HOP as u64 * HOP as u64) - (SIZE - HOP) as i128;
        self.delta.resize((end - start) as usize, 0.0);

        for (channel, levels) in profile.levels.iter().enumerate() {
            if !selected(edit, channel) {
                continue;
            }
            for (noise, level) in self.noise.iter_mut().zip(levels) {
                *noise = if *level == QUIETEST_LEVEL {
                    0.0
                } else {
                    10.0_f32.powf(f32::from(*level) / 100.0)
                };
            }
            self.delta.fill(0.0);
            for window in (first_window..i128::from(end)).step_by(HOP) {
                self.analyze(&input, window, channel);
                self.reduce_bins(low_bin, high_bin, floor);
                self.inverse
                    .process_with_scratch(&mut self.bins, &mut self.scratch);
                let begin = window.max(i128::from(start));
                let limit = (window + SIZE as i128).min(i128::from(end));
                let offset = (begin - window) as usize;
                let samples = (limit - begin) as usize;
                let target = (begin - i128::from(start)) as usize;
                for ((delta, bin), weight) in self.delta[target..target + samples]
                    .iter_mut()
                    .zip(&self.bins[offset..offset + samples])
                    .zip(&self.window[offset..offset + samples])
                {
                    // Periodic Hann squared sums to 1.5 with quarter-window hops.
                    *delta += f64::from(bin.re * weight) * (PCM_SCALE / (1.5 * SIZE as f64));
                }
            }
            for (offset, delta) in self.delta.iter().enumerate() {
                let position = start + offset as u64;
                let progress = (position - edit.start_frame + 1)
                    .min(edit.end_frame - position)
                    .min(fade) as f64
                    / fade as f64;
                let mix = progress * progress * (3.0 - 2.0 * progress);
                let index = (position - first) as usize * input.channels + channel;
                output[index] = (f64::from(output[index]) + mix * delta).round() as i32;
            }
        }
    }

    fn reduce_bins(&mut self, low: usize, high: usize, floor: f32) {
        for (power, bin) in self.power.iter_mut().zip(&self.bins) {
            *power = bin.norm_sqr() * BIN_POWER_SCALE;
        }
        self.bins[..low].fill(Complex32::default());
        self.bins[high + 1..BINS].fill(Complex32::default());
        for k in low..=high {
            let left = k.saturating_sub(1);
            let right = (k + 1).min(BINS - 1);
            // Smooth the decision across neighboring bins to limit musical noise.
            let noise = self.noise[k] * 0.6 + (self.noise[left] + self.noise[right]) * 0.2;
            let power = self.power[k] * 0.6 + (self.power[left] + self.power[right]) * 0.2;
            let excess = (power - 1.5 * noise).max(0.0);
            let signal = excess / power.max(f32::MIN_POSITIVE);
            self.bins[k] *= (floor - 1.0) * (1.0 - signal);
        }
        for k in BINS..SIZE {
            self.bins[k] = self.bins[SIZE - k].conj();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::RepairChannel;

    const RATE: u32 = 48_000;

    fn pcm(samples: &[i32], first: usize, channels: usize) -> Pcm<'_> {
        Pcm {
            samples,
            first: first as u64,
            channels,
            rate: RATE,
        }
    }

    fn white_noise(seed: u32) -> impl Iterator<Item = i32> {
        let mut state = seed;
        std::iter::from_fn(move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            Some((state as i32) / 16)
        })
    }

    fn tone(frame: usize, bin: usize) -> i32 {
        let phase = std::f64::consts::TAU * frame as f64 * bin as f64 / SIZE as f64;
        (phase.sin() * 400_000_000.0) as i32
    }

    fn edit(start_frame: usize, end_frame: usize) -> SpectralRepair {
        SpectralRepair {
            start_frame: start_frame as u64,
            end_frame: end_frame as u64,
            low_hz: 0,
            high_hz: RATE / 2,
            ..SpectralRepair::default()
        }
    }

    fn squared_error(actual: &[i32], reference: &[i32]) -> f64 {
        actual
            .iter()
            .zip(reference)
            .map(|(&actual, &reference)| (f64::from(actual) - f64::from(reference)).powi(2))
            .sum()
    }

    #[test]
    fn learned_floor_reduces_noise_and_retains_a_foreground_tone() {
        let profile = learn(pcm(&white_noise(0).take(24_000).collect::<Vec<_>>(), 0, 1)).unwrap();
        let reference: Vec<_> = (0..16_384).map(|frame| tone(frame, 85)).collect();
        let dry: Vec<_> = reference
            .iter()
            .zip(white_noise(49))
            .map(|(&signal, noise)| signal + noise)
            .collect();
        let mut wet = dry.clone();
        let selection = edit(0, dry.len());
        Denoiser::new().apply(pcm(&dry, 0, 1), 0, &mut wet, &selection, &profile, 18);

        let interior = SIZE..dry.len() - SIZE;
        let dry_error = squared_error(&dry[interior.clone()], &reference[interior.clone()]);
        let wet_error = squared_error(&wet[interior.clone()], &reference[interior.clone()]);
        assert!(
            wet_error < dry_error * 0.24,
            "Noise reduction relative to clean reference was {:.2} dB",
            10.0 * (dry_error / wet_error).log10(),
        );
        let (tone_projection, tone_energy) = wet[interior.clone()]
            .iter()
            .zip(&reference[interior])
            .fold((0.0, 0.0), |(projection, energy), (&sample, &tone)| {
                (
                    projection + f64::from(sample) * f64::from(tone),
                    energy + f64::from(tone).powi(2),
                )
            });
        assert!((tone_projection / tone_energy - 1.0).abs() < 0.02);
    }

    #[test]
    fn per_channel_edit_and_seek_preserve_samples_and_playback_parity() {
        let recorded_noise: Vec<_> = white_noise(11)
            .zip(white_noise(23))
            .take(14_000)
            .flat_map(|(left, right)| [left, right / 2])
            .collect();
        let profile = learn(pcm(&recorded_noise, 0, 2)).unwrap();
        let dry: Vec<_> = white_noise(35)
            .zip(white_noise(47))
            .take(14_000)
            .flat_map(|(left, right)| [left, right / 2])
            .collect();
        let mut selection = edit(3_117, 10_926);
        selection.channel = Some(RepairChannel::Right);
        selection.low_hz = 500;
        selection.high_hz = 4_300;
        let mut complete = dry.clone();
        Denoiser::new().apply(pcm(&dry, 0, 2), 0, &mut complete, &selection, &profile, 15);
        for (index, (&wet, &sample)) in complete.iter().zip(&dry).enumerate() {
            if index % 2 == 0 || !(3_117..10_926).contains(&(index / 2)) {
                assert_eq!(wet, sample, "sample {index}");
            }
        }
        assert_ne!(complete[7_001], dry[7_001]);

        let first = 4_527;
        let stop = 12_263;
        let preroll = first - context(RATE) as usize;
        let mut seek = Denoiser::new();
        let mut chunked = dry[first * 2..stop * 2].to_vec();
        for (index, block) in chunked.chunks_mut(623 * 2).enumerate() {
            let position = first + index * 623;
            seek.apply(
                pcm(&dry[preroll * 2..], preroll, 2),
                position as u64,
                block,
                &selection,
                &profile,
                15,
            );
        }
        assert_eq!(chunked, complete[first * 2..stop * 2]);
    }

    #[test]
    fn a_frequency_edit_preserves_a_tone_well_outside_its_band() {
        let profile = learn(pcm(&white_noise(59).take(16_384).collect::<Vec<_>>(), 0, 1)).unwrap();
        let dry: Vec<_> = (0..10_240).map(|frame| tone(frame, 400)).collect();
        let mut wet = dry.clone();
        let mut selection = edit(0, dry.len());
        selection.high_hz = 1_200;
        Denoiser::new().apply(pcm(&dry, 0, 1), 0, &mut wet, &selection, &profile, 20);
        let interior = SIZE..dry.len() - SIZE;
        let dry_energy = dry[interior.clone()]
            .iter()
            .map(|&sample| f64::from(sample).powi(2))
            .sum::<f64>();
        assert!(squared_error(&wet[interior.clone()], &dry[interior]) < dry_energy * 1e-10);
    }

    #[test]
    fn learning_requires_a_full_window_and_valid_source_profile() {
        assert!(learn(pcm(&vec![0; SIZE - 1], 0, 1)).is_err());
        let noise: Vec<_> = white_noise(71).take(SIZE).collect();
        let profile = learn(pcm(&noise, 0, 1)).unwrap();
        assert!(profile.is_valid_for(RATE, 1));
        assert!(!profile.is_valid_for(RATE, 2));
        assert!(!profile.is_valid_for(RATE / 2, 1));
    }
}
