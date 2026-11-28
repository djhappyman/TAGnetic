//! Source-aligned spectral repair processors shared by audition, probes and export.

mod declick;
mod deess;
mod dehum;
mod denoise;
mod deplosive;
mod derumble;
mod donor;
mod fade;
pub use denoise::NoiseProfile;
use std::sync::Arc;

use super::{check_cancelled, MediaError, PreviewDecoder, SeekIndex, SourceInfo, SpectralRepair};
use crate::{FrameRange, RepairChannel};
use serde::{Deserialize, Serialize};
use std::fs::File;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum RepairTool {
    DeClick {
        sensitivity: u8,
    },
    DeHum {
        frequency_hz: u16,
        harmonics: u8,
    },
    DeNoise {
        profile: Arc<NoiseProfile>,
    },
    DeRumble {
        cutoff_hz: u16,
    },
    DePlosive {
        cutoff_hz: u16,
        sensitivity: u8,
    },
    DeEss {
        frequency_hz: u16,
        sensitivity: u8,
    },
    Donor {
        donor_frame: u64,
        fade_ms: u16,
    },
    Fade {
        fade_ms: u16,
        direction: FadeDirection,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeDirection {
    In,
    Out,
    Both,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairLearnKind {
    Hum,
    Noise,
}

#[derive(Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum RepairLearning {
    Hum { frequency_hz: u16 },
    Noise { profile: NoiseProfile },
}

#[derive(Clone, Copy)]
pub(super) struct Pcm<'a> {
    pub samples: &'a [i32],
    pub first: u64,
    pub channels: usize,
    pub rate: u32,
}

impl Pcm<'_> {
    fn sample(self, frame: u64, channel: usize) -> Option<i32> {
        let offset = usize::try_from(frame.checked_sub(self.first)?).ok()?;
        self.samples
            .get(offset.checked_mul(self.channels)?.checked_add(channel)?)
            .copied()
    }
}

fn selected(edit: &SpectralRepair, channel: usize) -> bool {
    edit.channel
        .is_none_or(|target| usize::from(target == RepairChannel::Right) == channel)
}

impl RepairTool {
    pub(super) fn context(&self, rate: u32, edit_start: u64) -> u64 {
        match self {
            Self::DeClick { .. } => declick::context(rate),
            Self::DeNoise { .. } => denoise::context(rate),
            Self::DeHum { .. } => dehum::context(rate),
            Self::DeRumble { .. } => derumble::context(rate),
            Self::DePlosive { .. } => deplosive::context(rate),
            Self::DeEss { .. } => deess::context(rate),
            Self::Donor { donor_frame, .. } => donor_frame.abs_diff(edit_start).min(96_000),
            Self::Fade { .. } => 0,
        }
    }

    fn cut_band(&self, edit: &SpectralRepair) -> Option<(u32, u32)> {
        match self {
            Self::DeHum {
                frequency_hz,
                harmonics,
            } => Some((
                edit.low_hz.max(u32::from(*frequency_hz).saturating_sub(8)),
                edit.high_hz
                    .min(u32::from(*frequency_hz) * u32::from(*harmonics) + 8),
            )),
            Self::DeNoise { .. } => Some((edit.low_hz, edit.high_hz)),
            Self::DeRumble { cutoff_hz } | Self::DePlosive { cutoff_hz, .. } => {
                Some((0, u32::from(*cutoff_hz) * 2))
            }
            Self::DeEss { frequency_hz, .. } => Some((u32::from(*frequency_hz), edit.high_hz)),
            _ => None,
        }
    }

    pub(super) fn overlaps_cut(edit: &SpectralRepair, previous: &SpectralRepair) -> bool {
        if edit.bypassed
            || previous.bypassed
            || previous.start_frame >= edit.end_frame
            || edit.start_frame >= previous.end_frame
            || matches!((edit.channel, previous.channel), (Some(a), Some(b)) if a != b)
        {
            return false;
        }
        let Some((low, high)) = edit.tool.as_ref().and_then(|tool| tool.cut_band(edit)) else {
            return false;
        };
        previous
            .tool
            .as_ref()
            .and_then(|tool| tool.cut_band(previous))
            .is_some_and(|(lo, hi)| low <= hi && lo <= high)
    }

