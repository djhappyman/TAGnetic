import type { SpectralRepair } from './audio-treatment.js';

export type NoiseProfile = { sampleRate: number; channels: number; levels: number[][] };
export type RepairLearner = 'hum' | 'noise';
export type RepairLearning = { kind: 'hum'; frequencyHz: number } | { kind: 'noise'; profile: NoiseProfile };
export type FadeDirection = 'in' | 'out' | 'both';
export type RepairTool =
  | { kind: 'de_click'; sensitivity: number }
  | { kind: 'de_hum'; frequencyHz: number; harmonics: number }
  | { kind: 'de_noise'; profile: NoiseProfile }
  | { kind: 'de_rumble'; cutoffHz: number }
  | { kind: 'de_plosive'; cutoffHz: number; sensitivity: number }
  | { kind: 'de_ess'; frequencyHz: number; sensitivity: number }
  | { kind: 'donor'; donorFrame: number; fadeMs: number }
  | { kind: 'fade'; fadeMs: number; direction: FadeDirection };

export type RepairToolId = RepairTool['kind'] | 'reduce' | 'interpolate';

export const repairToolNames: Record<RepairToolId, string> = {
  reduce: 'Spectral Reduce', interpolate: 'Interpolate', de_click: 'De-click', de_hum: 'De-hum',
  de_noise: 'Spectral De-noise', de_rumble: 'De-rumble', de_plosive: 'De-plosive', de_ess: 'De-ess',
  donor: 'Patch from Donor', fade: 'Fade Edges',
};

export const repairToolLabel = (edit: SpectralRepair) => edit.tool ? repairToolNames[edit.tool.kind]
  : edit.interpolate ? repairToolNames.interpolate : repairToolNames.reduce;

export type RepairToolControls = {
  amountDb: number; sensitivity: number; frequencyHz: number; cutoffHz: number; harmonics: number;
  fadeMs: number; direction: FadeDirection; donorFrame?: number; profile?: NoiseProfile;
};

export function defaultRepairControls(id: RepairToolId): RepairToolControls {
  return {
    amountDb: id === 'de_noise' || id === 'de_ess' ? 6 : 12,
    sensitivity: id === 'de_click' ? 40 : 50, frequencyHz: id === 'de_hum' ? 50 : 6500,
    cutoffHz: id === 'de_rumble' ? 35 : 120, harmonics: 4,
    fadeMs: id === 'donor' ? 5 : 20, direction: 'both',
  };
}

function integer(value: number, min: number, max: number) {
  return Number.isSafeInteger(value) && value >= min && value <= max;
}

const knownProfiles = new WeakSet<NoiseProfile>();
function validProfile(profile: NoiseProfile | undefined) {
  if (!profile || typeof profile !== 'object') return false;
  if (knownProfiles.has(profile)) return true;
  return integer(profile.sampleRate, 1, 768_000) && integer(profile.channels, 1, 2)
    && Array.isArray(profile.levels) && profile.levels.length === profile.channels
    && profile.levels.every(lane => Array.isArray(lane) && lane.length === 1025
      && lane.every(level => integer(level, -1800, 0)));
}

export function acceptNoiseProfile(profile: NoiseProfile) {
  if (!validProfile(profile)) return;
  if (!knownProfiles.has(profile)) {
    const clean = { sampleRate: profile.sampleRate, channels: profile.channels,
      levels: profile.levels.map(lane => Object.freeze([...lane])) as number[][] };
    Object.freeze(clean.levels);
    Object.freeze(clean);
    knownProfiles.add(clean);
    return clean;
  }
  return profile;
}

export const noiseProfileBands = [
  { label: 'Low', hz: 60 },
  { label: 'Low-mid', hz: 300 },
  { label: 'High-mid', hz: 1800 },
  { label: 'High', hz: 8000 },
] as const;

/** Profile values are stored in tenths of a dB on the native FFT grid. */
export function shapeNoiseProfile(profile: NoiseProfile, offsets: readonly number[]): NoiseProfile {
  if (!offsets.some(offset => offset !== 0)) return profile;
  const levels = profile.levels.map(lane => lane.map((level, bin) => {
    if (level === -1800) return level; // Keep bins without a learned level silent.
    const hz = bin * profile.sampleRate / 2048;
    const next = noiseProfileBands.findIndex(band => band.hz > hz);
    const offset = next < 0 ? offsets[noiseProfileBands.length - 1]
      : next === 0 ? offsets[0]
      : offsets[next - 1] + (offsets[next] - offsets[next - 1])
        * Math.log(hz / noiseProfileBands[next - 1].hz) / Math.log(noiseProfileBands[next].hz / noiseProfileBands[next - 1].hz);
    return Math.max(-1800, Math.min(0, level + Math.round(offset * 10)));
  }));
  return { ...profile, levels };
}

