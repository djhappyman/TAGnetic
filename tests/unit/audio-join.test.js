import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  applyJoinEdgeTrims, cutJoinRange, joinClip, joinClipAtFrame, joinFadeGain, joinFadeLimit, joinRequests, joinTimeline,
  joinWaveSlices, moveJoinClip, projectJoinPeaks, readJoinClips, remapJoinFrame, remapJoinPlayhead, remapJoinRepairs,
  reorderJoinPeaks,
} from '../../app/ui/js/audio-join.ts';
import { readTreatment } from '../../app/ui/js/audio-treatment.ts';

function clip(id, frames = 48_000, sampleRate = 48_000, channels = 2, path = id) {
  return joinClip(id, { path: '/test/' + path + '.wav', frames, sampleRate, channels, sourceStamp: 'stamp-' + path });
}

const ranges = clips => clips.map(({ id, originId, startFrame, endFrame }) => [id, originId, startFrame, endFrame]);
const placed = timeline => timeline.clips.map(({ timelineStartFrame, timelineEndFrame }) => [timelineStartFrame, timelineEndFrame]);
const nextClip = () => 'split-right';
const region = (startFrame, endFrame, more = {}) => ({ startFrame, endFrame, lowHz: 100, highHz: 3000, amountDb: 8, ...more });

test('cached waveform slices take their new position and keep their original samples', () => {
  const clips = [clip('a', 100), clip('b', 100), clip('c', 100)];
  const before = joinTimeline(clips);
  const after = joinTimeline(moveJoinClip(clips, 'c', 0));
  const slices = joinWaveSlices(before, after);
  assert.deepEqual(slices.map(({ id, start, sourceStart }) => [id, start, sourceStart]),
    [['c', 0, 200], ['a', 100, 0], ['b', 200, 100]]);
  assert.deepEqual([...reorderJoinPeaks(Float32Array.of(-1, 1, -2, 2, -3, 3), 300, slices)],
    [-3, 3, -1, 1, -2, 2]);
});

test('long fades use the available audio and preserve curve tension in a reopened draft', () => {
  const first = { ...clip('a', 480_000), fadeStartMs: 10_000, fadeStartTension: 0.5 };
  const second = { ...clip('b', 480_000), fadeIn: { fromId: 'a', durationMs: 9_000, curve: 'linear', tension: -0.5 } };
  const third = { ...clip('c', 480_000), fadeIn: { fromId: 'b', durationMs: 8_000, curve: 'equalPower' } };
  const restored = readJoinClips(JSON.parse(JSON.stringify([first, second, third])));
  assert.deepEqual(joinRequests(restored)[1].fadeIn, { durationMs: 9000, curve: 'linear', tension: -0.5 });
  const timeline = joinTimeline(restored);
  assert.deepEqual(timeline.clips.map(item => item.fadeFrames), [0, 432_000, 48_000]);
  assert.equal(timeline.clips[0].fadeStartFrames, 48_000);
  assert.equal(joinFadeLimit(timeline.clips, 2, 'crossfade', timeline.sampleRate), 1_000);
  assert.equal(joinTimeline([first]).clips[0].fadeStartFrames, 480_000);
  assert.equal(joinFadeGain(0.5, false, -0.5), 0.25);
  assert.ok(joinFadeGain(0.5, true, 0.5) > joinFadeGain(0.5, true));
});

test('a temporary cut overview drops the removed interval and keeps stereo bins aligned', () => {
  const peaks = Float32Array.from([
    1, 2, 3, 4,
    5, 6, 7, 8,
    9, 10, 11, 12,
    13, 14, 15, 16,
  ]);
  assert.deepEqual([...projectJoinPeaks(peaks, 4, 400, { start: 100, end: 300 })],
    [1, 2, 3, 4, 1, 2, 3, 4, 13, 14, 15, 16, 13, 14, 15, 16]);
  assert.deepEqual([...projectJoinPeaks(Float32Array.of(1, 2), 1, 200, { start: 0, end: 100 })], [2, 2]);
  assert.deepEqual([...projectJoinPeaks(Float32Array.of(1, 2), 1, 200, { start: 100, end: 200 })], [1, 1]);
});

