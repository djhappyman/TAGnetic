//! Local recording analysis and export. A frame is one sample per channel.

mod codec;
mod frame_copy;
pub mod markers;

pub use codec::{
    assemble_join, assemble_prepared_join, check_output, compare_preview_levels, flac_output_bits,
    inspect, inspect_file, inspect_file_with_progress, join_clip_loudness, join_edge_silence,
    learn_eq_threshold, learn_repair, match_reference, match_reference_details, prepare_join_clip,
    prepare_treatment, probe_file, probe_treatment, probe_treatment_with_options, render,
    render_file, render_file_with_outputs, render_treated_file, waveform,
    waveform_channels_file_indexed, waveform_file, waveform_file_indexed, Analysis,
    AnalysisProgress, AudioTreatment, DynamicEq, EqBand, EqBandKind, EqChannel, EqReferenceMatch,
    FadeDirection, FrameCount, HumFilter, JoinBlend, JoinInput, JoinLoudness, MaskOperation,
    MediaError, MonoMode, NoiseProfile, OutputFormat, Peak, PlaybackHistory, PlaybackProbeWindow,
    PlaybackReadings, Polarity, PreparedJoinClip, PreparedTreatment, PreviewComparison,
    PreviewDecoder, PreviewMonitor, ProbedSource, RenderProgress, RenderSegment, RepairBlock,
    RepairChannel, RepairLearnKind, RepairLearning, RepairMask, RepairMaskPoint, RepairMaskRegion,
    RepairSource, RepairTool, SeekIndex, SelectionPcm, SourceInfo, SpectralEqResponse,
    SpectralRepair, SpectrogramChannel, SpectrogramDetail, SpectrogramFocus, SpectrumView,
    TreatmentProbe, TreatmentProbeOptions, TreatmentProcessor, WaveformIndex, WaveformPeaks,
    MAX_EQ_BANDS, MAX_SPECTRAL_REPAIRS,
};
pub use frame_copy::{CopyCodec, FrameCopyIndex};
pub use markers::FrameRange;
