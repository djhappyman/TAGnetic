import assert from 'node:assert/strict';
import { test } from 'node:test';
import { noTreatment } from '../../app/ui/js/audio-treatment.ts';
import { drawTreatmentPlot } from '../../app/ui/js/audio-treatment-plot.ts';

function captureHistoryPaint(t) {
  class Trace {
    starts = [];

    moveTo(x, y) { this.starts.push([x, y]); }
    lineTo() {}
    closePath() {}
  }

  const transforms = [];
  let offset = 0;
  let strokes = [];
  let fills = [];
  let labels = [];
  let clip;
  let rectangle;
  const ctx = {
    setTransform() { offset = 0; },
    save() { transforms.push(offset); },
    restore() { offset = transforms.pop(); },
    translate(x) { offset += x; },
    clearRect() {},
    beginPath() {},
    rect(x, y, width, height) { rectangle = [x + offset, y, width, height]; },
    clip() { clip = rectangle; },
    fillText(text, x) { labels.push([text, x]); },
    moveTo() {},
    lineTo() {},
    fill() { fills.push({ color: this.fillStyle, alpha: this.globalAlpha }); },
    setLineDash() {},
    stroke(path) {
      if (path) strokes.push({ path, offset, color: this.strokeStyle, width: this.lineWidth });
    },
  };
  const globals = {
    window: { devicePixelRatio: 1 }, Path2D: Trace,
    getComputedStyle: () => ({ getPropertyValue: () => '' }),
  };
  const previous = new Map(Object.keys(globals).map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
  Object.assign(globalThis, globals);
  t.after(() => {
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
  });

  const canvas = { getContext: () => ctx };
  return (history, historyEnd, width = 430, threshold = -18) => {
    strokes = [];
    fills = [];
    labels = [];
    drawTreatmentPlot(canvas, width, 200, 'dynamics', noTreatment, 48_000, null,
      { mode: 'compressor', history, historyEnd, historyThreshold: threshold, outputStereo: true });
    return { signal: strokes.find(stroke => stroke.width === 2), clip, strokes, fills, labels };
  };
}

const reading = (time, discontinuity = false, reduction = -3) => ({ time, input: -15, reduction, discontinuity });

test('Dynamics history keeps its clip fixed while reusing and scrolling trace geometry', t => {
  const paint = captureHistoryPaint(t);
  const history = [reading(0), reading(2), reading(4, true), reading(6)];

  const initial = paint(history, 6);
  const animated = paint(history, 6.125, 430, -24);
  assert.equal(animated.signal.path, initial.signal.path);
  assert.deepEqual(animated.clip, initial.clip);
  assert.deepEqual(animated.clip, [34, 30, 310, 136]);
  assert.deepEqual(animated.labels.filter(([label]) => label === 'L' || label === 'R'), [['L', 362], ['R', 378], ['L', 399], ['R', 415]]);
  assert.ok(Math.abs(initial.signal.offset - animated.signal.offset - 310 * 0.125 / 6) < 1e-9);
  assert.equal(initial.signal.path.starts.length, 2, 'a real discontinuity starts a new stroke');

  history.push(reading(6.25));
  history.shift();
  const updated = paint(history, 6.25);
  assert.notEqual(updated.signal.path, initial.signal.path);
  assert.notEqual(paint(history, 6.25, 470).signal.path, updated.signal.path);
  history.length = 0;
  assert.equal(paint(history, 0).signal.path.starts.length, 0);
});

test('Dynamics traces measured gain reduction from zero separately from the retained signal', t => {
  const paint = captureHistoryPaint(t);
  const y = db => 30 + 136 * (1 - (db + 60) / 60);
  const active = paint([reading(0), reading(6)], 6);
  const [inputCeiling, retained, gainReduction] = active.strokes;
  assert.equal(inputCeiling.path.starts[0][1], y(-15));
  assert.equal(retained.path.starts[0][1], y(-18));
  assert.equal(gainReduction.path.starts[0][1], y(-3));
  assert.equal(gainReduction.color, '#fa9e9e');
  assert.equal(inputCeiling.color, retained.color);
  assert.deepEqual(active.fills.map(fill => fill.color), [retained.color, retained.color]);
  assert.ok(active.fills[0].alpha > active.fills[1].alpha);

  const inactive = paint([reading(0, false, 0), reading(6, false, 0)], 6);
  assert.equal(inactive.strokes.length, 1);
  assert.equal(inactive.signal.path.starts[0][1], y(-15));
  assert.equal(inactive.fills.length, 1);
});
