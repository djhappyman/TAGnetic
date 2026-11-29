import type { FrameRange, PeakTile, Tags, Track } from './audio-split.ts';
import { remapRepairMask } from './audio-repair-selection.ts';
import { patchTreatment, type AudioTreatment, type SpectralRepair } from './audio-treatment.ts';

export type JoinSource = {
  path: string;
  frames: number;
  sampleRate: number;
  channels: number;
  sourceStamp: string;
  tags?: Tags;
};

export type JoinClip = {
  id: string;
  originId: string;
  source: JoinSource;
  startFrame: number;
  endFrame: number;
  gainDb?: number;
  fadeIn?: { fromId: string; durationMs: number; curve: 'linear' | 'equalPower'; tension?: number };
  fadeStartMs?: number;
  fadeEndMs?: number;
  fadeStartTension?: number;
  fadeEndTension?: number;
};

export type JoinTimelineClip = JoinClip & {
  timelineStartFrame: number;
  timelineEndFrame: number;
  fadeFrames: number;
  fadeStartFrames: number;
  fadeEndFrames: number;
};

export type JoinFade = 'in' | 'out' | 'crossfade';
export type JoinEdgeFadePreview = { id: string; kind: Exclude<JoinFade, 'crossfade'>; frames: number; previous: number; tension?: number };

export function joinFadeLimit(clips: readonly JoinTimelineClip[], index: number, kind: JoinFade, rate: number) {
  const clip = clips[index];
  const prior = clips[index - 1];
  const outgoing = clips[index + 1]?.fadeFrames ?? 0;
  const length = clip.timelineEndFrame - clip.timelineStartFrame;
  const frames = kind === 'crossfade'
    ? prior ? Math.min(length - outgoing, prior.timelineEndFrame - prior.timelineStartFrame - prior.fadeFrames) : 0
    : length - clip.fadeFrames - outgoing;
  return Math.min(0xffffffff, Math.ceil(frames * 1000 / rate));
}

export type JoinTimeline = {
  sampleRate: number;
  channels: number;
  frames: number;
  clips: JoinTimelineClip[];
};

export function joinClip(id: string, source: JoinSource): JoinClip {
  return { id, originId: id, source, startFrame: 0, endFrame: source.frames };
}

function nearestFrame(frames: number, rate: number, sourceRate: number): number {
  const numerator = frames * rate + Math.floor(sourceRate / 2);
  if (Number.isSafeInteger(numerator)) return Math.floor(numerator / sourceRate);
  return Number((BigInt(frames) * BigInt(rate) + BigInt(sourceRate) / 2n) / BigInt(sourceRate));
}

export function joinTimeline(clips: readonly JoinClip[], sampleRate = clips[0]?.source.sampleRate ?? 0, minimumChannels = 1): JoinTimeline {
  let frames = 0;
  let channels = minimumChannels;
  const lengths = clips.map(clip => Math.max(1, nearestFrame(clip.endFrame - clip.startFrame, sampleRate, clip.source.sampleRate)));
  const overlaps: number[] = [];
  const fadeFrames = (ms = 0) => Math.floor(ms * sampleRate / 1000);
  const placed = clips.map((clip, index) => {
    const fade = clip.fadeIn;
    const overlap = index && fade?.fromId === clips[index - 1].id
      ? Math.min(fadeFrames(fade.durationMs), lengths[index - 1] - overlaps[index - 1], lengths[index])
      : 0;
    overlaps.push(overlap);
    const timelineStartFrame = frames - overlap;
    frames = timelineStartFrame + lengths[index];
    channels = Math.max(channels, clip.source.channels);
    return { ...clip, timelineStartFrame, timelineEndFrame: frames, fadeFrames: overlap, fadeStartFrames: 0, fadeEndFrames: 0 };
  });
  for (const [index, clip] of placed.entries()) {
    const outgoing = overlaps[index + 1] ?? 0;
    const exclusive = lengths[index] - clip.fadeFrames - outgoing;
    if (!clip.fadeFrames) clip.fadeStartFrames = Math.min(fadeFrames(clip.fadeStartMs), exclusive);
    if (!outgoing) clip.fadeEndFrames = Math.min(fadeFrames(clip.fadeEndMs), exclusive);
  }
  return { sampleRate, channels, frames, clips: placed };
}

