//! A source-aligned splice with complementary, smooth crossfades.

use super::{selected, Pcm, SpectralRepair};

pub(super) fn apply(
    input: Pcm<'_>,
    first: u64,
    output: &mut [i32],
    edit: &SpectralRepair,
    donor_frame: u64,
    fade_ms: u16,
) {
    let channels = input.channels;
    if channels == 0 {
        return;
    }
    let fade = u64::from(fade_ms) * u64::from(input.rate) / 1000;
    let start = first.max(edit.start_frame);
    let end = first
        .saturating_add((output.len() / channels) as u64)
        .min(edit.end_frame);
    if start >= end || fade == 0 {
        return;
    }

    // Validate the donor slice before changing either channel. A short
    // decode cannot leave behind a partial splice inside this block.
    let donor = donor_frame
        .checked_add(start - edit.start_frame)
        .and_then(|frame| frame.checked_sub(input.first))
        .and_then(|offset| usize::try_from(offset).ok())
        .and_then(|offset| offset.checked_mul(channels))
        .and_then(|offset| input.samples.get(offset..))
        .and_then(|tail| tail.get(..(end - start) as usize * channels));
    let Some(donor) = donor else {
        return;
    };
    let target_start = (start - first) as usize * channels;
    let target_end = (end - first) as usize * channels;
    let target = &mut output[target_start..target_end];
    for (index, (target, donor)) in target
        .chunks_exact_mut(channels)
        .zip(donor.chunks_exact(channels))
        .enumerate()
    {
        let frame = start + index as u64;
        let edge = (frame - edit.start_frame).min(edit.end_frame - 1 - frame);
        if edge == 0 {
            continue;
        }
        let progress = edge.min(fade) as f64 / fade as f64;
        let weight = progress * progress * (3.0 - 2.0 * progress);
        for (channel, (target, &donor)) in target.iter_mut().zip(donor).enumerate() {
            if selected(edit, channel) {
                // The gains sum to one, so matching waveforms do not rise
                // in level and a full-scale splice cannot introduce clipping.
                let current = f64::from(*target);
                *target = (current + (f64::from(donor) - current) * weight).round() as i32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepairChannel;

    const CHANNELS: usize = 2;
    const RATE: u32 = 8_000;
    const FIRST: u64 = 300;

    fn edit() -> SpectralRepair {
        SpectralRepair {
            start_frame: FIRST + 20,
            end_frame: FIRST + 84,
            channel: Some(RepairChannel::Left),
            ..SpectralRepair::default()
        }
    }

    fn frame_at(samples: &[i32], frame: u64) -> &[i32] {
        let index = (frame - FIRST) as usize * CHANNELS;
        &samples[index..index + CHANNELS]
    }

    fn pcm(samples: &[i32], first: u64) -> Pcm<'_> {
        Pcm {
            samples,
            first,
            channels: CHANNELS,
            rate: RATE,
        }
    }

    #[test]
    fn splices_exact_donor_with_symmetric_fades_and_preserves_other_samples() {
        let edit = edit();
        let donor_start = FIRST + 100;
        let mut samples: Vec<_> = [40_000, -400].repeat(180);
        for offset in 0..(edit.end_frame - edit.start_frame) as usize {
            samples[(100 + offset) * CHANNELS] = 80_000 + offset as i32 * 128;
        }
        let mut output = samples.clone();
        apply(
            pcm(&samples, FIRST),
            FIRST,
            &mut output,
            &edit,
            donor_start,
            2,
        );

        for frame in FIRST..FIRST + 180 {
            let [left, right] = frame_at(&output, frame) else {
                unreachable!();
            };
            assert_eq!(*right, frame_at(&samples, frame)[1]);
            if frame <= edit.start_frame || frame >= edit.end_frame - 1 {
                assert_eq!(*left, frame_at(&samples, frame)[0]);
                continue;
            }
            let offset = frame - edit.start_frame;
            let donor = frame_at(&samples, donor_start + offset)[0];
            let edge = offset.min(edit.end_frame - 1 - frame);
            if edge >= 16 {
                assert_eq!(*left, donor);
            } else if edge == 8 {
                assert_eq!(*left, (40_000 + donor) / 2);
            } else {
                assert!(*left > 40_000 && *left < donor);
            }
        }
    }

    #[test]
    fn leading_and_trailing_donor_render_identically_after_unaligned_seeks() {
        let mut edit = edit();
        edit.start_frame += 72;
        edit.end_frame += 72;
        edit.channel = None;
        let samples: Vec<_> = (0..270).flat_map(|n| [n * 667, -n * 223]).collect();
        for donor in [FIRST + 8, FIRST + 178] {
            let mut full = samples.clone();
            apply(pcm(&samples, FIRST), FIRST, &mut full, &edit, donor, 1);
            for first in [
                edit.start_frame - 1,
                edit.start_frame + 3,
                edit.end_frame - 10,
            ] {
                for count in [1, 3, 17] {
                    let target_index = (first - FIRST) as usize * CHANNELS;
                    let target_stop = target_index + count * CHANNELS;
                    let part = &samples[target_index..target_stop];
                    let guard = donor.abs_diff(edit.start_frame);
                    let context_start = first.saturating_sub(guard).max(FIRST);
                    let context_end = (first + count as u64 + guard).min(FIRST + 270);
                    let start_index = (context_start - FIRST) as usize * CHANNELS;
                    let stop_index = (context_end - FIRST) as usize * CHANNELS;
                    let context = pcm(&samples[start_index..stop_index], context_start);
                    let mut out = part.to_vec();
                    apply(context, first, &mut out, &edit, donor, 1);
                    assert_eq!(out, full[target_index..target_stop]);
                }
            }
        }
    }

    #[test]
    fn coherent_full_scale_audio_keeps_exact_level() {
        let mut edit = edit();
        edit.channel = None;
        let input = [i32::MAX, i32::MIN].repeat(180);
        let mut output = input.clone();
        apply(
            pcm(&input, FIRST),
            FIRST,
            &mut output,
            &edit,
            FIRST + 100,
            2,
        );
        assert_eq!(output, input);
    }

    #[test]
    fn missing_donor_leaves_the_current_mix_untouched() {
        let edit = edit();
        let input = [100, 200].repeat(104);
        let mut output = [300, 400].repeat(104);
        let previous_mix = output.clone();
        for missing in [FIRST - 10, FIRST + 100, u64::MAX] {
            apply(pcm(&input, FIRST), FIRST, &mut output, &edit, missing, 2);
            assert_eq!(output, previous_mix);
        }
    }
}