export function readRepairTool(value: RepairTool | undefined): RepairTool | undefined {
  if (!value || typeof value !== 'object') return;
  switch (value.kind) {
    case 'de_click':
      if (integer(value.sensitivity, 0, 100)) return { kind: value.kind, sensitivity: value.sensitivity };
      break;
    case 'de_hum':
      if (integer(value.frequencyHz, 40, 400) && integer(value.harmonics, 1, 16))
        return { kind: value.kind, frequencyHz: value.frequencyHz, harmonics: value.harmonics };
      break;
    case 'de_noise': {
      const profile = acceptNoiseProfile(value.profile);
      if (profile) return { kind: value.kind, profile };
      break;
    }
    case 'de_rumble':
      if (integer(value.cutoffHz, 15, 160)) return { kind: value.kind, cutoffHz: value.cutoffHz };
      break;
    case 'de_plosive':
      if (integer(value.cutoffHz, 50, 250) && integer(value.sensitivity, 0, 100))
        return { kind: value.kind, cutoffHz: value.cutoffHz, sensitivity: value.sensitivity };
      break;
    case 'de_ess':
      if (integer(value.frequencyHz, 3000, 12000) && integer(value.sensitivity, 0, 100))
        return { kind: value.kind, frequencyHz: value.frequencyHz, sensitivity: value.sensitivity };
      break;
    case 'donor':
      if (integer(value.donorFrame, 0, Number.MAX_SAFE_INTEGER) && integer(value.fadeMs, 1, 100))
        return { kind: value.kind, donorFrame: value.donorFrame, fadeMs: value.fadeMs };
      break;
    case 'fade':
      if (integer(value.fadeMs, 1, 10000) && ['in', 'out', 'both'].includes(value.direction))
        return { kind: value.kind, fadeMs: value.fadeMs, direction: value.direction };
      break;
  }
}

export function sameRepairTool(a?: RepairTool, b?: RepairTool) {
  if (a === b) return true;
  if (a?.kind === 'de_noise' && b?.kind === 'de_noise') {
    const { profile } = a;
    return profile === b.profile || (profile.sampleRate === b.profile.sampleRate && profile.channels === b.profile.channels
      && profile.levels.every((lane, i) => lane.every((level, j) => level === b.profile.levels[i][j])));
  }
  return JSON.stringify(a) === JSON.stringify(b);
}

