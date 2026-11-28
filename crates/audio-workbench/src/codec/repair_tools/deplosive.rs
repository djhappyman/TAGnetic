//! Bounded transient reduction for close-mic pops in speech.

use super::{selected, Pcm, SpectralRepair};

const ANALYSIS_HZ: u16 = 75;
const FLANK_HOPS: i64 = 12;
const PCM_SCALE: f64 = 2_147_483_648.0;

fn analysis_hop(rate: u32) -> u64 {
    (u64::from(rate) * 8 / 1000).max(1)
}

fn filter_width(rate: u32, frequency: u16) -> i64 {
    // Two equal box filters have an approximately -3 dB point at 0.319 / width
    // cycles per sample. Their centered convolution is a triangular FIR.
    (u64::from(rate) * 319 / (1000 * u64::from(frequency))).max(1) as i64
}

pub(super) fn context(rate: u32) -> u64 {
    // The next gain anchor can need a full hop past the requested output.
    (FLANK_HOPS as u64 + 1) * analysis_hop(rate) + filter_width(rate, ANALYSIS_HZ) as u64
}

pub(super) fn apply(
    input: Pcm<'_>,
    first: u64,
    output: &mut [i32],
    edit: &SpectralRepair,
    cutoff_hz: u16,
    sensitivity: u8,
) {
    if input.rate == 0 || input.channels == 0 || input.samples.len() < input.channels {
        return;
    }
    let start = first.max(edit.start_frame);
    let end = (first + (output.len() / input.channels) as u64).min(edit.end_frame);
    if start >= end || edit.amount_db == 0 {
        return;
    }
    let hop = analysis_hop(input.rate);
    let first_anchor = (start / hop) as i64;
    let last_anchor = ((end - 1) / hop + 1) as i64;
    let fade = (u64::from(input.rate) / 200)
        .max(1)
        .min((edit.end_frame - edit.start_frame).div_ceil(2));
    let reduction = 1.0 - 10f64.powf(-f64::from(edit.amount_db) / 20.0);
    let sensitivity = f64::from(sensitivity.min(100)) / 100.0;
    let width = filter_width(input.rate, cutoff_hz.clamp(50, 250));
    let mut energies = Vec::with_capacity((last_anchor - first_anchor + 2 * FLANK_HOPS) as usize);
    let mut envelope = Vec::with_capacity((last_anchor - first_anchor + 1) as usize);

    for channel in (0..input.channels).filter(|&channel| selected(edit, channel)) {
        let lane = Lane { input, channel };
        let mut detector = Triangle::new(
            lane,
            (first_anchor - FLANK_HOPS) * hop as i64,
            filter_width(input.rate, ANALYSIS_HZ),
        );
        energies.clear();
        for _ in first_anchor - FLANK_HOPS..last_anchor + FLANK_HOPS {
            energies.push(Energy::measure(&mut detector, hop));
        }
        envelope.clear();
        for offset in 0..=last_anchor - first_anchor {
            let center = (offset + FLANK_HOPS) as usize;
            envelope.push(gain_at(&energies, center, sensitivity));
        }
        if envelope.iter().all(|&gain| gain == 0.0) {
            continue;
        }
        let mut filter = Triangle::new(lane, start as i64, width);
        for frame in start..end {
            let anchor = (frame / hop) as i64 - first_anchor;
            let gain_start = envelope[anchor as usize];
            let gain_end = envelope[anchor as usize + 1];
            let low = filter.next();
            let phase = (frame % hop) as f64 / hop as f64;
            let mix = gain_start + (gain_end - gain_start) * smoothstep(phase);
            if mix == 0.0 {
                continue;
            }
            let edge = (frame - edit.start_frame).min(edit.end_frame - 1 - frame);
            let ramp = smoothstep(edge as f64 / fade as f64);
            let index = (frame - first) as usize * input.channels + channel;
            let corrected = f64::from(output[index]) - low * reduction * mix * ramp;
            output[index] = corrected.round() as i32;
        }
    }
}

fn smoothstep(value: f64) -> f64 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct Energy {
    low: f64,
    total: f64,
}