test('Join derives the exact per-source output lengths with a stable project format', () => {
  const clips = [clip('a', 48_001, 48_000, 1), clip('b', 441, 44_100), clip('tiny', 1, 96_000)];
  const timeline = joinTimeline(clips);
  assert.equal(timeline.sampleRate, 48_000);
  assert.equal(timeline.channels, 2);
  assert.equal(timeline.frames, 48_482);
  assert.deepEqual(placed(timeline), [[0, 48_001], [48_001, 48_481], [48_481, 48_482]]);
  assert.equal(joinClipAtFrame(timeline, 48_001).id, 'b');
  assert.equal(joinClipAtFrame(timeline, timeline.frames).id, 'tiny');
  assert.equal(joinClipAtFrame(timeline, -1), undefined);
  const mono = [clips[0]];
  assert.equal(joinTimeline(mono, 44_100, 2).channels, 2);
  assert.equal(joinTimeline(mono, 44_100, 2).frames, 44_101);
  assert.deepEqual(joinRequests([clips[1]]), [{ path: '/test/b.wav', sourceStamp: 'stamp-b', startFrame: 0, endFrame: 441 }]);
});

test('cutting across two join markers removes the middle clip and retains the neighbouring parts', () => {
  const clips = [clip('a', 100), clip('b', 100), clip('c', 100)];
  const result = cutJoinRange(clips, joinTimeline(clips), { start: 81, end: 216 }, nextClip);
  assert.deepEqual(ranges(result), [['a', 'a', 0, 81], ['c', 'c', 16, 100]]);
  assert.equal(joinTimeline(result).frames, 165);
  assert.equal(joinTimeline(clips).frames, 300);
  assert.equal(cutJoinRange(result, joinTimeline(clips), { start: 0, end: 10 }, nextClip), result);
});

test('the playhead in removed audio lands at the nearest surviving boundary', () => {
  const clips = [clip('a', 100), clip('b', 100), clip('c', 100)];
  const before = joinTimeline(clips);
  const cut = joinTimeline(cutJoinRange(clips, before, { start: 81, end: 216 }, nextClip));
  assert.equal(remapJoinPlayhead(215, before, cut), 81);
  assert.equal(remapJoinPlayhead(115, before, cut), 81);
  assert.equal(remapJoinPlayhead(224, before, cut), 89);
  assert.equal(remapJoinPlayhead(25, before, joinTimeline(clips.slice(1))), 0);
  assert.equal(remapJoinPlayhead(275, before, joinTimeline(clips.slice(0, 2))), 200);
  assert.equal(remapJoinPlayhead(290, before, joinTimeline([clip('other', 100)])), undefined);
});

test('cutting inside a resampled clip uses source frames and keeps each remainder identifiable', () => {
  const clips = [clip('a', 480), clip('b', 441, 44_100)];
  const result = cutJoinRange(clips, joinTimeline(clips), { start: 600, end: 720 }, nextClip);
  assert.deepEqual(ranges(result), [['a', 'a', 0, 480], ['b', 'b', 0, 110], ['split-right', 'b', 221, 441]]);
  assert.deepEqual(placed(joinTimeline(result)), [[0, 480], [480, 600], [600, 839]]);
  const undoOrder = moveJoinClip(result, 'split-right', 0);
  assert.deepEqual(undoOrder.map(clip => clip.id), ['split-right', 'a', 'b']);
  assert.equal(moveJoinClip(result, 'a', 0), result);
});

test('edge silence trims only shrink existing clips and leave an all-quiet clip in place', () => {
  const original = [clip('a', 100), clip('b', 100)];
  const clips = [{ ...original[0], startFrame: 10, endFrame: 80 }, original[1]];
  const result = applyJoinEdgeTrims(clips, [{ start: 0, end: 70 }, null]);
  assert.deepEqual(ranges(result), [['a', 'a', 10, 70], ['b', 'b', 0, 100]]);
  assert.equal(applyJoinEdgeTrims(clips, [{ start: 85, end: 95 }, null]), clips);
  assert.equal(applyJoinEdgeTrims(clips, [{ start: 10, end: 20 }]), clips);
});

