//! Short-time harmonic regression for steady electrical hum.

use super::{selected, Pcm, SpectralRepair};
use std::f64::consts::TAU;

const MAX_HARMONICS: usize = 16;
const MANUAL_FREQUENCY: std::ops::RangeInclusive<u16> = 40..=400;
const MIN_HUM_HZ: u16 = 45;
const MAX_HUM_HZ: u16 = 65;
const PCM_SCALE: f64 = 2_147_483_648.0;

pub(super) fn context(rate: u32) -> u64 {
    // The farther fit sits one hop away and uses a three-hop radius.
    hop(rate) * 4
}

fn hop(rate: u32) -> u64 {
    (u64::from(rate) / 8).max(1)
}

/// Reuses fitted coefficients across blocks in one immutable source stream.
#[derive(Default)]
pub(super) struct Processor {
    settings: Option<Settings>,
    fits: Vec<FitPair>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Settings {
    rate: u32,
    frequency: u16,
    harmonics: u8,
    low: u32,
    high: u32,
    channels: usize,
}

impl Processor {
    pub(super) fn apply(
        &mut self,
        input: Pcm<'_>,
        first: u64,
        output: &mut [i32],
        edit: &SpectralRepair,
        frequency_hz: u16,
        harmonics: u8,
    ) {
        if input.channels == 0
            || input.rate == 0
            || edit.amount_db == 0
            || !MANUAL_FREQUENCY.contains(&frequency_hz)
        {
            return;
        }
        let end = first.saturating_add((output.len() / input.channels) as u64);
        let start = first.max(edit.start_frame);
        let stop = end.min(edit.end_frame);
        if start >= stop {
            return;
        }

        let depth = 1.0 - 10_f64.powf(-f64::from(edit.amount_db) / 20.0);
        let step = hop(input.rate);
        let fade = (u64::from(input.rate) / 200)
            .clamp(1, ((edit.end_frame - edit.start_frame) / 2).max(1));
        let mut frequencies = [0; MAX_HARMONICS];
        let mut count = 0;
        for harmonic in 1..=usize::from(harmonics).min(MAX_HARMONICS) {
            let frequency = u32::from(frequency_hz) * harmonic as u32;
            if frequency * 2 < input.rate
                && frequency >= edit.low_hz
                && (edit.high_hz == 0 || frequency < edit.high_hz)
            {
                frequencies[count] = frequency;
                count += 1;
            }
        }
        let frequencies = &frequencies[..count];
        if frequencies.is_empty() {
            return;
        }

        let settings = Settings {
            rate: input.rate,
            frequency: frequency_hz,
            harmonics,
            low: edit.low_hz,
            high: edit.high_hz,
            channels: input.channels,
        };
        if self.settings != Some(settings) {
            self.fits.clear();
            self.fits.resize_with(input.channels, FitPair::default);
            self.settings = Some(settings);
        }
        for (channel, fits) in self.fits.iter_mut().enumerate() {
            if !selected(edit, channel) {
                continue;
            }
            // These anchors depend only on absolute source position. Preview can
            // start mid-file and a different decoder block size gives the same sum.
            let mut anchor = start - start % step;
            fits.prepare(&input, channel, anchor, step, frequencies);
            for frame in start..stop {
                if frame >= anchor.saturating_add(step) {
                    anchor += step;
                    fits.prepare(&input, channel, anchor, step, frequencies);
                }
                let mix = smooth((frame - anchor) as f64 / step as f64);
                let edge = (frame - edit.start_frame + 1)
                    .min(edit.end_frame - frame)
                    .min(fade);
                let wet = depth * smooth(edge as f64 / fade as f64);
                let [sin_step, cos_step] = basis(frame, u32::from(frequency_hz), input.rate);
                let [mut sin, mut cos] = if frequencies[0] == u32::from(frequency_hz) {
                    [sin_step, cos_step]
                } else {
                    basis(frame, frequencies[0], input.rate)
                };
                let mut component = 0.0;
                for (left, right) in fits.left.tones[..count]
                    .iter()
                    .zip(&fits.right.tones[..count])
                {
                    let cosine = left[0] + mix * (right[0] - left[0]);
                    let sine = left[1] + mix * (right[1] - left[1]);
                    component += cosine * cos + sine * sin;
                    // A frequency band retains a consecutive range of harmonics.
                    // Angle addition gives the next one with no additional trig.
                    (sin, cos) = (
                        sin * cos_step + cos * sin_step,
                        cos * cos_step - sin * sin_step,
                    );
                }
                let sample = &mut output[(frame - first) as usize * input.channels + channel];
                *sample = (f64::from(*sample) - component * wet).round() as i32;
            }
        }
    }
}

fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

fn basis(frame: u64, hz: u32, rate: u32) -> [f64; 2] {
    // Integer Hz has an exact period in seconds. Keep trig arguments precise
    // even when the edit is hours from the start of the recording.
    let phase = ((frame % u64::from(rate)) * u64::from(hz)) % u64::from(rate);
    let (sin, cos) = (TAU * phase as f64 / f64::from(rate)).sin_cos();
    [sin, cos]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    center: u64,
    first: u64,
    end: u64,
}

impl Span {
    fn new(input: &Pcm<'_>, center: u64, radius: u64) -> Self {
        let first = center.saturating_sub(radius).max(input.first);
        let source_end = input
            .first
            .saturating_add((input.samples.len() / input.channels) as u64);
        let end = center.saturating_add(radius).min(source_end);
        Self { center, first, end }
    }
}

#[derive(Clone, Copy, Default)]
struct Fit {
    span: Option<Span>,
    tones: [[f64; 2]; MAX_HARMONICS],
}

impl Fit {
    fn new(input: &Pcm<'_>, channel: usize, span: Span, radius: u64, frequencies: &[u32]) -> Self {
        let mut output = Self {
            span: Some(span),
            ..Self::default()
        };
        let Span { center, first, end } = span;
        if end.saturating_sub(first) < u64::from(input.rate) / 15 {
            return output;
        }
        let full_window =
            center >= radius && first == center - radius && end.checked_sub(center) == Some(radius);
        let samples = &input.samples[(first - input.first) as usize * input.channels
            ..(end - input.first) as usize * input.channels];
        let window = Window::new(samples, input.channels, channel, first, center, radius);
        for (&frequency, tone) in frequencies.iter().zip(&mut output.tones) {
            *tone = window.tone(frequency, input.rate, full_window);
        }
        output
    }
}

#[derive(Default)]
struct FitPair {
    left: Fit,
    right: Fit,
}

impl FitPair {
    fn prepare(
        &mut self,
        input: &Pcm<'_>,
        channel: usize,
        anchor: u64,
        step: u64,
        frequencies: &[u32],
    ) {
        let radius = step * 3;
        let left = Span::new(input, anchor, radius);
        let right = Span::new(input, anchor.saturating_add(step), radius);
        if self.right.span == Some(left) {
            self.left = self.right;
        } else if self.left.span != Some(left) {
            self.left = Fit::new(input, channel, left, radius, frequencies);
        }
        if self.right.span != Some(right) {
            self.right = Fit::new(input, channel, right, radius, frequencies);
        }
    }
}

struct Window {
    values: Vec<f64>,
    weights: Vec<f64>,
    total_weight: f64,
    last: u64,
}

impl Window {
    fn new(
        input: &[i32],
        channels: usize,
        channel: usize,
        first: u64,
        center: u64,
        radius: u64,
    ) -> Self {
        let count = input.len() / channels;
        let mut weights = Vec::with_capacity(count);
        let mut weighted_sum = 0.0;
        let mut total_weight = 0.0;
        let increment = TAU / (radius * 2) as f64;
        let (sin_step, cos_step) = increment.sin_cos();
        let initial =
            (first.abs_diff(center) as f64).copysign(if first < center { -1.0 } else { 1.0 });
        let (mut sin, mut cos) = (increment * initial).sin_cos();
        for frame in input.chunks_exact(channels) {
            let weight = 0.5 + 0.5 * cos;
            weights.push(weight);
            weighted_sum += f64::from(frame[channel]) * weight;
            total_weight += weight;
            (sin, cos) = (
                sin * cos_step + cos * sin_step,
                cos * cos_step - sin * sin_step,
            );
        }
        let mean = weighted_sum / total_weight.max(f64::EPSILON);
        let values = input
            .chunks_exact(channels)
            .zip(&weights)
            .map(|(frame, weight)| (f64::from(frame[channel]) - mean) * weight)
            .collect();
        Self {
            values,
            weights,
            total_weight,
            last: first + count.saturating_sub(1) as u64,
        }
    }

