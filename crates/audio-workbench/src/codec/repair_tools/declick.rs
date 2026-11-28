//! Conservative repair of short, isolated PCM impulses.

use super::{selected, Pcm, SpectralRepair};
use crate::codec::restoration::interpolated_sample;

fn pulse_width(rate: u32) -> u64 {
    (u64::from(rate) * 3 / 10_000).clamp(1, 64)
}

fn reference_width(rate: u32) -> u64 {
    (u64::from(rate) * 35 / 100_000).clamp(8, 64)
}

pub(super) fn context(rate: u32) -> u64 {
    pulse_width(rate) + reference_width(rate)
}

pub(super) fn apply(
    input: Pcm<'_>,
    first: u64,
    output: &mut [i32],
    edit: &SpectralRepair,
    sensitivity: u8,
) {
    if input.channels == 0 {
        return;
    }
    let max_width = pulse_width(input.rate);
    let reference = reference_width(input.rate);
    let sensitivity = i64::from(sensitivity.min(100));
    // Map sensitivity to a 3%–0.5% full-scale floor and a 14x–6x slope ratio.
    let minimum = i64::from(i32::MAX) * (600 - sensitivity * 5) / 20_000;
    let slope_ratio = 14 - sensitivity * 8 / 100;
    let last = first.saturating_add((output.len() / input.channels) as u64);
    let scan_end = last.min(edit.end_frame);
    let scan_start = first
        .saturating_sub(max_width - 1)
        .max(edit.start_frame)
        .max(input.first.saturating_add(reference + 1));

    for channel in (0..input.channels).filter(|&channel| selected(edit, channel)) {
        let pcm = |frame| input.sample(frame, channel);
        for start in scan_start..scan_end {
            let Some((end, anchors)) = isolate_pulse(
                &pcm,
                start,
                start.saturating_add(max_width).min(edit.end_frame),
                reference,
                minimum,
                slope_ratio,
            ) else {
                continue;
            };
            for frame in start.max(first)..end.min(last) {
                output[(frame - first) as usize * input.channels + channel] =
                    interpolated_sample(anchors, (frame - start) as usize, (end - start) as usize);
            }
        }
    }
}

fn slope(current: i32, previous: i32) -> i64 {
    i64::from(current) - i64::from(previous)
}

fn quiet_reference(
    pcm: &impl Fn(u64) -> Option<i32>,
    first: u64,
    width: u64,
    ceiling: i64,
) -> Option<()> {
    let mut previous = pcm(first)?;
    for offset in 1..=width {
        let sample = pcm(first.checked_add(offset)?)?;
        if slope(sample, previous).abs() >= ceiling {
            return None;
        }
        previous = sample;
    }
    Some(())
}