export function joinRequests(clips: readonly JoinClip[]) {
  return clips.map(({ source, startFrame, endFrame, gainDb, fadeIn, fadeStartMs, fadeEndMs, fadeStartTension, fadeEndTension }, index) => ({
    path: source.path, sourceStamp: source.sourceStamp, startFrame, endFrame,
    ...(gainDb ? { gainDb } : {}),
    ...(fadeStartMs ? { fadeStartMs } : {}),
    ...(fadeEndMs ? { fadeEndMs } : {}),
    ...(fadeStartTension ? { fadeStartTension } : {}),
    ...(fadeEndTension ? { fadeEndTension } : {}),
    ...(index && fadeIn && fadeIn.fromId === clips[index - 1].id ? { fadeIn: { durationMs: fadeIn.durationMs, curve: fadeIn.curve, ...(fadeIn.tension ? { tension: fadeIn.tension } : {}) } } : {}),
  }));
}

export function joinTimelineTracks(timeline: JoinTimeline, title: (path: string) => string): Track[] {
  return timeline.clips.map(clip => ({
    id: clip.id, startFrame: clip.timelineStartFrame, include: true,
    tags: { ...clip.source.tags, title: clip.source.tags?.title || title(clip.source.path) },
  }));
}

// Preview a ripple cut using the overview already displayed. The native
// waveform replaces this approximation once it has decoded the new timeline.
export function projectJoinPeaks(values: Float32Array, stride: number, total: number, removed: FrameRange) {
  const bins = values.length / stride;
  const remaining = total - (removed.end - removed.start);
  if (!bins || remaining <= 0) return values;
  const projected = new Float32Array(values.length);
  for (let bin = 0; bin < bins; bin++) {
    const frame = (bin + 0.5) * remaining / bins;
    const original = frame < removed.start ? frame : frame + removed.end - removed.start;
    const from = Math.min(bins - 1, Math.floor(original / total * bins)) * stride;
    projected.set(values.subarray(from, from + stride), bin * stride);
  }
  return projected;
}

export type JoinWaveSlice = FrameRange & {
  id: string; previousId: string; sourceStart: number;
  gain: number; clipStart: number; clipEnd: number;
  fadeIn: number; fadeOut: number; equalPowerIn: boolean; equalPowerOut: boolean; tensionIn?: number; tensionOut?: number;
};

export function joinWaveSlices(before: JoinTimeline, after: JoinTimeline, rawClips = false): JoinWaveSlice[] {
  const origins = new Map(before.clips.map(clip => [clip.id, clip]));
  return after.clips.flatMap((clip, index) => {
    const old = origins.get(clip.id) ?? before.clips.find(candidate => sameOrigin(candidate, clip)
      && candidate.endFrame > clip.startFrame && candidate.startFrame < clip.endFrame);
    if (!old || !sameOrigin(old, clip)) return [];
    const first = Math.max(old.startFrame, clip.startFrame);
    const last = Math.min(old.endFrame, clip.endFrame);
    if (first >= last) return [];
    const next = after.clips[index + 1];
    return [{
      id: clip.id,
      previousId: old.id,
      start: sourceToTimeline(clip, after.sampleRate, first), end: sourceToTimeline(clip, after.sampleRate, last),
      sourceStart: sourceToTimeline(old, before.sampleRate, first),
      gain: 10 ** (((clip.gainDb ?? 0) - (old.gainDb ?? 0)) / 20),
      clipStart: clip.timelineStartFrame, clipEnd: clip.timelineEndFrame,
      fadeIn: clip.fadeFrames || (rawClips ? clip.fadeStartFrames : 0),
      fadeOut: next?.fadeFrames || (rawClips ? clip.fadeEndFrames : 0),
      equalPowerIn: !!clip.fadeFrames && clip.fadeIn?.curve === 'equalPower',
      equalPowerOut: !!next?.fadeFrames && next.fadeIn?.curve === 'equalPower',
      tensionIn: clip.fadeFrames ? clip.fadeIn?.tension : clip.fadeStartTension,
      tensionOut: next?.fadeFrames ? next.fadeIn?.tension : clip.fadeEndTension,
    }];
  });
}

