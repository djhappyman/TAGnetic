import { expect, test } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { resolve, sep } from 'node:path';
import { noTreatment } from '../../app/ui/js/audio-treatment.ts';

const build = resolve('.test-dist');
const sourceId = 'dynamics-fixture';

async function openDynamics(page) {
  await page.route('http://tagrex.test/**', async route => {
    const path = resolve(build, '.' + new URL(route.request().url()).pathname);
    if (!path.startsWith(build + sep)) return route.abort();
    try {
      await route.fulfill({
        body: await readFile(path),
        contentType: path.endsWith('.js') ? 'text/javascript' : path.endsWith('.css') ? 'text/css' : path.endsWith('.woff2') ? 'font/woff2' : 'text/html',
      });
    } catch { await route.fulfill({ status: 404, body: 'Missing fixture' }); }
  });
  await page.addInitScript(state => {
    const handlers = new Map();
    window.dynamicsCalls = [];
    window.sendDynamicsState = patch => { Object.assign(state, patch); snapshot(); };
    window.sendDynamicsProbe = probe => handlers.get('tagnetic:audio-tools-probe')?.({ payload: { sourceId: state.sourceId, probe } });
    const snapshot = () => handlers.get('tagnetic:audio-tools-state')?.({ payload: { ...state, settings: { ...state.settings } } });
    window.__TAURI__ = {
      event: {
        async listen(name, callback) { handlers.set(name, callback); return () => handlers.delete(name); },
        async emitTo(_target, _event, payload) {
          window.dynamicsCalls.push(payload);
          if (payload.action === 'edit') {
            Object.assign(state.settings, payload.patch);
            state.revision = payload.revision;
          }
          if (payload.action === 'sync' || payload.action === 'edit') queueMicrotask(snapshot);
        },
      },
    };
  }, {
    sourceId, frame: 48_000, frames: 480_000, sampleRate: 48_000, stereo: true,
    playing: false, original: false, loop: false,
    settings: { ...noTreatment, compressorDb: -18, compressorRatio: 3 },
    theme: { theme: 'dark', palette: 'navy', accent: [] },
    normalisation: { loudnessLufs: -22.7, gainDb: 4.7 },
  });
  await page.goto('http://tagrex.test/app/ui/audio-tools.html?tool=dynamics');
  await expect(page.getByRole('button', { name: /Threshold, −?-?18/ })).toBeEnabled();
}

test('the compressor rolls back a dial drag, supports exact dial values and keeps audition momentary', async ({ page }) => {
  await openDynamics(page);

  await page.getByRole('button', { name: 'Input gain, 0 dB' }).press('Enter');
  const inputGain = page.getByRole('textbox', { name: 'Input gain in dB' });
  await expect(inputGain).toHaveValue('0');
  await inputGain.fill('12');
  await inputGain.press('Enter');
  await expect.poll(() => page.evaluate(() => window.dynamicsCalls.findLast(call => call.action === 'edit')?.patch))
    .toEqual({ compressorInputDb: 12 });

  const threshold = page.getByRole('button', { name: /^Threshold,/ });
  const position = await threshold.boundingBox();
  const x = position.x + position.width / 2;
  const y = position.y + position.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y + 48);
  await expect(threshold).not.toHaveAccessibleName(/Threshold, -18/);
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect(threshold).toHaveAccessibleName(/Threshold, -18/);
  const edits = await page.evaluate(() => window.dynamicsCalls.filter(call => call.action === 'edit' && call.gesture));
  expect(edits.at(-1).patch.compressorDb).toBe(-18);
  expect(new Set(edits.map(edit => edit.gesture)).size).toBe(1);

  const difference = page.getByRole('button', { name: 'Hear what compression removes' });
  await expect(difference).toBeEnabled();
  await difference.focus();
  await page.keyboard.down('Space');
  await expect(difference).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.up('Space');
  await expect(difference).toHaveAttribute('aria-pressed', 'false');
  expect(await page.evaluate(() => window.dynamicsCalls.filter(call => call.action.includes('audition') || call.action.includes('difference')).map(call => call.action)))
    .toEqual(['difference-compressor', 'stop-audition']);

  const knee = page.getByRole('button', { name: 'Knee, 0 dB' });
  await knee.press('Enter');
  await page.getByRole('textbox', { name: 'Knee in dB' }).fill('6');
  await page.getByRole('textbox', { name: 'Knee in dB' }).press('Enter');
  await expect(page.getByRole('button', { name: 'Knee, 6 dB' })).toBeFocused();

  const detector = page.getByRole('button', { name: /^Detector,/ });
  await expect(detector).toHaveAccessibleName('Detector, Off');
  await detector.press('Enter');
  const cutoff = page.getByRole('textbox', { name: 'Detector in Hz' });
  await cutoff.fill('80');
  await cutoff.press('Enter');
  await expect(detector).toHaveAccessibleName('Detector, 80 Hz');
  await detector.press('Enter');
  await cutoff.fill('0');
  await cutoff.press('Enter');
  await expect(detector).toHaveAccessibleName('Detector, Off');

  const attackDial = page.getByRole('button', { name: 'Attack, 8 ms' });
  await attackDial.press('Enter');
  const attack = page.getByLabel('Attack in ms', { exact: true });
  await attack.fill('0.15');
  await attack.press('Escape');
  await expect(attackDial).toBeFocused();
  await attackDial.press('Enter');
  await attack.fill('0.15');
  await attack.press('Enter');
  await expect.poll(() => page.evaluate(() => window.dynamicsCalls.findLast(call => call.action === 'edit')?.patch.compressorAttackMs)).toBe(0.15);

});