impl Energy {
    fn measure(detector: &mut Triangle, hop: u64) -> Self {
        let mut low = 0.0;
        let mut total = 0.0;
        for _ in 0..hop {
            let sample = detector.lane.sample(detector.frame) as f64 / PCM_SCALE;
            let band = detector.next() / PCM_SCALE;
            low += band * band;
            total += sample * sample;
        }
        Self {
            low: low / hop as f64,
            total: total / hop as f64,
        }
    }
}

fn gain_at(energies: &[Energy], at: usize, sensitivity: f64) -> f64 {
    let center = &energies[at - 1..at + 1];
    let local = (center[0].low + center[1].low) * 0.5;
    let quiet = 0.000_004 - 0.000_003 * sensitivity;
    if local <= quiet {
        return 0.0;
    }
    // Use the louder flank as the reference. A rise into sustained bass or
    // speech fundamentals should not sound like a short isolated pop.
    let before = energies[at - 12..at - 4].iter().map(|e| e.low).sum::<f64>() / 8.0;
    let after = energies[at + 4..at + 12].iter().map(|e| e.low).sum::<f64>() / 8.0;
    let background = before.max(after).max(quiet);
    let contrast = smoothstep((local / background - (5.0 - 2.5 * sensitivity)) / 4.0);
    let full = ((center[0].total + center[1].total) * 0.5).max(quiet);
    let dominance = smoothstep((local / full - (0.13 - 0.08 * sensitivity)) / 0.2);
    let excess = 1.0 - (background / local).sqrt().min(1.0);
    contrast * dominance * excess
}

#[derive(Clone, Copy)]
struct Lane<'a> {
    input: Pcm<'a>,
    channel: usize,
}

impl Lane<'_> {
    fn sample(self, frame: i64) -> i64 {
        // Extend the endpoints where the physical source ends. Interior blocks
        // receive the full declared context, so clamping does not apply there.
        let last = self.input.samples.len() / self.input.channels - 1;
        let offset = frame.saturating_sub(self.input.first as i64).max(0) as usize;
        i64::from(self.input.samples[offset.min(last) * self.input.channels + self.channel])
    }
}

struct Triangle<'a> {
    lane: Lane<'a>,
    frame: i64,
    width: i64,
    sum: i64,
    left: i64,
    right: i64,
}

impl<'a> Triangle<'a> {
    fn new(lane: Lane<'a>, frame: i64, width: i64) -> Self {
        let mut sum = lane.sample(frame) * width;
        let mut left = lane.sample(frame);
        let mut right = lane.sample(frame + width);
        for i in 1..width {
            let a = lane.sample(frame - i);
            let b = lane.sample(frame + i);
            sum += (a + b) * (width - i);
            left += a;
            right += b;
        }
        Self {
            lane,
            frame,
            width,
            sum,
            left,
            right,
        }
    }