fn isolate_pulse(
    pcm: &impl Fn(u64) -> Option<i32>,
    start: u64,
    latest_end: u64,
    reference: u64,
    minimum: i64,
    slope_ratio: i64,
) -> Option<(u64, [i32; 4])> {
    let left = pcm(start - 1)?;
    let edge = slope(pcm(start)?, left);
    if edge.abs() < minimum {
        return None;
    }
    let before = pcm(start - 2)?;
    let ceiling = edge.abs() / slope_ratio;
    if slope(left, before).abs() >= ceiling {
        return None;
    }

    for end in start + 1..=latest_end {
        let right = pcm(end)?;
        let exit = slope(right, pcm(end - 1)?);
        if exit.signum() == edge.signum() || exit.abs() < minimum.max(edge.abs() / 3) {
            continue;
        }

        // Require the clean sides of the pulse to meet at the same local
        // baseline. Large swings and persistent level steps are left alone.
        let after = pcm(end.checked_add(1)?)?;
        let incoming = slope(after, right);
        if incoming.abs() >= ceiling {
            continue;
        }
        let outgoing = slope(left, before);
        let span = (end - start + 1) as i64;
        let predicted_drift = (outgoing + incoming) * span / 2;
        let peak = edge.abs().min(exit.abs());
        if (slope(right, left) - predicted_drift).abs() > peak / 4 {
            continue;
        }

        // The same criterion on both unmodified flanks keeps periodic notes,
        // noisy attacks and adjacent impulses out of the interpolation.
        let ceiling = peak / slope_ratio;
        quiet_reference(pcm, start - 1 - reference, reference, ceiling)?;
        quiet_reference(pcm, end, reference, ceiling)?;
        return Some((end, [before, left, right, after]));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::RepairChannel;
    use std::f64::consts::TAU;

    const RATE: u32 = 48_000;

    fn bass(frame: usize) -> i32 {
        ((TAU * frame as f64 * 170.0 / f64::from(RATE)).sin() * 210_000_000.0) as i32
    }

    fn stereo(source: &[i32]) -> Pcm<'_> {
        Pcm {
            samples: source,
            first: 0,
            rate: RATE,
            channels: 2,
        }
    }

    #[test]
    fn restores_isolated_pulses_only_in_the_selected_time_and_channel() {
        let clean: Vec<_> = (0..2400)
            .flat_map(|frame| [bass(frame), bass(frame)])
            .collect();
        let mut input = clean.clone();
        for frame in 920..929 {
            input[frame * 2] += 640_000_000;
            input[frame * 2 + 1] -= 640_000_000;
        }
        input[440 * 2] -= 720_000_000;
        input[1400 * 2] += 720_000_000;
        let mut output = input.clone();
        let selection = SpectralRepair {
            start_frame: 600,
            end_frame: 1400,
            channel: Some(RepairChannel::Left),
            ..Default::default()
        };
        apply(stereo(&input), 0, &mut output, &selection, 60);

        for (index, &sample) in output.iter().enumerate() {
            if index % 2 == 0 && (920..929).contains(&(index / 2)) {
                assert!((sample - clean[index]).abs() < 180_000);
            } else {
                assert_eq!(sample, input[index], "sample {index} outside the pulse");
            }
        }
    }

    #[test]
    fn chunk_boundaries_do_not_change_detection_or_reconstruction() {
        let mut input: Vec<_> = (0..1800)
            .flat_map(|frame| [bass(frame), bass(frame)])
            .collect();
        for frame in 332..341 {
            input[frame * 2 + 1] -= 940_000_000;
        }
        input[1000 * 2] += 720_000_000;
        // This pulse straddles the edit start and must be left alone.
        for frame in 140..154 {
            input[frame * 2] += 900_000_000;
        }
        let selection = SpectralRepair {
            start_frame: 150,
            end_frame: 1800,
            ..Default::default()
        };
        let mut expected = input.clone();
        apply(stereo(&input), 0, &mut expected, &selection, 70);
        assert_ne!(expected, input);
        assert_eq!(&expected[140 * 2..154 * 2], &input[140 * 2..154 * 2]);
        for chunk_size in [1, 2, 7, 101, 337, 512] {
            let mut actual = input.clone();
            let width = context(RATE) as usize;
            for (chunk, output) in actual.chunks_mut(chunk_size * 2).enumerate() {
                let first = chunk * chunk_size;
                let start = first.saturating_sub(width);
                let end = (first + output.len() / 2 + width).min(input.len() / 2);
                let source = Pcm {
                    samples: &input[start * 2..end * 2],
                    first: start as u64,
                    ..stereo(&input)
                };
                apply(source, first as u64, output, &selection, 70);
            }
            assert_eq!(actual, expected, "chunk size {chunk_size}");
        }
    }

    #[test]
    fn preserves_percussion_and_periodic_sharp_edges_at_high_sensitivity() {
        let mut random = 1627_u32;
        let input: Vec<_> = (0..9600)
            .flat_map(|frame| {
                let t = frame as f64 / f64::from(RATE);
                let kick = (TAU * (55.0 * t + 2.0 * (1.0 - (-t * 80.0).exp()))).sin();
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = f64::from(random as i32) / f64::from(i32::MAX);
                let hit = (kick * (-t * 20.0).exp() + noise * 0.5 * (-t * 65.0).exp()) * 1e9;
                let square = if frame % 24 < 12 {
                    600_000_000
                } else {
                    -600_000_000
                };
                [hit as i32, square]
            })
            .collect();
        let mut output = input.clone();
        let selection = SpectralRepair {
            end_frame: 9600,
            ..Default::default()
        };
        apply(stereo(&input), 0, &mut output, &selection, 100);
        assert_eq!(output, input);
    }

    #[test]
    fn sensitivity_changes_detection_threshold_without_changing_full_scale_math() {
        let mut input = vec![0; 1200];
        input[200] = i32::MIN;
        input[600] = 22_000_000;
        let mut low = input.clone();
        let mut high = input.clone();
        let selection = SpectralRepair {
            end_frame: 600,
            ..Default::default()
        };
        apply(stereo(&input), 0, &mut low, &selection, 0);
        apply(stereo(&input), 0, &mut high, &selection, 100);
        assert_eq!(low[200], 0);
        assert_eq!(low[600], input[600]);
        assert!(high.iter().all(|&sample| sample == 0));
    }

    #[test]
    fn keeps_the_existing_mix_outside_the_detected_click_in_the_right_lane() {
        let mut input = vec![0; 1200];
        input[200] = i32::MAX;
        input[201] = i32::MIN;
        let mut output = vec![321; input.len()];
        let selection = SpectralRepair {
            end_frame: 600,
            channel: Some(RepairChannel::Right),
            ..Default::default()
        };
        apply(stereo(&input), 0, &mut output, &selection, 50);
        assert_eq!(output[201], 0);
        output[201] = 321;
        assert!(output.iter().all(|&sample| sample == 321));
    }
}
