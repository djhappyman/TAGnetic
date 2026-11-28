//! Bounded, zero-phase low-frequency reduction for a time and channel selection.

use super::{selected, Pcm, SpectralRepair};

const MIN_CUTOFF_HZ: u16 = 15;
const MAX_RATE: u32 = 768_000;

fn box_width(rate: u32, cutoff_hz: u16) -> usize {
    // Four symmetric box passes give a sinc⁴ low-pass component. The 0.42
    // factor puts its complementary high-pass response near −3 dB at cutoff.
    let half_width =
        21 * u64::from(rate.min(MAX_RATE)) / (100 * u64::from(cutoff_hz.max(MIN_CUTOFF_HZ)));
    2 * half_width as usize + 1
}

pub(super) fn context(rate: u32) -> u64 {
    2 * (box_width(rate, MIN_CUTOFF_HZ) - 1) as u64
}

fn smooth(input: &[i32], output: &mut Vec<i32>, width: usize) {
    let mut sum: i64 = input[..width].iter().map(|value| i64::from(*value)).sum();
    let scale = width as i64;
    let midpoint = scale / 2;
    output.clear();
    output.push(((sum + midpoint * sum.signum()) / scale) as i32);
    for (&leaving, &entering) in input.iter().zip(&input[width..]) {
        sum += i64::from(entering) - i64::from(leaving);
        output.push(((sum + midpoint * sum.signum()) / scale) as i32);
    }
}