export function joinFadeGain(position: number, equalPower = false, tension = 0) {
  const t = Math.max(0, Math.min(1, position));
  const gain = equalPower ? Math.sin(t * Math.PI / 2) : t;
  return tension === 0 ? gain : gain ** (2 ** (-2 * Math.max(-1, Math.min(1, tension))));
}

export function joinWaveGain(slice: JoinWaveSlice, frame: number) {
  let gain = slice.gain;
  if (slice.fadeIn && frame < slice.clipStart + slice.fadeIn) {
    const position = Math.max(0, Math.min(1, (frame - slice.clipStart) / Math.max(1, slice.fadeIn - 1)));
    gain *= joinFadeGain(position, slice.equalPowerIn, slice.tensionIn);
  }
  if (slice.fadeOut && frame >= slice.clipEnd - slice.fadeOut) {
    const position = Math.max(0, Math.min(1, (slice.clipEnd - 1 - frame) / Math.max(1, slice.fadeOut - 1)));
    gain *= joinFadeGain(position, slice.equalPowerOut, slice.tensionOut);
  }
  return gain;
}

export function reorderJoinPeaks(
  values: Float32Array, total: number, slices: readonly JoinWaveSlice[],
  extent = total, clips?: ReadonlyMap<string, { combined: PeakTile }>,
) {
  const bins = values.length / 2;
  if (!bins || !total || !slices.length) return values;
  const projected = new Float32Array(values.length);
  let at = 0;
  for (let bin = 0; bin < bins; bin++) {
    const frame = (bin + 0.5) * extent / bins;
    while (at + 1 < slices.length && frame >= slices[at].end) at++;
    for (let index = at; index < slices.length && slices[index].start <= frame; index++) {
      const slice = slices[index];
      if (frame >= slice.end) continue;
      const tile = clips?.get(slice.previousId)?.combined;
      const source = tile?.values.length ? tile.values : values;
      const sourceFrame = slice.sourceStart + frame - slice.start - (tile?.start ?? 0);
      const span = tile ? tile.end - tile.start : total;
      const count = source.length / 2;
      const from = Math.min(count - 1, Math.max(0, Math.floor(sourceFrame * count / span))) * 2;
      const gain = joinWaveGain(slice, frame);
      projected[bin * 2] += source[from] * gain;
      projected[bin * 2 + 1] += source[from + 1] * gain;
    }
  }
  return projected;
}

/** Edit a clip edge in native frames. A negative or positive drag can restore source audio. */
export function trimJoinEdge(clip: JoinClip, edge: 'start' | 'end', delta: number, projectRate: number, fine: boolean, snap: boolean): JoinClip {
  const move = Math.round(delta * clip.source.sampleRate / projectRate);
  if (!move || !Number.isFinite(move)) return clip;
  const old = edge === 'start' ? clip.startFrame : clip.endFrame;
  const candidate = old + move;
  const step = Math.max(1, Math.round(clip.source.sampleRate / 100));
  const proposed = snap && !fine ? Math.round(candidate / step) * step : candidate;
  const frame = edge === 'start' ? Math.min(clip.endFrame - 1, Math.max(0, proposed))
    : Math.min(clip.source.frames, Math.max(clip.startFrame + 1, proposed));
  return frame === old ? clip : { ...clip, [edge === 'start' ? 'startFrame' : 'endFrame']: frame };
}

export function joinClipAtFrame(timeline: JoinTimeline, frame: number): JoinTimelineClip | undefined {
  return timeline.clips.find(clip => frame >= clip.timelineStartFrame && frame < clip.timelineEndFrame)
    ?? (frame === timeline.frames ? timeline.clips.at(-1) : undefined);
}

function timelineToSource(clip: JoinTimelineClip, rate: number, frame: number): number {
  if (frame <= clip.timelineStartFrame) return clip.startFrame;
  if (frame >= clip.timelineEndFrame) return clip.endFrame;
  return Math.min(clip.endFrame,
    clip.startFrame + nearestFrame(frame - clip.timelineStartFrame, clip.source.sampleRate, rate));
}

function sourceToTimeline(clip: JoinTimelineClip, rate: number, frame: number): number {
  if (frame <= clip.startFrame) return clip.timelineStartFrame;
  if (frame >= clip.endFrame) return clip.timelineEndFrame;
  return Math.min(clip.timelineEndFrame,
    clip.timelineStartFrame + nearestFrame(frame - clip.startFrame, rate, clip.source.sampleRate));
}