    pub(super) fn validate(
        &self,
        edit: &SpectralRepair,
        source: SourceInfo,
        limit: u64,
    ) -> Result<(), MediaError> {
        let full_band = edit.low_hz == 0 && edit.high_hz == source.sample_rate.div_ceil(2);
        let band_supported = matches!(self, Self::DeHum { .. } | Self::DeNoise { .. })
            && edit.low_hz < edit.high_hz
            && edit.high_hz <= source.sample_rate.div_ceil(2);
        if edit.interpolate || edit.mask.is_some() || !(full_band || band_supported) {
            return Err(MediaError::Range(
                "Choose a full-frequency time range for this repair",
            ));
        }
        match self {
            Self::DeClick { sensitivity } if *sensitivity <= 100 => Ok(()),
            Self::DeHum {
                frequency_hz,
                harmonics,
            } if (40..=400).contains(frequency_hz)
                && (1..=16).contains(harmonics)
                && (1..=u32::from(*harmonics)).any(|order| {
                    let hz = order * u32::from(*frequency_hz);
                    hz >= edit.low_hz && hz < edit.high_hz && hz * 2 < source.sample_rate
                }) =>
            {
                Ok(())
            }
            Self::DeNoise { profile }
                if profile.is_valid_for(source.sample_rate, usize::from(source.channels))
                    && denoise::has_bin(source.sample_rate, edit.low_hz, edit.high_hz) =>
            {
                Ok(())
            }
            Self::DeRumble { cutoff_hz }
                if (15..=160).contains(cutoff_hz)
                    && u32::from(*cutoff_hz) * 3 < source.sample_rate =>
            {
                Ok(())
            }
            Self::DePlosive {
                cutoff_hz,
                sensitivity,
            } if (50..=250).contains(cutoff_hz)
                && u32::from(*cutoff_hz) * 3 < source.sample_rate
                && *sensitivity <= 100 =>
            {
                Ok(())
            }
            Self::DeEss {
                frequency_hz,
                sensitivity,
            } if (3000..=12_000).contains(frequency_hz)
                && u32::from(*frequency_hz) * 2 < source.sample_rate
                && *sensitivity <= 100 =>
            {
                Ok(())
            }
            Self::Donor {
                donor_frame,
                fade_ms,
            } => {
                let length = edit.end_frame - edit.start_frame;
                let donor_end = donor_frame.saturating_add(length);
                let fade = u64::from(*fade_ms) * u64::from(source.sample_rate) / 1000;
                if !(1..=100).contains(fade_ms)
                    || fade == 0
                    || length <= fade * 2
                    || length > u64::from(source.sample_rate) / 4
                    || donor_end > limit
                    || donor_frame.abs_diff(edit.start_frame) > 96_000
                    || (*donor_frame < edit.end_frame && donor_end > edit.start_frame)
                {
                    return Err(MediaError::Range(
                        "Choose a nearby, non-overlapping donor for a repair up to 250 ms",
                    ));
                }
                Ok(())
            }
            Self::Fade { fade_ms, direction } => {
                let length = edit.end_frame - edit.start_frame;
                let fade = u64::from(*fade_ms) * u64::from(source.sample_rate) / 1000;
                let edges = if matches!(direction, FadeDirection::Both) {
                    2
                } else {
                    1
                };
                if !(1..=10_000).contains(fade_ms) || fade < 2 || fade * edges > length {
                    return Err(MediaError::Range(
                        "Choose a time range long enough for the fade",
                    ));
                }
                Ok(())
            }
            _ => Err(MediaError::Range(
                "Check the repair controls for this recording",
            )),
        }
    }
}

pub(super) struct Tools {
    edits: Vec<SpectralRepair>,
    denoiser: Option<denoise::Denoiser>,
    hum: Vec<Option<dehum::Processor>>,
}

impl Tools {
    pub(super) fn new(mut edits: Vec<SpectralRepair>) -> Self {
        // A fade must be the final operation so a source-relative correction
        // never reintroduces audio at its silent endpoints.
        edits.sort_by_key(|edit| matches!(edit.tool.as_deref(), Some(RepairTool::Fade { .. })));
        let hum = (0..edits.len()).map(|_| None).collect();
        Self {
            edits,
            denoiser: None,
            hum,
        }
    }

    pub(super) fn context(&self, rate: u32, start: u64, end: u64) -> u64 {
        self.edits
            .iter()
            .filter_map(|edit| {
                let context = edit.tool.as_ref()?.context(rate, edit.start_frame);
                (edit.start_frame < end.saturating_add(context) && edit.end_frame > start)
                    .then_some(context)
            })
            .max()
            .unwrap_or_default()
    }

    pub(super) fn active(&self, start: u64, end: u64) -> bool {
        self.edits
            .iter()
            .any(|edit| edit.start_frame < end && edit.end_frame > start)
    }

