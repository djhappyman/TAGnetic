//! Source-aligned fade to or from silence over one or both selection edges.

use super::{selected, FadeDirection, Pcm, SpectralRepair};
use std::{f64::consts::FRAC_PI_2, ops::Range};

pub(super) fn apply(
    input: Pcm<'_>,
    first: u64,
    output: &mut [i32],
    edit: &SpectralRepair,
    fade_ms: u16,
    direction: FadeDirection,
) {
    let fade = u64::from(fade_ms) * u64::from(input.rate) / 1000;
    let edges = if direction == FadeDirection::Both {
        2
    } else {
        1
    };
    if input.channels == 0
        || fade < 2
        || fade * edges > edit.end_frame.saturating_sub(edit.start_frame)
    {
        return;
    }

    let block = first..first.saturating_add((output.len() / input.channels) as u64);
    if matches!(direction, FadeDirection::In | FadeDirection::Both) {
        apply_edge(
            output,
            input.channels,
            edit,
            &block,
            edit.start_frame..edit.start_frame + fade,
            false,
        );
    }
    if matches!(direction, FadeDirection::Out | FadeDirection::Both) {
        apply_edge(
            output,
            input.channels,
            edit,
            &block,
            edit.end_frame - fade..edit.end_frame,
            true,
        );
    }
}

fn apply_edge(
    output: &mut [i32],
    channels: usize,
    edit: &SpectralRepair,
    block: &Range<u64>,
    edge: Range<u64>,
    reversed: bool,
) {
    let first = block.start.max(edge.start);
    let last = block.end.min(edge.end);
    if first >= last {
        return;
    }
    let steps = edge.end - edge.start - 1;
    let angle_per_frame = FRAC_PI_2 / steps as f64;
    let start_sample = (first - block.start) as usize * channels;
    let end_sample = (last - block.start) as usize * channels;
    for (frame, samples) in
        (first..last).zip(output[start_sample..end_sample].chunks_exact_mut(channels))
    {
        let step = if reversed {
            edge.end - 1 - frame
        } else {
            frame - edge.start
        };
        if step == steps {
            continue;
        }
        // Half of a Hann window, from its zero to its peak. Calculate from
        // the absolute frame so seeking produces the same gain as export.
        let sine = (step as f64 * angle_per_frame).sin();
        let gain = sine * sine;
        for (channel, sample) in samples.iter_mut().enumerate() {
            if selected(edit, channel) {
                *sample = (f64::from(*sample) * gain).round() as i32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepairChannel;

    fn input<'a>(samples: &'a [i32], channels: usize, rate: u32) -> Pcm<'a> {
        Pcm {
            samples,
            first: 0,
            channels,
            rate,
        }
    }

    #[test]
    fn both_fades_are_exact_at_edges_and_keep_intervening_audio() {
        let source = [5000; 15];
        let mut output = [2000; 15];
        let edit = SpectralRepair {
            start_frame: 2,
            end_frame: 13,
            ..Default::default()
        };
        apply(
            input(&source, 1, 1000),
            0,
            &mut output,
            &edit,
            5,
            FadeDirection::Both,
        );
        assert_eq!(
            output,
            [2000, 2000, 0, 293, 1000, 1707, 2000, 2000, 2000, 1707, 1000, 293, 0, 2000, 2000]
        );
    }

    #[test]
    fn start_and_end_modes_preserve_the_other_edge_on_a_short_range() {
        let source = [i32::MIN; 5];
        let edit = SpectralRepair {
            start_frame: 1,
            end_frame: 4,
            ..Default::default()
        };
        let mut start = source;
        let mut end = source;
        let input = input(&source, 1, 1000);
        apply(input, 0, &mut start, &edit, 2, FadeDirection::In);
        apply(input, 0, &mut end, &edit, 2, FadeDirection::Out);
        assert_eq!(start, [i32::MIN, 0, i32::MIN, i32::MIN, i32::MIN]);
        assert_eq!(end, [i32::MIN, i32::MIN, i32::MIN, 0, i32::MIN]);
    }

    #[test]
    fn seek_matches_full_stereo_render_and_keeps_the_unselected_channel() {
        let source = [i32::MAX, i32::MIN].repeat(1400);
        let input = input(&source, 2, 48_000);
        let edit = SpectralRepair {
            start_frame: 93,
            end_frame: 1191,
            channel: Some(RepairChannel::Right),
            ..Default::default()
        };
        let mut full = source.clone();
        apply(input, 0, &mut full, &edit, 10, FadeDirection::Both);
        for pair in full.as_chunks::<2>().0 {
            assert_eq!(pair[0], i32::MAX);
            assert!(pair[1] <= 0);
        }

        let first = 128;
        let mut sought = source[first * 2..].to_vec();
        for (block, samples) in sought.chunks_mut(97 * 2).enumerate() {
            apply(
                input,
                (first + block * 97) as u64,
                samples,
                &edit,
                10,
                FadeDirection::Both,
            );
        }
        assert_eq!(sought, full[first * 2..]);
        assert_eq!(full[..93 * 2], source[..93 * 2]);
        assert_eq!(full[1191 * 2..], source[1191 * 2..]);
    }

    #[test]
    fn a_fade_that_would_overlap_its_opposite_edge_leaves_audio_intact() {
        let source = [2000; 11];
        let mut output = source;
        let edit = SpectralRepair {
            start_frame: 2,
            end_frame: 9,
            ..Default::default()
        };
        apply(
            input(&source, 1, 1000),
            0,
            &mut output,
            &edit,
            4,
            FadeDirection::Both,
        );
        assert_eq!(output, source);
    }
}
