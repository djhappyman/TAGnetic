//! Dynamic reduction of isolated high-frequency bursts in a voice recording.

use super::super::treatment::biquad::Biquad;
use super::{selected, Pcm, SpectralRepair};
use std::f64::consts::{PI, TAU};

const BACKGROUND_HOPS: u64 = 23;
const WARMUP_HOPS: u64 = 2;
const MAX_RADIUS: usize = 128;
const MIN_POWER: f64 = 4_398_046_511_104.0; // −60 dBFS.

fn hop(rate: u32) -> u64 {
    u64::from(rate / 250).max(1)
}

pub(super) fn context(rate: u32) -> u64 {
    // The last interpolant can lie one hop beyond the emitted sample. Each
    // comparison window extends another hop, plus sidechain warmup on its left.
    hop(rate) * (BACKGROUND_HOPS + WARMUP_HOPS + 2)
}

pub(super) fn apply(
    input: Pcm<'_>,
    first: u64,
    output: &mut [i32],
    edit: &SpectralRepair,
    frequency_hz: u16,
    sensitivity: u8,
) {
    if input.channels == 0
        || input.samples.len() < input.channels
        || frequency_hz == 0
        || u32::from(frequency_hz) * 2 >= input.rate
        || edit.amount_db == 0
    {
        return;
    }

    let start = first.max(edit.start_frame);
    let end = (first + (output.len() / input.channels) as u64).min(edit.end_frame);
    if start >= end {
        return;
    }

    let step = hop(input.rate);
    let taper = step.min((edit.end_frame - edit.start_frame).div_ceil(2));
    let detector = Detector {
        input,
        high_pass: Biquad::high_pass(f64::from(input.rate), frequency_hz),
        step,
        ratio_threshold: 0.26 - 0.19 * f64::from(sensitivity.min(100)) / 100.0,
        amount: -f64::from(edit.amount_db) / 20.0,
    };
    let mut split = None;

    for channel in (0..input.channels).filter(|&channel| selected(edit, channel)) {
        let mut anchor = start / step * step;
        let mut before = detector.reduction(anchor, channel);
        let mut after = detector.reduction(anchor + step, channel);
        for frame in start..end {
            if frame == anchor + step {
                anchor += step;
                before = after;
                after = detector.reduction(anchor + step, channel);
            }
            if before == 0.0 && after == 0.0 {
                continue;
            }

            let fraction = (frame - anchor) as f64 / step as f64;
            let depth = before + (after - before) * smoothstep(fraction);
            let from_edge = (frame - edit.start_frame).min(edit.end_frame - 1 - frame);
            let edge_gain = smoothstep(from_edge.min(taper) as f64 / taper as f64);
            let high_band = split
                .get_or_insert_with(|| SplitBand::new(input.rate, frequency_hz))
                .high(input, frame, channel);
            let sample = &mut output[(frame - first) as usize * input.channels + channel];
            *sample = (f64::from(*sample) - depth * edge_gain * high_band).round() as i32;
        }
    }
}

fn smoothstep(value: f64) -> f64 {
    value * value * (3.0 - 2.0 * value)
}

struct Detector<'a> {
    input: Pcm<'a>,
    high_pass: Biquad,
    step: u64,
    ratio_threshold: f64,
    amount: f64,
}

