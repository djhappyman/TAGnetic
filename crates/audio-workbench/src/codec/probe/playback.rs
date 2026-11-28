//! Analysis uses decoded playback packets on the worker, never on the device callback.
use super::{
    centered, interleaved, overlap, probe_fft_size, spectrum_views, with_spectrum, MediaError,
    SampleLevels, SourceInfo, SpectralEqResponse, TreatmentProbe, TreatmentProbeOptions,
    REDUCTION_POINTS,
};
use crate::{AudioTreatment, FrameRange};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_HISTORY_SAMPLES: usize = 2_097_152;

#[derive(Clone, Default)]
pub struct PlaybackReadings {
    pub reduction: f32,
    pub detector: Option<f32>,
    pub gate_reduction: f32,
    pub mix: Vec<f32>,
    pub eq_detectors: Vec<Option<f32>>,
    pub overload: bool,
    pub eq_input_peak: Option<f32>,
    pub spectral_response: Vec<SpectralEqResponse>,
}

struct Packet {
    start: u64,
    end: u64,
    dry: Vec<i32>,
    wet: Vec<i32>,
    readings: PlaybackReadings,
    revision: u64,
}

#[derive(Default)]
pub struct PlaybackHistory {
    requested: Option<Instant>,
    layout: Option<(SourceInfo, SourceInfo)>,
    treatment: AudioTreatment,
    revision: u64,
    producing: bool,
    cached_loop: Option<crate::FrameRange>,
    packets: VecDeque<Arc<Packet>>,
    sample_count: usize,
    last_read: Option<u64>,
}

pub struct PlaybackProbeWindow {
    frame: u64,
    rate: u32,
    dry_channels: usize,
    wet_channels: usize,
    span: FrameRange,
    meter_range: FrameRange,
    packets: Vec<Arc<Packet>>,
    readings: PlaybackReadings,
    reduction: Vec<f32>,
    gate: Option<Vec<f32>>,
}

impl PlaybackHistory {
    fn footprint(packet: &Packet) -> usize {
        packet.dry.len()
            + packet.wet.len()
            + packet
                .readings
                .spectral_response
                .iter()
                .map(|trace| trace.gains_db.len())
                .sum::<usize>()
    }

    pub fn set_producing(&mut self, producing: bool) {
        self.producing = producing;
    }

    pub fn producing(&self) -> bool {
        self.producing
    }

    pub fn retain_cached_loop(&mut self, start: u64, end: u64) {
        self.cached_loop = Some(crate::FrameRange { start, end });
    }

    pub fn wanted(&self) -> bool {
        self.cached_loop.is_some()
            || self
                .requested
                .is_some_and(|time| time.elapsed() < Duration::from_secs(2))
    }

    pub fn push(
        &mut self,
        start: u64,
        layout: (SourceInfo, SourceInfo),
        treatment: AudioTreatment,
        dry: &[i32],
        wet: &[i32],
        readings: PlaybackReadings,
    ) {
        if !self.wanted() {
            return;
        }
        let channels = usize::from(layout.0.channels);
        let wet_channels = usize::from(layout.1.channels);
        let frames = (dry.len() / channels).min(wet.len() / wet_channels);
        let range = self.cached_loop.map_or(
            (frames != 0).then_some(crate::FrameRange {
                start,
                end: start + frames as u64,
            }),
            |loop_range| overlap(start, start + frames as u64, loop_range),
        );
        let Some(range) = range else { return };
        let dry = &dry[interleaved(range, start, channels)];
        let wet = &wet[interleaved(range, start, wet_channels)];
        let start = range.start;
        if self.layout != Some(layout) || self.packets.back().is_some_and(|last| last.end != start)
        {
            self.packets.clear();
            self.sample_count = 0;
            self.last_read = None;
        }
        self.layout = Some(layout);
        if self.treatment != treatment {
            self.revision = self.revision.wrapping_add(1);
            self.treatment = treatment;
        }
        let end = range.end;
        let packet = Packet {
            start,
            end,
            dry: dry.to_vec(),
            wet: wet.to_vec(),
            readings,
            revision: self.revision,
        };
        self.sample_count += Self::footprint(&packet);
        self.packets.push_back(Arc::new(packet));
        let oldest = self.cached_loop.map_or_else(
            || end.saturating_sub(u64::from(layout.0.sample_rate) * 2),
            |range| range.start,
        );
        while self
            .packets
            .front()
            .is_some_and(|first| first.end <= oldest || self.sample_count > MAX_HISTORY_SAMPLES)
        {
            let packet = self
                .packets
                .pop_front()
                .expect("first playback packet exists");
            self.sample_count -= Self::footprint(&packet);
        }
    }