    pub(super) fn apply(
        &mut self,
        input: Pcm<'_>,
        first: u64,
        output: &mut [i32],
        cancelled: &mut impl FnMut() -> bool,
    ) -> Result<(), MediaError> {
        let end = first + (output.len() / input.channels) as u64;
        for (index, edit) in self
            .edits
            .iter()
            .enumerate()
            .filter(|(_, edit)| edit.start_frame < end && edit.end_frame > first)
        {
            check_cancelled(cancelled)?;
            match edit.tool.as_deref() {
                Some(RepairTool::DeClick { sensitivity }) => {
                    declick::apply(input, first, output, edit, *sensitivity)
                }
                Some(RepairTool::DeNoise { profile }) => self
                    .denoiser
                    .get_or_insert_with(denoise::Denoiser::new)
                    .apply(input, first, output, edit, profile, edit.amount_db),
                Some(RepairTool::DeHum {
                    frequency_hz,
                    harmonics,
                }) => self.hum[index]
                    .get_or_insert_with(dehum::Processor::default)
                    .apply(input, first, output, edit, *frequency_hz, *harmonics),
                Some(RepairTool::DeRumble { cutoff_hz }) => {
                    derumble::apply(input, first, output, edit, *cutoff_hz)
                }
                Some(RepairTool::DePlosive {
                    cutoff_hz,
                    sensitivity,
                }) => deplosive::apply(input, first, output, edit, *cutoff_hz, *sensitivity),
                Some(RepairTool::Donor {
                    donor_frame,
                    fade_ms,
                }) => donor::apply(input, first, output, edit, *donor_frame, *fade_ms),
                Some(RepairTool::DeEss {
                    frequency_hz,
                    sensitivity,
                }) => deess::apply(input, first, output, edit, *frequency_hz, *sensitivity),
                Some(RepairTool::Fade { fade_ms, direction }) => {
                    fade::apply(input, first, output, edit, *fade_ms, *direction)
                }
                None => {}
            }
        }
        Ok(())
    }
}

pub fn learn_repair(
    source: File,
    info: SourceInfo,
    range: FrameRange,
    index: Option<&SeekIndex>,
    kind: RepairLearnKind,
    channel: Option<RepairChannel>,
    mut cancelled: impl FnMut() -> bool,
) -> Result<RepairLearning, MediaError> {
    let rate = u64::from(info.sample_rate);
    let channels = usize::from(info.channels);
    let (min, max) = match kind {
        RepairLearnKind::Hum => (rate, rate * 2),
        RepairLearnKind::Noise => (2048u64.max(rate / 10), rate * 4),
    };
    let count = range.end.saturating_sub(range.start);
    if range.end > info.frames || count < min || count > max || !matches!(channels, 1 | 2) {
        return Err(MediaError::Range(
            "Choose a short noise-only selection inside the recording",
        ));
    }
    let mut decoder = PreviewDecoder::open_indexed(source, range.start, index, &mut cancelled)?;
    let chosen = channel
        .filter(|_| matches!(kind, RepairLearnKind::Hum) && channels == 2)
        .map(|target| usize::from(target == RepairChannel::Right));
    let capture_channels = if chosen.is_some() { 1 } else { channels };
    let mut remaining = count as usize;
    let mut samples = Vec::with_capacity(remaining * capture_channels);
    while remaining > 0 {
        let Some(block) = decoder.next_block(&mut cancelled)? else {
            return Err(MediaError::Range(
                "The noise sample extends beyond the recording",
            ));
        };
        let frames = remaining.min(block.len() / channels);
        let block = &block[..frames * channels];
        if let Some(channel) = chosen {
            samples.extend(block.chunks_exact(channels).map(|frame| frame[channel]));
        } else {
            samples.extend_from_slice(block);
        }
        remaining -= frames;
    }
    check_cancelled(&mut cancelled)?;
    let input = Pcm {
        samples: &samples,
        first: range.start,
        channels: capture_channels,
        rate: info.sample_rate,
    };
    let learned = match kind {
        RepairLearnKind::Noise => RepairLearning::Noise {
            profile: denoise::learn(input)?,
        },
        RepairLearnKind::Hum => RepairLearning::Hum {
            frequency_hz: dehum::detect(input).ok_or(MediaError::Range(
                "No steady mains hum found. Choose a cleaner sample or set the frequency manually.",
            ))?,
        },
    };
    check_cancelled(&mut cancelled)?;
    Ok(learned)
}