    fn next(&mut self) -> f64 {
        let sample = self.sum as f64 / (self.width * self.width) as f64;
        self.sum += self.right - self.left;
        let middle = self.lane.sample(self.frame + 1);
        self.left += middle - self.lane.sample(self.frame - self.width + 1);
        self.right += self.lane.sample(self.frame + self.width + 1) - middle;
        self.frame += 1;
        sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepairChannel;
    use std::f64::consts::TAU;

    const RATE: u32 = 48_000;
    const FRAMES: usize = 24_000;
    const POP: usize = 12_000;

    fn sine(frame: usize, frequency: f64) -> f64 {
        (TAU * frame as f64 * frequency / f64::from(RATE)).sin()
    }

    fn sample(signal: f64) -> i32 {
        (signal * PCM_SCALE).round() as i32
    }

    fn pop(frame: usize) -> f64 {
        let t = (frame as f64 - POP as f64) / f64::from(RATE);
        0.68 * (1.0 - (t / 0.017).powi(2)).max(0.0).powi(2) * sine(frame, 42.0)
    }

    fn dialogue(frame: usize) -> f64 {
        0.09 * sine(frame, 138.0) + 0.07 * sine(frame, 828.0) + 0.03 * sine(frame, 2208.0)
    }

    fn edit() -> SpectralRepair {
        SpectralRepair {
            start_frame: 2_000,
            end_frame: 22_000,
            amount_db: 24,
            ..SpectralRepair::default()
        }
    }

    fn render(
        input: &[i32],
        channels: usize,
        edit: &SpectralRepair,
        cutoff: u16,
        sensitivity: u8,
    ) -> Vec<i32> {
        let mut output = input.to_vec();
        apply(
            Pcm {
                samples: input,
                first: 0,
                channels,
                rate: RATE,
            },
            0,
            &mut output,
            edit,
            cutoff,
            sensitivity,
        );
        output
    }

    #[test]
    fn reduces_a_pop_under_foreground_and_preserves_adjacent_audio() {
        let dry: Vec<_> = (0..FRAMES).map(|i| sample(dialogue(i) + pop(i))).collect();
        let wet = render(&dry, 1, &edit(), 120, 50);
        let error = |samples: &[i32]| {
            (POP - 500..POP + 500)
                .map(|i| {
                    let diff = f64::from(samples[i]) / PCM_SCALE - dialogue(i);
                    diff * diff
                })
                .sum::<f64>()
        };
        assert!(
            error(&wet) < error(&dry) * 0.4,
            "pop residual ratio = {}",
            error(&wet) / error(&dry)
        );
        assert_eq!(wet[..POP - 4100], dry[..POP - 4100]);
        assert_eq!(wet[POP + 4100..], dry[POP + 4100..]);
        let level = |samples: &[i32]| {
            (POP - 480..POP + 480)
                .map(|i| {
                    let window = (TAU * (i + 480 - POP) as f64 / 960.0).cos();
                    f64::from(samples[i]) * sine(i, 2208.0) * (1.0 - window)
                })
                .sum::<f64>()
        };
        let level_change = level(&wet) / level(&dry) - 1.0;
        assert!(
            level_change.abs() < 0.02,
            "high-frequency change = {level_change}"
        );
    }

    #[test]
    fn rejects_steady_bass_and_a_bright_transient() {
        let dry: Vec<_> = (0..FRAMES)
            .map(|i| {
                let t = (i as f64 - POP as f64) / 768.0;
                sample(0.33 * sine(i, 43.0) + 0.5 * (-t * t).exp() * sine(i, 2208.0))
            })
            .collect();
        assert_eq!(render(&dry, 1, &edit(), 250, 100), dry);
    }

    #[test]
    fn irregular_chunks_and_seek_match_continuous_and_preserve_other_lane() {
        let dry: Vec<_> = (0..FRAMES)
            .flat_map(|i| {
                [
                    sample(dialogue(i) + pop(i)),
                    sample(dialogue(i) * 0.7 + pop(i)),
                ]
            })
            .collect();
        let edit = SpectralRepair {
            channel: Some(RepairChannel::Right),
            ..edit()
        };
        let whole = render(&dry, 2, &edit, 120, 50);
        assert!(whole
            .as_chunks::<2>()
            .0
            .iter()
            .zip(dry.as_chunks::<2>().0)
            .all(|(wet, dry)| wet[0] == dry[0]));
        assert_ne!(&whole[POP * 2..POP * 2 + 50], &dry[POP * 2..POP * 2 + 50]);

        let guard = context(RATE) as usize;
        for start in [0, 7231, POP - 3, POP + 101] {
            let mut output = dry[start * 2..].to_vec();
            for (block, chunk) in output.chunks_mut(2 * 487).enumerate() {
                let first = start + block * 487;
                let lo = first.saturating_sub(guard);
                let hi = (first + chunk.len() / 2 + guard).min(FRAMES);
                apply(
                    Pcm {
                        samples: &dry[lo * 2..hi * 2],
                        first: lo as u64,
                        channels: 2,
                        rate: RATE,
                    },
                    first as u64,
                    chunk,
                    &edit,
                    120,
                    50,
                );
            }
            assert_eq!(output, whole[start * 2..]);
        }
    }
}