export function createToolEdit(id: RepairToolId, controls: RepairToolControls, selection: SpectralRepair | undefined,
  rate: number, frames: number, wholeBand: boolean): { edit?: SpectralRepair; issue?: string } {
  const top = Math.ceil(rate / 2);
  if (selection && (selection.lowHz < 0 || selection.highHz > top))
    return { issue: 'Keep the selection within the recording’s frequency range.' };
  if (selection && selection.highHz - selection.lowHz < 20) return { issue: 'Select an area at least 20 Hz wide.' };
  const requiresSelection = id === 'reduce' || id === 'interpolate' || id === 'donor';
  if (requiresSelection && !selection) return { issue: 'Select the audio you want to repair.' };
  const startFrame = selection?.startFrame ?? 0;
  const endFrame = selection?.endFrame ?? frames;
  const channel = selection?.channel;
  const length = endFrame - startFrame;
  if (startFrame < 0 || endFrame > frames || length <= 0) return { issue: 'Choose a range inside the recording.' };
  const base = { startFrame, endFrame, ...(channel ? { channel } : {}), amountDb: controls.amountDb };
  if (id === 'reduce' && selection) {
    const mask = selection.mask ?? { version: 1 as const, featherFrames: 0, featherHz: 0,
      regions: [{ kind: 'rectangle' as const, operation: 'add' as const, startFrame, endFrame,
        lowHz: selection.lowHz, highHz: selection.highHz }] };
    return { edit: { ...base, mask, lowHz: selection.lowHz, highHz: selection.highHz } };
  }
  const [region] = selection?.mask?.regions ?? [];
  const isRectangle = !selection?.mask || (selection.mask.regions.length === 1 && !selection.mask.featherFrames && !selection.mask.featherHz && region?.kind === 'rectangle'
    && region.operation === 'add' && region.lowHz === selection.lowHz && region.highHz === selection.highHz
    && region.startFrame === startFrame && region.endFrame === endFrame);
  const canBand = id === 'de_hum' || id === 'de_noise';
  const selectedFullBand = !selection || (isRectangle && selection.lowHz === 0 && selection.highHz >= top);
  if (!selectedFullBand && !wholeBand && (!canBand || !isRectangle)) {
    return { issue: 'Use a time selection or explicitly include all frequencies.' };
  }
  const useBand = canBand && !selectedFullBand && !wholeBand;
  const bounds = { lowHz: useBand ? selection!.lowHz : 0, highHz: useBand ? selection!.highHz : top };
  const { sensitivity, cutoffHz, frequencyHz, harmonics, profile, donorFrame, fadeMs, direction } = controls;
  let tool: RepairTool;
  switch (id) {
    case 'interpolate':
      if (startFrame < 2 || endFrame + 2 > frames || length > Math.floor(rate / 500)) {
        return { issue: 'Select up to 2 ms with audio on both sides.' };
      }
      return { edit: { ...base, lowHz: 20, highHz: Math.min(20000, Math.floor(rate * .45)), amountDb: 1, interpolate: true } };
    case 'de_click': tool = { kind: id, sensitivity }; break;
    case 'de_hum': {
      const first = Math.max(1, Math.ceil(bounds.lowHz / frequencyHz));
      const hz = first * frequencyHz;
      if (first > harmonics || hz >= bounds.highHz || hz * 2 >= rate)
        return { issue: 'This area contains none of the configured hum harmonics.' };
      tool = { kind: id, frequencyHz, harmonics };
      break;
    }
    case 'de_noise':
      if (!profile || profile.sampleRate !== rate) return { issue: 'Learn a sample containing only the noise.' };
      if (Math.ceil(bounds.lowHz * 2048 / rate) > Math.min(1024, Math.floor(bounds.highHz * 2048 / rate)))
        return { issue: 'Widen the frequency selection to include a noise analysis bin.' };
      tool = { kind: id, profile };
      break;
    case 'de_rumble': tool = { kind: id, cutoffHz }; break;
    case 'de_plosive': tool = { kind: id, cutoffHz, sensitivity }; break;
    case 'de_ess':
      if (frequencyHz * 2 >= rate) return { issue: 'Lower the sibilance frequency for this recording.' };
      tool = { kind: id, frequencyHz, sensitivity };
      break;
    case 'donor': {
      if (length > Math.floor(rate / 4)) return { issue: 'Select a damaged range of up to 250 ms.' };
      if (donorFrame === undefined) return { issue: 'Choose the start of a clean donor near the selection.' };
      const donorEnd = donorFrame + length;
      if (donorFrame < 0 || donorEnd > frames || Math.abs(donorFrame - startFrame) > 96000
        || (donorFrame < endFrame && donorEnd > startFrame)) return { issue: 'Choose a nearby donor outside the damaged range.' };
      if (2 * Math.floor(rate * fadeMs / 1000) >= length) return { issue: 'Shorten the crossfade to fit the selection.' };
      tool = { kind: id, donorFrame, fadeMs };
      break;
    }
    case 'fade':
      if (Math.floor(rate * fadeMs / 1000) * (direction === 'both' ? 2 : 1) > length)
        return { issue: 'Shorten the fade to fit this range.' };
      tool = { kind: id, fadeMs, direction };
      break;
    default: return {};
  }
  return { edit: { ...base, ...bounds, tool } };
}

function cutBand(edit: SpectralRepair): [number, number] | undefined {
  const tool = edit.tool;
  switch (tool?.kind) {
    case 'de_hum': return [Math.max(edit.lowHz, tool.frequencyHz - 8), Math.min(edit.highHz, tool.frequencyHz * tool.harmonics + 8)];
    case 'de_noise': return [edit.lowHz, edit.highHz];
    case 'de_rumble':
    case 'de_plosive': return [0, tool.cutoffHz * 2];
    case 'de_ess': return [tool.frequencyHz, edit.highHz];
  }
}

export function conflictingRepair(edit: SpectralRepair, repairs?: readonly (SpectralRepair | null)[] | null, slot?: number) {
  const cut = cutBand(edit);
  if (!cut || edit.bypassed) return;
  return repairs?.find((other, index) => {
    if (!other || index === slot || other.bypassed || other.startFrame >= edit.endFrame || edit.startFrame >= other.endFrame
      || (edit.channel && other.channel && edit.channel !== other.channel)) return false;
    const previous = cutBand(other);
    return !!previous && cut[0] <= previous[1] && previous[0] <= cut[1];
  }) ?? undefined;
}