    fn tone(&self, hz: u32, rate: u32, full_window: bool) -> [f64; 2] {
        let [cosine, sine] = project(&self.values, self.last, hz, rate);
        if full_window && rate.saturating_sub(hz * 2) >= u32::from(*MANUAL_FREQUENCY.start()) {
            // Away from DC and Nyquist, each basis function carries half
            // the energy of a full Hann window to high accuracy.
            let normalize = 2.0 / self.total_weight;
            return [cosine * normalize, sine * normalize];
        }

        // At file boundaries the missing portion of the window makes sine,
        // cosine and DC non-orthogonal. Solve the centered 2x2 Gram system.
        let [sum_cos, sum_sin] = project(&self.weights, self.last, hz, rate);
        // Evaluate the doubled angle even when it aliases back into the
        // sampled bandwidth. Those samples are the correct Gram basis.
        let [twice_cos, twice_sin] = project(&self.weights, self.last, hz * 2, rate);
        let w = self.total_weight;
        let cos_squared = (w + twice_cos) * 0.5 - sum_cos * sum_cos / w;
        let sin_squared = (w - twice_cos) * 0.5 - sum_sin * sum_sin / w;
        let cross = twice_sin * 0.5 - sum_sin * sum_cos / w;
        let determinant = cos_squared * sin_squared - cross * cross;
        if determinant <= w * w * f64::EPSILON {
            return [0.0; 2];
        }
        [
            (sine.mul_add(-cross, cosine * sin_squared)) / determinant,
            (cosine.mul_add(-cross, sine * cos_squared)) / determinant,
        ]
    }
}

/// Phase-referenced cosine and sine correlations through a Goertzel recurrence.
/// The terminal rotation converts the recurrence's final phase to source phase.
fn project(values: &[f64], last: u64, hz: u32, rate: u32) -> [f64; 2] {
    let [sin_step, cos_step] = basis(1, hz, rate);
    let coefficient = 2.0 * cos_step;
    let mut previous = 0.0;
    let mut older = 0.0;
    for &sample in values {
        let next = sample + coefficient * previous - older;
        older = previous;
        previous = next;
    }
    let real = previous - older * cos_step;
    let imaginary = older * sin_step;
    let [sin_last, cos_last] = basis(last, hz, rate);
    [
        real * cos_last + imaginary * sin_last,
        real * sin_last - imaginary * cos_last,
    ]
}

/// Suggest a fundamental using sustained, narrow energy in both halves of a
/// bounded capture. Analyze channels independently so anti-phase hum survives.
pub(super) fn detect(input: Pcm<'_>) -> Option<u16> {
    if input.channels == 0 || input.rate <= u32::from(SEARCH_END) * 2 {
        return None;
    }
    let count = (input.samples.len() / input.channels).min(input.rate as usize * 2);
    let half = count / 2;
    if count < input.rate as usize {
        return None;
    }
    let mut best = None;
    for channel in 0..input.channels {
        let first = &input.samples[..half * input.channels];
        let second = &input.samples[half * input.channels..half * 2 * input.channels];
        let a = capture_spectrum(first, input.channels, channel, input.first, input.rate);
        let b = capture_spectrum(
            second,
            input.channels,
            channel,
            input.first.saturating_add(half as u64),
            input.rate,
        );
        let (powers_a, powers_b) = (&a.powers, &b.powers);
        for hz in MIN_HUM_HZ..=MAX_HUM_HZ {
            let index = usize::from(hz - SEARCH_START);
            let power = powers_a[index].min(powers_b[index]);
            let background = powers_a[index - 5]
                .max(powers_a[index + 5])
                .max(powers_b[index - 5])
                .max(powers_b[index + 5]);
            // Require a component above -66 dBFS and 12 dB above its shoulders.
            // The two phase-referenced halves must also agree to within 60°.
            let dot = a.tones[index][0] * b.tones[index][0] + a.tones[index][1] * b.tones[index][1];
            if power >= 0.0005_f64.powi(2)
                && power >= 16.0 * background
                && dot > 0.5 * (powers_a[index] * powers_b[index]).sqrt()
                && best.is_none_or(|(_, level)| power > level)
            {
                best = Some((hz, power));
            }
        }
    }
    best.map(|(hz, _)| hz)
}

const SEARCH_START: u16 = MIN_HUM_HZ - 5;
const SEARCH_END: u16 = MAX_HUM_HZ + 5;
const SEARCH_BINS: usize = (SEARCH_END - SEARCH_START + 1) as usize;

struct CaptureSpectrum {
    powers: [f64; SEARCH_BINS],
    tones: [[f64; 2]; SEARCH_BINS],
}

fn capture_spectrum(
    samples: &[i32],
    channels: usize,
    channel: usize,
    first: u64,
    rate: u32,
) -> CaptureSpectrum {
    let radius = (samples.len() / channels) as u64 / 2;
    let window = Window::new(samples, channels, channel, first, first + radius, radius);
    let mut powers = [0.0; SEARCH_BINS];
    let mut tones = [[0.0; 2]; SEARCH_BINS];
    for ((power, tone), hz) in powers
        .iter_mut()
        .zip(&mut tones)
        .zip(SEARCH_START..=SEARCH_END)
    {
        *tone = window
            .tone(u32::from(hz), rate, true)
            .map(|value| value / PCM_SCALE);
        *power = tone[0] * tone[0] + tone[1] * tone[1];
    }
    CaptureSpectrum { powers, tones }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepairChannel;

    const RATE: u32 = 48_000;

    fn sine(frame: u64, hz: u32, amplitude: f64, phase: f64) -> i32 {
        let time = frame as f64 / f64::from(RATE);
        (amplitude * PCM_SCALE * (TAU * f64::from(hz) * time + phase).sin()).round() as i32
    }

    fn stereo(frames: u64, hz: u32) -> Vec<i32> {
        (0..frames)
            .flat_map(|frame| {
                let hum = sine(frame, hz, 0.10, 0.5) + sine(frame, hz * 2, 0.06, -0.4);
                let melody = sine(frame, 57, 0.07, 0.3) + sine(frame, 437, 0.27, 0.0);
                [melody + hum, melody - hum]
            })
            .collect()
    }

    fn amplitude(samples: &[i32], first: u64, channels: usize, channel: usize, hz: u32) -> f64 {
        let signal: Vec<_> = samples
            .chunks_exact(channels)
            .map(|frame| f64::from(frame[channel]) / PCM_SCALE)
            .collect();
        let [cos, sin] = project(&signal, first + signal.len() as u64 - 1, hz, RATE);
        2.0 * cos.hypot(sin) / signal.len() as f64
    }

    #[test]
    fn attenuates_hum_and_its_harmonic_without_spilling_into_other_channels_or_time() {
        let signal = stereo(u64::from(RATE) * 3, 50);
        let mut output = signal.clone();
        let edit = SpectralRepair {
            start_frame: 24_000,
            end_frame: 120_000,
            amount_db: 24,
            channel: Some(RepairChannel::Left),
            ..Default::default()
        };
        Processor::default().apply(
            Pcm {
                samples: &signal,
                first: 0,
                channels: 2,
                rate: RATE,
            },
            0,
            &mut output,
            &edit,
            50,
            6,
        );

        assert_eq!(&output[..48_000], &signal[..48_000]);
        assert_eq!(&output[240_000..], &signal[240_000..]);
        assert!(output
            .as_chunks::<2>()
            .0
            .iter()
            .zip(signal.as_chunks::<2>().0)
            .all(|(wet, dry)| wet[1] == dry[1]));
        let body_start = 48_000;
        let range = body_start as usize * 2..body_start as usize * 2 + RATE as usize * 2;
        let before = &signal[range.clone()];
        let after = &output[range];
        for hz in [50, 100] {
            let actual =
                amplitude(after, body_start, 2, 0, hz) / amplitude(before, body_start, 2, 0, hz);
            assert!(
                (actual - 10_f64.powf(-24.0 / 20.0)).abs() < 0.004,
                "{hz} Hz residual {actual}"
            );
        }
        for hz in [57, 437] {
            let actual =
                amplitude(after, body_start, 2, 0, hz) / amplitude(before, body_start, 2, 0, hz);
            assert!(
                (actual - 1.0).abs() < 0.002,
                "{hz} Hz program signal {actual}"
            );
        }
    }

    #[test]
    fn band_selection_limits_harmonics() {
        let signal = stereo(u64::from(RATE) * 3, 50);
        let mut output = signal.clone();
        let edit = SpectralRepair {
            start_frame: 0,
            end_frame: u64::from(RATE) * 3,
            low_hz: 75,
            high_hz: 125,
            amount_db: 30,
            ..Default::default()
        };
        Processor::default().apply(
            Pcm {
                samples: &signal,
                first: 0,
                channels: 2,
                rate: RATE,
            },
            0,
            &mut output,
            &edit,
            50,
            2,
        );

        let after = &output[RATE as usize * 2..RATE as usize * 4];
        assert!((amplitude(after, u64::from(RATE), 2, 0, 50) - 0.10).abs() < 0.0002);
        assert!(amplitude(after, u64::from(RATE), 2, 0, 100) < 0.0021);
    }

    #[test]
    fn manual_frequency_can_target_hum_above_the_mains_fundamental() {
        let len = u64::from(RATE) * 2;
        let signal = (0..len)
            .map(|frame| sine(frame, 120, 0.08, 0.3))
            .collect::<Vec<_>>();
        let mut output = signal.clone();
        let edit = SpectralRepair {
            start_frame: 0,
            end_frame: len,
            amount_db: 20,
            ..Default::default()
        };
        Processor::default().apply(
            Pcm {
                samples: &signal,
                first: 0,
                channels: 1,
                rate: RATE,
            },
            0,
            &mut output,
            &edit,
            120,
            1,
        );
        let body = &output[RATE as usize / 2..RATE as usize * 3 / 2];
        assert!((amplitude(body, u64::from(RATE) / 2, 1, 0, 120) - 0.008).abs() < 0.0001);
    }

    #[test]
    fn sliced_preview_matches_full_render_with_declared_context() {
        let len = u64::from(RATE) + 437;
        let signal = stereo(len, 60);
        let mut whole = signal.clone();
        let mut sliced = signal.clone();
        let edit = SpectralRepair {
            start_frame: 127,
            end_frame: len - 397,
            amount_db: 30,
            ..Default::default()
        };
        Processor::default().apply(
            Pcm {
                samples: &signal,
                first: 0,
                channels: 2,
                rate: RATE,
            },
            0,
            &mut whole,
            &edit,
            60,
            4,
        );
        let padding = context(RATE);
        let mut processor = Processor::default();
        // Visit an out-of-order seek too, with the same processor instance.
        let blocks = (0..len).step_by(1_029).chain([len / 2, 0]);
        for first in blocks {
            let stop = (first + 1_029).min(len);
            let source_first = first.saturating_sub(padding);
            let source_stop = stop.saturating_add(padding).min(len);
            let target = &mut sliced[first as usize * 2..stop as usize * 2];
            target.copy_from_slice(&signal[first as usize * 2..stop as usize * 2]);
            processor.apply(
                Pcm {
                    samples: &signal[source_first as usize * 2..source_stop as usize * 2],
                    first: source_first,
                    channels: 2,
                    rate: RATE,
                },
                first,
                target,
                &edit,
                60,
                4,
            );
        }
        assert_eq!(whole, sliced);
    }

    #[test]
    fn adjusting_settings_refits_the_same_anchor() {
        let signal = stereo(u64::from(RATE), 50);
        let input = Pcm {
            samples: &signal,
            first: 0,
            channels: 2,
            rate: RATE,
        };
        let mut edit = SpectralRepair {
            start_frame: 0,
            end_frame: u64::from(RATE),
            amount_db: 24,
            ..Default::default()
        };
        let mut processor = Processor::default();
        let start = 12_345;
        let dry = &signal[start * 2..(start + 320) * 2];
        let mut before = dry.to_vec();
        processor.apply(input, start as u64, &mut before, &edit, 50, 1);
        edit.low_hz = 75;
        let mut updated = dry.to_vec();
        processor.apply(input, start as u64, &mut updated, &edit, 50, 2);
        let mut fresh = dry.to_vec();
        Processor::default().apply(input, start as u64, &mut fresh, &edit, 50, 2);

        assert_eq!(updated, fresh);
        assert_ne!(updated, before);
    }

    #[test]
    fn suggests_between_mains_presets_and_ignores_a_transient_tone() {
        let len = u64::from(RATE) * 3 / 2;
        let first = 789;
        let recorded = (first..first + len)
            .flat_map(|frame| {
                let hum = sine(frame, 54, 0.05, 0.8);
                let melody = sine(frame, 330, 0.7, 0.1);
                [hum + melody, -hum + melody]
            })
            .collect::<Vec<_>>();
        assert_eq!(
            detect(Pcm {
                samples: &recorded,
                first,
                channels: 2,
                rate: RATE
            }),
            Some(54)
        );

        let transient = (0..len)
            .map(|frame| {
                if frame < 10_000 {
                    sine(frame, 54, 0.2, 0.8)
                } else {
                    sine(frame, 330, 0.7, 0.1)
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(
            detect(Pcm {
                samples: &transient,
                first: 0,
                channels: 1,
                rate: RATE
            }),
            None
        );
    }

    #[test]
    fn suggests_no_frequency_in_silence_or_below_minimum_capture_length() {
        let silence = vec![0; RATE as usize * 2];
        assert_eq!(
            detect(Pcm {
                samples: &silence,
                first: 0,
                channels: 2,
                rate: RATE
            }),
            None
        );
        let short = stereo(u64::from(RATE) / 4, 60);
        assert_eq!(
            detect(Pcm {
                samples: &short,
                first: 0,
                channels: 2,
                rate: RATE
            }),
            None
        );
    }
}