test('a playhead and a masked repair follow a retained piece after a cut and reorder', () => {
  const clips = [clip('a', 1000), clip('b', 1000)];
  const before = joinTimeline(clips);
  const cut = cutJoinRange(clips, before, { start: 1300, end: 1400 }, nextClip);
  const after = joinTimeline(moveJoinClip(cut, 'split-right', 0));
  assert.equal(remapJoinFrame(1350, before, after), undefined);
  assert.equal(remapJoinFrame(1450, before, after), 50);
  const treatment = readTreatment({ normalize: true, spectralRepairs: [null, region(1500, 1700, { mask: {
    version: 1, featherFrames: 12, featherHz: 10,
    regions: [
      { kind: 'rectangle', operation: 'add', startFrame: 1500, endFrame: 1700, lowHz: 100, highHz: 3000 },
      { kind: 'brush', operation: 'subtract', radiusFrames: 20, radiusHz: 100, points: [{ frame: 1630, hz: 500 }] },
    ],
  } })] });
  const result = remapJoinRepairs(treatment, before, after);
  assert.equal(result.needsReview, 0);
  assert.equal(result.treatment.normalize, true);
  assert.equal(result.treatment.spectralRepairs[0], null);
  const translated = result.treatment.spectralRepairs[1];
  assert.deepEqual([translated.startFrame, translated.endFrame], [100, 300]);
  assert.deepEqual(translated.mask.regions.map(region => region.startFrame ?? region.points[0].frame), [100, 230]);
  assert.equal(treatment.spectralRepairs[1].startFrame, 1500);
});

test('seam repairs follow an intact pair and suspend if the pair is separated or reversed', () => {
  const clips = [clip('a', 1000), clip('b', 1000), clip('c', 1000)];
  const before = joinTimeline(clips);
  const treatment = readTreatment({ spectralRepairs: [region(970, 1100)] });
  const pair = remapJoinRepairs(treatment, before, joinTimeline(moveJoinClip(clips, 'c', 0)));
  assert.equal(pair.needsReview, 0);
  assert.deepEqual(pair.treatment.spectralRepairs, [region(1970, 2100)]);
  for (const order of [[clips[0], clips[2], clips[1]], [clips[1], clips[0], clips[2]]]) {
    const result = remapJoinRepairs(treatment, before, joinTimeline(order));
    assert.equal(result.needsReview, 1);
    assert.equal(result.treatment.spectralRepairs, null);
    assert.deepEqual(result.suspended, treatment.spectralRepairs);
  }
});

test('duplicate source paths are distinct clips and donor patches follow both of their source regions', () => {
  const clips = [clip('a', 48_000), clip('b', 48_000, 48_000, 2, 'a')];
  const before = joinTimeline(clips);
  const after = joinTimeline(moveJoinClip(clips, 'b', 0));
  const treatment = readTreatment({ spectralRepairs: [region(48_100, 49_000, {
    lowHz: 0, highHz: 24_000, tool: { kind: 'donor', donorFrame: 8_000, fadeMs: 5 },
  })] });
  const result = remapJoinRepairs(treatment, before, after);
  assert.equal(result.needsReview, 0);
  assert.deepEqual(result.treatment.spectralRepairs, [region(100, 1000, {
    lowHz: 0, highHz: 24_000, tool: { kind: 'donor', donorFrame: 56_000, fadeMs: 5 },
  })]);
  const cut = cutJoinRange(clips, before, { start: 8500, end: 8750 }, nextClip);
  assert.equal(remapJoinRepairs(treatment, before, joinTimeline(cut)).needsReview, 1);
});

test('incompatible learned repair profiles and click interpolation without edge samples require review', () => {
  const clips = [clip('a', 48_000, 48_000, 1), clip('b', 48_000, 48_000, 1)];
  const before = joinTimeline(clips);
  const treatment = readTreatment({ spectralRepairs: [
    region(48_000, 48_050, { interpolate: true }),
    region(5000, 7000, { tool: { kind: 'de_noise', profile: { sampleRate: 48_000, channels: 1, levels: [Array(1025).fill(-300)] } } }),
  ] });
  const after = joinTimeline(moveJoinClip(clips, 'b', 0), 48_000, 2);
  const result = remapJoinRepairs(treatment, before, after);
  assert.equal(result.needsReview, 2);
  assert.deepEqual(result.suspended, treatment.spectralRepairs);
});

test('saved Join drafts only accept identifiable clips with finite valid native frame ranges', () => {
  const a = clip('a');
  const serialized = JSON.parse(JSON.stringify([{ ...a, source: { ...a.source, tags: { title: 'Mix', unknown: 12 } } }]));
  assert.deepEqual(readJoinClips(serialized), [{ ...a, source: { ...a.source, tags: { title: 'Mix' } } }]);
  assert.equal(readJoinClips([a, a]), null);
  assert.equal(readJoinClips([{ ...a, endFrame: a.source.frames + 1 }]), null);
  assert.equal(readJoinClips([{ ...a, startFrame: Infinity }]), null);
  assert.equal(readJoinClips([{ ...a, source: { ...a.source, sourceStamp: '' } }]), null);
  assert.equal(readJoinClips([]), null);
});