pub(super) fn apply(
    input: Pcm<'_>,
    first: u64,
    output: &mut [i32],
    edit: &SpectralRepair,
    cutoff_hz: u16,
) {
    if input.channels == 0 || input.samples.len() < input.channels || input.rate == 0 {
        return;
    }
    let start = first.max(edit.start_frame);
    let end = (first + (output.len() / input.channels) as u64).min(edit.end_frame);
    if start >= end {
        return;
    }

    let width = box_width(input.rate, cutoff_hz);
    let radius = 2 * (width - 1);
    let count = (end - start) as usize + 2 * radius;
    let source_frames = input.samples.len() / input.channels;
    let source_offset = start as i64 - input.first as i64 - radius as i64;
    let fade_frames = (u64::from(input.rate) * 8 / 1000)
        .clamp(1, ((edit.end_frame - edit.start_frame) / 2).max(1));
    let depth = 1.0 - 10_f64.powf(-f64::from(edit.amount_db) / 20.0);
    let mut input_window = Vec::with_capacity(count);
    let mut filtered = Vec::with_capacity(count - width + 1);

    for channel in (0..input.channels).filter(|&channel| selected(edit, channel)) {
        input_window.clear();
        for offset in 0..count {
            // Hold the first or last source sample when a window touches EOF.
            let frame = (source_offset + offset as i64).clamp(0, source_frames as i64 - 1) as usize;
            input_window.push(input.samples[frame * input.channels + channel]);
        }
        smooth(&input_window, &mut filtered, width);
        smooth(&filtered, &mut input_window, width);
        smooth(&input_window, &mut filtered, width);
        smooth(&filtered, &mut input_window, width);

        for (frame, low) in (start..end).zip(input_window.iter().copied()) {
            let from_edge = (frame - edit.start_frame).min(edit.end_frame - 1 - frame);
            let taper = from_edge.min(fade_frames) as f64 / fade_frames as f64;
            let mix = taper * taper * (3.0 - 2.0 * taper) * depth;
            let sample = &mut output[(frame - first) as usize * input.channels + channel];
            *sample = (f64::from(*sample) - mix * f64::from(low)).round() as i32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepairChannel;
    use std::f64::consts::TAU;

    const RATE: u32 = 48_000;
    const FRAMES: usize = RATE as usize;

    fn sine(frame: usize, hz: f64) -> f64 {
        (TAU * hz * frame as f64 / f64::from(RATE)).sin()
    }

    fn recording(channels: usize) -> Vec<i32> {
        (0..FRAMES)
            .flat_map(|frame| {
                let mixed =
                    (80_000_000.0 * sine(frame, 10.0) + 100_000_000.0 * sine(frame, 440.0)) as i32;
                std::iter::repeat_n(mixed, channels)
            })
            .collect()
    }

    fn level(pcm: &[i32], channels: usize, hz: f64) -> f64 {
        (FRAMES / 4..3 * FRAMES / 4)
            .map(|frame| f64::from(pcm[frame * channels]) * sine(frame, hz))
            .sum::<f64>()
            .abs()
    }

    fn selected_range() -> SpectralRepair {
        SpectralRepair {
            start_frame: 6000,
            end_frame: 42_000,
            amount_db: 24,
            ..SpectralRepair::default()
        }
    }

    #[test]
    fn reduces_sub_bass_without_phase_shifting_program_audio() {
        let source = recording(1);
        let mut repaired = source.clone();
        apply(
            Pcm {
                samples: &source,
                first: 0,
                channels: 1,
                rate: RATE,
            },
            0,
            &mut repaired,
            &selected_range(),
            60,
        );
        let attenuation = |hz| 20.0 * (level(&repaired, 1, hz) / level(&source, 1, hz)).log10();
        assert!(attenuation(10.0) < -20.0);
        assert!(attenuation(440.0).abs() < 0.02);
    }

    #[test]
    fn changes_only_selected_channel_and_fades_to_exact_endpoints() {
        let source = recording(2);
        let mut repaired = source.clone();
        let edit = SpectralRepair {
            channel: Some(RepairChannel::Left),
            ..selected_range()
        };
        apply(
            Pcm {
                samples: &source,
                first: 0,
                channels: 2,
                rate: RATE,
            },
            0,
            &mut repaired,
            &edit,
            35,
        );
        let (wet_frames, wet_remainder) = repaired.as_chunks::<2>();
        let (dry_frames, dry_remainder) = source.as_chunks::<2>();
        assert!(wet_remainder.is_empty() && dry_remainder.is_empty());
        for (frame, (wet, dry)) in wet_frames.iter().zip(dry_frames).enumerate() {
            assert_eq!(wet[1], dry[1], "right channel at frame {frame}");
            if frame as u64 <= edit.start_frame || frame as u64 >= edit.end_frame - 1 {
                assert_eq!(wet[0], dry[0], "left channel at frame {frame}");
            }
        }
        assert_ne!(repaired, source);
    }

    #[test]
    fn block_size_and_seek_position_do_not_change_the_result() {
        let source = recording(1);
        let mut reference = source.clone();
        let edit = selected_range();
        apply(
            Pcm {
                samples: &source,
                first: 0,
                channels: 1,
                rate: RATE,
            },
            0,
            &mut reference,
            &edit,
            MIN_CUTOFF_HZ,
        );

        let seek = 12_821;
        let mut repaired = source[seek..].to_vec();
        for (index, block) in repaired.chunks_mut(997).enumerate() {
            let position = seek + index * 997;
            let guard = context(RATE) as usize;
            let before = position.saturating_sub(guard);
            let after = (position + block.len() + guard).min(source.len());
            apply(
                Pcm {
                    samples: &source[before..after],
                    first: before as u64,
                    channels: 1,
                    rate: RATE,
                },
                position as u64,
                block,
                &edit,
                MIN_CUTOFF_HZ,
            );
        }
        assert_eq!(repaired, reference[seek..]);
    }

    #[test]
    fn holds_source_edges_and_caps_the_reduction_on_constant_signal() {
        let source = [1_000_000; 257];
        let mut output = source;
        apply(
            Pcm {
                samples: &source,
                first: 0,
                channels: 1,
                rate: 8000,
            },
            0,
            &mut output,
            &SpectralRepair {
                start_frame: 0,
                end_frame: 257,
                amount_db: 12,
                ..SpectralRepair::default()
            },
            15,
        );
        assert!(output[64..193].iter().all(|value| *value == 251_189));
        assert_eq!(output[0], source[0]);
        assert_eq!(output[256], source[256]);
    }
}