export function moveJoinClip(clips: readonly JoinClip[], id: string, toIndex: number): readonly JoinClip[] {
  return moveJoinClips(clips, [id], toIndex);
}

/** Insert clips in their current order at a slot among the remaining clips. */
export function moveJoinClips(clips: readonly JoinClip[], ids: readonly string[], toIndex: number): readonly JoinClip[] {
  if (!Number.isSafeInteger(toIndex)) return clips;
  const selected = new Set(ids);
  const block = clips.filter(clip => selected.has(clip.id));
  if (!block.length) return clips;
  const remaining = clips.filter(clip => !selected.has(clip.id));
  const to = Math.max(0, Math.min(remaining.length, toIndex));
  const moved = [...remaining.slice(0, to), ...block, ...remaining.slice(to)];
  return moved.every((clip, index) => clip === clips[index]) ? clips : moved;
}

export function cutJoinRange(clips: readonly JoinClip[], timeline: JoinTimeline, range: FrameRange, makeId: () => string): readonly JoinClip[] {
  if (!Number.isSafeInteger(range.start) || !Number.isSafeInteger(range.end) || range.start >= range.end) return clips;
  if (clips.length !== timeline.clips.length || clips.some((clip, index) => {
    const placed = timeline.clips[index];
    return placed.id !== clip.id || placed.startFrame !== clip.startFrame || placed.endFrame !== clip.endFrame || !sameOrigin(placed, clip);
  })) return clips;
  let changed = false;
  const result = clips.flatMap((clip, index) => {
    const placed = timeline.clips[index];
    if (range.end <= placed.timelineStartFrame || range.start >= placed.timelineEndFrame) return [clip];
    const start = timelineToSource(placed, timeline.sampleRate, range.start);
    const end = timelineToSource(placed, timeline.sampleRate, range.end);
    if (end <= start) return [clip];
    changed = true;
    const parts: JoinClip[] = [];
    if (start > clip.startFrame) parts.push({ ...clip, endFrame: start, fadeEndMs: undefined });
    if (end < clip.endFrame) parts.push({ ...clip, id: parts.length ? makeId() : clip.id, startFrame: end, fadeStartMs: undefined, fadeIn: undefined });
    return parts;
  });
  return changed ? result : clips;
}

export function applyJoinEdgeTrims(clips: readonly JoinClip[], trims: readonly (FrameRange | null)[]): readonly JoinClip[] {
  if (clips.length !== trims.length) return clips;
  let changed = false;
  const result = clips.map((clip, index) => {
    const trim = trims[index];
    if (!trim || !Number.isSafeInteger(trim.start) || !Number.isSafeInteger(trim.end)) return clip;
    const startFrame = Math.max(clip.startFrame, trim.start);
    const endFrame = Math.min(clip.endFrame, trim.end);
    if (startFrame >= endFrame || startFrame === clip.startFrame && endFrame === clip.endFrame) return clip;
    changed = true;
    return { ...clip, startFrame, endFrame };
  });
  return changed ? result : clips;
}

function sameOrigin(a: JoinClip, b: JoinClip): boolean {
  return a.originId === b.originId && a.source.path === b.source.path && a.source.sourceStamp === b.source.sourceStamp
    && a.source.sampleRate === b.source.sampleRate && a.source.channels === b.source.channels;
}

function placements(clip: JoinTimelineClip, before: JoinTimeline, after: JoinTimeline) {
  return after.clips.flatMap(next => {
    const first = Math.max(clip.startFrame, next.startFrame);
    const last = Math.min(clip.endFrame, next.endFrame);
    if (first >= last || !sameOrigin(clip, next)) return [];
    const start = sourceToTimeline(clip, before.sampleRate, first);
    const end = sourceToTimeline(clip, before.sampleRate, last);
    const targetStart = sourceToTimeline(next, after.sampleRate, first);
    const targetEnd = sourceToTimeline(next, after.sampleRate, last);
    if (start === end || targetStart === targetEnd) return [];
    return [{ start, end, map(frame: number) {
      if (frame === end) return targetEnd;
      return Math.min(targetEnd, targetStart + nearestFrame(frame - start, after.sampleRate, before.sampleRate));
    } }];
  });
}

