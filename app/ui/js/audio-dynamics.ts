import type { AudioTreatment } from './audio-treatment';

export type DynamicsMode = 'compressor' | 'gate' | 'gain' | 'normalise';

export const dynamicsHistorySeconds = 6;
export const dynamicsHistoryOverscan = 0.4;
export const dynamicsTraceOpacity = { output: 0.55, reduction: 0.76 } as const;

export function createDynamicsHistoryClock() {
  // Buffer a few probe intervals so the animation can follow display frames
  // even when the readings arrive on alternating or delayed frames.
  const lead = 0.12;
  let position: number | undefined;
  let paintedAt = 0;
  let newest = 0;
  let receivedAt = 0;
  let rate = 1;
  let rolling = false;
  return {
    reset() { position = undefined; },
    advance(target: number, now: number, animate: boolean) {
      if (position === undefined || !animate || target < position || target - position > dynamicsHistoryOverscan) {
        position = newest = target;
        paintedAt = receivedAt = now;
        rate = 1;
        rolling = false;
        return { end: position, rolling };
      }
      if (target !== newest) {
        newest = target;
        receivedAt = now;
      }
      const ahead = target - position;
      const elapsed = Math.max(0, Math.min(1 / 30, (now - paintedAt) / 1000));
      rolling ||= ahead >= lead;
      if (rolling) {
        const age = now - receivedAt;
        // Correct drift gradually. Individual packets must not change the
        // trace velocity, even when two readings arrive on adjacent frames.
        const leadEstimate = ahead + Math.min(age / 1000, 0.045);
        const desiredRate = Math.max(0.93, Math.min(1.1, 1 + (leadEstimate - lead) * 1.5));
        rate += (desiredRate - rate) * Math.min(1, elapsed * 4);
        const step = elapsed * (age >= 150 ? rate : Math.min(rate, ahead / 0.035));
        position = ahead - step < 0.0005 ? target : position + step;
        rolling = position < target;
      }
      paintedAt = now;
      return { end: position, rolling };
    },
  };
}

export type DynamicsHistoryPoint = {
  time: number;
  input: number;
  reduction: number;
  discontinuity: boolean;
};

export type DynamicsPlotOptions = {
  mode: DynamicsMode;
  history?: readonly DynamicsHistoryPoint[];
  historySurface?: HTMLCanvasElement;
  historyThreshold?: number;
  historyEnd?: number;
  outputStereo?: boolean;
  channelPeakHold?: readonly [number, number];
  appearance?: object;
  inputPeakHold?: number;
  outputPeakHold?: number;
  normalisation?: { gainDb: number; loudnessLufs: number | null };
};

const compressorPreset = {
  compressorEnabled: true, compressorInputDb: 0, compressorMakeupDb: 0, compressorKneeDb: 0,
  compressorRangeDb: 0, compressorSidechainHz: 0, compressorMix: 100,
};

export const dynamicsPresets = {
  compressor: [
    { label: 'Tame loud peaks', patch: { ...compressorPreset, compressorDb: -18, compressorRatio: 4, compressorAttackMs: 0.5, compressorReleaseMs: 100, compressorKneeDb: 6 } },
    { label: 'Even out speech', patch: { ...compressorPreset, compressorDb: -24, compressorRatio: 3, compressorAttackMs: 15, compressorReleaseMs: 220, compressorKneeDb: 10 } },
    { label: 'Gentle mix glue', patch: { ...compressorPreset, compressorDb: -16, compressorRatio: 1.5, compressorAttackMs: 30, compressorReleaseMs: 180, compressorKneeDb: 8, compressorRangeDb: 4 } },
    { label: 'Parallel punch', patch: { ...compressorPreset, compressorDb: -28, compressorRatio: 8, compressorAttackMs: 10, compressorReleaseMs: 120, compressorMix: 30 } },
  ],
  gate: [
    { label: 'Quiet gaps, keep room tone', patch: { gateDb: -52, gateReductionDb: 8 } },
    { label: 'Lower hiss between phrases', patch: { gateDb: -45, gateReductionDb: 12 } },
  ],
  gain: [
    { label: 'Trim source gain by 3 dB', patch: { gainDb: -3 } },
    { label: 'Lift quiet audio by 3 dB', patch: { gainDb: 3 } },
  ],
  normalise: [
    { label: 'Match the set to −18 LUFS', patch: { normalize: true, normalizeTargetDb: -18 } },
    { label: 'Match the set to −16 LUFS', patch: { normalize: true, normalizeTargetDb: -16 } },
  ],
} as const satisfies Record<DynamicsMode, readonly { label: string; patch: Partial<AudioTreatment> }[]>;

export function dynamicsMode(value: string): DynamicsMode {
  return value === 'gate' || value === 'gain' || value === 'normalise' ? value : 'compressor';
}