impl Detector<'_> {
    fn reduction(&self, anchor: u64, channel: usize) -> f64 {
        let (high, full) = self.powers(anchor, channel);
        if high < MIN_POWER || high < self.ratio_threshold * full {
            return 0.0;
        }

        let distance = self.step * BACKGROUND_HOPS;
        let left = anchor
            .checked_sub(distance)
            .map_or(0.0, |center| self.powers(center, channel).0);
        let right = self.powers(anchor + distance, channel).0;
        let background = left.max(right).max(MIN_POWER);

        // Require a rise above the nearby high-frequency bed as well as excess
        // energy relative to the voice. Sustained bright sounds otherwise
        // trigger even when the voice carries no isolated sibilance.
        let transient = ((high / background - 2.0) / 4.0).clamp(0.0, 1.0);
        let dominance =
            ((high / full.max(MIN_POWER) - self.ratio_threshold) / 0.30).clamp(0.0, 1.0);
        1.0 - 10.0_f64.powf(self.amount * transient * dominance)
    }

    fn powers(&self, anchor: u64, channel: usize) -> (f64, f64) {
        let channels = self.input.channels;
        let source_frames = (self.input.samples.len() / channels) as u64;
        let relative = |frame: u64| frame.saturating_sub(self.input.first).min(source_frames);
        let start = relative(anchor.saturating_sub(self.step));
        let end = relative(anchor + self.step);
        if start >= end {
            return (0.0, 0.0);
        }
        let warmup = relative(anchor.saturating_sub(self.step * (WARMUP_HOPS + 1)));
        let samples = &self.input.samples[warmup as usize * channels..end as usize * channels];
        let mut first_filter = self.high_pass.clone();
        let mut second_filter = self.high_pass.clone();
        let mut high = 0.0;
        let mut full = 0.0;
        // Warm each detector window from the same source positions, so block
        // starts, loop iterations and independent seeks agree sample for sample.
        for (index, frame) in samples.chunks_exact(channels).enumerate() {
            let dry = f64::from(frame[channel]);
            let band = second_filter.filter(first_filter.filter(dry));
            if index >= (start - warmup) as usize {
                high += band * band;
                full += dry * dry;
            }
        }
        let count = (end - start) as f64;
        (high / count, full / count)
    }
}

struct SplitBand {
    taps: [f64; MAX_RADIUS + 1],
    radius: usize,
}

impl SplitBand {
    fn new(rate: u32, frequency_hz: u16) -> Self {
        let radius = (rate.div_ceil(1500) as usize).clamp(12, MAX_RADIUS);
        let angle = TAU * f64::from(frequency_hz) / f64::from(rate);
        let mut taps = [0.0; MAX_RADIUS + 1];
        taps[0] = angle / PI;
        for (distance, tap) in taps[..=radius].iter_mut().enumerate().skip(1) {
            let distance = distance as f64;
            let phase = PI * distance / radius as f64;
            let blackman = 0.42 + 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
            *tap = blackman * (angle * distance).sin() / (PI * distance);
        }
        let sum = taps[0] + 2.0 * taps[1..=radius].iter().sum::<f64>();
        for tap in &mut taps[..=radius] {
            *tap /= sum;
        }
        Self { taps, radius }
    }