export function remapJoinFrame(frame: number, before: JoinTimeline, after: JoinTimeline): number | undefined {
  if (!Number.isSafeInteger(frame)) return;
  const clip = joinClipAtFrame(before, frame);
  if (!clip) return;
  const matches = placements(clip, before, after).filter(piece => frame >= piece.start
    && (frame < piece.end || frame === before.frames && frame === piece.end));
  if (matches.length === 1) return matches[0].map(frame);
}

export function remapJoinPlayhead(frame: number, before: JoinTimeline, after: JoinTimeline): number | undefined {
  const retained = remapJoinFrame(frame, before, after);
  if (retained !== undefined || !Number.isSafeInteger(frame) || frame < 0 || frame > before.frames) return retained;
  let distance = Infinity;
  let nearest: number | undefined;
  for (const clip of before.clips) {
    for (const piece of placements(clip, before, after)) {
      const startDistance = Math.abs(frame - piece.start);
      const endDistance = Math.abs(frame - piece.end);
      const candidateDistance = Math.min(startDistance, endDistance);
      if (candidateDistance < distance) {
        distance = candidateDistance;
        nearest = piece.map(startDistance <= endDistance ? piece.start : piece.end);
      }
    }
  }
  return nearest;
}

function remapJoinRange(range: FrameRange, before: JoinTimeline, after: JoinTimeline): FrameRange | undefined {
  if (range.start < 0 || range.end > before.frames || range.start >= range.end) return;
  const touchesOverlap = (bounds: FrameRange, timeline: JoinTimeline) => timeline.clips.some(clip =>
    clip.fadeFrames && bounds.start < clip.timelineStartFrame + clip.fadeFrames && bounds.end > clip.timelineStartFrame);
  if (touchesOverlap(range, before)) return;
  let result: FrameRange | undefined;
  for (const clip of before.clips) {
    const start = Math.max(range.start, clip.timelineStartFrame);
    const end = Math.min(range.end, clip.timelineEndFrame);
    if (start >= end) continue;
    const matches = placements(clip, before, after).filter(piece => start >= piece.start && end <= piece.end);
    if (matches.length !== 1) return;
    const mapped = { start: matches[0].map(start), end: matches[0].map(end) };
    // A seam edit stays live only if its original audio stays adjacent and in order.
    if (mapped.start >= mapped.end || result && result.end !== mapped.start) return;
    result = { start: result?.start ?? mapped.start, end: mapped.end };
  }
  return result && !touchesOverlap(result, after) ? result : undefined;
}

function relocateRepair(edit: SpectralRepair, before: JoinTimeline, after: JoinTimeline): SpectralRepair | undefined {
  const mapped = remapJoinRange({ start: edit.startFrame, end: edit.endFrame }, before, after);
  if (!mapped || edit.channel && after.channels < 2) return;
  const nyquist = Math.ceil(after.sampleRate / 2);
  const previousNyquist = Math.ceil(before.sampleRate / 2);
  const bounds = { startFrame: mapped.start, endFrame: mapped.end, lowHz: edit.lowHz,
    highHz: edit.tool && edit.lowHz === 0 && edit.highHz === previousNyquist ? nyquist : edit.highHz };
  if (bounds.highHz > nyquist) return;
  let tool = edit.tool;
  if (!tool && !edit.mask && bounds.highHz > Math.floor(after.sampleRate * 0.45)) return;
  if (tool?.kind === 'de_noise' && (tool.profile.sampleRate !== after.sampleRate || tool.profile.channels !== after.channels)) return;
  const length = mapped.end - mapped.start;
  if (edit.interpolate && (mapped.start < 2 || mapped.end + 2 > after.frames || length > Math.floor(after.sampleRate / 500))) return;
  if (tool?.kind === 'donor') {
    const donor = remapJoinRange({ start: tool.donorFrame, end: tool.donorFrame + edit.endFrame - edit.startFrame }, before, after);
    const fade = Math.floor(tool.fadeMs * after.sampleRate / 1000);
    if (!donor || donor.end - donor.start !== length || fade < 1 || length <= fade * 2
      || length > after.sampleRate / 4 || Math.abs(donor.start - mapped.start) > 96_000
      || donor.start < mapped.end && donor.end > mapped.start) return;
    tool = { ...tool, donorFrame: donor.start };
  }
  if (tool?.kind === 'fade') {
    const fade = Math.floor(tool.fadeMs * after.sampleRate / 1000);
    if (fade < 2 || fade * (tool.direction === 'both' ? 2 : 1) > length) return;
  }
  const mask = edit.mask && remapRepairMask(edit.mask, edit, bounds, after.frames, nyquist, after.sampleRate);
  if (edit.mask && !mask) return;
  return { ...edit, ...bounds, ...(tool ? { tool } : {}), ...(mask ? { mask } : {}) };
}