    pub fn take(
        &mut self,
        frame: u64,
        treatment: Option<&AudioTreatment>,
    ) -> Option<PlaybackProbeWindow> {
        self.requested = Some(Instant::now());
        let (input, output) = self.layout?;
        if frame >= input.frames {
            return None;
        }
        let first = self.packets.front()?.start;
        let last = self.packets.back()?.end;
        let width = u64::from(live_fft_size(input.sample_rate));
        let desired = centered(frame, width, input.frames);
        let audible = self
            .packets
            .iter()
            .find(|packet| (packet.start..packet.end).contains(&frame))?;
        // Dynamics-only callers omit the recipe and rely on the stream's
        // measurements. EQ readings also need the caller's matching recipe.
        let same_eq_recipe = treatment.is_some_and(|settings| self.treatment == *settings)
            && audible.revision == self.revision;
        let treatment = treatment.unwrap_or(&self.treatment);
        let mut readings = if same_eq_recipe {
            audible.readings.clone()
        } else {
            // Scalar readings still describe the audible packet during a
            // retune. Per-band readings belong only to the matching recipe.
            PlaybackReadings {
                detector: audible.readings.detector,
                overload: audible.readings.overload,
                ..PlaybackReadings::default()
            }
        };
        // A playback worker can be slightly behind the right side of a centred
        // FFT window. Use the available adjacent frames rather than seeking.
        let span = overlap(first, last, desired)?;
        let available = self
            .cached_loop
            .map_or(input.frames, |range| range.end - range.start);
        if span.end - span.start < width.min(available) / 2 {
            return None;
        }
        let compressor = treatment.compressor_active() || audible.readings.reduction != 0.0;
        let gate_enabled = treatment.gate_db != 0 || audible.readings.gate_reduction != 0.0;
        let history = frame.saturating_sub(u64::from(input.sample_rate) * 3 / 4);
        let step = (frame + 1 - history).div_ceil(REDUCTION_POINTS as u64);
        let mut reduction = if compressor {
            Vec::with_capacity(REDUCTION_POINTS)
        } else {
            Vec::new()
        };
        let mut gate = gate_enabled.then(|| Vec::with_capacity(REDUCTION_POINTS));
        let mut at = history.max(first);
        let meter_start = frame
            .saturating_sub(u64::from(input.sample_rate) / 30)
            .max(span.start);
        let meter_range = FrameRange {
            start: meter_start,
            end: frame + 1,
        };
        let since = self
            .last_read
            .filter(|previous| *previous <= frame)
            .unwrap_or(meter_start);
        self.last_read = Some(frame);
        let mut overload = false;
        let mut eq_input_peak = None::<f32>;
        let mut packets = Vec::new();
        for packet in &self.packets {
            if packet.start >= span.end {
                break;
            }
            if packet.end > span.start {
                packets.push(Arc::clone(packet));
            }
            if packet.end > meter_start
                && packet.start <= frame
                && packet.revision == audible.revision
            {
                if let Some(peak) = packet.readings.eq_input_peak {
                    eq_input_peak = Some(eq_input_peak.map_or(peak, |previous| previous.max(peak)));
                }
            }
            if packet.end > since && packet.start <= frame {
                overload |= packet.readings.overload;
            }
            if compressor || gate_enabled {
                while at >= packet.start && at < packet.end && at <= frame {
                    if compressor {
                        reduction.push(packet.readings.reduction);
                    }
                    if let Some(gate) = &mut gate {
                        gate.push(packet.readings.gate_reduction);
                    }
                    at += step;
                }
            }
        }
        // The history stride can end before the packet at the playhead.
        // Match its latest point to the same audible frame as the detector.
        if let Some(last) = reduction.last_mut() {
            *last = audible.readings.reduction;
        }
        if let Some(last) = gate.as_mut().and_then(|trace| trace.last_mut()) {
            *last = audible.readings.gate_reduction;
        }
        readings.overload |= overload;
        readings.eq_input_peak = eq_input_peak;
        Some(PlaybackProbeWindow {
            frame,
            rate: input.sample_rate,
            dry_channels: usize::from(input.channels),
            wet_channels: usize::from(output.channels),
            span,
            meter_range,
            packets,
            readings,
            reduction,
            gate,
        })
    }
}

