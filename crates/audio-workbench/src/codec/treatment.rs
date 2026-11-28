//! Source-rate processing shared by analysis, preview and export.
use super::{
    check_cancelled,
    decode::{Recording, MAX_FRAMES},
    FrameCount, MediaError, RepairSource, SourceInfo,
};
use ebur128::{EbuR128, Mode};
use serde::de::{Error, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::File;
use std::marker::PhantomData;

mod band_repair;
pub(super) mod biquad;
mod dynamics;
mod eq_band;
mod eq_glide;
pub(super) mod mask;
mod preview_ceiling;
mod spectral_eq;

use band_repair::BandRepair;
pub use band_repair::{RepairChannel, SpectralRepair, MAX_SPECTRAL_REPAIRS};
use biquad::Biquad;
use dynamics::Dynamics;
use eq_band::{DynamicBand, MAX_EQ_GAIN_DB};
pub use eq_band::{DynamicEq, EqBand, EqBandKind, EqChannel, MAX_EQ_BANDS};
pub use mask::{MaskOperation, RepairMask, RepairMaskPoint, RepairMaskRegion};
use preview_ceiling::PreviewCeiling;
use spectral_eq::SpectralEq;

const TARGET_LUFS: i8 = -18;
const CEILING_DBTP: f64 = -1.0;
const MAX_BOOST_DB: f64 = 18.0;
const MAX_PREVIEW_BOOST_DB: f64 = 12.0;
const PCM_SCALE: f64 = 2_147_483_648.0;
const BASS_HZ: u16 = 120;
const PRESENCE_HZ: u16 = 1_500;
const TREBLE_HZ: u16 = 4_000;
const BYPASS_LOW_CUT: u8 = 1;
const BYPASS_BASS: u8 = 2;
const BYPASS_BELL: u8 = 4;
const BYPASS_NOTCH: u8 = 8;
const BYPASS_TREBLE: u8 = 16;
const BYPASS_HIGH_CUT: u8 = 32;

type Slots<T, const N: usize> = Option<[Option<T>; N]>;

fn deserialize_slots<'de, D, T, const N: usize>(deserializer: D) -> Result<Slots<T, N>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    struct Bounded<T, const N: usize>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for Bounded<T, N> {
        type Value = Slots<T, N>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "at most {N} audio edits")
        }

        fn visit_none<E: Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: serde::Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            deserializer.deserialize_seq(self)
        }

        fn visit_seq<S: SeqAccess<'de>>(self, mut values: S) -> Result<Self::Value, S::Error> {
            let mut slots = [const { None }; N];
            for slot in &mut slots {
                let Some(entry) = values.next_element::<Option<T>>()? else {
                    return Ok(Some(slots));
                };
                *slot = entry;
            }
            if values.next_element::<IgnoredAny>()?.is_some() {
                return Err(S::Error::invalid_length(N + 1, &self));
            }
            Ok(Some(slots))
        }
    }

    deserializer.deserialize_option(Bounded::<T, N>(PhantomData))
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MonoMode {
    #[default]
    Off,
    Mix,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HumFilter {
    #[default]
    Off,
    Hz50,
    Hz60,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Polarity {
    #[default]
    Off,
    Left,
    Right,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioTreatment {
    pub normalize: bool,
    pub normalize_target_db: i8,
    pub mono: MonoMode,
    pub rumble: bool,
    pub rumble_hz: u16,
    pub rumble_slope: u8,
    pub hum: HumFilter,
    pub hum_harmonics: u8,
    pub dc_hz: u16,
    pub high_cut_hz: u16,
    pub high_cut_slope: u8,
    pub notch_hz: u16,
    pub notch_q: u8,
    pub bass_db: f32,
    pub bass_hz: u16,
    pub presence_db: f32,
    pub presence_hz: u16,
    /// Peaking filter Q multiplied by 100.
    pub presence_q: u16,
    pub treble_db: f32,
    pub treble_hz: u16,
    pub eq_bypassed: u8,
    #[serde(
        deserialize_with = "eq_band::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    pub eq_bands: Option<[Option<EqBand>; MAX_EQ_BANDS]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eq_strength: Option<f32>,
    pub eq_input_db: f32,
    pub eq_output_db: f32,
    pub gain_db: i8,
    pub compressor_input_db: i8,
    pub compressor_db: i8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compressor_enabled: Option<bool>,
    pub compressor_ratio: f32,
    pub compressor_attack_ms: f32,
    pub compressor_release_ms: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compressor_mix: Option<u8>,
    pub compressor_makeup_db: f32,
    /// Zero leaves gain reduction uncapped.
    pub compressor_range_db: u8,
    pub compressor_sidechain_hz: u16,
    pub compressor_knee_db: u8,
    pub gate_db: i8,
    pub gate_reduction_db: u8,
    pub balance: i8,
    pub stereo_width: i8,
    pub swap_channels: bool,
    pub polarity: Polarity,
    #[serde(
        deserialize_with = "band_repair::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    pub spectral_repairs: Option<[Option<SpectralRepair>; MAX_SPECTRAL_REPAIRS]>,
}

impl AudioTreatment {
    pub fn is_active(&self) -> bool {
        self.normalize
            || self.mono != MonoMode::Off
            || self.has_filter()
            || self.active_repairs().next().is_some()
            || self.gate_db != 0
            || self.compressor_affects_audio()
            || self.has_stereo_repair()
            || self.eq_input_db != 0.0
            || self.eq_output_db != 0.0
            || self.gain_db != 0
            || self.compressor_input_db != 0
    }

    fn has_filter(&self) -> bool {
        self.eq_enabled(self.rumble, BYPASS_LOW_CUT)
            || self.hum != HumFilter::Off
            || self.dc_hz != 0
            || self.eq_enabled(self.high_cut_hz != 0, BYPASS_HIGH_CUT)
            || self.eq_enabled(self.notch_hz != 0, BYPASS_NOTCH)
            || self.eq_enabled(self.bass_db * self.eq_weight() != 0.0, BYPASS_BASS)
            || self.eq_enabled(self.presence_db * self.eq_weight() != 0.0, BYPASS_BELL)
            || self.eq_enabled(self.treble_db * self.eq_weight() != 0.0, BYPASS_TREBLE)
            || self.bands().any(|band| band.active(self.eq_weight()))
    }

    fn eq_weight(&self) -> f32 {
        self.eq_strength.unwrap_or(100.0) / 100.0
    }

    fn eq_enabled(&self, configured: bool, mask: u8) -> bool {
        configured && self.eq_bypassed & mask == 0
    }

    pub(super) fn bands(&self) -> impl Iterator<Item = EqBand> + '_ {
        self.eq_bands.iter().flatten().copied().flatten()
    }

    pub(super) fn has_spectral_eq(&self) -> bool {
        self.bands()
            .any(|band| !band.bypassed && band.dynamic.is_some_and(|mode| mode.spectral))
    }

    fn ordinary_eq_dynamics_match(&self, other: &Self) -> bool {
        let ordinary = |band: &EqBand| band.dynamic.is_some_and(|mode| !mode.spectral);
        self.bands()
            .filter(ordinary)
            .eq(other.bands().filter(ordinary))
    }

    fn repairs(&self) -> impl Iterator<Item = &SpectralRepair> {
        self.spectral_repairs.iter().flatten().flatten()
    }

    fn active_repairs(&self) -> impl Iterator<Item = &SpectralRepair> {
        self.repairs().filter(|repair| !repair.bypassed)
    }

    pub(super) fn mask_repairs(&self) -> impl Iterator<Item = &SpectralRepair> {
        self.active_repairs().filter(|repair| repair.mask.is_some())
    }

    pub(super) fn click_repairs(&self) -> impl Iterator<Item = &SpectralRepair> {
        self.active_repairs().filter(|repair| repair.interpolate)
    }

    pub(super) fn tool_repairs(&self) -> impl Iterator<Item = &SpectralRepair> {
        self.active_repairs().filter(|repair| repair.tool.is_some())
    }

    fn band_repairs(&self) -> impl Iterator<Item = &SpectralRepair> {
        self.active_repairs()
            .filter(|repair| repair.mask.is_none() && !repair.interpolate && repair.tool.is_none())
    }

    pub(super) fn compressor_active(&self) -> bool {
        self.compressor_enabled.unwrap_or(self.compressor_db != 0)
    }

    fn compressor_affects_audio(&self) -> bool {
        self.compressor_active()
            && self.compressor_mix != Some(0)
            && (self.compressor_ratio != 1.0 || self.compressor_makeup_db != 0.0)
    }

    pub(super) fn compressor_warmup_frames(&self, rate: u64) -> u64 {
        if !self.compressor_affects_audio() {
            return 0;
        }
        let release_ms = if self.compressor_release_ms == 0 {
            160
        } else {
            self.compressor_release_ms
        };
        // Warm enough to get below the soft-knee entry even with input and EQ boosts.
        let target_db = f64::from(self.compressor_input_db) - f64::from(self.compressor_db)
            + 0.5 * f64::from(self.compressor_knee_db)
            + 30.0;
        let decay_constants = (target_db * std::f64::consts::LN_10 / 20.0).max(5.0);
        (rate as f64 * f64::from(release_ms) * decay_constants / 1000.0).ceil() as u64
    }

    fn has_dynamics(&self) -> bool {
        self.compressor_active() || self.gate_db != 0
    }

    fn level_gain_db(&self) -> f64 {
        // Apply the linear gains together. The compressor detector separately
        // receives the input gain, so output gain never drives compression.
        f64::from(self.compressor_input_db) + f64::from(self.gain_db) + f64::from(self.eq_output_db)
    }

    fn has_stereo_repair(&self) -> bool {
        self.swap_channels
            || self.polarity != Polarity::Off
            || self.balance != 0
            || self.stereo_width != 0
    }

    /// Whole-file loudness or peak protection is only required for certain tools.
    pub fn needs_measurement(&self) -> bool {
        self.normalize
            || self.has_filter()
            || self.gate_db != 0
            || self.compressor_affects_audio()
            || self.eq_input_db > 0.0
            || self.eq_output_db > 0.0
            || self.gain_db > 0
            || self.compressor_input_db > 0
            || self.stereo_width > 0
    }

    fn rumble_cutoff(&self) -> u16 {
        if self.rumble_hz == 0 {
            35
        } else {
            self.rumble_hz
        }
    }

    fn tone_frequencies(&self) -> [u16; 3] {
        [
            (self.bass_hz, BASS_HZ),
            (self.presence_hz, PRESENCE_HZ),
            (self.treble_hz, TREBLE_HZ),
        ]
        .map(|(chosen, default)| if chosen == 0 { default } else { chosen })
    }

    fn hum_frequency(&self) -> u16 {
        match self.hum {
            HumFilter::Off => 0,
            HumFilter::Hz50 => 50,
            HumFilter::Hz60 => 60,
        }
    }

    fn normalize_target(&self) -> f64 {
        f64::from(if self.normalize_target_db == 0 {
            TARGET_LUFS
        } else {
            self.normalize_target_db
        })
    }

    fn validate(&self, sample_rate: u32) -> Result<(), MediaError> {
        let in_range = |value, min, max| value == 0 || (min..=max).contains(&value);
        if [self.bass_db, self.presence_db, self.treble_db]
            .into_iter()
            .any(|gain| !(-MAX_EQ_GAIN_DB..=MAX_EQ_GAIN_DB).contains(&gain))
        {
            return Err(MediaError::Unsupported(
                "Choose an EQ gain between −24 and +24 dB",
            ));
        }
        if !(0.0..=1.0).contains(&self.eq_weight()) {
            return Err(MediaError::Unsupported(
                "Choose an EQ strength between 0 and 100%",
            ));
        }
        if !(-24.0..=12.0).contains(&self.eq_input_db) {
            return Err(MediaError::Unsupported(
                "Choose an EQ input between −24 and +12 dB",
            ));
        }
        if !(-24.0..=12.0).contains(&self.eq_output_db) {
            return Err(MediaError::Unsupported(
                "Choose an EQ output between −24 and +12 dB",
            ));
        }
        let ratio_floor = if self.compressor_enabled.is_some() {
            1.0
        } else {
            2.0
        };
        if self.compressor_ratio != 0.0 && !(ratio_floor..=20.0).contains(&self.compressor_ratio) {
            return Err(MediaError::Unsupported(
                "Choose a compression ratio between 1:1 and 20:1",
            ));
        }
        if self.compressor_attack_ms != 0.0 && !(0.05..=250.0).contains(&self.compressor_attack_ms)
        {
            return Err(MediaError::Unsupported(
                "Choose an attack between 0.05 and 250 ms",
            ));
        }
        if !(-24.0..=24.0).contains(&self.compressor_makeup_db)
            || self.compressor_mix.is_some_and(|mix| mix > 100)
        {
            return Err(MediaError::Unsupported(
                "Choose compressor makeup between −24 and +24 dB and mix between 0 and 100%",
            ));
        }
        for (value, min, max, error) in [
            (
                i32::from(self.normalize_target_db),
                -30,
                -8,
                "Choose a normalisation target between −30 and −8 LUFS",
            ),
            (
                i32::from(self.rumble_hz),
                15,
                100,
                "Choose a rumble cutoff between 15 and 100 Hz",
            ),
            (
                i32::from(self.hum_harmonics),
                1,
                5,
                "Choose one to five hum bands",
            ),
            (
                i32::from(self.dc_hz),
                2,
                15,
                "Choose a DC cutoff between 2 and 15 Hz",
            ),
            (
                i32::from(self.high_cut_hz),
                4000,
                18000,
                "Choose a high cut between 4 and 18 kHz",
            ),
            (
                i32::from(self.notch_hz),
                200,
                12000,
                "Choose a whistle frequency between 200 Hz and 12 kHz",
            ),
            (
                i32::from(self.notch_q),
                5,
                30,
                "Choose a notch sharpness between 5 and 30",
            ),
            (
                i32::from(self.presence_q),
                20,
                1200,
                "Choose a presence Q between 0.20 and 12.00",
            ),
            (
                i32::from(self.gain_db),
                -18,
                12,
                "Choose a gain adjustment between −18 and +12 dB",
            ),
            (
                i32::from(self.compressor_input_db),
                -24,
                24,
                "Choose a compressor input gain between −24 and +24 dB",
            ),
            (
                i32::from(self.compressor_db),
                -60,
                0,
                "Choose a compression threshold between −60 and 0 dBFS",
            ),
            (
                i32::from(self.compressor_release_ms),
                5,
                2_000,
                "Choose a release between 5 and 2000 ms",
            ),
            (
                i32::from(self.compressor_range_db),
                1,
                60,
                "Choose a maximum compression reduction between 1 and 60 dB",
            ),
            (
                i32::from(self.compressor_sidechain_hz),
                20,
                500,
                "Choose a detector high-pass between 20 and 500 Hz",
            ),
            (
                i32::from(self.compressor_knee_db),
                0,
                24,
                "Choose a knee between 0 and 24 dB",
            ),
            (
                i32::from(self.gate_db),
                -72,
                -30,
                "Choose a quiet-gap threshold between −72 and −30 dBFS",
            ),
            (
                i32::from(self.gate_reduction_db),
                3,
                24,
                "Choose a quiet-gap reduction between 3 and 24 dB",
            ),
            (
                i32::from(self.balance),
                -100,
                100,
                "Choose a stereo balance between −100 and +100",
            ),
            (
                i32::from(self.stereo_width),
                -100,
                50,
                "Choose a stereo width between 0% and 150%",
            ),
        ] {
            if !in_range(value, min, max) {
                return Err(MediaError::Unsupported(error));
            }
        }
        for frequency in [self.bass_hz, self.presence_hz, self.treble_hz] {
            if !in_range(i32::from(frequency), 20, 18_000) {
                return Err(MediaError::Unsupported(
                    "Choose an EQ frequency between 20 Hz and 18 kHz",
                ));
            }
        }
        for slope in [self.rumble_slope, self.high_cut_slope] {
            if !matches!(slope, 0 | 12 | 24 | 36 | 48) {
                return Err(MediaError::Unsupported(
                    "Choose a cutoff slope of 12, 24, 36, or 48 dB/octave",
                ));
            }
        }
        let [bass_hz, presence_hz, treble_hz] = self.tone_frequencies();
        let highest_frequency = [
            self.dc_hz,
            if self.eq_enabled(self.rumble, BYPASS_LOW_CUT) {
                self.rumble_cutoff()
            } else {
                0
            },
            self.hum_frequency() * u16::from(self.hum_harmonics.max(1)),
            if self.eq_enabled(true, BYPASS_HIGH_CUT) {
                self.high_cut_hz
            } else {
                0
            },
            if self.eq_enabled(true, BYPASS_NOTCH) {
                self.notch_hz
            } else {
                0
            },
            if self.eq_enabled(self.bass_db * self.eq_weight() != 0.0, BYPASS_BASS) {
                bass_hz
            } else {
                0
            },
            if self.eq_enabled(self.presence_db * self.eq_weight() != 0.0, BYPASS_BELL) {
                presence_hz
            } else {
                0
            },
            if self.eq_enabled(self.treble_db * self.eq_weight() != 0.0, BYPASS_TREBLE) {
                treble_hz
            } else {
                0
            },
        ]
        .into_iter()
        .max()
        .unwrap_or_default();
        // Stay clear of Nyquist so a narrow notch can settle within the seek preroll.
        if f64::from(highest_frequency) > f64::from(sample_rate) * 0.45 {
            return Err(MediaError::Unsupported(
                "Lower the filter frequency for this recording's sample rate",
            ));
        }
        for band in self.bands() {
            band.validate(sample_rate, self.eq_weight())?;
        }
        Ok(())
    }

    pub fn output_info(&self, source: SourceInfo) -> Result<SourceInfo, MediaError> {
        self.output_info_with_frames(source, Some(source.frames))
    }

    pub(super) fn output_info_with_frames(
        &self,
        mut source: SourceInfo,
        verified_frames: Option<u64>,
    ) -> Result<SourceInfo, MediaError> {
        if source.sample_rate == 0 || source.channels == 0 {
            return Err(MediaError::Unsupported(
                "The recording has no usable audio format",
            ));
        }
        self.validate(source.sample_rate)?;
        if source.channels != 2 && self.bands().any(|band| band.channel != EqChannel::Stereo) {
            return Err(MediaError::Unsupported(
                "Channel EQ needs a stereo recording",
            ));
        }
        let frequency_limit = (u64::from(source.sample_rate) * 45 / 100).min(20_000);
        for (index, repair) in self.repairs().enumerate() {
            if repair.tool.is_some()
                && self
                    .repairs()
                    .take(index)
                    .any(|previous| super::repair_tools::RepairTool::overlaps_cut(repair, previous))
            {
                return Err(MediaError::Range(
                    "Adjust or bypass the overlapping repair before applying this tool",
                ));
            }
            if repair.channel.is_some() && source.channels != 2 {
                return Err(MediaError::Unsupported(
                    "A channel-specific repair needs a stereo recording",
                ));
            }
            if repair.start_frame >= repair.end_frame
                || repair.end_frame > verified_frames.unwrap_or(MAX_FRAMES).min(MAX_FRAMES)
            {
                return Err(MediaError::Range("Choose a repair inside the recording"));
            }
            if repair
                .name
                .as_ref()
                .is_some_and(|name| name.chars().take(81).count() > 80)
            {
                return Err(MediaError::Range("Keep repair names within 80 characters"));
            }
            if repair.interpolate
                && (repair.mask.is_some()
                    || repair.start_frame < 2
                    || repair.end_frame + 2 > verified_frames.unwrap_or(MAX_FRAMES).min(MAX_FRAMES)
                    || repair.end_frame - repair.start_frame > u64::from(source.sample_rate) / 500)
            {
                return Err(MediaError::Range(
                    "Click interpolation needs a selection of up to 2 ms with two source samples at each edge",
                ));
            }
            if let Some(tool) = &repair.tool {
                tool.validate(
                    repair,
                    source,
                    verified_frames.unwrap_or(MAX_FRAMES).min(MAX_FRAMES),
                )?;
            } else if let Some(mask) = &repair.mask {
                if repair.high_hz <= repair.low_hz
                    || repair.high_hz > source.sample_rate.div_ceil(2)
                {
                    return Err(MediaError::Range(
                        "Choose a mask within the recording’s frequency range",
                    ));
                }
                mask.validate(
                    repair,
                    source,
                    verified_frames.unwrap_or(MAX_FRAMES).min(MAX_FRAMES),
                )?;
            } else if repair.low_hz < 20
                || repair.high_hz.saturating_sub(repair.low_hz) < 20
                || u64::from(repair.high_hz) > frequency_limit
            {
                return Err(MediaError::Unsupported(
                    "Choose a repair band at least 20 Hz wide within the recording’s frequency range",
                ));
            }
            if !(1..=36).contains(&repair.amount_db) {
                return Err(MediaError::Unsupported(
                    "Choose a repair attenuation between 1 and 36 dB",
                ));
            }
        }
        if self.has_stereo_repair() && source.channels != 2 {
            return Err(MediaError::Unsupported(
                "Stereo repair requires a stereo source",
            ));
        }
        if self.mono != MonoMode::Off {
            if source.channels != 2 {
                return Err(MediaError::Unsupported(
                    "Mono controls require a stereo source",
                ));
            }
            source.channels = 1;
        }
        if self.normalize
            || self.has_filter()
            || self.active_repairs().next().is_some()
            || self.gate_db != 0
            || self.compressor_affects_audio()
            || self.mono == MonoMode::Mix
            || self.eq_input_db != 0.0
            || self.eq_output_db != 0.0
            || self.gain_db != 0
            || self.compressor_input_db != 0
            || self.balance != 0
            || self.stereo_width != 0
        {
            source.bits_per_sample = Some(24);
        }
        Ok(source)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum PreviewMonitor {
    #[default]
    Normal,
    Band {
        low_hz: u16,
        high_hz: u16,
        #[serde(default)]
        channel: EqChannel,
    },
    CompressorDifference,
    CompressorDetector,
    Channel {
        channel: EqChannel,
    },
    RepairDifference {
        channel: Option<EqChannel>,
    },
}

/// Find the original sample that feeds a treated output channel.
pub(super) fn dry_monitor_sample(frame: &[i32], lane: usize, mono: MonoMode, swapped: bool) -> i32 {
    if let [left, right] = frame {
        let source = match mono {
            MonoMode::Off => lane,
            MonoMode::Left => 0,
            MonoMode::Right => 1,
            MonoMode::Mix => {
                let sum = i64::from(*left) + i64::from(*right);
                return ((sum + sum.signum()) / 2) as i32;
            }
        };
        frame[source ^ usize::from(swapped)]
    } else {
        frame[lane]
    }
}

fn monitor_lane(channels: usize, channel: Option<EqChannel>) -> Option<usize> {
    match channel {
        Some(EqChannel::Left) if channels == 2 => Some(0),
        Some(EqChannel::Right) if channels == 2 => Some(1),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct PreparedTreatment {
    settings: AudioTreatment,
    gain: f64,
    monitor_gain: f64,
    loudness: Option<f64>,
    preview_ceiling: bool,
    monitor: PreviewMonitor,
    preview_selection: Option<SpectralRepair>,
}

impl Default for PreparedTreatment {
    fn default() -> Self {
        Self {
            settings: AudioTreatment::default(),
            gain: 1.0,
            monitor_gain: 1.0,
            loudness: None,
            preview_ceiling: false,
            monitor: PreviewMonitor::Normal,
            preview_selection: None,
        }
    }
}

impl PreparedTreatment {
    /// Prepare an immediate audition without scanning the recording. Until
    /// measurement completes, only a linked sample ceiling protects peaks.
    pub fn preview(settings: AudioTreatment, source: SourceInfo) -> Result<Self, MediaError> {
        settings.output_info(source)?;
        Ok(Self {
            preview_ceiling: settings.needs_measurement(),
            settings,
            ..Self::default()
        })
    }

    /// Estimate recording-wide level changes from the dry overview.
    /// EQ uses the linked sample ceiling only when processed peaks reach it.
    pub fn with_preview_level(mut self, mean_square: f64, peak: f64) -> Self {
        if !self.preview_ceiling || !(0.0..=1.0).contains(&peak) {
            return self;
        }
        let mut manual_db = self.settings.level_gain_db();
        if self.settings.normalize {
            manual_db += f64::from(self.settings.eq_input_db);
        } else {
            // Preserve manual EQ boosts and let the existing
            // sample ceiling catch only peaks that actually need protection.
            manual_db -= f64::from(self.settings.eq_output_db.max(0.0));
        }
        let width = 1.0 + f64::from(self.settings.stereo_width.max(0)) * 0.01;
        if !self.settings.normalize && manual_db <= 0.0 && width == 1.0 {
            return self;
        }
        let estimated_gain = if self.settings.normalize && (1e-7..=1.0).contains(&mean_square) {
            let approximate_db = 10.0 * mean_square.log10() + manual_db;
            db_gain((self.settings.normalize_target() - approximate_db).min(MAX_PREVIEW_BOOST_DB))
        } else {
            1.0
        };
        let estimated_peak = peak * db_gain(manual_db) * width;
        // Constant gain keeps ordinary peaks out of the instantaneous guard.
        // The guard remains a fallback for unmeasured filter transients.
        self.gain = if estimated_peak > 0.0 {
            estimated_gain.min(db_gain(CEILING_DBTP) / estimated_peak)
        } else {
            estimated_gain
        };
        self
    }

    pub fn settings(&self) -> &AudioTreatment {
        &self.settings
    }

    pub fn gain_db(&self) -> f64 {
        20.0 * self.gain.log10()
    }

    pub fn loudness_lufs(&self) -> Option<f64> {
        self.loudness
    }

    pub fn with_preview_monitor(
        mut self,
        monitor: Option<PreviewMonitor>,
        attenuation_db: Option<f32>,
    ) -> Self {
        self.monitor = monitor.unwrap_or_default();
        self.monitor_gain = db_gain(f64::from(
            attenuation_db.unwrap_or_default().clamp(-48.0, 0.0),
        ));
        self
    }

    pub fn same_preview(&self, other: &Self) -> bool {
        self.settings == other.settings
            && self.gain == other.gain
            && self.monitor_gain == other.monitor_gain
            && self.monitor == other.monitor
            && self.preview_selection == other.preview_selection
            && self.preview_ceiling == other.preview_ceiling
    }

    pub fn with_preview_selection(mut self, mut selection: Option<SpectralRepair>) -> Self {
        if let Some(pick) = &mut selection {
            if self.settings.swap_channels {
                pick.channel = pick.channel.map(|channel| match channel {
                    RepairChannel::Left => RepairChannel::Right,
                    RepairChannel::Right => RepairChannel::Left,
                });
            }
            if self.settings.mono != MonoMode::Off {
                pick.channel = None;
            }
        }
        self.preview_selection = selection;
        self
    }

    pub fn preview_selection(&self) -> Option<&SpectralRepair> {
        self.preview_selection.as_ref()
    }

    /// Fast preview updates can keep decoding the same source and crossfade
    /// two EQ processors. Stateful treatments outside EQ keep their normal handoff.
    pub fn can_retune_eq(&self, next: &Self, sample_rate: u32) -> bool {
        if !self.can_stream_eq() || !next.can_stream_eq() {
            return false;
        }
        let a = &self.settings;
        let b = &next.settings;
        let a_strength = a.eq_weight();
        let b_strength = b.eq_weight();
        if a.bands().count() != b.bands().count()
            || !a.bands().zip(b.bands()).all(|(left, right)| {
                left.id == right.id
                    && left.kind == right.kind
                    && left.channel == right.channel
                    && left.slope == right.slope
                    && left.bypassed == right.bypassed
                    && left.dynamic.map(|dynamic| dynamic.spectral)
                        == right.dynamic.map(|dynamic| dynamic.spectral)
            })
        {
            return false;
        }
        if a.has_spectral_eq() {
            // The producer may update spectral settings in place. Send edits
            // that require new filter history to the background preview worker.
            let legacy_gain_filters = |settings: &AudioTreatment, strength| {
                [
                    settings.eq_enabled(settings.bass_db * strength != 0.0, BYPASS_BASS),
                    settings.eq_enabled(settings.presence_db * strength != 0.0, BYPASS_BELL),
                    settings.eq_enabled(settings.treble_db * strength != 0.0, BYPASS_TREBLE),
                ]
            };
            if !a.ordinary_eq_dynamics_match(b)
                || self.gain != next.gain
                || self.monitor_gain != next.monitor_gain
                || legacy_gain_filters(a, a_strength) != legacy_gain_filters(b, b_strength)
                || a.bands()
                    .zip(b.bands())
                    .any(|(left, right)| left.active(a_strength) != right.active(b_strength))
            {
                return false;
            }
        }
        // Keep the full preroll handoff for resonant filters whose poles
        // need more history than the live decoder retains.
        let settles_quickly = |hz: u16, q: f64| {
            let edge = u32::from(hz).min((sample_rate / 2).saturating_sub(u32::from(hz)));
            f64::from(edge) >= q * 24.0
        };
        if b.bands().any(|band| {
            band.active(b_strength)
                && !(band.gain_db * b_strength == 0.0
                    && band.dynamic.is_some_and(|mode| mode.spectral))
                && !settles_quickly(band.hz, band.effective_quality())
        }) || b.eq_enabled(b.notch_hz != 0, BYPASS_NOTCH)
            && !settles_quickly(
                b.notch_hz,
                f64::from(if b.notch_q == 0 { 15 } else { b.notch_q }),
            )
        {
            return false;
        }
        fn without_eq(settings: &AudioTreatment) -> AudioTreatment {
            AudioTreatment {
                rumble_hz: 0,
                high_cut_hz: 0,
                notch_hz: 0,
                notch_q: 0,
                bass_db: 0.0,
                bass_hz: 0,
                presence_db: 0.0,
                presence_hz: 0,
                presence_q: 0,
                treble_db: 0.0,
                treble_hz: 0,
                eq_strength: None,
                eq_input_db: 0.0,
                eq_output_db: 0.0,
                eq_bands: None,
                ..settings.clone()
            }
        }
        (a.high_cut_hz == 0) == (b.high_cut_hz == 0)
            && (a.notch_hz == 0) == (b.notch_hz == 0)
            && without_eq(a) == without_eq(b)
    }

    pub fn can_stream_eq(&self) -> bool {
        self.can_stream_retune()
            && !self.settings.has_dynamics()
            && self.settings.active_repairs().next().is_none()
    }

    /// Treat the same decoded PCM with new control settings in the live worker.
    pub fn can_stream_retune(&self) -> bool {
        self.monitor == PreviewMonitor::Normal
            && self.preview_selection.is_none()
            && !self.settings.normalize
            // Source-stage repairs stay on the current decoder. Legacy band
            // repairs live in the processor and may need longer preroll.
            && self.settings.band_repairs().next().is_none()
    }

    pub fn can_retune_dynamics(&self, next: &Self) -> bool {
        if !self.can_stream_retune() || !next.can_stream_retune() {
            return false;
        }

        fn without_dynamics(settings: &AudioTreatment) -> AudioTreatment {
            AudioTreatment {
                gain_db: 0,
                compressor_input_db: 0,
                compressor_db: 0,
                compressor_enabled: None,
                compressor_ratio: 0.0,
                compressor_attack_ms: 0.0,
                compressor_release_ms: 0,
                compressor_mix: None,
                compressor_makeup_db: 0.0,
                compressor_range_db: 0,
                compressor_sidechain_hz: 0,
                compressor_knee_db: 0,
                gate_db: 0,
                gate_reduction_db: 0,
                ..settings.clone()
            }
        }

        without_dynamics(&self.settings) == without_dynamics(&next.settings)
    }

    /// Prime stateful effects before a seek so they approach their settled
    /// continuous-playback state. Stateless changes start on the exact frame.
    pub fn preview_start(&self, start: u64, rate: u32) -> u64 {
        let settings = &self.settings;
        let mut decode_start = start;
        if self.preview_ceiling {
            decode_start = start.saturating_sub(PreviewCeiling::history_frames(rate));
        }
        for repair in settings
            .band_repairs()
            .filter(|repair| start < repair.end_frame)
        {
            let history = band_repair::history_frames(rate, repair);
            let repair_warmup = repair.start_frame.saturating_sub(history);
            if start > repair_warmup {
                decode_start =
                    decode_start.min(start.max(repair.start_frame).saturating_sub(history));
            }
        }
        if !settings.has_filter()
            && !settings.has_dynamics()
            && self.monitor == PreviewMonitor::Normal
        {
            return decode_start;
        }
        let rate = u64::from(rate);
        let mut frames = (rate * 2).max(settings.compressor_warmup_frames(rate));
        if settings.eq_enabled(settings.notch_hz != 0, BYPASS_NOTCH) {
            // A notch very close to Nyquist settles more slowly. Budget for
            // the narrower side of the available band at unusual sample rates.
            let frequency = u64::from(settings.notch_hz);
            let edge = frequency.min((rate / 2).saturating_sub(frequency)).max(1);
            let quality = if settings.notch_q == 0 {
                15
            } else {
                settings.notch_q
            };
            frames = frames.max((rate * u64::from(quality) * 6).div_ceil(edge));
        }
        for band in settings
            .bands()
            .filter(|band| band.active(settings.eq_weight()))
        {
            let frequency = u64::from(band.hz);
            let edge = frequency.min((rate / 2).saturating_sub(frequency)).max(1);
            let quality = (band.effective_quality() * 100.0).round() as u64;
            frames = frames.max((rate * quality * 6).div_ceil(edge * 100));
        }
        decode_start.min(start.saturating_sub(frames))
    }

    pub fn processor(&self, source: SourceInfo) -> Result<TreatmentProcessor, MediaError> {
        self.processor_at(source, 0)
    }

    /// Begin a processor at the absolute source frame of its first PCM input.
    pub fn processor_at(
        &self,
        source: SourceInfo,
        first_frame: u64,
    ) -> Result<TreatmentProcessor, MediaError> {
        if first_frame > MAX_FRAMES {
            return Err(MediaError::Range(
                "Audio processing starts outside the recording",
            ));
        }
        TreatmentProcessor::new(self.clone(), source, first_frame)
    }
}

/// Measure the entire recording after channel and filter changes. One gain
/// covers all splits, retaining their relative volume. The meter is bounded.
pub fn prepare_treatment(
    source: File,
    settings: AudioTreatment,
    mut cancelled: impl FnMut() -> bool,
) -> Result<PreparedTreatment, MediaError> {
    check_cancelled(&mut cancelled)?;
    let mut recording = Recording::open(source)?;
    let info = recording.info();
    let mut prepared = PreparedTreatment {
        settings: settings.clone(),
        ..PreparedTreatment::default()
    };
    let declared = recording.probed_source().frame_count == FrameCount::Declared;
    settings.output_info_with_frames(info, declared.then_some(info.frames))?;
    let repair_end = if declared {
        None
    } else {
        settings.repairs().map(|repair| repair.end_frame).max()
    };
    if !settings.needs_measurement() {
        if let Some(end) = repair_end {
            while recording.position() < end {
                if recording.next(&mut cancelled)?.is_none() {
                    return Err(MediaError::Range("Choose a repair inside the recording"));
                }
            }
        }
        return Ok(prepared);
    }
    let mut processor = prepared.processor(info)?;

    let channels = u32::from(processor.output_info().channels);
    let mut meter = EbuR128::new(
        channels,
        info.sample_rate,
        Mode::I | Mode::TRUE_PEAK | Mode::HISTOGRAM,
    )
    .map_err(measurement_error)?;
    let mut recording = RepairSource::from_recording(recording, &settings)?;
    let mut samples = Vec::new();
    while let Some(block) = recording.next_block(&mut cancelled)? {
        samples.clear();
        processor.visit::<false>(block.samples(), |frame, _| samples.extend_from_slice(frame));
        meter.add_frames_f64(&samples).map_err(measurement_error)?;
    }
    check_cancelled(&mut cancelled)?;
    if repair_end.is_some_and(|end| end > recording.position()) {
        return Err(MediaError::Range("Choose a repair inside the recording"));
    }
    let loudness = meter.loudness_global().map_err(measurement_error)?;
    let peak = (0..channels)
        .map(|channel| meter.true_peak(channel))
        .try_fold(0.0_f64, |peak, channel| {
            channel.map(|value| peak.max(value))
        })
        .map_err(measurement_error)?;
    prepared.loudness = loudness.is_finite().then_some(loudness);
    let gain_db = match prepared.loudness {
        Some(loudness) if settings.normalize => {
            (settings.normalize_target() - loudness).min(MAX_BOOST_DB)
        }
        _ => 0.0,
    };
    let ceiling_gain = if peak > 0.0 {
        db_gain(CEILING_DBTP) / peak
    } else {
        1.0
    };
    prepared.gain = db_gain(gain_db).min(ceiling_gain);
    Ok(prepared)
}

fn measurement_error(error: ebur128::Error) -> MediaError {
    MediaError::Decode(format!("Could not measure audio loudness: {error}"))
}

fn db_gain(db: f64) -> f64 {
    10.0_f64.powf(db / 20.0)
}

pub struct TreatmentProcessor {
    prepared: PreparedTreatment,
    source_channels: usize,
    output: SourceInfo,
    filters: Vec<Vec<Biquad>>,
    monitor_filters: Vec<[Biquad; 2]>,
    source_eq: [ChannelEq; 2],
    matrix_eq: [ChannelEq; 2],
    has_matrix_eq: bool,
    eq_glide: Option<eq_glide::EqGlide>,
    preview_guard: Option<PreviewCeiling>,
    spectral_eq: Option<SpectralEq>,
    dynamic_eq: Vec<DynamicBand>,
    band_repairs: Vec<BandRepair>,
    channel_repairs: Vec<BandRepair>,
    next_frame: u64,
    dynamics: Option<Dynamics>,
    frame: Vec<f64>,
    eq_sidechain: Vec<f64>,
    width: f64,
    balance: [f64; 2],
    eq_input_gain: f64,
    level_gain: f64,
}

impl TreatmentProcessor {
    fn new(
        prepared: PreparedTreatment,
        source: SourceInfo,
        first_frame: u64,
    ) -> Result<Self, MediaError> {
        let settings = &prepared.settings;
        // Preparation validates against the recording's length. A decoder
        // reopened for a seek may only know the file header's estimate.
        let output = settings.output_info_with_frames(source, None)?;
        let mut filters = Vec::new();
        let rate = f64::from(source.sample_rate);
        if settings.dc_hz != 0 {
            filters.push(Biquad::high_pass(rate, settings.dc_hz));
        }
        if settings.eq_enabled(settings.rumble, BYPASS_LOW_CUT) {
            filters.extend(Biquad::cut(
                rate,
                settings.rumble_cutoff(),
                settings.rumble_slope,
                true,
            ));
        }
        let hum_frequency = settings.hum_frequency();
        if hum_frequency != 0 {
            for harmonic in 1..=settings.hum_harmonics.max(1) {
                filters.push(Biquad::notch(rate, hum_frequency * u16::from(harmonic), 10));
            }
        }
        if settings.eq_enabled(settings.notch_hz != 0, BYPASS_NOTCH) {
            let quality = if settings.notch_q == 0 {
                15
            } else {
                settings.notch_q
            };
            filters.push(Biquad::notch(rate, settings.notch_hz, quality));
        }
        if settings.eq_enabled(settings.high_cut_hz != 0, BYPASS_HIGH_CUT) {
            filters.extend(Biquad::cut(
                rate,
                settings.high_cut_hz,
                settings.high_cut_slope,
                false,
            ));
        }
        let strength = settings.eq_weight();
        let [bass_hz, presence_hz, treble_hz] = settings.tone_frequencies();
        if settings.eq_enabled(settings.bass_db * strength != 0.0, BYPASS_BASS) {
            filters.push(Biquad::shelf(
                rate,
                bass_hz,
                settings.bass_db * strength,
                false,
            ));
        }
        if settings.eq_enabled(settings.presence_db * strength != 0.0, BYPASS_BELL) {
            let quality = if settings.presence_q == 0 {
                0.8
            } else {
                f64::from(settings.presence_q) / 100.0
            };
            filters.push(Biquad::peak(
                rate,
                presence_hz,
                settings.presence_db * strength,
                quality,
            ));
        }
        if settings.eq_enabled(settings.treble_db * strength != 0.0, BYPASS_TREBLE) {
            filters.push(Biquad::shelf(
                rate,
                treble_hz,
                settings.treble_db * strength,
                true,
            ));
        }
        let balance = f64::from(settings.balance) * 0.01;
        let channels = usize::from(output.channels);
        let mut source_eq: [ChannelEq; 2] = Default::default();
        let mut matrix_eq: [ChannelEq; 2] = Default::default();
        let mut dynamic_eq = Vec::new();
        let mut spectral_bands = Vec::new();
        for (index, band) in settings
            .bands()
            .enumerate()
            .filter(|(_, band)| band.active(strength))
        {
            let channel = match band.channel {
                EqChannel::Stereo => {
                    filters.extend(band.filters(rate, strength));
                    dynamic_eq.extend(DynamicBand::new(index, band, rate, channels));
                    if band.dynamic.is_some_and(|dynamic| dynamic.spectral) {
                        spectral_bands.push((index, band));
                    }
                    continue;
                }
                EqChannel::Left => &mut source_eq[0],
                EqChannel::Right => &mut source_eq[1],
                EqChannel::Mid => &mut matrix_eq[0],
                EqChannel::Side => &mut matrix_eq[1],
            };
            channel.filters.extend(band.filters(rate, strength));
            channel
                .dynamic
                .extend(DynamicBand::new(index, band, rate, 1));
            if band.dynamic.is_some_and(|dynamic| dynamic.spectral) {
                channel.spectral_bands.push((index, band));
            }
        }
        for channel in source_eq.iter_mut().chain(&mut matrix_eq) {
            channel.spectral =
                SpectralEq::new(&channel.spectral_bands, source.sample_rate, 1, first_frame);
            channel.spectral_bands = Vec::new();
        }
        let has_matrix_eq = matrix_eq.iter().any(ChannelEq::is_active);
        let spectral_eq =
            SpectralEq::new(&spectral_bands, source.sample_rate, channels, first_frame);
        let monitor_filters = if let PreviewMonitor::Band {
            low_hz, high_hz, ..
        } = prepared.monitor
        {
            if low_hz < 20
                || high_hz.saturating_sub(low_hz) < 20
                || f64::from(high_hz) > (rate * 0.45).min(20_000.0)
            {
                return Err(MediaError::Unsupported("Choose a valid band to audition"));
            }
            let filter = Biquad::band_pass(rate, low_hz, high_hz);
            vec![[filter.clone(), filter]; channels]
        } else {
            Vec::new()
        };
        let mut band_repairs = Vec::new();
        let mut channel_repairs = Vec::new();
        for repair in settings.band_repairs() {
            if repair.channel.is_some() {
                channel_repairs.push(BandRepair::new(
                    repair,
                    source.sample_rate,
                    usize::from(source.channels),
                ));
            } else {
                band_repairs.push(BandRepair::new(repair, source.sample_rate, channels));
            }
        }
        Ok(Self {
            source_channels: usize::from(source.channels),
            output,
            filters: vec![filters; channels],
            monitor_filters,
            source_eq,
            matrix_eq,
            has_matrix_eq,
            eq_glide: None,
            preview_guard: prepared
                .preview_ceiling
                .then(|| PreviewCeiling::new(source.sample_rate, db_gain(CEILING_DBTP))),
            spectral_eq,
            dynamic_eq,
            band_repairs,
            channel_repairs,
            next_frame: first_frame,
            dynamics: Dynamics::new(settings, rate, channels),
            frame: vec![0.0; channels],
            eq_sidechain: vec![0.0; channels],
            width: 1.0 + f64::from(settings.stereo_width) * 0.01,
            balance: [1.0 - balance.max(0.0), 1.0 + balance.min(0.0)],
            eq_input_gain: db_gain(f64::from(settings.eq_input_db)),
            level_gain: db_gain(settings.level_gain_db()),
            prepared,
        })
    }

    pub fn output_info(&self) -> SourceInfo {
        self.output
    }

    /// The compressor's signed gain in dB on the last processed frame.
    pub fn compression_gain_db(&self) -> f32 {
        self.dynamics
            .as_ref()
            .map_or(0.0, Dynamics::compression_gain_db)
    }

    pub fn dynamics_detector_db(&self) -> Option<f32> {
        self.dynamics
            .as_ref()
            .and_then(Dynamics::compressor_detector_db)
    }

    pub fn gate_gain_db(&self) -> f32 {
        self.dynamics.as_ref().map_or(0.0, Dynamics::gate_gain_db)
    }

    fn channel_eq(&self) -> impl Iterator<Item = &ChannelEq> {
        self.source_eq.iter().chain(&self.matrix_eq)
    }

    fn dynamic_readings(&self) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        self.dynamic_eq
            .iter()
            .chain(self.channel_eq().flat_map(|channel| &channel.dynamic))
            .map(|band| (band.index, band.mix() as f32, band.detector_db()))
            .chain(
                self.spectral_eq
                    .iter()
                    .chain(
                        self.channel_eq()
                            .filter_map(|channel| channel.spectral.as_ref()),
                    )
                    .flat_map(SpectralEq::readings),
            )
    }

    pub(super) fn dynamic_eq_readings(&self) -> (Vec<f32>, Vec<Option<f32>>) {
        let mut mix = Vec::new();
        let mut detectors = Vec::new();
        for (index, reduction, detector) in self.dynamic_readings() {
            if mix.len() <= index {
                mix.resize(index + 1, 0.0);
                detectors.resize(index + 1, None);
            }
            mix[index] = reduction;
            detectors[index] = Some(detector);
        }
        (mix, detectors)
    }

    pub(super) fn spectral_eq_response(&self) -> Vec<super::probe::SpectralEqResponse> {
        [
            (EqChannel::Stereo, self.spectral_eq.as_ref()),
            (EqChannel::Left, self.source_eq[0].spectral.as_ref()),
            (EqChannel::Right, self.source_eq[1].spectral.as_ref()),
            (EqChannel::Mid, self.matrix_eq[0].spectral.as_ref()),
            (EqChannel::Side, self.matrix_eq[1].spectral.as_ref()),
        ]
        .into_iter()
        .filter_map(|(channel, eq)| eq?.response(channel, self.output.sample_rate))
        .collect()
    }

    pub(super) fn dynamic_eq_detector(&self, index: usize) -> Option<f32> {
        self.dynamic_readings()
            .find(|&(band, _, _)| band == index)
            .map(|(_, _, detector)| detector)
    }

    pub fn carry_eq_state(&mut self, previous: &Self) {
        if let (Some(next), Some(previous)) = (&mut self.dynamics, &previous.dynamics) {
            next.carry_detectors(previous);
        }
        if let (Some(next), Some(previous)) = (&mut self.preview_guard, &previous.preview_guard) {
            next.carry_state(previous);
        }
        fn carry_bands(next: &mut [DynamicBand], previous: &[DynamicBand]) {
            for (next, previous) in next.iter_mut().zip(previous) {
                next.carry_state(previous);
            }
        }
        let channels_unchanged = |mode: fn(EqChannel) -> bool| {
            self.prepared
                .settings
                .bands()
                .filter(|band| mode(band.channel))
                .eq(previous
                    .prepared
                    .settings
                    .bands()
                    .filter(|band| mode(band.channel)))
                && self.prepared.settings.eq_weight() == previous.prepared.settings.eq_weight()
        };
        let same_source = channels_unchanged(|channel| channel.source_index().is_some());
        let same_matrix =
            channels_unchanged(|channel| matches!(channel, EqChannel::Mid | EqChannel::Side));
        if same_source && same_matrix {
            carry_bands(&mut self.dynamic_eq, &previous.dynamic_eq);
            if let (Some(next), Some(previous)) = (&mut self.spectral_eq, &previous.spectral_eq) {
                next.carry_detector(previous);
            }
        }
        if same_source {
            for (next, previous) in self.matrix_eq.iter_mut().zip(&previous.matrix_eq) {
                next.carry_detectors(previous);
            }
        }
        for (next, previous) in self.source_eq.iter_mut().zip(&previous.source_eq) {
            next.carry_detectors(previous);
        }
    }

    pub fn process_for_playback(
        &mut self,
        input: &[i32],
        output: &mut Vec<i32>,
    ) -> super::PlaybackReadings {
        self.process_repaired_for_playback(input, input, output)
    }

    /// Process a repaired source block with aligned original PCM for the removed-audio monitor.
    pub fn process_repaired_for_playback(
        &mut self,
        dry: &[i32],
        repaired: &[i32],
        output: &mut Vec<i32>,
    ) -> super::PlaybackReadings {
        let (unclipped_peak, eq_input_peak) = self.process_pcm::<true, true>(repaired, output, dry);
        let (mix, eq_detectors) = self.dynamic_eq_readings();
        super::PlaybackReadings {
            reduction: self.compression_gain_db(),
            detector: self.dynamics_detector_db(),
            gate_reduction: self.gate_gain_db(),
            mix,
            eq_detectors,
            overload: unclipped_peak > 1.0,
            eq_input_peak: Some(super::probe::amplitude_db(eq_input_peak)),
            spectral_response: self.spectral_eq_response(),
        }
    }

    /// Process complete, interleaved frames, retaining history between blocks.
    /// The output uses the same signed full-scale representation as the decoder.
    pub fn process(&mut self, input: &[i32], output: &mut Vec<i32>) {
        self.process_aligned(input, input, output);
    }

    /// Process aligned source and pre-repaired PCM without collecting meters.
    pub fn process_aligned(&mut self, dry: &[i32], repaired: &[i32], output: &mut Vec<i32>) {
        self.process_pcm::<false, false>(repaired, output, dry);
    }

    pub(super) fn process_with_peak(&mut self, input: &[i32], output: &mut Vec<i32>) -> f64 {
        self.process_pcm::<true, false>(input, output, input).0
    }

    fn process_pcm<const MEASURE: bool, const EQ_INPUT: bool>(
        &mut self,
        input: &[i32],
        output: &mut Vec<i32>,
        dry: &[i32],
    ) -> (f64, f64) {
        output.clear();
        if !self.prepared.settings.is_active()
            && self.prepared.monitor == PreviewMonitor::Normal
            && self.prepared.gain == 1.0
            && self.prepared.monitor_gain == 1.0
            && self.eq_glide.is_none()
        {
            output.extend_from_slice(input);
            let peak = if MEASURE {
                input
                    .iter()
                    .map(|&sample| f64::from(sample).abs() / PCM_SCALE)
                    .fold(0.0, f64::max)
            } else {
                0.0
            };
            return (peak, peak);
        }
        let gain = self.prepared.gain;
        let monitor_gain = self.prepared.monitor_gain;
        let mut preview_guard = self.preview_guard.take();
        let mut output_peak = 0.0_f64;
        let mut input_peak = 0.0_f64;
        let channels = usize::from(self.output.channels);
        let swapped = self.prepared.settings.swap_channels;
        // Repair controls address source lanes. Monitor the corresponding
        // output lane if the treatment swaps the stereo image.
        let chosen_lane = match self.prepared.monitor {
            PreviewMonitor::Channel { channel } => monitor_lane(channels, Some(channel)),
            PreviewMonitor::RepairDifference { channel } => monitor_lane(channels, channel),
            _ => None,
        }
        .map(|lane| lane ^ usize::from(swapped));
        let removed = matches!(
            self.prepared.monitor,
            PreviewMonitor::RepairDifference { .. }
        );
        let mono = self.prepared.settings.mono;
        let mut dry_frames = dry.chunks_exact(self.source_channels);
        self.visit::<EQ_INPUT>(input, |frame, eq_input| {
            if EQ_INPUT {
                input_peak = input_peak.max(eq_input);
            }
            let peak = if MEASURE || preview_guard.is_some() {
                frame_peak(frame)
            } else {
                0.0
            };
            if MEASURE {
                output_peak = output_peak.max(peak * gain);
            }
            let protected = preview_guard
                .as_mut()
                .map_or(gain, |guard| guard.gain(peak, gain));
            // Apply level matching to the same protected signal measured for
            // comparison. Attenuating before the guard changes its response.
            if removed {
                let dry_frame = dry_frames
                    .next()
                    .expect("dry and repaired audio share source frames");
                let removed_sample = |lane: usize| {
                    let wet = (frame[lane] * protected * PCM_SCALE).round() as i32;
                    let difference =
                        dry_monitor_sample(dry_frame, lane, mono, swapped).saturating_sub(wet);
                    (f64::from(difference) * monitor_gain).round() as i32
                };
                output
                    .extend((0..channels).map(|lane| removed_sample(chosen_lane.unwrap_or(lane))));
            } else if let Some(lane) = chosen_lane {
                let sample = (frame[lane] * protected * monitor_gain * PCM_SCALE).round() as i32;
                output.extend([sample; 2]);
            } else {
                let scale = protected * monitor_gain * PCM_SCALE;
                output.extend(frame.iter().map(|sample| (sample * scale).round() as i32));
            }
        });
        self.preview_guard = preview_guard;
        (output_peak, input_peak)
    }

    fn visit<const EQ_INPUT: bool>(
        &mut self,
        input: &[i32],
        mut produced: impl FnMut(&[f64], f64),
    ) {
        let AudioTreatment {
            swap_channels,
            polarity,
            stereo_width,
            mono,
            ..
        } = self.prepared.settings;
        let pcm = |sample: i32| f64::from(sample) / PCM_SCALE;
        for input_frame in input.chunks_exact(self.source_channels) {
            self.advance_eq_glide();
            let mut eq_input = 0.0;
            if let &[left, right] = input_frame {
                let mut stereo = [pcm(left), pcm(right)];
                for repair in &mut self.channel_repairs {
                    repair.apply(self.next_frame, &mut stereo);
                }
                for (sample, eq) in stereo.iter_mut().zip(&mut self.source_eq) {
                    *sample *= self.eq_input_gain;
                    if EQ_INPUT {
                        eq_input = sample.abs().max(eq_input);
                    }
                    eq.apply(sample);
                }
                if self.has_matrix_eq {
                    let [mut mid, mut side] = mid_side(stereo);
                    self.matrix_eq[0].apply(&mut mid);
                    self.matrix_eq[1].apply(&mut side);
                    stereo = [mid + side, mid - side];
                }
                if swap_channels {
                    stereo.swap(0, 1);
                }
                match polarity {
                    Polarity::Off => {}
                    Polarity::Left => stereo[0] = -stereo[0],
                    Polarity::Right => stereo[1] = -stereo[1],
                }
                if stereo_width != 0 {
                    let mid = (stereo[0] + stereo[1]) * 0.5;
                    let side = (stereo[0] - stereo[1]) * (0.5 * self.width);
                    stereo = [mid + side, mid - side];
                }
                stereo[0] *= self.balance[0];
                stereo[1] *= self.balance[1];
                match mono {
                    MonoMode::Off => self.frame.copy_from_slice(&stereo),
                    MonoMode::Mix => self.frame[0] = (stereo[0] + stereo[1]) * 0.5,
                    MonoMode::Left => self.frame[0] = stereo[0],
                    MonoMode::Right => self.frame[0] = stereo[1],
                }
            } else {
                for (output, &sample) in self.frame.iter_mut().zip(input_frame) {
                    *output = pcm(sample) * self.eq_input_gain;
                    if EQ_INPUT {
                        eq_input = output.abs().max(eq_input);
                    }
                }
            }
            for repair in &mut self.band_repairs {
                repair.apply(self.next_frame, &mut self.frame);
            }
            if !self.band_repairs.is_empty() || !self.channel_repairs.is_empty() {
                self.next_frame += 1;
            }
            if !self.dynamic_eq.is_empty() || self.spectral_eq.is_some() {
                self.eq_sidechain.copy_from_slice(&self.frame);
            }
            for (sample, filters) in self.frame.iter_mut().zip(&mut self.filters) {
                for filter in filters {
                    *sample = filter.filter(*sample);
                }
            }
            for band in &mut self.dynamic_eq {
                band.apply(&mut self.frame, &self.eq_sidechain);
            }
            if let Some(spectral) = &mut self.spectral_eq {
                spectral.apply(&mut self.frame, &self.eq_sidechain);
            }
            let dynamics_gain = match self.prepared.monitor {
                PreviewMonitor::CompressorDifference => self
                    .dynamics
                    .as_mut()
                    .map_or(0.0, |dynamics| dynamics.difference_gain(&self.frame)),
                PreviewMonitor::CompressorDetector => {
                    if let Some(dynamics) = &mut self.dynamics {
                        dynamics.listen_detector(&mut self.frame);
                    }
                    1.0
                }
                _ => self
                    .dynamics
                    .as_mut()
                    .map_or(1.0, |dynamics| dynamics.gain(&self.frame)),
            };
            let gain = self.level_gain * dynamics_gain;
            for sample in &mut self.frame {
                *sample *= gain;
            }
            if let (PreviewMonitor::Band { channel, .. }, [left, right]) =
                (self.prepared.monitor, self.frame.as_mut_slice())
            {
                let stereo = [*left, *right];
                let isolated = match channel {
                    EqChannel::Stereo => None,
                    EqChannel::Left => Some(stereo[0]),
                    EqChannel::Right => Some(stereo[1]),
                    EqChannel::Mid => Some(mid_side(stereo)[0]),
                    EqChannel::Side => Some(mid_side(stereo)[1]),
                };
                if let Some(isolated) = isolated {
                    *left = isolated;
                    *right = isolated;
                }
            }
            for (sample, filters) in self.frame.iter_mut().zip(&mut self.monitor_filters) {
                for filter in filters {
                    *sample = filter.filter(*sample);
                }
            }
            produced(&self.frame, eq_input);
        }
    }
}

#[derive(Default)]
struct ChannelEq {
    filters: Vec<Biquad>,
    dynamic: Vec<DynamicBand>,
    spectral_bands: Vec<(usize, EqBand)>,
    spectral: Option<SpectralEq>,
}

impl ChannelEq {
    fn is_active(&self) -> bool {
        !self.filters.is_empty() || !self.dynamic.is_empty() || self.spectral.is_some()
    }

    fn carry_detectors(&mut self, previous: &Self) {
        for (next, previous) in self.dynamic.iter_mut().zip(&previous.dynamic) {
            next.carry_state(previous);
        }
        if let (Some(next), Some(previous)) = (&mut self.spectral, &previous.spectral) {
            next.carry_detector(previous);
        }
    }

    fn apply(&mut self, sample: &mut f64) {
        let dry = *sample;
        for filter in &mut self.filters {
            *sample = filter.filter(*sample);
        }
        for band in &mut self.dynamic {
            band.apply(std::slice::from_mut(sample), std::slice::from_ref(&dry));
        }
        if let Some(spectral) = &mut self.spectral {
            spectral.apply(std::slice::from_mut(sample), std::slice::from_ref(&dry));
        }
    }
}

fn mid_side([left, right]: [f64; 2]) -> [f64; 2] {
    [(left + right) * 0.5, (left - right) * 0.5]
}

fn frame_peak(frame: &[f64]) -> f64 {
    frame
        .iter()
        .fold(0.0, |peak, sample| peak.max(sample.abs()))
}

#[cfg(test)]
mod eq_features_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, Write};

    const RATE: u32 = 48_000;

    fn info(channels: u16) -> SourceInfo {
        SourceInfo {
            sample_rate: RATE,
            channels,
            frames: u64::from(RATE),
            bits_per_sample: Some(16),
        }
    }

    fn pcm(amplitude: f64) -> i32 {
        (amplitude * PCM_SCALE).round() as i32
    }

    fn tone(frequency: f64, amplitude: f64) -> Vec<i32> {
        (0..RATE)
            .map(|frame| {
                let angle = f64::from(frame) * std::f64::consts::TAU * frequency / f64::from(RATE);
                pcm(amplitude * angle.sin())
            })
            .collect()
    }

    fn rms(samples: &[i32]) -> f64 {
        let power = samples
            .iter()
            .map(|sample| (f64::from(*sample) / PCM_SCALE).powi(2))
            .sum::<f64>();
        (power / samples.len() as f64).sqrt()
    }

    fn audition(input: &[i32], settings: AudioTreatment, channels: u16) -> Vec<i32> {
        let source = info(channels);
        let mut processor = PreparedTreatment::preview(settings, source)
            .unwrap()
            .processor(source)
            .unwrap();
        let mut output = Vec::new();
        processor.process(input, &mut output);
        output
    }

    fn test_audio(amplitude: f64, frequency: f64) -> File {
        let mut source = tempfile::tempfile().unwrap();
        let frames = RATE * 2;
        let bytes = frames * 2;
        source.write_all(b"RIFF").unwrap();
        source.write_all(&(36 + bytes).to_le_bytes()).unwrap();
        source.write_all(b"WAVEfmt ").unwrap();
        source.write_all(&[16, 0, 0, 0, 1, 0, 1, 0]).unwrap();
        source.write_all(&RATE.to_le_bytes()).unwrap();
        source.write_all(&(RATE * 2).to_le_bytes()).unwrap();
        source.write_all(&[2, 0, 16, 0]).unwrap();
        source.write_all(b"data").unwrap();
        source.write_all(&bytes.to_le_bytes()).unwrap();
        let pcm: Vec<_> = (0..frames)
            .flat_map(|frame| {
                let angle = f64::from(frame) * std::f64::consts::TAU * frequency / f64::from(RATE);
                ((angle.sin() * amplitude * 32767.0) as i16).to_le_bytes()
            })
            .collect();
        source.write_all(&pcm).unwrap();
        source.rewind().unwrap();
        source
    }

    #[test]
    fn normalization_targets_loudness_without_boosting_silence() {
        let settings = AudioTreatment {
            normalize: true,
            ..AudioTreatment::default()
        };
        let tone = prepare_treatment(test_audio(0.03, 1000.0), settings.clone(), || false).unwrap();
        assert!(tone.gain_db() > 6.0);
        assert!(
            (tone.loudness_lufs().unwrap() + tone.gain_db() - f64::from(TARGET_LUFS)).abs() < 0.1
        );
        let silent = prepare_treatment(test_audio(0.0, 1000.0), settings, || false).unwrap();
        assert_eq!(silent.gain_db(), 0.0);
        assert_eq!(silent.loudness_lufs(), None);
    }

    #[test]
    fn preview_normalization_uses_overview_without_boosting_silence() {
        let settings = AudioTreatment {
            normalize: true,
            normalize_target_db: -21,
            ..AudioTreatment::default()
        };
        let preview = PreparedTreatment::preview(settings, info(1)).unwrap();
        let quiet = preview.clone().with_preview_level(0.00045, 0.03);
        assert!((quiet.gain_db() - MAX_PREVIEW_BOOST_DB).abs() < 0.01);
        let mut output = Vec::new();
        quiet
            .processor(info(1))
            .unwrap()
            .process(&[pcm(0.03)], &mut output);
        assert!(output[0] > pcm(0.11));
        assert_eq!(preview.clone().with_preview_level(0.0, 0.0).gain_db(), 0.0);
        assert_eq!(preview.with_preview_level(f64::NAN, 0.03).gain_db(), 0.0);
        quiet
            .processor(info(1))
            .unwrap()
            .process(&[pcm(0.5)], &mut output);
        assert_eq!(output[0], pcm(db_gain(CEILING_DBTP)));
    }

    #[test]
    fn preview_gain_uses_constant_headroom_before_the_peak_guard() {
        let settings = AudioTreatment {
            gain_db: 12,
            ..AudioTreatment::default()
        };
        let prepared = PreparedTreatment::preview(settings, info(1))
            .unwrap()
            .with_preview_level(0.18, 0.6);
        let input: Vec<_> = (0..48)
            .map(|frame| {
                let phase = f64::from(frame) * std::f64::consts::TAU / 48.0;
                (phase.sin() * 0.6 * PCM_SCALE).round() as i32
            })
            .collect();
        let mut output = Vec::new();
        prepared
            .processor(info(1))
            .unwrap()
            .process(&input, &mut output);
        let constant_gain = db_gain(CEILING_DBTP) / 0.6;
        for (actual, input) in output.into_iter().zip(input) {
            assert!((f64::from(actual) - f64::from(input) * constant_gain).abs() <= 2.0);
        }
    }

    #[test]
    fn a_narrow_eq_boost_does_not_turn_down_unrelated_preview_frequencies() {
        let input = tone(60.0, 0.65);
        let mut bands = [None; MAX_EQ_BANDS];
        bands[0] = Some(EqBand {
            kind: EqBandKind::Bell,
            hz: 450,
            gain_db: 16.0,
            q: 400,
            ..EqBand::default()
        });
        let settings = AudioTreatment {
            eq_bands: Some(bands),
            ..AudioTreatment::default()
        };
        let preview = PreparedTreatment::preview(settings, info(1))
            .unwrap()
            .with_preview_level(0.65 * 0.65 / 2.0, 0.65);
        let mut output = Vec::new();
        preview
            .processor(info(1))
            .unwrap()
            .process(&input, &mut output);
        let settled = RATE as usize / 2;
        let change = 20.0 * (rms(&output[settled..]) / rms(&input[settled..])).log10();
        assert!(change.abs() < 0.1, "60 Hz changed by {change:.2} dB");
    }

    #[test]
    fn legacy_draft_and_dormant_parameters_leave_dry_audio_inactive() {
        let draft = serde::de::value::MapDeserializer::<_, serde::de::value::Error>::new(
            [("rumble", false), ("normalize", false)].into_iter(),
        );
        let settings = AudioTreatment::deserialize(draft).unwrap();
        assert_eq!(settings, AudioTreatment::default());
        let settings = AudioTreatment {
            normalize_target_db: -23,
            rumble_hz: 50,
            rumble_slope: 24,
            high_cut_slope: 48,
            hum_harmonics: 3,
            notch_q: 25,
            bass_hz: 100,
            presence_hz: 2500,
            presence_q: 125,
            treble_hz: 5000,
            compressor_ratio: 4.0,
            gate_reduction_db: 18,
            ..settings
        };
        assert!(!settings.is_active());
        assert!(!settings.needs_measurement());
        let input = [i32::MIN, 77, 1, i32::MAX];
        assert_eq!(audition(&input, settings, 1), input);
    }

    #[test]
    fn settings_validate_channel_layout_frequency_and_parameter_bounds() {
        let settings = AudioTreatment {
            swap_channels: true,
            ..AudioTreatment::default()
        };
        assert!(PreparedTreatment::preview(settings.clone(), info(1)).is_err());
        assert!(!settings.needs_measurement());
        assert_eq!(
            settings.output_info(info(2)).unwrap().bits_per_sample,
            Some(16)
        );
        for settings in [
            AudioTreatment {
                high_cut_hz: 8000,
                ..AudioTreatment::default()
            },
            AudioTreatment {
                notch_hz: 700,
                notch_q: 31,
                ..AudioTreatment::default()
            },
            AudioTreatment {
                compressor_db: -20,
                compressor_ratio: 1.0,
                ..AudioTreatment::default()
            },
            AudioTreatment {
                gate_db: -55,
                gate_reduction_db: 2,
                ..AudioTreatment::default()
            },
            AudioTreatment {
                rumble_slope: 13,
                ..AudioTreatment::default()
            },
            AudioTreatment {
                presence_q: 1201,
                ..AudioTreatment::default()
            },
            AudioTreatment {
                treble_hz: 19,
                ..AudioTreatment::default()
            },
        ] {
            assert!(PreparedTreatment::preview(
                settings,
                SourceInfo {
                    sample_rate: 8000,
                    ..info(2)
                }
            )
            .is_err());
        }
    }

    #[test]
    fn sample_rate_limits_only_active_eq_bands() {
        let source = SourceInfo {
            sample_rate: 8000,
            ..info(2)
        };
        let settings = AudioTreatment {
            bass_hz: 3600,
            presence_hz: 3601,
            treble_hz: 10_000,
            ..AudioTreatment::default()
        };
        assert!(settings.output_info(source).is_ok());
        assert!(AudioTreatment {
            bass_db: 1.0,
            ..settings.clone()
        }
        .output_info(source)
        .is_ok());
        assert!(AudioTreatment {
            presence_db: 1.0,
            ..settings.clone()
        }
        .output_info(source)
        .is_err());
        assert!(AudioTreatment {
            treble_db: 1.0,
            ..settings
        }
        .output_info(source)
        .is_err());
    }

    #[test]
    fn cleanup_filters_reject_dc_harmonics_and_hiss_without_removing_the_passband() {
        let fixtures = [
            (
                AudioTreatment {
                    dc_hz: 5,
                    ..AudioTreatment::default()
                },
                0.0,
                40.0,
                0.001,
            ),
            (
                AudioTreatment {
                    hum: HumFilter::Hz60,
                    hum_harmonics: 3,
                    ..AudioTreatment::default()
                },
                180.0,
                550.0,
                0.001,
            ),
            (
                AudioTreatment {
                    notch_hz: 1000,
                    notch_q: 20,
                    ..AudioTreatment::default()
                },
                1000.0,
                750.0,
                0.001,
            ),
            (
                AudioTreatment {
                    high_cut_hz: 4000,
                    ..AudioTreatment::default()
                },
                16000.0,
                1000.0,
                0.05,
            ),
        ];
        let settled = RATE as usize / 2;
        for (settings, stop, pass, max_ratio) in fixtures {
            let stopband = if stop == 0.0 {
                vec![pcm(0.2); RATE as usize]
            } else {
                tone(stop, 0.2)
            };
            let rejected = audition(&stopband, settings.clone(), 1);
            assert!(
                rms(&rejected[settled..]) / rms(&stopband[settled..]) < max_ratio,
                "{settings:?}"
            );
            let passband = tone(pass, 0.2);
            let allowed = audition(&passband, settings.clone(), 1);
            assert!(
                rms(&allowed[settled..]) / rms(&passband[settled..]) > 0.97,
                "{settings:?}"
            );
        }
    }

    #[test]
    fn tone_controls_shape_three_distinct_bands_and_report_processed_precision() {
        for (settings, in_band, out_of_band, db) in [
            (
                AudioTreatment {
                    bass_db: 6.0,
                    ..AudioTreatment::default()
                },
                30.0,
                9000.0,
                6.0,
            ),
            (
                AudioTreatment {
                    presence_db: -6.0,
                    ..AudioTreatment::default()
                },
                1500.0,
                90.0,
                -6.0,
            ),
            (
                AudioTreatment {
                    treble_db: 6.0,
                    ..AudioTreatment::default()
                },
                13000.0,
                300.0,
                6.0,
            ),
        ] {
            assert!((tone_gain(settings.clone(), in_band) - db).abs() < 0.25);
            assert!(tone_gain(settings.clone(), out_of_band).abs() < 0.1);
            assert_eq!(
                settings.output_info(info(1)).unwrap().bits_per_sample,
                Some(24)
            );
        }
    }

    #[test]
    fn eq_applies_fractional_gain_beyond_six_db() {
        let legacy = AudioTreatment {
            presence_db: -18.3,
            ..AudioTreatment::default()
        };
        assert!((tone_gain(legacy.clone(), 1500.0) + 18.3).abs() < 0.01);

        let mut bands = [None; MAX_EQ_BANDS];
        bands[0] = Some(EqBand {
            kind: EqBandKind::Bell,
            hz: 1500,
            gain_db: 16.7,
            q: 80,
            ..EqBand::default()
        });
        let editable = AudioTreatment {
            eq_bands: Some(bands),
            ..AudioTreatment::default()
        };
        assert!((tone_gain(editable, 1500.0) - 16.7).abs() < 0.01);
        assert!(AudioTreatment {
            presence_db: 24.1,
            ..legacy
        }
        .output_info(info(1))
        .is_err());
    }

    fn tone_gain(settings: AudioTreatment, frequency: f64) -> f64 {
        let input = tone(frequency, 0.1);
        let output = audition(&input, settings, 1);
        let settled = RATE as usize / 2;
        20.0 * (rms(&output[settled..]) / rms(&input[settled..])).log10()
    }

    #[test]
    fn adaptive_eq_narrows_bell_boosts_and_cuts_without_changing_centre_gain() {
        for gain_db in [-12.0, 12.0] {
            let band = EqBand {
                kind: EqBandKind::Bell,
                hz: 1500,
                gain_db,
                q: 80,
                ..EqBand::default()
            };
            let treatment_for = |band| {
                let mut bands = [None; MAX_EQ_BANDS];
                bands[0] = Some(band);
                AudioTreatment {
                    eq_bands: Some(bands),
                    ..AudioTreatment::default()
                }
            };
            let fixed = treatment_for(band);
            let adaptive = treatment_for(EqBand {
                adaptive_q: true,
                ..band
            });
            assert!((tone_gain(adaptive.clone(), 1500.0) - f64::from(gain_db)).abs() < 0.01);
            assert!(tone_gain(adaptive, 1000.0).abs() + 2.0 < tone_gain(fixed, 1000.0).abs());
        }
    }

    #[test]
    fn presence_center_and_q_change_the_native_response() {
        let legacy = AudioTreatment {
            presence_db: 6.0,
            ..AudioTreatment::default()
        };
        let shifted = AudioTreatment {
            presence_hz: 3000,
            ..legacy.clone()
        };
        let narrow = AudioTreatment {
            presence_q: 400,
            ..shifted.clone()
        };
        assert!((tone_gain(legacy, 1500.0) - 6.0).abs() < 0.01);
        assert!((tone_gain(shifted.clone(), 3000.0) - 6.0).abs() < 0.01);
        assert!((tone_gain(narrow.clone(), 3000.0) - 6.0).abs() < 0.01);
        assert!(tone_gain(shifted, 1500.0) > tone_gain(narrow, 1500.0) + 2.0);
    }

    #[test]
    fn shelf_centers_follow_the_configured_frequencies() {
        for (settings, frequency) in [
            (
                AudioTreatment {
                    bass_db: 6.0,
                    bass_hz: 480,
                    ..AudioTreatment::default()
                },
                480.0,
            ),
            (
                AudioTreatment {
                    treble_db: 6.0,
                    treble_hz: 7500,
                    ..AudioTreatment::default()
                },
                7500.0,
            ),
        ] {
            assert!((tone_gain(settings, frequency) - 3.0).abs() < 0.01);
        }
    }

    #[test]
    fn steeper_cutoffs_keep_the_same_corner_and_reject_more_outside_it() {
        let rumble = |slope| AudioTreatment {
            rumble: true,
            rumble_hz: 50,
            rumble_slope: slope,
            ..AudioTreatment::default()
        };
        let high_cut = |slope| AudioTreatment {
            high_cut_hz: 6000,
            high_cut_slope: slope,
            ..AudioTreatment::default()
        };
        let fixture = tone(110.0, 0.1);
        assert_eq!(
            audition(&fixture, rumble(0), 1),
            audition(&fixture, rumble(12), 1)
        );
        assert_eq!(
            audition(&fixture, high_cut(0), 1),
            audition(&fixture, high_cut(12), 1)
        );
        for slope in [24, 36, 48] {
            assert!((tone_gain(rumble(slope), 50.0) + 3.0103).abs() < 0.01);
            assert!((tone_gain(high_cut(slope), 6000.0) + 3.0103).abs() < 0.01);
        }
        assert!(tone_gain(rumble(48), 25.0) < tone_gain(rumble(12), 25.0) - 30.0);
        assert!(tone_gain(high_cut(48), 12000.0) < tone_gain(high_cut(12), 12000.0) - 30.0);
    }

    #[test]
    fn input_gain_drives_compression_while_output_gain_does_not() {
        let source = info(1);
        let settings = AudioTreatment {
            compressor_db: -20,
            compressor_ratio: 2.0,
            ..AudioTreatment::default()
        };
        let measure = |settings| {
            let mut processor = PreparedTreatment::preview(settings, source)
                .unwrap()
                .processor(source)
                .unwrap();
            let mut output = Vec::new();
            processor.process(&[pcm(0.05); 4096], &mut output);
            (
                processor.dynamics_detector_db().unwrap(),
                processor.compression_gain_db(),
                20.0 * (f64::from(output[4095]) / PCM_SCALE).log10(),
            )
        };
        let (detector, reduction, _) = measure(settings.clone());
        let (driven, attenuation, driven_output) = measure(AudioTreatment {
            compressor_input_db: 12,
            ..settings.clone()
        });
        let (unchanged, output_reduction, louder_output) = measure(AudioTreatment {
            gain_db: 12,
            ..settings
        });
        assert!((driven - detector - 12.0).abs() < 0.01);
        assert_eq!(unchanged, detector);
        assert_eq!(output_reduction, reduction);
        assert!(attenuation < -2.9);
        assert!((driven_output - louder_output - f64::from(attenuation)).abs() < 0.01);
    }

    #[test]
    fn compressor_meter_reports_the_latest_applied_reduction() {
        let settings = AudioTreatment {
            compressor_db: -20,
            gate_db: -30,
            ..AudioTreatment::default()
        };
        let source = info(1);
        let mut compressor = PreparedTreatment::preview(settings, source)
            .unwrap()
            .processor(source)
            .unwrap();
        let mut output = Vec::new();
        assert_eq!(compressor.compression_gain_db(), 0.0);
        compressor.process(&[pcm(0.5); 4096], &mut output);
        assert!((compressor.compression_gain_db() + 6.99).abs() < 0.01);
        compressor.process(&[pcm(0.001); 24_000], &mut output);
        assert_eq!(compressor.compression_gain_db(), 0.0);
        assert!(output.last().unwrap() < &pcm(0.001));
    }

    fn spectral_fixture() -> SpectralRepair {
        SpectralRepair {
            start_frame: u64::from(RATE) / 4,
            end_frame: u64::from(RATE) * 3 / 4,
            low_hz: 800,
            high_hz: 1250,
            amount_db: 24,
            ..SpectralRepair::default()
        }
    }

    fn with_spectral_repair(repair: SpectralRepair) -> AudioTreatment {
        let mut repairs = [const { None }; MAX_SPECTRAL_REPAIRS];
        repairs[0] = Some(repair);
        AudioTreatment {
            spectral_repairs: Some(repairs),
            ..AudioTreatment::default()
        }
    }

    #[test]
    fn channel_repair_preserves_the_other_source_channel_and_follows_a_swap() {
        let repair = SpectralRepair {
            channel: Some(RepairChannel::Right),
            ..spectral_fixture()
        };
        let settings = with_spectral_repair(repair.clone());
        let mono = tone(1000.0, 0.2);
        let input: Vec<_> = mono.iter().flat_map(|sample| [*sample, *sample]).collect();
        let output = audition(&input, settings.clone(), 2);
        let swapped = audition(
            &input,
            AudioTreatment {
                swap_channels: true,
                ..settings.clone()
            },
            2,
        );
        assert_eq!(output.iter().step_by(2).copied().collect::<Vec<_>>(), mono);
        assert_eq!(
            swapped
                .iter()
                .skip(1)
                .step_by(2)
                .copied()
                .collect::<Vec<_>>(),
            mono
        );
        let start = RATE as usize / 3 * 2;
        let end = RATE as usize / 2 * 2;
        let repaired: Vec<_> = output[start + 1..end].iter().step_by(2).copied().collect();
        assert!(rms(&repaired) < rms(&mono) * 0.07);
        assert_eq!(
            output[..repair.start_frame as usize * 2],
            input[..repair.start_frame as usize * 2]
        );
        assert_eq!(
            output[repair.end_frame as usize * 2..],
            input[repair.end_frame as usize * 2..]
        );
        assert!(settings.output_info(info(1)).is_err());
    }

    #[test]
    fn channel_eq_keeps_the_other_source_channel_untouched() {
        let signal = tone(1_000.0, 0.1);
        let input: Vec<_> = signal
            .iter()
            .flat_map(|sample| [*sample, *sample])
            .collect();
        let mut bands = [None; MAX_EQ_BANDS];
        bands[0] = Some(EqBand {
            kind: EqBandKind::Notch,
            hz: 1_000,
            q: 1500,
            channel: EqChannel::Left,
            ..EqBand::default()
        });
        let settings = AudioTreatment {
            eq_bands: Some(bands),
            ..AudioTreatment::default()
        };
        let processed = audition(&input, settings.clone(), 2);
        let left: Vec<_> = processed.iter().step_by(2).copied().collect();
        let right: Vec<_> = processed.iter().skip(1).step_by(2).copied().collect();
        assert_eq!(right, signal);
        assert!(rms(&left[6000..]) < rms(&signal) * 0.05);
        assert_eq!(
            audition(
                &input,
                AudioTreatment {
                    mono: MonoMode::Right,
                    ..settings
                },
                2
            ),
            signal
        );
    }

    #[test]
    fn dynamic_bell_only_reduces_loud_content_near_its_frequency() {
        let mut bands = [None; MAX_EQ_BANDS];
        bands[0] = Some(EqBand {
            hz: 1_000,
            q: 300,
            dynamic: Some(DynamicEq {
                spectral: false,
                threshold_db: -24.0,
                ratio: 2.0,
                amount_db: 9.0,
            }),
            ..EqBand::default()
        });
        let settings = AudioTreatment {
            eq_bands: Some(bands),
            ..AudioTreatment::default()
        };
        let quiet = tone(1_000.0, 0.015);
        assert_eq!(audition(&quiet, settings.clone(), 1), quiet);
        let off_band = tone(4_000.0, 0.5);
        let processed = audition(&off_band, settings.clone(), 1);
        assert!(rms(&processed[6000..]) > rms(&off_band) * 0.97);
        let loud = tone(1_000.0, 0.5);
        let reduced = audition(&loud, settings, 1);
        assert!(rms(&reduced[6000..]) < rms(&loud) * 0.4);
    }

    #[test]
    fn dynamic_eq_ratio_sets_the_in_band_level_slope() {
        for (amount_db, quiet, loud) in [(12.0, 0.13, 0.26), (-12.0, 0.027, 0.054)] {
            let quiet = tone(1_000.0, quiet);
            let loud = tone(1_000.0, loud);
            let recipe = |ratio| {
                let mut bands = [None; MAX_EQ_BANDS];
                bands[0] = Some(EqBand {
                    hz: 1_000,
                    q: 300,
                    dynamic: Some(DynamicEq {
                        spectral: false,
                        threshold_db: -24.0,
                        amount_db,
                        ratio,
                    }),
                    ..EqBand::default()
                });
                AudioTreatment {
                    eq_bands: Some(bands),
                    ..AudioTreatment::default()
                }
            };
            assert_eq!(audition(&quiet, recipe(1.0), 1), quiet);
            assert_eq!(audition(&loud, recipe(1.0), 1), loud);
            for ratio in [2.0, 4.0] {
                let quiet_rms = rms(&audition(&quiet, recipe(ratio), 1)[18000..]);
                let loud_rms = rms(&audition(&loud, recipe(ratio), 1)[18000..]);
                let expected = 2.0_f64.powf(1.0 / f64::from(ratio));
                assert!(
                    (loud_rms / quiet_rms - expected).abs() < 0.08,
                    "{amount_db}, {ratio}: {loud_rms}/{quiet_rms}"
                );
            }
        }
    }

    #[test]
    fn upward_dynamic_bell_lifts_quiet_in_band_audio_and_leaves_loud_audio_alone() {
        let mut bands = [None; MAX_EQ_BANDS];
        bands[0] = Some(EqBand {
            hz: 1_000,
            q: 300,
            dynamic: Some(DynamicEq {
                spectral: false,
                threshold_db: -24.0,
                ratio: 2.0,
                amount_db: -9.0,
            }),
            ..EqBand::default()
        });
        let settings = AudioTreatment {
            eq_bands: Some(bands),
            ..AudioTreatment::default()
        };
        let quiet = tone(1_000.0, 0.012);
        let quiet_boost = audition(&quiet, settings.clone(), 1);
        assert!(rms(&quiet_boost[12000..]) > rms(&quiet[12000..]) * 1.35);
        assert!(rms(&quiet_boost[12000..]) < rms(&quiet[12000..]) * 2.83);
        let loud = tone(1_000.0, 0.5);
        assert_eq!(audition(&loud, settings.clone(), 1)[12000..], loud[12000..]);
        let off_band = tone(4_000.0, 0.012);
        let lifted = audition(&off_band, settings.clone(), 1);
        assert!(rms(&lifted[12000..]) < rms(&off_band[12000..]) * 1.04);
        let silence = vec![0; quiet.len()];
        assert_eq!(audition(&silence, settings, 1), silence);
    }

    #[test]
    fn dynamic_eq_moves_both_ways_on_every_filter_shape() {
        let cases = [
            (EqBandKind::Low, 520.0, 0.0, 80),
            (EqBandKind::Bass, 250.0, -3.0, 80),
            (EqBandKind::Bell, 1_000.0, 3.0, 300),
            (EqBandKind::Notch, 1_070.0, 0.0, 500),
            (EqBandKind::Treble, 4_000.0, 3.0, 80),
            (EqBandKind::High, 2_000.0, 0.0, 80),
        ];
        for (kind, frequency, gain_db, q) in cases {
            let recipe = |amount_db: Option<f32>| {
                let mut bands = [None; MAX_EQ_BANDS];
                bands[0] = Some(EqBand {
                    kind,
                    hz: 1_000,
                    gain_db,
                    q,
                    dynamic: amount_db.map(|amount_db| DynamicEq {
                        spectral: false,
                        threshold_db: -24.0,
                        ratio: 2.0,
                        amount_db,
                    }),
                    ..EqBand::default()
                });
                AudioTreatment {
                    eq_bands: Some(bands),
                    ..AudioTreatment::default()
                }
            };
            let quiet = tone(frequency, 0.012);
            let loud = tone(frequency, 0.55);
            let power = |input: &[i32], amount| rms(&audition(input, recipe(amount), 1)[12000..]);
            let quiet_static = power(&quiet, None);
            let loud_static = power(&loud, None);
            assert!(power(&quiet, Some(-9.0)) > quiet_static * 1.1, "{kind:?}");
            assert!(power(&loud, Some(9.0)) < loud_static * 0.9, "{kind:?}");
            assert!(
                (power(&loud, Some(-9.0)) / loud_static - 1.0).abs() < 0.01,
                "{kind:?}"
            );
            assert!(
                (power(&quiet, Some(9.0)) / quiet_static - 1.0).abs() < 0.01,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn added_eq_bands_and_independent_bypass_affect_native_audio() {
        let mut bands = [None; MAX_EQ_BANDS];
        bands[0] = Some(EqBand {
            id: Some(7),
            kind: EqBandKind::Bell,
            hz: 1000,
            gain_db: -6.0,
            q: 300,
            ..EqBand::default()
        });
        bands[1] = Some(EqBand {
            id: Some(8),
            kind: EqBandKind::Notch,
            hz: 6000,
            gain_db: 0.0,
            q: 1500,
            ..EqBand::default()
        });
        let settings = AudioTreatment {
            eq_bands: Some(bands),
            ..AudioTreatment::default()
        };
        assert!((tone_gain(settings.clone(), 1000.0) + 6.0).abs() < 0.2);
        assert!(tone_gain(settings.clone(), 6000.0) < -36.0);
        bands[1].as_mut().unwrap().bypassed = true;
        let bypassed = AudioTreatment {
            eq_bands: Some(bands),
            ..settings
        };
        assert!(tone_gain(bypassed, 6000.0).abs() < 0.05);
        let legacy = AudioTreatment {
            presence_db: -6.0,
            presence_hz: 1000,
            eq_bypassed: BYPASS_BELL,
            ..AudioTreatment::default()
        };
        assert!(!legacy.is_active());
        assert!(tone_gain(legacy, 1000.0).abs() < 0.01);
    }

    #[test]
    fn audition_band_and_preview_attenuation_are_separate_from_saved_settings() {
        let source = info(1);
        let prepared = PreparedTreatment::preview(AudioTreatment::default(), source).unwrap();
        let isolated = prepared.clone().with_preview_monitor(
            Some(PreviewMonitor::Band {
                channel: EqChannel::Stereo,
                low_hz: 800,
                high_hz: 1250,
            }),
            None,
        );
        let attenuated = prepared.clone().with_preview_monitor(None, Some(-6.0));
        let middle = RATE as usize / 3;
        let mut output = Vec::new();
        for (frequency, min, max) in [(1000.0, 0.95, 1.05), (6000.0, 0.0, 0.015)] {
            let input = tone(frequency, 0.2);
            isolated
                .processor(source)
                .unwrap()
                .process(&input, &mut output);
            let ratio = rms(&output[middle..]) / rms(&input[middle..]);
            assert!((min..max).contains(&ratio), "{frequency} Hz ratio {ratio}");
            attenuated
                .processor(source)
                .unwrap()
                .process(&input, &mut output);
            assert!((rms(&output[middle..]) / rms(&input[middle..]) - 0.5012).abs() < 0.001);
        }
        assert_eq!(prepared.settings(), isolated.settings());
        assert!(!prepared.same_preview(&isolated));
        assert!(!prepared.same_preview(&attenuated));
    }

    #[test]
    fn repair_monitor_subtracts_aligned_pcm_and_isolates_the_requested_channel() {
        let source = info(2);
        let prepared = PreparedTreatment::preview(AudioTreatment::default(), source).unwrap();
        let dry = [12_000, -40_000, 100_000, 18_000, 7_000, 16_000];
        let repaired = [2_000, -40_000, 50_000, -2_000, 7_000, 16_000];
        let mut output = Vec::new();
        for (channel, expected) in [
            (None, [10_000, 0, 50_000, 20_000, 0, 0]),
            (Some(EqChannel::Right), [0, 0, 20_000, 20_000, 0, 0]),
        ] {
            prepared
                .clone()
                .with_preview_monitor(Some(PreviewMonitor::RepairDifference { channel }), None)
                .processor(source)
                .unwrap()
                .process_repaired_for_playback(&dry, &repaired, &mut output);
            assert_eq!(output, expected);
        }
        prepared
            .with_preview_monitor(
                Some(PreviewMonitor::Channel {
                    channel: EqChannel::Left,
                }),
                None,
            )
            .processor(source)
            .unwrap()
            .process_for_playback(&dry, &mut output);
        assert_eq!(output, [12_000, 12_000, 100_000, 100_000, 7_000, 7_000]);
    }

    #[test]
    fn repair_monitors_keep_source_lane_identity_through_a_stereo_swap() {
        let source = info(2);
        let settings = AudioTreatment {
            swap_channels: true,
            ..AudioTreatment::default()
        };
        let prepared = PreparedTreatment::preview(settings, source).unwrap();
        let dry = [100_000, 24_000, 20_000, 90_000];
        let repaired = [70_000, 24_000, 8_000, 64_000];
        let monitor = |mode| {
            let mut output = Vec::new();
            prepared
                .clone()
                .with_preview_monitor(Some(mode), None)
                .processor(source)
                .unwrap()
                .process_repaired_for_playback(&dry, &repaired, &mut output);
            output
        };
        assert_eq!(
            monitor(PreviewMonitor::Normal),
            [24_000, 70_000, 64_000, 8_000]
        );
        assert_eq!(
            monitor(PreviewMonitor::Channel {
                channel: EqChannel::Left
            }),
            [70_000, 70_000, 8_000, 8_000]
        );
        assert_eq!(
            monitor(PreviewMonitor::Channel {
                channel: EqChannel::Right
            }),
            [24_000, 24_000, 64_000, 64_000]
        );
        assert_eq!(
            monitor(PreviewMonitor::RepairDifference { channel: None }),
            [0, 30_000, 26_000, 12_000]
        );
        assert_eq!(
            monitor(PreviewMonitor::RepairDifference {
                channel: Some(EqChannel::Left)
            }),
            [30_000, 30_000, 12_000, 12_000]
        );
        assert_eq!(
            monitor(PreviewMonitor::RepairDifference {
                channel: Some(EqChannel::Right)
            }),
            [0, 0, 26_000, 26_000]
        );
    }

    #[test]
    fn spectral_repair_attenuates_its_band_in_its_time_span_only() {
        let repair = spectral_fixture();
        let settings = with_spectral_repair(repair.clone());
        let input: Vec<_> = tone(1000.0, 0.2)
            .into_iter()
            .zip(tone(6000.0, 0.2))
            .flat_map(|(inside, outside)| [inside, outside])
            .collect();
        assert!(settings.is_active());
        assert!(!settings.needs_measurement());
        let output = audition(&input, settings.clone(), 2);
        let start = repair.start_frame as usize * 2;
        let end = repair.end_frame as usize * 2;
        assert_eq!(output[..start], input[..start]);
        assert_eq!(output[end..], input[end..]);
        assert!((f64::from(output[start + 1]) - f64::from(input[start + 1])).abs() < 10_000.0);

        let settled = start + RATE as usize / 4..end - RATE as usize / 4;
        for (channel, expected_db) in [(0, -24.0), (1, 0.0)] {
            let power = |samples: &[i32]| {
                samples[settled.clone()]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|frame| (f64::from(frame[channel]) / PCM_SCALE).powi(2))
                    .sum::<f64>()
            };
            let gain_db = 10.0 * (power(&output) / power(&input)).log10();
            assert!((gain_db - expected_db).abs() < 0.04, "{gain_db}");
        }
    }

    #[test]
    fn spectral_repair_validates_source_coordinates_and_keeps_legacy_drafts() {
        let repair = spectral_fixture();
        for invalid in [
            SpectralRepair {
                start_frame: repair.end_frame,
                ..repair.clone()
            },
            SpectralRepair {
                end_frame: u64::from(RATE) + 1,
                ..repair.clone()
            },
            SpectralRepair {
                low_hz: 19,
                ..repair.clone()
            },
            SpectralRepair {
                high_hz: repair.low_hz + 19,
                ..repair.clone()
            },
            SpectralRepair {
                high_hz: 18_000,
                ..repair.clone()
            },
            SpectralRepair {
                amount_db: 37,
                ..repair.clone()
            },
        ] {
            assert!(with_spectral_repair(invalid)
                .output_info(SourceInfo {
                    sample_rate: 32_000,
                    ..info(1)
                })
                .is_err());
        }
        assert_eq!(AudioTreatment::default().spectral_repairs, None);
        assert_eq!(
            with_spectral_repair(repair)
                .output_info(info(1))
                .unwrap()
                .bits_per_sample,
            Some(24)
        );
    }

    #[test]
    fn spectral_repair_matches_flac_export_when_preview_starts_mid_edit() {
        use crate::{render_treated_file, FrameRange, OutputFormat, PreviewDecoder, RenderSegment};

        let rate = u64::from(RATE);
        let settings = with_spectral_repair(SpectralRepair {
            start_frame: rate / 2,
            end_frame: rate * 3 / 2,
            ..spectral_fixture()
        });
        let source = SourceInfo {
            frames: rate * 2,
            ..info(1)
        };
        let prepared = PreparedTreatment::preview(settings, source).unwrap();
        let start = rate * 3 / 4;
        let end = rate * 7 / 4;
        let warmup = prepared.preview_start(start, RATE);
        assert!(warmup > 0 && warmup < start);
        let mut decoder = PreviewDecoder::open(test_audio(0.2, 1000.0), warmup, || false).unwrap();
        let mut processor = prepared.processor_at(source, warmup).unwrap();
        let mut preview = Vec::new();
        let mut chunk = Vec::new();
        while let Some(block) = decoder.next_block(|| false).unwrap() {
            processor.process(block, &mut chunk);
            preview.extend_from_slice(&chunk);
        }

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("repaired.flac");
        render_treated_file(
            test_audio(0.2, 1000.0),
            &[RenderSegment {
                range: FrameRange { start, end },
                output: path.clone(),
            }],
            OutputFormat::Flac,
            prepared,
            || false,
            |_| {},
            |output| {
                File::options()
                    .read(true)
                    .write(true)
                    .create_new(true)
                    .open(output)
            },
        )
        .unwrap();
        let mut export = Recording::open(File::open(path).unwrap()).unwrap();
        let mut rendered = Vec::new();
        while let Some(block) = export.next(&mut || false).unwrap() {
            rendered.extend_from_slice(block);
        }
        assert_eq!(rendered.len(), (end - start) as usize);
        for (actual, preview) in rendered.iter().zip(&preview[(start - warmup) as usize..]) {
            assert!((i64::from(*actual) - i64::from(*preview)).abs() < 256);
        }
        assert!(
            rms(&rendered[..RATE as usize / 4]) < rms(&rendered[7 * RATE as usize / 8..]) * 0.07
        );
    }

    #[test]
    fn stereo_mapping_precedes_mono_selection_and_preserves_frame_count() {
        let stereo = [pcm(0.25), pcm(0.5), pcm(-0.5), pcm(0.0)];
        let swap = AudioTreatment {
            swap_channels: true,
            polarity: Polarity::Left,
            ..AudioTreatment::default()
        };
        assert_eq!(
            audition(&stereo, swap.clone(), 2),
            [pcm(-0.5), pcm(0.25), 0, pcm(-0.5)]
        );
        assert_eq!(
            audition(
                &stereo,
                AudioTreatment {
                    mono: MonoMode::Left,
                    ..swap
                },
                2
            ),
            [pcm(-0.5), 0]
        );
        let field = AudioTreatment {
            stereo_width: -100,
            balance: 100,
            ..AudioTreatment::default()
        };
        assert_eq!(audition(&stereo, field, 2), [0, pcm(0.375), 0, pcm(-0.25)]);
    }

    #[test]
    fn dynamics_attenuate_both_channels_and_preview_ceiling_preserves_balance() {
        let compressor = AudioTreatment {
            compressor_db: -18,
            compressor_ratio: 4.0,
            ..AudioTreatment::default()
        };
        let loud = [pcm(0.6), pcm(0.3)].repeat(RATE as usize);
        let compressed = audition(&loud, compressor, 2);
        let pair = &compressed[compressed.len() - 2..];
        assert!((0.17..0.20).contains(&(f64::from(pair[0]) / PCM_SCALE)));
        assert!((pair[0] - pair[1] * 2).abs() <= 1);

        let expander = AudioTreatment {
            gate_db: -40,
            gate_reduction_db: 18,
            ..AudioTreatment::default()
        };
        let quiet = [pcm(0.001), pcm(0.0005)].repeat(RATE as usize);
        let expanded = audition(&quiet, expander, 2);
        let pair = &expanded[expanded.len() - 2..];
        assert!((f64::from(pair[0]) / f64::from(quiet[0]) - db_gain(-18.0)).abs() < 0.001);
        assert!((pair[0] - pair[1] * 2).abs() <= 1);

        let boost = AudioTreatment {
            gain_db: 12,
            ..AudioTreatment::default()
        };
        let limited = audition(&loud[..2], boost, 2);
        assert_eq!(limited[0], pcm(db_gain(CEILING_DBTP)));
        assert!((limited[0] - limited[1] * 2).abs() <= 4);
    }

    #[test]
    fn stateful_effects_are_packet_independent_and_seek_preroll_settles() {
        let settings = AudioTreatment {
            dc_hz: 2,
            high_cut_hz: 8000,
            compressor_db: -24,
            gate_db: -48,
            ..AudioTreatment::default()
        };
        let source = info(1);
        let prepared = PreparedTreatment::preview(settings, source).unwrap();
        let input = tone(275.0, 0.4).repeat(4);
        let mut continuous = Vec::new();
        prepared
            .processor(source)
            .unwrap()
            .process(&input, &mut continuous);
        let mut split = prepared.processor(source).unwrap();
        let mut block = Vec::new();
        let mut joined = Vec::new();
        for samples in input.chunks(711) {
            split.process(samples, &mut block);
            joined.extend_from_slice(&block);
        }
        assert_eq!(joined, continuous);
        let start = 3 * u64::from(RATE);
        let head = prepared.preview_start(start, RATE) as usize;
        let skip = start as usize - head;
        let mut seek = prepared.processor(source).unwrap();
        seek.process(&input[head..], &mut block);
        assert_eq!(block.len() - skip, continuous.len() - start as usize);
        assert!(block[skip..]
            .iter()
            .zip(&continuous[start as usize..])
            .all(|(a, b)| a.abs_diff(*b) <= 64));
    }

    #[test]
    fn hum_filter_reduces_its_frequency_and_retains_history_across_blocks() {
        let settings = AudioTreatment {
            hum: HumFilter::Hz50,
            ..AudioTreatment::default()
        };
        let mut recording = Recording::open(test_audio(0.4, 50.0)).unwrap();
        let prepared = prepare_treatment(test_audio(0.4, 50.0), settings, || false).unwrap();
        let mut processor = prepared.processor(recording.info()).unwrap();
        let mut position = 0;
        let mut processed = Vec::new();
        while let Some(block) = recording.next(&mut || false).unwrap() {
            processor.process(block, &mut processed);
            if position > u64::from(RATE) {
                assert!(processed
                    .iter()
                    .all(|sample| sample.unsigned_abs() < 250_000));
            }
            position += block.len() as u64;
        }
        assert_eq!(position, u64::from(RATE) * 2);
    }
}