export function remapJoinRepairs(treatment: AudioTreatment, before: JoinTimeline, after: JoinTimeline) {
  if (!treatment.spectralRepairs?.some(Boolean)) return { treatment, needsReview: 0, suspended: [] as SpectralRepair[] };
  const spectralRepairs = treatment.spectralRepairs.map(edit => edit ? relocateRepair(edit, before, after) ?? null : null);
  const adjusted = patchTreatment(treatment, { spectralRepairs });
  const suspended = treatment.spectralRepairs.flatMap((edit, index) => edit && !adjusted.spectralRepairs?.[index] ? [edit] : []);
  return { treatment: adjusted, needsReview: suspended.length, suspended };
}

function record(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === 'object' && !Array.isArray(value);
}

function validInt(value: unknown, min: number, max: number): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= min && value <= max;
}

export function readJoinClips(value: unknown): JoinClip[] | null {
  if (!Array.isArray(value) || !value.length || value.length > 200) return null;
  const clips: JoinClip[] = [];
  const ids = new Set<string>();
  for (const clip of value) {
    if (!record(clip) || !record(clip.source)) return null;
    const { id, originId, startFrame, endFrame, source } = clip;
    const { path, frames, sampleRate, channels, sourceStamp, tags } = source;
    if (typeof id !== 'string' || !id || ids.has(id) || typeof originId !== 'string' || !originId
      || typeof path !== 'string' || !path || path.includes('\0')
      || !validInt(frames, 1, 2 ** 36 - 1) || !validInt(sampleRate, 1, 768_000) || !validInt(channels, 1, 8)
      || !validInt(startFrame, 0, frames - 1) || !validInt(endFrame, startFrame + 1, frames)
      || typeof sourceStamp !== 'string' || !sourceStamp) return null;
    const cleanTags = record(tags) ? Object.fromEntries(Object.entries(tags).filter((entry): entry is [string, string] => typeof entry[1] === 'string')) : undefined;
    ids.add(id);
    const gainDb = clip.gainDb;
    const fade = clip.fadeIn;
    const { fadeStartMs, fadeEndMs, fadeStartTension, fadeEndTension } = clip;
    const validTension = (value: unknown): value is number | undefined => value === undefined ||
      typeof value === 'number' && Number.isFinite(value) && value >= -1 && value <= 1;
    if (!validTension(fadeStartTension) || !validTension(fadeEndTension)) return null;
    if (gainDb !== undefined && (typeof gainDb !== 'number' || !Number.isFinite(gainDb) || gainDb < -24 || gainDb > 12)) return null;
    if (fade !== undefined && (!record(fade) || typeof fade.fromId !== 'string' ||
      !validInt(fade.durationMs, 0, 0xffffffff) || !validTension(fade.tension) || (fade.curve !== 'linear' && fade.curve !== 'equalPower'))) return null;
    if (fadeStartMs !== undefined && !validInt(fadeStartMs, 0, 0xffffffff)
        || fadeEndMs !== undefined && !validInt(fadeEndMs, 0, 0xffffffff)) return null;
    clips.push({ id, originId, startFrame, endFrame,
      ...(typeof gainDb === 'number' ? { gainDb } : {}),
      ...(typeof fadeStartMs === 'number' ? { fadeStartMs } : {}),
      ...(typeof fadeEndMs === 'number' ? { fadeEndMs } : {}),
      ...(fadeStartTension ? { fadeStartTension } : {}),
      ...(fadeEndTension ? { fadeEndTension } : {}),
      ...(record(fade) ? { fadeIn: { fromId: String(fade.fromId), durationMs: Number(fade.durationMs), curve: fade.curve as 'linear' | 'equalPower', ...(typeof fade.tension === 'number' ? { tension: fade.tension } : {}) } } : {}),
      source: { path, frames, sampleRate, channels, sourceStamp, tags: cleanTags } });
  }
  return clips;
}