    fn high(&self, input: Pcm<'_>, frame: u64, channel: usize) -> f64 {
        let channels = input.channels;
        let last = input.samples.len() / channels - 1;
        let center = (frame.saturating_sub(input.first) as usize).min(last);
        let read = |index: usize| f64::from(input.samples[index * channels + channel]);
        let dry = read(center);
        let mut low = self.taps[0] * dry;
        // Complement of a symmetric low-pass. Subtract only the high-band
        // contribution and leave the phase and timeline of the body intact.
        if center >= self.radius && center + self.radius <= last {
            for (distance, tap) in self.taps[..=self.radius].iter().enumerate().skip(1) {
                low += tap * (read(center - distance) + read(center + distance));
            }
        } else {
            for (distance, tap) in self.taps[..=self.radius].iter().enumerate().skip(1) {
                low += tap
                    * (read(center.saturating_sub(distance)) + read((center + distance).min(last)));
            }
        }
        dry - low
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepairChannel;
    use std::ops::Range;

    const RATE: u32 = 48_000;
    const BODY: f64 = 520.0;

    fn tone(frame: usize, frequency: f64) -> f64 {
        (TAU * frequency * frame as f64 / f64::from(RATE)).sin()
    }

    fn fixture(first: usize, end: usize) -> Vec<i32> {
        let mut random = 84_u32;
        (0..RATE as usize)
            .flat_map(|index| {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let breath = f64::from(random as i32) / f64::from(i32::MAX);
                let voice = tone(index, BODY) * 120_000_000.0;
                let edge = index
                    .saturating_sub(first)
                    .min(end.saturating_sub(index))
                    .min(100);
                let s = (tone(index, 8100.0) * 0.7 + breath * 0.3) * (edge as f64 / 100.0);
                let sample = (voice + s * 700_000_000.0) as i32;
                [sample, sample]
            })
            .collect()
    }

    fn selection(start: u64, end: u64) -> SpectralRepair {
        SpectralRepair {
            start_frame: start,
            end_frame: end,
            amount_db: 15,
            channel: Some(RepairChannel::Left),
            ..SpectralRepair::default()
        }
    }

    fn processing(input: &[i32], edit: &SpectralRepair, cutoff: u16, sensitivity: u8) -> Vec<i32> {
        let mut out = input.to_vec();
        apply(
            Pcm {
                samples: input,
                first: 0,
                channels: 2,
                rate: RATE,
            },
            0,
            &mut out,
            edit,
            cutoff,
            sensitivity,
        );
        out
    }

    fn projected_amplitude(samples: &[i32], range: Range<usize>, frequency: f64) -> f64 {
        range
            .map(|i| f64::from(samples[i * 2]) * tone(i, frequency))
            .sum::<f64>()
            .abs()
    }

    #[test]
    fn reduces_sibilant_burst_without_changing_voice_body_or_other_channel() {
        let input = fixture(15_000, 18_500);
        let edit = selection(13_000, 20_000);
        let out = processing(&input, &edit, 6500, 70);
        let raw_s = projected_amplitude(&input, 15_600..18_000, 8100.0);
        let wet_s = projected_amplitude(&out, 15_600..18_000, 8100.0);
        let raw_body = projected_amplitude(&input, 15_600..18_000, BODY);
        let wet_body = projected_amplitude(&out, 15_600..18_000, BODY);
        assert!(wet_s / raw_s < 0.25, "sibilance ratio {}", wet_s / raw_s);
        assert!(
            (wet_body / raw_body - 1.0).abs() < 0.003,
            "voice-body ratio {}",
            wet_body / raw_body
        );
        assert_eq!(&out[..26_000], &input[..26_000]);
        assert_eq!(&out[40_000..], &input[40_000..]);
        assert_eq!(
            out[1..].iter().step_by(2).collect::<Vec<_>>(),
            input[1..].iter().step_by(2).collect::<Vec<_>>()
        );
    }

    #[test]
    fn keeps_sustained_brightness_and_lower_frequencies_intact() {
        let input: Vec<i32> = (0..RATE as usize)
            .flat_map(|frame| {
                let sample = ((tone(frame, BODY) + tone(frame, 8100.0)) * 130_000_000.0) as i32;
                [sample, sample]
            })
            .collect();
        assert_eq!(
            processing(&input, &selection(0, u64::from(RATE)), 6500, 100),
            input
        );
        let only_body = fixture(0, 0);
        assert_eq!(
            processing(&only_body, &selection(0, u64::from(RATE)), 3000, 100),
            only_body
        );
    }

    #[test]
    fn respects_the_crossover_control() {
        let input = fixture(15_000, 18_500);
        let edit = selection(13_000, 20_000);
        let low_crossover = processing(&input, &edit, 6500, 70);
        let high_crossover = processing(&input, &edit, 12_000, 70);
        assert!(
            projected_amplitude(&high_crossover, 15_600..18_000, 8100.0)
                > 3.0 * projected_amplitude(&low_crossover, 15_600..18_000, 8100.0)
        );
    }

    #[test]
    fn seek_and_chunk_sizes_match_full_range() {
        let input = fixture(15_000, 18_500);
        let edit = selection(13_000, 20_000);
        let out = processing(&input, &edit, 6500, 70);
        let guard = context(RATE);
        for length in [1, 97, 1024, 4096] {
            for first in [13_103_u64, 15_019, 18_401] {
                let end = first + length;
                let source_first = first - guard;
                let source_end = end + guard;
                let mut seek = input[first as usize * 2..end as usize * 2].to_vec();
                let source = Pcm {
                    samples: &input[source_first as usize * 2..source_end as usize * 2],
                    first: source_first,
                    channels: 2,
                    rate: RATE,
                };
                apply(source, first, &mut seek, &edit, 6500, 70);
                assert_eq!(seek, out[first as usize * 2..end as usize * 2]);
            }
        }
    }
}