test('Dynamics starts on history, retains zero Mix and ignores mismatched audition meters', async ({ page }) => {
  await openDynamics(page);
  const chart = page.getByRole('group', { name: 'Compressor response and gain reduction' });
  await expect(chart.getByText('Gain reduction', { exact: true })).toHaveCount(0);
  await expect(chart.getByRole('group', { name: 'Compressor controls' }).getByRole('button')).toHaveCount(10);
  await expect(chart.getByRole('button', { name: /Reset peak hold|Show compressor curve/ })).toHaveCount(0);
  await expect(page.getByRole('button', { name: /^(Original|Treated|Undo|Redo|Match preview levels|Quiet-gap reduction controls|Gain controls|Normalise controls)$/ })).toHaveCount(0);
  const transport = page.getByRole('group', { name: 'Preview controls' });
  await expect(transport.getByRole('button', { name: 'Compressor', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('slider', { name: 'Compression threshold' })).toHaveCount(0);
  const mix = page.getByRole('button', { name: 'Mix, 100 %' });
  await mix.press('Enter');
  const input = page.getByLabel('Mix in %', { exact: true });
  await input.fill('0');
  await input.press('Enter');
  await expect(page.getByRole('button', { name: 'Mix, 0 %' })).toBeFocused();
  await page.evaluate(() => window.sendDynamicsState({ playing: true, clockRunning: true, transportSequence: 2 }));
  await expect(page.getByText('Waiting for live playback')).toBeVisible();
  await page.evaluate(() => window.sendDynamicsProbe({
    frequencies: [], original: [], treated: [], reduction: [-6], input: -10, output: -16,
    inputPeak: -5, outputPeak: -11, outputChannelPeaks: [-11, -16], outputOverload: true,
    playbackFrame: 48_000, playbackSequence: 1, playbackOriginal: false, fromPlayback: true,
  }));
  const meters = page.locator('[id$="-meters"]');
  await expect(meters).not.toContainText('Gain reduction −6.0 dB');
  await page.evaluate(() => window.sendDynamicsProbe({
    frequencies: [], original: [], treated: [], reduction: [-6], input: -10, output: -16,
    inputPeak: -5, outputPeak: -11, outputChannelPeaks: [-11, -16], outputOverload: true,
    playbackFrame: 52_000, playbackSequence: 2, playbackOriginal: false, fromPlayback: true,
  }));
  await expect(page.getByText('Waiting for live playback')).toHaveCount(0);
  await expect(meters).toContainText('Gain reduction −6.0 dB');
  await page.evaluate(() => window.sendDynamicsState({ monitor: 'difference-compressor' }));
  await expect(page.getByText('Waiting for live playback')).toBeVisible();
});

test('the dials float over a full-height chart at both normal and minimum window sizes', async ({ page }) => {
  await openDynamics(page);
  const chart = page.getByRole('group', { name: 'Compressor response and gain reduction' });
  const canvas = chart.locator('canvas.history-guide');
  const dials = chart.getByRole('group', { name: 'Compressor controls' });
  for (const [width, height] of [[680, 510], [420, 320]]) {
    await page.setViewportSize({ width, height });
    const graph = await canvas.boundingBox();
    const controls = await dials.boundingBox();
    expect(controls.y).toBeGreaterThan(graph.y);
    expect(controls.y + controls.height).toBeLessThan(graph.y + graph.height - 24);
    expect(controls.x + controls.width).toBeLessThan(graph.x + graph.width - 80);
    const knee = chart.getByRole('button', { name: 'Knee, 0 dB' });
    await expect(knee).toBeInViewport();
    await knee.press('Enter');
    await expect(chart.getByRole('textbox', { name: 'Knee in dB' })).toBeInViewport();
    expect(await canvas.boundingBox()).toEqual(graph);
    await page.keyboard.press('Escape');
    await expect(knee).toBeFocused();
  }
});

test('power fades and locks the graph, then threshold edits update the live guide', async ({ page }) => {
  await page.addInitScript(() => {
    const fillText = CanvasRenderingContext2D.prototype.fillText;
    CanvasRenderingContext2D.prototype.fillText = function (label, x, y, ...rest) {
      if (label.startsWith('Threshold ')) window.dynamicsGuide = { label, y };
      fillText.call(this, label, x, y, ...rest);
    };
  });
  await openDynamics(page);
  await page.evaluate(noTreatment => window.sendDynamicsState({
    settings: { ...noTreatment, compressorDb: 0 }, playing: true, clockRunning: true, transportSequence: 2,
  }), noTreatment);
  const power = page.getByRole('button', { name: 'Compressor', exact: true });
  await expect(power).toHaveAttribute('aria-pressed', 'false');
  const graph = page.locator('.compressor-content');
  const controls = page.getByRole('group', { name: 'Compressor controls' });
  await expect(graph).toHaveCSS('opacity', '0.38');
  await expect(graph).toHaveCSS('transition-duration', '0.18s');
  await expect(controls).toHaveAttribute('aria-disabled', 'true');
  await expect(controls.getByRole('button', { name: /^Threshold,/ })).toBeDisabled();
  const fade = () => page.evaluate(async () => {
    const layer = document.querySelector('.compressor-content');
    const canvas = layer.querySelector('.history-signal');
    const button = document.querySelector('button[aria-label="Compressor"]');
    const frames = [Number(getComputedStyle(layer).opacity)];
    const started = performance.now();
    button.click();
    await new Promise(resolve => {
      function sample(now) {
        frames.push(Number(getComputedStyle(layer).opacity));
        if (now - started < 235) requestAnimationFrame(sample);
        else resolve();
      }
      requestAnimationFrame(sample);
    });
    return { frames, retained: canvas === document.querySelector('.compressor-content .history-signal') };
  });
  for (const direction of [1, -1, 1]) {
    const { frames, retained } = await fade();
    expect(retained).toBe(true);
    expect(frames.some(opacity => opacity > 0.4 && opacity < 0.98)).toBe(true);
    expect(frames.every((opacity, index) => index === 0 || direction * (opacity - frames[index - 1]) >= -0.002)).toBe(true);
  }
  await expect(power).toHaveAttribute('aria-pressed', 'true');
  await expect(graph).toHaveCSS('opacity', '1');
  await expect(controls).toHaveAttribute('aria-disabled', 'false');
  await expect(page.getByRole('button', { name: 'Pause' })).toBeVisible();
  const guide = () => page.evaluate(() => window.dynamicsGuide);
  await expect.poll(async () => (await guide())?.label).toBe('Threshold −18 dBFS');
  const initial = await guide();
  const ring = page.getByRole('button', { name: /Threshold, -18/ });
  const rect = await ring.boundingBox();
  const x = rect.x + rect.width / 2;
  const y = rect.y + 20;
  await page.mouse.move(x, y);
  await page.mouse.down();
  try {
    await page.mouse.move(x, y + 40, { steps: 5 });
    await expect(power).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(async () => (await guide()).y).toBeGreaterThan(initial.y);
    const moved = await guide();
    await page.evaluate(() => window.sendDynamicsProbe({
      frequencies: [], original: [], treated: [], reduction: [-6], input: -12, output: -18,
      detector: -12, playbackFrame: 52_000, playbackSequence: 2, playbackOriginal: false, fromPlayback: true,
    }));
    await expect(page.locator('[id$="-meters"]')).toContainText('Gain reduction −6.0 dB');
    await page.mouse.move(x, y + 62, { steps: 5 });
    await expect.poll(async () => (await guide()).y).toBeGreaterThan(moved.y);
  } finally {
    await page.mouse.up();
  }
});

test('power changes and late playback readings keep the signal trace connected', async ({ page }) => {
  await page.addInitScript(() => {
    const moves = new WeakMap();
    const moveTo = Path2D.prototype.moveTo;
    Path2D.prototype.moveTo = function (...args) {
      moves.set(this, (moves.get(this) ?? 0) + 1);
      return moveTo.apply(this, args);
    };
    const stroke = CanvasRenderingContext2D.prototype.stroke;
    CanvasRenderingContext2D.prototype.stroke = function (path) {
      if (path instanceof Path2D && this.lineWidth === 2) window.signalSegments = moves.get(path) ?? 0;
      return stroke.apply(this, arguments);
    };
  });
  await openDynamics(page);
  const power = page.getByRole('button', { name: 'Compressor', exact: true });
  await power.click();
  await expect(power).toHaveAttribute('aria-pressed', 'false');
  await page.evaluate(() => window.sendDynamicsState({ playing: true, clockRunning: true, transportSequence: 3 }));
  const probe = (frame, detector) => page.evaluate(({ frame, detector }) => window.sendDynamicsProbe({
    frequencies: [], original: [], treated: [], input: -10, output: detector ? -16 : -10,
    detector, reduction: detector ? [-6] : [], fromPlayback: true, playbackOriginal: false,
    playbackSequence: 3, playbackFrame: frame,
  }), { frame, detector });
  await probe(4800);
  await expect(page.locator('[id$="-meters"]')).toContainText('Input −10.0 dBFS');
  await power.click();
  await expect(power).toHaveAttribute('aria-pressed', 'true');
  await probe(28800, -13);
  await expect(page.locator('[id$="-meters"]')).toContainText('Gain reduction −6.0 dB');
  await expect.poll(() => page.evaluate(() => window.signalSegments)).toBe(1);
});

test('live history advances on display frames between new readings without repainting the trace', async ({ page }) => {
  await openDynamics(page);
  const result = await page.evaluate(async () => {
    const signal = document.querySelector('.history-signal');
    const ctx = signal.getContext('2d');
    const clear = ctx.clearRect;
    let paints = 0;
    ctx.clearRect = function (...args) {
      paints++;
      return clear.apply(this, args);
    };
    let movement = 0;
    let previous = signal.style.transform;
    let frame;
    let reading = 0;
    window.sendDynamicsState({ playing: true, clockRunning: true, transportSequence: 5 });
    const send = () => {
      reading++;
      window.sendDynamicsProbe({
        frequencies: [], original: [], treated: [], reduction: [-4], input: -12, output: -16,
        fromPlayback: true, playbackFrame: 1600 * reading, playbackSequence: 5, playbackOriginal: false,
      });
    };
    const measure = () => {
      const current = signal.style.transform;
      if (current !== previous) movement++;
      previous = current;
      frame = requestAnimationFrame(measure);
    };
    const timer = setInterval(send, 1000 / 30);
    frame = requestAnimationFrame(measure);
    try {
      await new Promise(resolve => setTimeout(resolve, 1150));
      return { movement, paints, reading, width: signal.width };
    } finally {
      clearInterval(timer);
      cancelAnimationFrame(frame);
      delete ctx.clearRect;
    }
  });
  expect(result.width).toBeGreaterThan(150);
  expect(result.paints).toBeLessThanOrEqual(result.reading + 2);
  expect(result.movement).toBeGreaterThan(result.paints + 6);
});