fn live_fft_size(rate: u32) -> u32 {
    probe_fft_size(rate) / 2
}

fn smooth_display_trace(levels: &mut [f32]) {
    let Some(&first) = levels.first() else {
        return;
    };
    let mut left = first;
    for index in 1..levels.len().saturating_sub(1) {
        let center = levels[index];
        levels[index] = 0.76 * center + 0.12 * (left + levels[index + 1]);
        left = center;
    }
}

impl PlaybackProbeWindow {
    pub fn analyze(
        self,
        options: TreatmentProbeOptions,
        mut stopped: impl FnMut() -> bool,
    ) -> Result<TreatmentProbe, MediaError> {
        // Decoded packet references were acquired under the history lock. PCM
        // inspection and the optional FFT use them on the analysis worker.
        let frames = (self.span.end - self.span.start) as usize;
        let mut spectrum_samples = options.spectrum.then(|| {
            (
                Vec::with_capacity(frames * self.dry_channels),
                Vec::with_capacity(frames * self.wet_channels),
            )
        });
        let mut input_levels = SampleLevels::default();
        let mut output_levels = SampleLevels::default();
        let mut output_peak = 0_u32;
        let mut stereo_peaks = [0_u32; 2];
        for packet in &self.packets {
            let span = FrameRange {
                start: packet.start.max(self.span.start),
                end: packet.end.min(self.span.end),
            };
            let dry = &packet.dry[interleaved(span, packet.start, self.dry_channels)];
            let wet = &packet.wet[interleaved(span, packet.start, self.wet_channels)];
            input_levels.extend(dry);
            output_levels.extend(wet);
            if let Some((dry_samples, wet_samples)) = &mut spectrum_samples {
                dry_samples.extend_from_slice(dry);
                wet_samples.extend_from_slice(wet);
            }
            if let Some(part) = overlap(packet.start, packet.end, self.meter_range) {
                let samples = &packet.wet[interleaved(part, packet.start, self.wet_channels)];
                if self.wet_channels == 2 {
                    for &[left, right] in samples.as_chunks::<2>().0 {
                        stereo_peaks[0] = stereo_peaks[0].max(left.unsigned_abs());
                        stereo_peaks[1] = stereo_peaks[1].max(right.unsigned_abs());
                    }
                } else {
                    for sample in samples {
                        output_peak = output_peak.max(sample.unsigned_abs());
                    }
                }
            }
        }
        let (input, input_peak) = input_levels.db();
        let (output, _) = output_levels.db();
        let peak_db = |sample| super::amplitude_db(f64::from(sample) / f64::from(super::PCM_SCALE));
        let (mut original, mut treated, mut frequencies) = (Vec::new(), Vec::new(), Vec::new());
        if let Some((dry, wet)) = spectrum_samples {
            with_spectrum(live_fft_size(self.rate) as usize, self.rate, |spectrum| {
                (original, treated) = spectrum_views(
                    spectrum,
                    (&dry, self.dry_channels),
                    (&wet, self.wet_channels),
                    true,
                    options.spectrum_view,
                    &mut stopped,
                )?;
                smooth_display_trace(&mut original);
                smooth_display_trace(&mut treated);
                frequencies = spectrum.frequencies.clone();
                Ok::<(), MediaError>(())
            })?;
        }
        Ok(TreatmentProbe {
            frequencies,
            original,
            treated,
            reduction: self.reduction,
            input,
            output,
            input_peak,
            eq_input_peak: self.readings.eq_input_peak.unwrap_or(input_peak),
            output_peak: peak_db(output_peak.max(stereo_peaks[0]).max(stereo_peaks[1])),
            output_overload: self.readings.overload,
            from_playback: true,
            playback_frame: Some(self.frame),
            output_channel_peaks: (self.wet_channels == 2).then(|| stereo_peaks.map(peak_db)),
            detector: self.readings.detector,
            gate_reduction: self.gate,
            dynamic_eq_mix: self.readings.mix,
            spectral_response: self.readings.spectral_response,
            dynamic_eq_detectors: self.readings.eq_detectors,
            eq_threshold_learning: true,
            upward_eq: true,
            dynamic_all_shapes: true,
            dynamic_ratio: true,
            spectral_eq: true,
            spectrogram: None,
            spectrogram_start: None,
            spectrogram_end: None,
            spectrogram_channel: None,
            spectrogram_treated: None,
            spectrogram_waveform: None,
            spectrogram_difference: None,
            spectrogram_detail: None,
            spectrogram_focus: None,
            spectrogram_window_frames: None,
            spectrogram_left: None,
            spectrogram_right: None,
            spectrogram_left_waveform: None,
            spectrogram_right_waveform: None,
            spectrogram_clicks: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meters_follow_the_trimmed_signal_and_cached_loop() {
        let source = SourceInfo {
            sample_rate: 48_000,
            channels: 1,
            frames: 150_000,
            bits_per_sample: Some(24),
        };
        let settings = AudioTreatment {
            eq_input_db: -18.0,
            ..AudioTreatment::default()
        };
        let mut processor = crate::PreparedTreatment::preview(settings.clone(), source)
            .unwrap()
            .processor(source)
            .unwrap();
        let mut history = PlaybackHistory::default();
        history.retain_cached_loop(1_000, 145_000);
        let input = vec![1_000_000_000; 2_000];
        let mut output = Vec::new();
        for frame in (0..146_000).step_by(2_000) {
            let readings = processor.process_for_playback(&input, &mut output);
            history.push(
                frame,
                (source, source),
                settings.clone(),
                &input,
                &output,
                readings,
            );
        }
        assert!(!history.producing());
        for recipe in [Some(&settings), None] {
            for frame in [144_000, 1_000] {
                let probe = history
                    .take(frame, recipe)
                    .unwrap()
                    .analyze(TreatmentProbeOptions::default(), || false)
                    .unwrap();
                assert!((probe.eq_input_peak - probe.input_peak + 18.0).abs() < 0.01);
                assert!((probe.output_peak - probe.eq_input_peak).abs() < 0.01);
            }
        }
    }

    #[test]
    fn live_spectrum_uses_audible_packets_during_a_treatment_change() {
        let input = SourceInfo {
            sample_rate: 48_000,
            channels: 1,
            frames: 48_000,
            bits_per_sample: Some(16),
        };
        let mut history = PlaybackHistory::default();
        let dry = vec![1_000_000_000; 4096];
        let wet = vec![500_000_000; dry.len()];
        let recipe = AudioTreatment::default();
        let changed = AudioTreatment {
            eq_output_db: -6.0,
            ..recipe.clone()
        };
        assert!(history.take(0, Some(&recipe)).is_none());
        history.push(
            0,
            (input, input),
            recipe.clone(),
            &dry,
            &wet,
            PlaybackReadings {
                mix: vec![0.3],
                eq_detectors: vec![Some(-12.0)],
                ..PlaybackReadings::default()
            },
        );
        history.push(
            4096,
            (input, input),
            changed.clone(),
            &dry,
            &wet,
            PlaybackReadings {
                overload: true,
                mix: vec![0.7],
                eq_detectors: vec![Some(-18.0)],
                ..PlaybackReadings::default()
            },
        );
        for (frame, settings) in [(3000, changed.clone()), (5000, recipe)] {
            let older = history
                .take(frame, Some(&settings))
                .unwrap()
                .analyze(
                    TreatmentProbeOptions {
                        spectrum: true,
                        ..TreatmentProbeOptions::default()
                    },
                    || false,
                )
                .unwrap();
            assert!(older.from_playback && !older.frequencies.is_empty());
            assert!(older.dynamic_eq_mix.is_empty() && older.dynamic_eq_detectors.is_empty());
            assert!((older.input - older.output - 6.0206).abs() < 0.001);
        }
        let result = history
            .take(5000, Some(&changed))
            .unwrap()
            .analyze(
                TreatmentProbeOptions {
                    spectrum: true,
                    spectrum_view: super::super::SpectrumView::After,
                    ..TreatmentProbeOptions::default()
                },
                || false,
            )
            .unwrap();
        assert!(result.from_playback);
        assert!(result.output_overload);
        assert!(result.original.is_empty() && !result.treated.is_empty());
        assert_eq!(result.dynamic_eq_mix, [0.7]);
        assert_eq!(result.dynamic_eq_detectors, [Some(-18.0)]);
        assert!((result.input - result.output - 6.0206).abs() < 0.001);
        history.push(
            12_288,
            (input, input),
            changed.clone(),
            &dry,
            &wet,
            PlaybackReadings::default(),
        );
        assert!(history.take(5000, Some(&changed)).is_none());
    }

    #[test]
    fn dynamics_meter_uses_audible_packet_and_keeps_exact_stereo_levels() {
        let source = SourceInfo {
            sample_rate: 48_000,
            channels: 2,
            frames: 48_000,
            bits_per_sample: Some(24),
        };
        let treatment = AudioTreatment {
            compressor_enabled: Some(true),
            compressor_db: -18,
            gate_db: -42,
            ..AudioTreatment::default()
        };
        let mut history = PlaybackHistory::default();
        assert!(history.take(0, None).is_none());
        let dry = [1_000_000_000, 700_000_000].repeat(4096);
        let previous_wet = [300_000_000, 150_000_000].repeat(4096);
        let mut wet = [500_000_000, 200_000_000].repeat(4096);
        // A peak after the playhead belongs to the RMS window, but not to the
        // meter interval. The meter must never report that future peak.
        wet[2] = i32::MIN;
        for (start, wet, reduction, gate) in
            [(0, &previous_wet, -3.0, -16.0), (4096, &wet, -7.0, -2.0)]
        {
            history.push(
                start,
                (source, source),
                treatment.clone(),
                &dry,
                wet,
                PlaybackReadings {
                    detector: Some(-12.0),
                    reduction,
                    gate_reduction: gate,
                    mix: vec![0.7],
                    eq_input_peak: Some(-21.0),
                    ..PlaybackReadings::default()
                },
            );
        }
        let meter = history.take(4096, None).unwrap();
        let spectrum = history.take(4096, Some(&treatment)).unwrap();
        // Seeking replaces the shared history. In-flight analysis still uses
        // the exact packets captured for its request.
        history.push(
            16_384,
            (source, source),
            treatment.clone(),
            &dry,
            &wet,
            PlaybackReadings::default(),
        );
        assert!(history.take(4096, None).is_none());
        let meter = meter
            .analyze(TreatmentProbeOptions::default(), || false)
            .unwrap();
        let spectrum = spectrum
            .analyze(
                TreatmentProbeOptions {
                    spectrum: true,
                    ..TreatmentProbeOptions::default()
                },
                || false,
            )
            .unwrap();
        assert_eq!(meter.playback_frame, Some(4096));
        assert_eq!(meter.reduction.len(), REDUCTION_POINTS);
        assert_eq!(&meter.reduction[REDUCTION_POINTS - 2..], [-3.0, -7.0]);
        assert_eq!(
            &meter.gate_reduction.as_ref().unwrap()[REDUCTION_POINTS - 2..],
            [-16.0, -2.0]
        );
        assert_eq!(meter.reduction, spectrum.reduction);
        assert_eq!(meter.gate_reduction, spectrum.gate_reduction);
        assert_eq!(spectrum.dynamic_eq_mix, [0.7]);
        assert!(meter.dynamic_eq_mix.is_empty() && meter.frequencies.is_empty());
        assert_eq!(meter.detector, spectrum.detector);
        assert_eq!(meter.input, spectrum.input);
        assert_eq!(meter.input_peak, spectrum.input_peak);
        assert_eq!(meter.eq_input_peak, spectrum.eq_input_peak);
        assert_eq!(meter.output, spectrum.output);
        assert_eq!(meter.output_peak, spectrum.output_peak);
        assert_eq!(meter.output_channel_peaks, spectrum.output_channel_peaks);
        let [left, right] = meter.output_channel_peaks.unwrap();
        assert!((left - (-12.6592)).abs() < 0.001);
        assert!((right - (-20.6180)).abs() < 0.001);
    }
}
