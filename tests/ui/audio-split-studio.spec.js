import { test, expect } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { resolve, sep } from 'node:path';
import { openTagSource } from './navigation.js';

const root = resolve(process.env.TAGNETIC_STUDIO_FIXTURE ?? '.test-dist');

async function serveFixture(route) {
  const path = resolve(root, '.' + new URL(route.request().url()).pathname);
  if (!path.startsWith(root + sep)) return route.abort();
  try {
    await route.fulfill({
      body: await readFile(path),
      contentType: path.endsWith('.js') ? 'text/javascript' : path.endsWith('.css') ? 'text/css' : path.endsWith('.woff2') ? 'font/woff2' : 'text/html',
    });
  } catch { await route.fulfill({ status: 404, body: 'Missing fixture' }); }
}

test.beforeEach(async ({ page }) => {
  await page.route('http://tagrex.test/**', serveFixture);
  await page.goto('http://tagrex.test/app/ui/index.html');
  await expect.poll(() => page.evaluate(() => typeof window.tagrex?.openLibrary)).toBe('function');
  await page.evaluate(async () => {
    document.getElementById('root').value = '/music';
    await window.tagrex.openLibrary();
    document.getElementById('discogs-token').value = 'fixture';
    const calls = [];
    const peaks = Array.from({ length: 512 }, (_, index) => (index % 2 ? 1 : -1) * (0.3 + 0.5 * Math.sin(index / 11) ** 2));
    function stereoWaveform(first = 0, last = 480000, bins = 256) {
      const peaks = [];
      const rms = [];
      for (let bin = 0; bin < bins; bin++) {
        const frame = first + (bin + 0.5) * (last - first) / bins;
        // The left channel keeps identical peaks but has two distinct energy levels.
        peaks.push(-0.8, 0.8, 0, 0);
        rms.push(frame < 240000 ? 0.21 : 0.64, 0);
      }
      return { peaks, rms };
    }
    const stereo = stereoWaveform();
    let finishExport;
    let reviewIndex = 0;
    const joinSources = new Map();
    let reviewed = null;
    window.studioFixture = { calls, slow: false, picked: '/exports', slowOpen: false, refreshes: [] };
    const eventHandlers = new Map();
    const toolVisibility = new Map();
    const toolPins = new Map();
    window.__TAURI__ = {
      event: {
        async listen(name, handler) {
          eventHandlers.set(name, handler);
          return () => eventHandlers.delete(name);
        },
        async emitTo(target, name, payload) {
          if (target === 'main') eventHandlers.get(name)?.({ payload });
          else if (name === 'tagnetic:audio-tools-state') {
            if (target === 'audio-tool-repair') window.studioFixture.repairUpdates?.push(JSON.parse(JSON.stringify(payload)));
            const previous = window.studioFixture.toolSnapshots?.[target];
            const state = payload?.sourceId === previous?.sourceId && payload && !payload.settings
              ? { ...payload, settings: previous.settings } : payload;
            window.studioFixture.toolSnapshots = { ...window.studioFixture.toolSnapshots, [target]: state };
          } else if (name === 'tagnetic:audio-tools-probe') {
            window.studioFixture.toolProbes = { ...window.studioFixture.toolProbes, [target]: payload };
          } else if (name === 'tagnetic:audio-tools-meter') {
            window.studioFixture.meterUpdates?.push({ ...payload, time: performance.now() });
          } else if (name === 'tagnetic:audio-tools-flush') {
            window.studioFixture.toolFence = payload;
          }
        },
      },
      core: {
        async invoke(command, args) {
          const timed = command === 'audio_split_transport' && window.studioFixture.repairUpdates;
          calls.push({ command, args, ...(timed ? { at: performance.now() } : {}) });
          switch (command) {
            case 'open_provider_page': return;
            case 'read_cover_summary': return { samples: [] };
            case 'read_cover_image': return { mime: 'image/png', data_base64: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jX1sAAAAASUVORK5CYII=' };
            case 'audio_split_join_inspect':
              return args.paths.map(path => ({
                path, frames: 480000, sampleRate: 48000, channels: 2, sourceStamp: path,
                tags: { album: 'Fixture session', ...window.studioFixture.joinTags?.[path] },
              }));
            case 'audio_split_join_open': {
              if (window.studioFixture.slowJoin) await new Promise((resolve, reject) => {
                window.studioFixture.finishJoin = resolve;
                window.studioFixture.rejectJoin = reject;
                (window.studioFixture.joinWaiters ||= []).push(resolve);
              });
              const id = 'joined-' + (joinSources.size + 1);
              const sampleRate = args.sampleRate ?? 48000;
              const lengths = args.clips.map(clip => Math.max(1, Math.round((clip.endFrame - clip.startFrame) * sampleRate / 48000)));
              let preceding = 0;
              const frames = args.clips.reduce((sum, clip, index) => {
                preceding = index && clip.fadeIn ? Math.min(
                  Math.floor(clip.fadeIn.durationMs * sampleRate / 1000), lengths[index - 1] - preceding, lengths[index],
                ) : 0;
                return sum + lengths[index] - preceding;
              }, 0);
              const clipWaveforms = args.clips.map(clip => ({
                overview: peaks.map(value => value * (clip.path.endsWith('first.wav') ? 0.55 : 0.9)),
                overviewRms: [],
              }));
              const source = { id, path: '/private/join/' + id + '.wav', frames, sampleRate,
                channels: 2, sourceStamp: id, overview: peaks, clipWaveforms, joinClipDetail: !!window.studioFixture.rawClipDetail, tags: { album: 'Fixture session' } };
              joinSources.set(id, source);
              return source;
            }
            case 'audio_split_join_measure': return [{ lufs: -20, gainDb: 2 }];
            case 'audio_split_join_write_cue': return [];
            case 'audio_split_join_trim':
              return args.clips.map(clip => ({ start: clip.startFrame + 12000, end: clip.endFrame - 12000 }));
            case 'audio_split_open':
              if (window.studioFixture.slowOpen) await new Promise(resolve => { window.studioFixture.finishOpen = resolve; });
              return { id: 'recording', path: args.path, frames: 480000, sampleRate: window.studioFixture.sampleRate || 48000, originalFormat: window.studioFixture.originalFormat, sourceStamp: 'unchanged-master', tags: { album: 'Saved album', ...window.studioFixture.sourceTags }, overview: peaks, ...(window.studioFixture.stereo ? {
                stereoOverview: stereo.peaks, stereoOverviewRms: stereo.rms,
                overviewRms: stereo.rms.filter((_, index) => index % 2 === 0).map(value => value * Math.SQRT1_2),
              } : {}) };
            case 'audio_split_loading':
              return { frames: 480000, sampleRate: 48000, scannedFrames: 48000, overview: peaks, ...window.studioFixture.joinLoading };
            case 'audio_split_cancel_open':
              window.studioFixture.finishOpen?.();
              return;
            case 'audio_split_reveal': return;
            case 'audio_split_peaks': {
              if (args.clipIndex !== undefined) {
                const count = Math.min(args.bins, args.endFrame - args.startFrame);
                return Float32Array.from({ length: count * 3 }, (_, index) => index < count * 2 ? (index % 2 ? 0.35 : -0.35) : 0.12).buffer;
              }
              if (!args.stereo) {
                const count = args.id.startsWith('joined-') ? Math.min(args.bins, args.endFrame - args.startFrame) * 2 : peaks.length;
                return Float32Array.from({ length: count }, (_, index) => peaks[index % peaks.length]).buffer;
              }
              const tile = stereoWaveform(args.startFrame, args.endFrame, Math.min(args.bins, args.endFrame - args.startFrame));
              return Float32Array.from(args.energy ? [...tile.peaks, ...tile.rms] : tile.peaks).buffer;
            }
            case 'audio_split_treatment':
              if (window.studioFixture.holdTreatment) await new Promise(resolve => { (window.studioFixture.treatmentWaiters ||= []).push(resolve); });
              return { gainDb: args.treatment.normalize ? 4.2 : 0, loudnessLufs: -22.2, outputChannels: args.treatment.mono === 'off' ? 2 : 1 };
            case 'audio_split_compare_levels': {
              if (window.studioFixture.holdComparison) await new Promise(resolve => { window.studioFixture.releaseComparison = resolve; });
              const measure = treatment => ({ input: -30, output: -30, ...window.studioFixture.treatmentProbe?.({ ...args, treatment }) });
              return { ...measure(args.treatment), alternateOutput: measure(args.alternate).output };
            }
            case 'audio_split_probe': {
              const probe = window.studioFixture.treatmentProbe?.(args);
              return { input: -30, output: -30, ...(probe instanceof Promise ? await probe : probe) };
            }
            case 'audio_split_eq_learn_threshold': return -32.5;
            case 'audio_split_eq_match':
              return window.studioFixture.eqMatchResult ?? [{ id: 1, kind: 'bell', hz: 2500, gainDb: -4, q: 140 }];
            case 'audio_split_tool_window':
              if (args.action === 'hide_all') { toolVisibility.clear(); return false; }
              if (args.action === 'pin' || args.action === 'unpin') toolPins.set(args.kind, args.action === 'pin');
              if (['pin', 'unpin', 'is_pinned'].includes(args.action)) return toolPins.get(args.kind) ?? false;
              toolVisibility.set(args.kind, args.action === 'toggle' && !toolVisibility.get(args.kind));
              return toolVisibility.get(args.kind);
            case 'audio_split_status':
              if (args.audition) return { playing: true, loading: false, sequence: args.sequence };
              return window.studioFixture.statusProbe?.(args) ?? { frame: 48001, playing: true };
            case 'audio_split_meter':
              return args.channel ? null : window.studioFixture.outputPeaks ?? null;
            case 'audio_split_audition_output': return;
            case 'audio_split_transport':
            case 'audio_split_close': return;
            case 'audio_split_cue':
              return { sourceName: 'other-master.flac', markers: [
                { frame: 48000, title: 'CUE first', artist: 'CUE artist', tags: { composer: 'CUE composer', isrc: 'GBABC2312345' }, index01: 75 },
                { frame: 144000, title: 'CUE second', index00: 210, index01: 225, pregapFrame: 134400, postgap: 4 },
              ], tags: { album: 'CUE album' }, warnings: ['This sheet has a POSTGAP instruction.'] };
            case 'audio_split_write_cue': return ['The saved CUE rounds to CD frames.'];
            case 'audio_split_discogs':
              if (args.releaseId === '65432') {
                if (args.anchors.some((item, index) => index > 0
                  && (item.startIndex < args.anchors[index - 1].endIndex || item.frame <= args.anchors[index - 1].frame))) {
                  throw new Error('Anchor track ranges and times must increase.');
                }
                const rows = ['A1', 'A2', 'B1', 'B2', 'C1', 'D1', 'C2', 'E1', 'E1'].map((position, index) => {
                  const anchor = args.anchors.find(item => item.startIndex <= index && item.endIndex > index);
                  return {
                    position, title: 'Release track ' + (index + 1), side: position[0], durationSeconds: 1,
                    frame: anchor ? anchor.frame + (index - anchor.startIndex) * 48000 : null,
                  };
                });
                return { rows, warnings: [] };
              }
              return { rows: [
                { position: 'A1', title: 'Release first', durationSeconds: 1, frame: args.anchors.length ? args.anchors[0].frame : null },
                { position: 'A2', title: 'Release second', durationSeconds: 1, frame: args.anchors.length ? args.anchors[0].frame + 48000 : null },
              ], tags: { album: 'Discogs release', genre: 'Electronic' }, warnings: [], spans: args.anchors.length ? [{ startIndex: 0, endIndex: 2, expectedEndFrame: args.anchors[0].frame + 96000, availableEndFrame: 480000 }] : [] };
            case 'audio_split_preview': {
              const { request } = args;
              const joined = joinSources.get(request.sessionId);
              if (joined) {
                reviewed = { id: 'review-' + ++reviewIndex, splitMethod: 'exact', warnings: [], backups: [],
                  outputs: [{ path: request.destination + '/Joined recording.' + request.format,
                    startFrame: 0, endFrame: joined.frames, sampleRate: joined.sampleRate, tags: request.tags }] };
                return reviewed;
              }
              const files = request.segments || request.sources.map(() => ({ include: true, startFrame: 0, tags: {} }));
              const cut = frame => request.splitMethod === 'copy' && frame === 144000 ? 143616 : frame;
              const directory = request.saveMode === 'folder' ? request.destination : '/music';
              const backups = request.saveMode === 'replace'
                ? request.sources.map(source => ({ source, path: (request.backupDirectory || '/recovery') + '/' + source.split('/').at(-1) }))
                : [];
              reviewed = {
                id: 'review-' + ++reviewIndex, splitMethod: request.splitMethod, warnings: ['Review the final tags.'], backups,
                outputs: files.flatMap((item, index) => {
                  const end = files[index + 1]?.startFrame ?? 480000;
                  return item.include ? [{
                    path: `${directory}/track-${index + 1}.${request.format}`,
                    startFrame: cut(item.startFrame), endFrame: cut(end),
                    requestedStartFrame: item.startFrame, requestedEndFrame: end,
                    sampleRate: 48000, tags: { ...request.tags, ...item.tags },
                  }] : [];
                }),
              };
              return reviewed;
            }
            case 'audio_split_progress': return { phase: 'Encoding', completed: 0, total: 2, framesDone: 10, framesTotal: 480000 };
            case 'audio_split_export': {
              if (window.studioFixture.slow) return await new Promise((resolve, reject) => { finishExport = reject; });
              return {
                paths: reviewed.outputs.map(output => output.path),
                replaced: reviewed.backups.map(backup => backup.source),
                backups: reviewed.backups.map(backup => backup.path),
                warnings: window.studioFixture.exportWarnings,
              };
            }
            case 'audio_split_undo_replacement': return {
              paths: reviewed.backups.map(backup => backup.source),
              removed: reviewed.outputs.map(output => output.path),
            };
            case 'audio_split_reveal': return;
            case 'audio_split_cancel':
              finishExport?.('Export stopped');
              finishExport = undefined;
              return;
            default: throw new Error('Unexpected audio studio call ' + command);
          }
        },
      },
      dialog: {
        open: async () => window.studioFixture.picked,
        save: async () => '/exports/draft.cue',
      },
    };
  });
});

const calls = (page, action) => page.evaluate(name => window.studioFixture.calls.filter(call => call.command === 'audio_split_' + name), action);
const rows = studio => studio.getByRole('region', { name: 'Tracks', exact: true }).locator('button.track');
const reviewAndSave = studio => studio.getByRole('button', { name: 'Review & save' }).click();
const advanced = studio => studio.getByRole('button', { name: 'Output settings' }).click();

test('dragging a Join selection moves its timeline tabs sideways and saves the order on drop', async ({ page }) => {
  await page.evaluate(() => document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
    detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav', '/music/third.wav'] },
  })));
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const list = studio.getByRole('group', { name: 'Clip order' });
  const first = list.getByRole('button', { name: /first/ });
  const second = list.getByRole('button', { name: /second/ });
  const third = list.getByRole('button', { name: /third/ });
  const tabs = studio.getByRole('group', { name: 'Timeline tracks' });
  const firstTab = tabs.locator('.track-header').filter({ hasText: /first/ });
  await expect(firstTab).toContainText('0:10');
  await first.click();
  await third.click({ modifiers: ['Control'] });
  await expect(list.locator('button[aria-pressed=true]')).toHaveText([/first/, /third/]);
  await third.click({ modifiers: ['Control'] });
  await first.click();
  await second.click({ modifiers: ['Shift'] });
  await expect(list.locator('button[aria-pressed=true]')).toHaveCount(2);
  await expect(tabs.locator('button[aria-pressed=true]')).toHaveCount(2);
  const from = await second.boundingBox();
  const to = await third.boundingBox();
  const originalX = (await firstTab.boundingBox()).x;
  await page.mouse.move(from.x + 20, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + 20, to.y + to.height * 0.85, { steps: 10 });
  await expect(studio.locator('.join-drag-card')).toHaveText(['first', 'second']);
  await expect(firstTab).toHaveAttribute('data-grabbed', 'true');
  await expect(tabs.locator('.track-header').filter({ hasText: /third/ })).toHaveAttribute('data-muted', 'true');
  await expect(studio.locator('.cached-wave[data-muted=true]')).toHaveCount(1);
  const grabbedWave = studio.locator('.cached-wave[data-grabbed=true]').first();
  await expect.poll(async () => (await firstTab.boundingBox()).x).toBeGreaterThan(originalX + 10);
  expect((await grabbedWave.boundingBox()).x).toBeGreaterThan(originalX + 10);
  expect(await calls(page, 'join_open')).toHaveLength(1);
  await page.mouse.up();
  await expect(list.locator('strong')).toHaveText(['third', 'first', 'second']);
  await expect(studio.getByText('Moved 2 clips.')).toBeVisible();
  expect((await calls(page, 'join_open')).at(-1).args.clips.map(clip => clip.path))
    .toEqual(['/music/third.wav', '/music/first.wav', '/music/second.wav']);
  await expect(tabs.locator('[data-muted=true]')).toHaveCount(0);
  await second.press('Control+ArrowUp');
  await expect(list.locator('strong')).toHaveText(['first', 'second', 'third']);
});

test('Join uses title and artist and can switch rows and timeline tabs to filenames', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.joinTags = { '/music/first.wav': { title: 'Night Drive', artist: 'Quiet Hours' } };
    document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
      detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav'] },
    }));
  });
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const list = studio.getByRole('group', { name: 'Clip order' });
  const tabs = studio.getByRole('group', { name: 'Timeline tracks' });
  await expect(list.locator('strong').first()).toHaveText('Night Drive');
  await expect(list.getByText('Quiet Hours')).toBeVisible();
  await expect(list.locator('[title]')).toHaveCount(0);
  await expect(tabs.locator('.track-header').filter({ hasText: /Night Drive/ })).toBeVisible();
  const filenames = studio.getByRole('button', { name: 'Show filenames' });
  await expect(filenames).toHaveAttribute('aria-pressed', 'false');
  await filenames.click();
  await expect(list.locator('strong').first()).toHaveText('first.wav');
  await expect(list.getByText('Quiet Hours')).toHaveCount(0);
  await expect(tabs.locator('.track-header').filter({ hasText: /first\.wav/ })).toBeVisible();
});

test('holding a Join tab moves cached audio and a second drag supersedes a ghosted rebuild', async ({ page }) => {
  await page.evaluate(() => document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
    detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav', '/music/third.wav'] },
  })));
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const tabs = studio.getByRole('group', { name: 'Timeline tracks' });
  const list = studio.getByRole('group', { name: 'Clip order' });
  const first = tabs.locator('.track-header').filter({ hasText: /first/ });
  const third = tabs.locator('.track-header').filter({ hasText: /third/ });
  await expect(first).toBeVisible();
  await page.evaluate(() => {
    window.studioFixture.slowJoin = true;
    window.studioFixture.joinLoading = { frames: 1440000, scannedFrames: 480000 };
  });
  const from = await first.boundingBox();
  const to = await third.boundingBox();
  const y = from.y + from.height / 2;
  await page.mouse.move(from.x + from.width / 2, y);
  await page.mouse.down();
  await expect(first).toHaveAttribute('data-grabbed', 'true');
  const waveLayer = studio.locator('.cached-waves');
  await waveLayer.evaluate(layer => {
    layer.removedClips = 0;
    new MutationObserver(records => {
      for (const record of records) layer.removedClips += record.removedNodes.length;
    }).observe(layer, { childList: true });
  });
  const canvas = await studio.locator('.cached-wave[data-grabbed=true] canvas').elementHandle();
  const pixels = await canvas.evaluate(node => {
    const context = node.getContext('2d');
    const clear = context.clearRect.bind(context);
    node.repaintCount = 0;
    context.clearRect = (...args) => { node.repaintCount++; clear(...args); };
    return node.toDataURL();
  });
  await page.mouse.move(to.x + to.width * 0.75, y, { steps: 10 });
  await expect(list.locator('strong')).toHaveText(['second', 'third', 'first']);
  await expect.poll(async () => (await studio.locator('.cached-wave[data-grabbed=true]').boundingBox()).x).toBeGreaterThan(to.x - 5);
  expect(await waveLayer.evaluate(layer => layer.removedClips)).toBe(0);
  expect(await waveLayer.evaluate(layer => getComputedStyle(layer).clipPath)).toBe('none');
  expect(await canvas.evaluate(node => node.isConnected && node.toDataURL())).toBe(pixels);
  expect(await canvas.evaluate(node => node.repaintCount)).toBe(0);
  const detail = studio.getByRole('group', { name: 'Waveform detail' });
  const waveformBox = await detail.boundingBox();
  const grabbedBox = await studio.locator('.cached-wave[data-grabbed=true]').boundingBox();
  const screenshot = await detail.screenshot({ scale: 'css' });
  const visibleColumns = await page.evaluate(async ({ png, first, last }) => {
    const frame = new Image();
    frame.src = 'data:image/png;base64,' + png;
    await frame.decode();
    const canvas = document.createElement('canvas');
    canvas.width = frame.width;
    canvas.height = frame.height;
    const context = canvas.getContext('2d');
    context.drawImage(frame, 0, 0);
    const { data } = context.getImageData(0, 0, frame.width, frame.height);
    const row = fraction => Math.floor(frame.height * fraction) * frame.width;
    let count = 0;
    for (let x = first; x < last; x++) {
      const backdrop = (row(0.1) + x) * 4;
      const waveform = (row(0.45) + x) * 4;
      if (Math.abs(data[waveform] - data[backdrop]) >= 6) count++;
    }
    return count;
  }, {
    png: screenshot.toString('base64'),
    first: Math.ceil(grabbedBox.x - waveformBox.x + grabbedBox.width * 0.15),
    last: Math.floor(grabbedBox.x - waveformBox.x + grabbedBox.width * 0.85),
  });
  expect(visibleColumns).toBeGreaterThan(grabbedBox.width / 2);
  expect(await calls(page, 'join_open')).toHaveLength(1);
  await page.mouse.up();
  const progress = studio.getByRole('progressbar', { name: 'Updating waveform' });
  await expect(studio.locator('.cached-waves')).toHaveAttribute('data-ghost', 'true');
  await expect(progress).toHaveAttribute('aria-valuenow', '480000');
  const nextFrom = await third.boundingBox();
  const target = await tabs.locator('.track-header').filter({ hasText: /second/ }).boundingBox();
  await page.mouse.move(nextFrom.x + nextFrom.width / 2, y);
  await page.mouse.down();
  await expect(third).toHaveAttribute('data-grabbed', 'true');
  await expect(progress).toHaveCount(0);
  await page.mouse.move(target.x + target.width * 0.2, y, { steps: 10 });
  await expect(list.locator('strong')).toHaveText(['third', 'second', 'first']);
  await page.mouse.up();
  await expect.poll(async () => (await calls(page, 'join_open')).length).toBe(3);
  expect(await calls(page, 'cancel_open')).toHaveLength(1);
  await expect(studio.locator('.cached-waves')).toHaveAttribute('data-ghost', 'true');
  await page.evaluate(() => window.studioFixture.joinWaiters[0]());
  await expect.poll(async () => (await calls(page, 'close')).some(call => call.args.id === 'joined-2')).toBe(true);
  await page.evaluate(() => window.studioFixture.joinWaiters[1]());
  await expect(progress).toHaveCount(0);
  await expect(list.locator('strong')).toHaveText(['third', 'second', 'first']);
  await studio.getByRole('button', { name: 'Play audio' }).click();
  expect((await calls(page, 'transport')).at(-1).args).toMatchObject({ id: 'joined-3', frame: 0, action: 'play' });
});

test('Join removes a clip visually before audio is ready, then supports Undo', async ({ page }) => {
  await page.evaluate(() => document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
    detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav'] },
  })));
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const clips = studio.getByRole('group', { name: 'Clip order' });
  const names = clips.locator('strong');
  await expect(names).toHaveText(['first', 'second']);
  await page.evaluate(() => {
    window.studioFixture.slowJoin = true;
    window.studioFixture.joinLoading = { scannedFrames: 0, overview: [] };
  });
  await clips.locator('.join-clip-row').first().hover();
  await studio.getByRole('button', { name: 'Remove clip 1' }).click();
  await expect(names).toHaveText(['second']);
  await expect(studio.getByText('Removing “first”…')).toBeVisible();
  await expect(studio.getByRole('group', { name: 'Timeline tracks' }).locator('.track-header')).toHaveCount(1);
  await expect(studio.getByRole('button', { name: 'Play audio' })).toBeDisabled();
  await expect(studio.getByRole('button', { name: 'Review & save' })).toBeDisabled();
  const progress = studio.getByRole('progressbar', { name: 'Updating waveform' });
  await expect(progress).not.toHaveAttribute('aria-valuenow', /.+/);
  const outline = () => studio.getByRole('group', { name: 'Waveform detail' }).locator('canvas').first().evaluate(canvas => {
    const context = canvas.getContext('2d');
    const alpha = fraction => {
      const { data } = context.getImageData(Math.round(canvas.width * fraction), 0, 1, canvas.height);
      return data.reduce((sum, value, index) => index % 4 === 3 ? sum + value : sum, 0);
    };
    return [alpha(0.2), alpha(0.8)];
  });
  const [ghostLeft, ghostRight] = await outline();
  await page.evaluate(() => {
    window.studioFixture.joinLoading = {
      scannedFrames: 240000,
      overview: Array.from({ length: 512 }, (_, i) => i % 2 ? 0.8 : -0.8),
    };
  });
  await expect(progress).toHaveAttribute('aria-valuenow', '240000');
  await expect.poll(async () => (await outline())[0]).toBeGreaterThan(ghostLeft);
  expect((await outline())[1]).toBe(ghostRight);
  await expect.poll(() => page.evaluate(() => typeof window.studioFixture.finishJoin)).toBe('function');
  await page.evaluate(() => {
    window.studioFixture.slowJoin = false;
    window.studioFixture.finishJoin();
  });
  await expect(studio.getByText('Removed “first”.')).toBeVisible();
  await expect(progress).toHaveCount(0);
  await expect(studio.getByRole('button', { name: 'Play audio' })).toBeEnabled();
  await studio.getByRole('button', { name: 'Undo draft change' }).click();
  await expect(names).toHaveText(['first', 'second']);
});

test('a failed or cancelled Join removal restores the visible timeline', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.evaluate(() => document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
    detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav'] },
  })));
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const names = studio.getByRole('group', { name: 'Clip order' }).locator('strong');
  const remove = studio.getByRole('button', { name: 'Remove clip 1' });
  await expect(names).toHaveText(['first', 'second']);
  await page.evaluate(() => { window.studioFixture.slowJoin = true; });
  await names.first().hover();
  await remove.click();
  await expect(names).toHaveText(['second']);
  await expect(studio.locator('.removed-region')).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => typeof window.studioFixture.rejectJoin)).toBe('function');
  await page.evaluate(() => window.studioFixture.rejectJoin('Join length mismatch: expected 48000 frames, got 47100 from the audio engine'));
  await expect(studio.getByRole('alert')).toHaveText('Could not apply the edit. Your timeline is unchanged. Try again.');
  await expect(studio.getByText('Timeline restored.')).toBeVisible();
  await expect(names).toHaveText(['first', 'second']);
  await expect(studio.getByRole('button', { name: 'Undo draft change' })).toBeDisabled();
  await names.first().hover();
  await remove.click();
  await expect(names).toHaveText(['second']);
  await expect.poll(async () => (await calls(page, 'join_open')).length).toBe(3);
  await studio.getByRole('button', { name: 'Cancel removal' }).click();
  await expect(names).toHaveText(['first', 'second']);
  await page.evaluate(() => window.studioFixture.finishJoin());
  await expect.poll(async () => (await calls(page, 'close')).some(call => call.args.id === 'joined-2')).toBe(true);
  await expect(names).toHaveText(['first', 'second']);
});

test('Join draws a partial waveform with progress while the timeline is still building', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.slowJoin = true;
    document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
      detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav'] },
    }));
  });
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  await expect(studio.getByRole('progressbar', { name: 'Joined timeline progress' })).toHaveAttribute('aria-valuenow', '48000');
  await expect(studio.locator('.audio-split-wave canvas').first()).toBeVisible();
  await expect(studio.getByRole('button', { name: 'Choose recordings…' })).toHaveCount(0);
  await expect(studio.getByRole('button', { name: 'Review & save' })).toBeDisabled();
  await page.evaluate(() => window.studioFixture.finishJoin());
  await expect(studio.getByRole('slider', { name: 'Waveform playhead' })).toBeVisible();
  await expect(studio.getByRole('progressbar', { name: 'Joined timeline progress' })).toHaveCount(0);
});

test('Join edits a cross-clip range and edge silence through the shared waveform and exports one treated recording', async ({ page }) => {
  expect(await page.getByRole('button', { name: 'Join recordings', exact: true }).isEnabled()).toBe(true);
  await page.evaluate(() => document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
    detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav'], opener: document.getElementById('ribbon-audio-join') },
  })));
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  await expect(studio.getByRole('textbox', { name: 'Recording album', exact: true })).toHaveValue('Fixture session');
  const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
  await expect(waveform).toBeVisible();
  const rect = await waveform.boundingBox();
  const x = fraction => rect.x + rect.width * fraction;
  const y = rect.y + rect.height * 0.55;
  await page.keyboard.down('Shift');
  await page.mouse.move(x(0.4), y);
  await page.mouse.down();
  await page.mouse.move(x(0.6), y, { steps: 5 });
  await page.mouse.up();
  await page.keyboard.up('Shift');
  await page.mouse.click(x(0.52), y, { button: 'right' });
  await page.getByRole('menuitem', { name: 'Cut selected range', exact: true }).click();
  await expect.poll(async () => (await calls(page, 'join_open')).length).toBe(2);
  const cuts = (await calls(page, 'join_open')).at(-1).args.clips;
  expect(cuts).toHaveLength(2);
  expect(cuts[0]).toMatchObject({ path: '/music/first.wav', startFrame: 0 });
  expect(cuts[0].endFrame).toBeLessThan(480000);
  expect(cuts[1]).toMatchObject({ path: '/music/second.wav', endFrame: 480000 });
  expect(cuts[1].startFrame).toBeGreaterThan(0);

  await studio.getByRole('button', { name: 'Undo draft change' }).click();
  await expect.poll(async () => (await calls(page, 'join_open')).at(-1).args.clips.map(clip => clip.endFrame - clip.startFrame))
    .toEqual([480000, 480000]);
  await page.mouse.click(x(0.24), y, { button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove edge silence from all clips' }).click();
  await expect.poll(async () => (await calls(page, 'join_open')).at(-1).args.clips.map(clip => [clip.startFrame, clip.endFrame]))
    .toEqual([[12000, 468000], [12000, 468000]]);

  await studio.getByRole('button', { name: 'Dynamics', exact: true }).click();
  const sourceId = (await calls(page, 'join_open')).length;
  await page.evaluate(sourceId => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    kind: 'dynamics', action: 'edit', sourceId: 'joined-' + sourceId,
    patch: { compressorEnabled: true, compressorDb: -24 },
  }), sourceId);
  await reviewAndSave(studio);
  await expect.poll(async () => (await calls(page, 'preview')).at(-1)?.args.request).toMatchObject({
    sessionId: 'joined-' + sourceId, saveMode: 'folder', treatment: { compressorEnabled: true, compressorDb: -24 },
  });
  await expect(studio.getByText('Joined recording.flac', { exact: true })).toHaveCount(1);
});

test('Join previews fades and gain without committing and trims edges reversibly', async ({ page }) => {
  await page.evaluate(() => document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
    detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav', '/music/third.wav'] },
  })));
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const tabs = studio.getByRole('group', { name: 'Timeline tracks' });
  await studio.getByRole('button', { name: /^Join at/ }).first().click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Crossfade settings…' }).click();
  const overlap = studio.getByRole('spinbutton', { name: 'Overlap in milliseconds' });
  await overlap.fill('1000');
  await overlap.blur();
  await expect(studio.locator('#audio-split-summary')).toContainText('0:29.0');
  expect(await calls(page, 'join_open')).toHaveLength(1);
  await studio.getByRole('button', { name: 'Preview', exact: true }).click();
  await expect(studio.getByRole('button', { name: 'Stop preview' })).toBeVisible();
  expect((await calls(page, 'transport')).at(-1).args).toMatchObject({ id: 'joined-2', action: 'audition' });
  await studio.getByRole('button', { name: 'Stop preview' }).click();
  await studio.getByRole('button', { name: 'Apply', exact: true }).click();
  await expect(studio.getByText('Crossfade updated.')).toBeVisible();
  expect((await calls(page, 'join_open')).at(-1).args.clips[1].fadeIn).toEqual({ durationMs: 1000, curve: 'equalPower' });
  const lastEdge = tabs.getByRole('button', { name: 'Trim end of third' });
  await lastEdge.press('ArrowLeft');
  await expect(studio.getByText('Clip edge updated.')).toBeVisible();
  expect((await calls(page, 'join_open')).at(-1).args.clips.at(-1).endFrame).toBe(479520);
  await lastEdge.press('ArrowRight');
  await expect.poll(async () => (await calls(page, 'join_open')).at(-1).args.clips.at(-1).endFrame).toBe(480000);
  const first = studio.getByRole('group', { name: 'Clip order' }).getByRole('button', { name: /first/ });
  await first.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Clip gain…' }).click();
  await studio.getByRole('button', { name: 'Suggest gain' }).click();
  await expect(studio.getByText('-20.0 LUFS measured')).toBeVisible();
  await expect(studio.getByRole('spinbutton', { name: 'Clip gain in decibels' })).toHaveValue('2');
  await studio.getByRole('button', { name: 'Apply', exact: true }).click();
  await expect(studio.getByText('Clip gain updated.')).toBeVisible();
  expect((await calls(page, 'join_open')).at(-1).args.clips[0].gainDb).toBe(2);
});

test('Join shows seam controls on hover and edits fades from the waveform', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.rawClipDetail = true;
    document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
      detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav', '/music/third.wav'] },
    }));
  });
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const seam = studio.locator('.join-seam').first();
  const zoom = seam.getByRole('button', { name: 'Zoom to join' });
  const leftId = await studio.getByRole('slider', { name: 'Fade out clip 1', exact: true }).getAttribute('data-fade-clip');
  const rightId = await studio.getByRole('slider', { name: 'Fade in clip 2', exact: true }).getAttribute('data-fade-clip');
  const leftClip = studio.locator(`.cached-wave[data-clip-id="${leftId}"]`);
  await expect(leftClip).toHaveCSS('transition-property', 'opacity');
  const checkSeamAlignment = () => page.evaluate(async ({ leftId, rightId }) => {
    const left = document.querySelector(`.cached-wave[data-clip-id="${leftId}"]`);
    const right = document.querySelector(`.cached-wave[data-clip-id="${rightId}"]`);
    const marker = document.querySelector(`[data-cut-id="${rightId}"] .marker-line`);
    let gap = 0;
    for (let frame = 0; frame < 8; frame++) {
      await new Promise(requestAnimationFrame);
      const edge = left.getBoundingClientRect().right;
      const line = marker.getBoundingClientRect();
      gap = Math.max(gap, Math.abs(edge - right.getBoundingClientRect().left), Math.abs(edge - (line.left + line.width / 2)));
    }
    return gap;
  }, { leftId, rightId });
  await expect(zoom).toHaveCSS('opacity', '0');
  const marker = seam.getByRole('button', { name: /^Join at/ });
  await marker.hover();
  await expect(marker).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  await expect(marker.locator('.marker-line')).toHaveCSS('width', '1px');
  await expect(seam).toHaveAttribute('data-tooltip-disabled', '');
  await expect(studio.locator('.marker-time:visible')).toHaveCount(0);
  await expect(zoom).toHaveCSS('opacity', '1');
  await zoom.hover();
  await expect(zoom).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  await zoom.click();
  expect(await checkSeamAlignment()).toBeLessThanOrEqual(1);
  const out = seam.getByRole('button', { name: 'Zoom out to overview' });
  await expect(out).toBeAttached();
  await expect(studio.getByRole('slider', { name: 'Waveform overview' })).toHaveAttribute('aria-valuemax', '1152000');
  const cached = studio.locator('.cached-waves');
  await expect(cached).toHaveAttribute('data-visible', 'false');
  await expect.poll(async () => (await calls(page, 'peaks')).some(call => call.args.clipIndex === 0)).toBe(true);
  const edge = await studio.getByRole('slider', { name: 'Fade out clip 1', exact: true }).boundingBox();
  const wave = studio.locator('.detail > canvas');
  const readWave = () => wave.evaluate((canvas, edgeX) => {
    const bounds = canvas.getBoundingClientRect();
    const scale = canvas.width / bounds.width;
    const edge = Math.round((edgeX - bounds.left) * scale);
    const context = canvas.getContext('2d');
    const energy = (x, width) => context.getImageData(x, 0, width, canvas.height).data
      .reduce((sum, value, index) => index % 4 === 3 ? sum + value : sum, 0);
    return {
      near: energy(edge - Math.round(16 * scale), Math.max(1, Math.round(10 * scale))),
      outside: energy(Math.floor(canvas.width / 4), 8),
    };
  }, edge.x + edge.width);
  const original = await readWave();
  await page.mouse.move(edge.x + edge.width / 2, edge.y + edge.height / 2);
  await page.mouse.down();
  await page.mouse.move(edge.x - 45, edge.y + edge.height / 2);
  await expect(studio.locator('.fade-curve[data-kind=out]')).toBeVisible();
  await expect(cached).toHaveAttribute('data-visible', 'false');
  await expect(wave).toHaveAttribute('data-tapering', 'true');
  await expect.poll(async () => (await readWave()).near).toBeLessThan(original.near);
  const faded = await readWave();
  expect(faded.outside).toEqual(original.outside);
  await page.mouse.move(edge.x - 75, edge.y + edge.height / 2);
  await expect.poll(async () => (await readWave()).near).toBeLessThan(faded.near);
  expect(await calls(page, 'join_open')).toHaveLength(1);
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect(studio.locator('.fade-curve[data-kind=out]')).toHaveCount(0);
  await expect(wave).toHaveAttribute('data-tapering', 'false');
  await expect.poll(readWave).toEqual(original);
  await page.evaluate(() => { window.studioFixture.slowJoin = true; });
  await page.mouse.move(edge.x + edge.width / 2, edge.y + edge.height / 2);
  await page.mouse.down();
  await page.mouse.move(edge.x - 75, edge.y + edge.height / 2);
  await expect.poll(async () => (await readWave()).near).toBeLessThan(faded.near);
  await page.mouse.up();
  await expect.poll(async () => (await calls(page, 'join_open')).length).toBe(2);
  await expect(studio.getByRole('progressbar', { name: 'Updating waveform' })).toHaveCount(0);
  expect((await readWave()).near).toBeLessThan(faded.near);
  await page.evaluate(() => {
    window.studioFixture.slowJoin = false;
    window.studioFixture.finishJoin();
  });
  await expect(studio.getByText('Fade-out updated.')).toBeVisible();
  await expect.poll(async () => (await readWave()).near).toBeLessThan(faded.near);
  const fadeHandle = await studio.getByRole('slider', { name: 'Fade out clip 1', exact: true }).boundingBox();
  await page.mouse.move(fadeHandle.x + fadeHandle.width / 2, fadeHandle.y + fadeHandle.height / 2);
  await page.mouse.down();
  await page.mouse.move(edge.x + edge.width, edge.y + edge.height / 2);
  await expect(studio.locator('.fade-curve[data-kind=out]')).toHaveCount(0);
  const reset = await readWave();
  expect(reset.near).toBeGreaterThan(faded.near);
  expect(reset.near).toBeLessThanOrEqual(original.near);
  await page.mouse.up();
  await expect.poll(async () => (await calls(page, 'join_open')).length).toBe(3);
  await expect(wave).toHaveAttribute('data-tapering', 'false');
  await expect.poll(readWave).toEqual(original);
  const existingOpens = (await calls(page, 'join_open')).length;
  await seam.getByRole('button', { name: /^Join at/ }).hover();
  await out.click();
  expect(await checkSeamAlignment()).toBeLessThanOrEqual(1);
  await expect(studio.getByRole('slider', { name: 'Waveform overview' })).toHaveAttribute('aria-valuemax', '0');
  await expect(studio.getByRole('button', { name: 'Audition join' })).toHaveCount(0);
  await seam.getByRole('button', { name: /^Join at/ }).click();
  await expect.poll(async () => (await calls(page, 'transport')).some(call => call.args.action === 'play' && call.args.frame === 432000)).toBe(true);

  const crossfade = studio.getByRole('slider', { name: 'Crossfade into clip 2', exact: true });
  const box = await crossfade.boundingBox();
  const width = (await studio.getByRole('group', { name: 'Waveform detail' }).boundingBox()).width;
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  const drag = async () => {
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x - width / 30, y);
    await expect(studio.locator('.fade-curve[data-kind=crossfade]')).toBeVisible();
    expect(await calls(page, 'join_open')).toHaveLength(existingOpens);
  };
  await drag();
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect(studio.locator('.fade-curve[data-kind=crossfade]')).toHaveCount(0);
  await drag();
  const previewMs = Number(await crossfade.getAttribute('aria-valuenow'));
  expect(previewMs).toBeGreaterThanOrEqual(950);
  expect(previewMs).toBeLessThanOrEqual(1050);
  await page.mouse.up();
  await expect(studio.getByText('Crossfade updated.')).toBeVisible();
  expect((await calls(page, 'join_open')).at(-1).args.clips[1].fadeIn).toEqual({ durationMs: previewMs, curve: 'equalPower' });

  await studio.getByRole('slider', { name: 'Fade in clip 1', exact: true }).press('ArrowRight');
  await expect(studio.getByText('Fade-in updated.')).toBeVisible();
  expect((await calls(page, 'join_open')).at(-1).args.clips[0].fadeStartMs).toBe(100);
  await studio.getByRole('slider', { name: 'Fade out clip 3' }).press('ArrowRight');
  await expect(studio.getByText('Fade-out updated.')).toBeVisible();
  expect((await calls(page, 'join_open')).at(-1).args.clips[2].fadeEndMs).toBe(100);
});

test('A zoomed crossfade uses detailed peaks and keeps the edit in view', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.evaluate(() => {
    window.studioFixture.rawClipDetail = true;
    document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
      detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav', '/music/third.wav'] },
    }));
  });
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const duration = studio.getByRole('slider', { name: 'Crossfade into clip 3', exact: true });
  const seam = duration.locator('..');
  await seam.getByRole('button', { name: /^Join at/ }).hover();
  const zoom = seam.getByRole('button', { name: 'Zoom to join' });
  expect((await duration.boundingBox()).x).toBeLessThan((await zoom.boundingBox()).x);
  await zoom.click();
  const ruler = studio.locator('.audio-split-wave .ruler');
  const ticks = await ruler.textContent();
  const fine = studio.locator('.cached-wave canvas[data-peak-detail="fine"]');
  const coarse = studio.locator('.cached-wave canvas[data-peak-detail="overview"]:visible');
  await expect(fine).toHaveCount(2);
  const chrome = await studio.evaluate(dialog => {
    const selectors = ['.transport', '.track-panel', '.tag-panel', '.footer', '.draft-actions [aria-keyshortcuts]',
      '.join-panel .column-top button:last-child', '.tag-panel input', '.studio-cover button', '#studio-waveform-options',
      '.footer .toolbar button:last-child'];
    const snapshot = () => ({
      controls: selectors.map(selector => {
        const element = dialog.querySelector(selector);
        const bounds = element.getBoundingClientRect();
        const style = getComputedStyle(element);
        return [bounds.y, bounds.height, style.opacity, style.color, style.backgroundColor];
      }),
      selectedClips: [...dialog.querySelectorAll('.track[aria-pressed=true], .track-header[aria-pressed=true]')]
        .map(element => element.getAttribute('id') || element.getAttribute('aria-label')),
      footerButtons: dialog.querySelectorAll('.footer button').length,
    });
    window.studioFixture.joinChrome = snapshot;
    return snapshot();
  });
  const button = await duration.boundingBox();
  await page.mouse.move(button.x + button.width / 2, button.y + button.height / 2);
  await page.mouse.down();
  await page.mouse.move(button.x - 90, button.y + button.height / 2);
  await expect(studio.locator('.fade-curve[data-kind=crossfade]')).toBeVisible();
  await expect(fine).toHaveCount(2);
  await expect(coarse).toHaveCount(0);
  await expect(ruler).toHaveText(ticks);
  await page.evaluate(() => { window.studioFixture.slowJoin = true; });
  const beforeRelease = await page.evaluate(() => {
    const fixture = window.studioFixture;
    const readFade = () => [...document.querySelectorAll('.fade-curve[data-kind=crossfade] path')].map(path => path.getAttribute('d'));
    fixture.fadeFrames = [];
    fixture.captureFadeFrames = true;
    const captureFrame = () => {
      if (!fixture.captureFadeFrames) return;
      fixture.fadeFrames.push({ chrome: fixture.joinChrome(), envelope: readFade() });
      requestAnimationFrame(captureFrame);
    };
    requestAnimationFrame(captureFrame);
    return readFade();
  });
  await page.mouse.up();
  await expect.poll(async () => (await calls(page, 'join_open')).length).toBe(2);
  expect(await page.evaluate(() => window.studioFixture.joinChrome())).toEqual(chrome);
  await expect(studio.getByRole('button', { name: 'Cancel update' })).toHaveCount(0);
  await page.evaluate(() => {
    window.studioFixture.slowJoin = false;
    window.studioFixture.finishJoin();
  });
  await expect(studio.getByText('Crossfade updated.')).toBeVisible();
  expect(await page.evaluate(() => window.studioFixture.joinChrome())).toEqual(chrome);
  const frames = await page.evaluate(async () => {
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    window.studioFixture.captureFadeFrames = false;
    return window.studioFixture.fadeFrames;
  });
  expect(frames.length).toBeGreaterThan(1);
  expect(frames.every(frame => JSON.stringify(frame.chrome) === JSON.stringify(chrome)
    && JSON.stringify(frame.envelope) === JSON.stringify(beforeRelease))).toBe(true);
  await expect(ruler).toHaveText(ticks);
  await expect(coarse).toHaveCount(0);
  const tension = studio.getByRole('slider', { name: 'Crossfade into clip 3 tension' });
  const point = await tension.boundingBox();
  await page.mouse.move(point.x + 12, point.y + 12);
  await page.mouse.down();
  await page.mouse.move(point.x + 12, point.y - 30);
  await expect(tension).toHaveAttribute('aria-valuenow', /^[1-9]/);
  await page.mouse.up();
  await expect.poll(async () => (await calls(page, 'join_open')).at(-1).args.clips[2].fadeIn.tension).toBeGreaterThan(0);
  await expect(ruler).toHaveText(ticks);
  await duration.press('End');
  await expect.poll(async () => (await calls(page, 'join_open')).at(-1).args.clips[2].fadeIn.durationMs).toBe(10_000);
});

test('Dragging an edge fade repaints only its cached clip', async ({ page }) => {
  await page.evaluate(() => {
    const paths = Array.from({ length: 24 }, (_, index) => `/music/clip-${index + 1}.wav`);
    document.dispatchEvent(new CustomEvent('tagrex:audio-studio', { detail: { mode: 'join', paths } }));
  });
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const handle = studio.getByRole('slider', { name: 'Fade in clip 1', exact: true });
  await expect(handle).toBeAttached();
  const box = await handle.boundingBox();
  const width = (await studio.getByRole('group', { name: 'Waveform detail' }).boundingBox()).width;
  await page.evaluate(() => {
    const clears = [];
    const clear = CanvasRenderingContext2D.prototype.clearRect;
    CanvasRenderingContext2D.prototype.clearRect = function (...args) {
      clears.push(this.canvas.closest('[data-clip-id]')?.dataset.clipId ?? 'timeline');
      return clear.apply(this, args);
    };
    window.studioFixture.waveClears = clears;
  });
  await page.mouse.move(box.x + 4, box.y + 8);
  await page.mouse.down();
  await page.mouse.move(box.x + 4 + width / 120, box.y + 8);
  await expect(studio.locator('.fade-curve[data-kind=in]')).toBeVisible();
  const firstClip = await handle.getAttribute('data-fade-clip');
  const repainted = await page.evaluate(() => [...new Set(window.studioFixture.waveClears)]);
  expect(repainted).toEqual([firstClip]);
  expect(await calls(page, 'join_open')).toHaveLength(1);
  await page.mouse.up();
  await expect(studio.getByText('Fade-in updated.')).toBeVisible();
});

test('Join reuses detailed cached peaks when returning to a seam', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.evaluate(() => document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
    detail: { mode: 'join', paths: ['/music/first.wav', '/music/second.wav', '/music/third.wav'] },
  })));
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  const seams = studio.locator('.join-seam');
  const zoom = async (seam, state) => {
    await seam.getByRole('button', { name: /^Join at/ }).hover();
    await seam.getByRole('button', { name: state, exact: true }).click();
  };
  await zoom(seams.first(), 'Zoom to join');
  await expect(studio.locator('.cached-waves')).toHaveAttribute('data-visible', 'false');
  await zoom(seams.first(), 'Zoom out to overview');
  await zoom(seams.nth(1), 'Zoom to join');
  await expect.poll(async () => (await calls(page, 'peaks')).length).toBe(2);
  await zoom(seams.first(), 'Zoom out to overview');
  await zoom(seams.first(), 'Zoom to join');
  await expect(studio.locator('.cached-waves')).toHaveAttribute('data-visible', 'false');
  expect(await calls(page, 'peaks')).toHaveLength(2);
});

test('reopening a low-rate Join draft picks a compatible MP3 bitrate', async ({ page }) => {
  await page.evaluate(() => {
    const paths = ['/music/first.wav', '/music/second.wav'];
    const joinClips = paths.map((path, i) => ({
      id: 'clip-' + i, originId: 'clip-' + i, startFrame: 0, endFrame: 480000,
      source: { path, frames: 480000, sampleRate: 48000, channels: 2, sourceStamp: path },
    }));
    localStorage.setItem('tagnetic.audio-join-draft-v1', JSON.stringify({
      draft: { joinClips }, inputPaths: paths, sampleRate: 22050, channels: 2,
    }));
    document.dispatchEvent(new CustomEvent('tagrex:audio-studio', { detail: { mode: 'join', paths } }));
  });
  const studio = page.getByRole('dialog', { name: 'Join recordings' });
  await reviewAndSave(studio);
  await studio.getByRole('combobox', { name: 'Output', exact: true }).click();
  await page.getByRole('option', { name: 'MP3', exact: true }).click();
  await advanced(studio);
  await studio.getByRole('combobox', { name: 'MP3 quality' }).click();
  await page.getByRole('option', { name: '320 kbps', exact: true }).click();
  await studio.getByRole('button', { name: 'Back to editing' }).click();
  await studio.getByRole('button', { name: /^(Continue|Reopen) draft$/ }).click();
  await expect.poll(async () => (await calls(page, 'join_open')).at(-1)?.args.sampleRate).toBe(22050);
  await reviewAndSave(studio);
  await advanced(studio);
  await expect(studio.getByRole('combobox', { name: 'MP3 quality' })).toContainText('128 kbps');
  expect((await calls(page, 'preview')).at(-1).args.request.bitrate).toBe(128);
});

async function importCuts(page, studio, name) {
  await studio.getByRole('button', { name: 'Import splits' }).click();
  await page.getByRole('menuitem', { name }).click();
}

async function waveformOption(page, studio, name) {
  await studio.getByRole('button', { name: 'Waveform options', exact: true }).click();
  await page.getByRole('menuitem', { name }).click();
}

test('opening waveform options clears its tooltip while the menu is open', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const options = studio.getByRole('button', { name: 'Waveform options' });
  await expect(options).toBeEnabled();
  const time = new Date('2026-01-01T00:00:00Z');
  await page.clock.install({ time });
  await page.clock.pauseAt(new Date(time.getTime() + 1000));
  const tip = page.locator('#controller-tooltip-content');
  await page.mouse.move(0, 0);
  await options.hover();
  await page.clock.runFor(550);
  await expect(tip).toBeVisible();
  await expect(tip).toHaveText('Waveform options');
  await options.click();
  await page.clock.runFor(700);
  await expect(page.getByRole('menuitem', { name: 'Zoom in' })).toBeVisible();
  await expect(tip).toBeHidden();
});

async function editFromMenu(page, target, action) {
  await target.click({ button: 'right' });
  await page.getByRole('menuitem', { name: action, exact: true }).click();
}

test('a webview reload releases the previous preview before opening another recording', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const session = () => page.evaluate(() => sessionStorage.getItem('tagnetic.audio-split-session'));
  await expect.poll(session).toBe('recording');

  await page.addInitScript(() => {
    window.reloadCalls = [];
    window.__TAURI__ = {
      core: {
        async invoke(command, args) {
          if (command === 'audio_split_close' || command === 'audio_split_open') {
            window.reloadCalls.push({ command, id: args.id });
          }
          switch (command) {
            case 'audio_split_close':
              if (args.id === 'recording') await new Promise(resolve => { window.finishReloadClose = resolve; });
              return;
            case 'audio_split_open':
              return { id: 'new-recording', path: args.path, frames: 480000, sampleRate: 48000, overview: [-0.1, 0.1] };
            case 'read_cover_summary': return { samples: [] };
            default: throw new Error('Unexpected reload fixture call ' + command);
          }
        },
      },
    };
  });
  await page.reload();
  const reloadCalls = () => page.evaluate(() => window.reloadCalls);
  await expect.poll(reloadCalls).toEqual([{ command: 'audio_split_close', id: 'recording' }]);
  await page.evaluate(() => {
    document.dispatchEvent(new CustomEvent('tagrex:audio-studio', {
      detail: { mode: 'split', paths: ['/music/next.mp3'], opener: null },
    }));
  });
  await expect(studio.getByRole('status')).toHaveText('Opening the recording…');
  expect(await reloadCalls()).toEqual([{ command: 'audio_split_close', id: 'recording' }]);
  await page.evaluate(() => window.finishReloadClose());
  await expect.poll(session).toBe('new-recording');
  expect((await reloadCalls()).map(call => call.command)).toEqual(['audio_split_close', 'audio_split_open']);

  await studio.getByRole('button', { name: 'Close audio studio' }).click();
  await expect.poll(session).toBe(null);
});

test('the track selection highlight contains both metadata lines and the time columns', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const track = rows(studio).first();
  const trackList = studio.getByRole('region', { name: 'Tracks', exact: true });
  await expect(trackList.getByRole('textbox')).toHaveCount(0);
  await track.click({ button: 'right' });
  await expect(page.getByRole('menuitem', { name: 'Loop track', exact: true })).toBeVisible();
  await expect(page.getByRole('menuitem', { name: 'Reset start', exact: true })).toBeDisabled();
  await page.getByRole('menuitem', { name: 'Edit Artist/Title' }).click();
  const artist = trackList.getByRole('textbox', { name: 'Artist for track 1' });
  await expect(artist).toBeFocused();
  const title = trackList.getByRole('textbox', { name: 'Title for track 1' });
  await expect(artist).toHaveAttribute('placeholder', 'Artist');
  await expect(title).toHaveAttribute('placeholder', 'Title');
  expect((await artist.boundingBox()).y).toBeCloseTo((await title.boundingBox()).y);
  await artist.fill('Source Artist');
  await artist.press('Tab');
  await expect(title).toBeFocused();
  await title.fill('First track');
  await studio.getByRole('heading', { name: 'Tracks', exact: true }).click();
  await expect(track).toContainText('First track');
  await expect(artist).toHaveCount(0);
  await expect(track).toContainText('Source Artist');
  await expect(track).toHaveAttribute('aria-pressed', 'true');
  expect(await track.evaluate(row => {
    const { top, bottom } = row.getBoundingClientRect();
    return Array.from(row.children).every(child => {
      const text = child.getBoundingClientRect();
      return text.top >= top && text.bottom <= bottom;
    });
  })).toBe(true);
  await track.press('Shift+F10');
  await page.getByRole('menuitem', { name: 'Edit Artist/Title' }).click();
  await expect(title).toHaveValue('First track');
  await expect(artist).toHaveValue('Source Artist');
  await title.fill('Discard this edit');
  await title.press('Escape');
  await expect(track).toBeFocused();
  await expect(track).not.toContainText('Discard this edit');
  await studio.getByRole('button', { name: 'Undo draft change' }).click();
  await expect(track).not.toContainText('Source Artist');
  await expect(track).not.toContainText('First track');
  await expect(studio.locator('.notice')).toBeHidden();
  expect(await calls(page, 'transport')).toHaveLength(0);
});

test('low-rate tape recordings start with a compatible MP3 bitrate', async ({ page }) => {
  await page.evaluate(() => { window.studioFixture.sampleRate = 22050; });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await reviewAndSave(studio);
  await advanced(studio);
  await expect(studio.getByRole('combobox', { name: 'MP3 quality' })).toContainText('128 kbps');
  await studio.getByRole('combobox', { name: 'MP3 quality' }).click();
  await expect(page.getByRole('option', { name: '160 kbps' })).toBeVisible();
  await expect(page.getByRole('option', { name: '192 kbps' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(studio.getByRole('heading', { name: '1 track to save' })).toBeVisible();
  expect((await calls(page, 'preview')).at(-1).args.request.bitrate).toBe(128);
});

for (const originalFormat of ['mp3', 'flac']) {
  test(`${originalFormat.toUpperCase()} starts with frame copy and reviews the actual cuts before exact re-encode`, async ({ page }) => {
    await page.setViewportSize({ width: 430, height: 710 });
    await page.evaluate(format => { window.studioFixture.originalFormat = format; }, originalFormat);
    await page.getByRole('button', { name: 'Split recording', exact: true }).click();
    const studio = page.getByRole('dialog', { name: 'Split recording' });
    const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
    for (let second = 0; second < 3; second++) await waveform.press('ArrowRight');
    await waveform.press('m');
    await reviewAndSave(studio);
    await advanced(studio);
    const method = studio.getByRole('combobox', { name: 'Split method' });
    const format = studio.getByRole('combobox', { name: 'Output', exact: true });
    await expect(format).toContainText(originalFormat.toUpperCase());
    await expect(method).toContainText('Fast split');
    await expect(studio.getByRole('combobox', { name: 'MP3 quality' })).toHaveCount(0);
    const info = studio.getByRole('button', { name: 'About split methods' });
    await info.click();
    await expect(page.getByText('copies the audio as it is', { exact: false })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(info).toBeFocused();

    const output = studio.getByRole('region', { name: 'Output review' });
    await expect(output.locator('details, dl')).toHaveCount(0);
    await expect(output.locator('li span')).toHaveText(['track-1.' + originalFormat, 'track-2.' + originalFormat]);
    await output.getByRole('button', { name: 'Audition track-2.' + originalFormat }).click();
    await expect.poll(async () => (await calls(page, 'audition_output')).at(-1)?.args)
      .toMatchObject({ id: 'review-1', index: 1 });
    await output.getByRole('button', { name: 'Stop audition of track-2.' + originalFormat }).click();
    await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args).toMatchObject({ action: 'pause' });
    expect((await calls(page, 'preview')).at(-1).args.request).toMatchObject({ format: originalFormat, splitMethod: 'copy' });
    expect((await calls(page, 'preview')).at(-1).args.request.bitrate).toBeUndefined();

    await method.click();
    await page.getByRole('option', { name: 'Exact cuts' }).click();
    await expect.poll(async () => (await calls(page, 'cancel')).at(-1)?.args).toEqual({ id: 'review-1', discard: true });
    if (originalFormat === 'mp3') {
      const quality = studio.getByRole('combobox', { name: 'MP3 quality' });
      await expect(quality).toBeVisible();
      const bounds = await Promise.all([format.boundingBox(), method.boundingBox(), quality.boundingBox()]);
      expect(bounds[1].y).toBeCloseTo(bounds[0].y, 0);
      expect(bounds[2].y).toBeCloseTo(bounds[0].y, 0);
      expect(await format.evaluate(button => getComputedStyle(button).borderTopWidth)).toBe('0px');
      expect(await quality.evaluate(button => getComputedStyle(button).borderTopWidth)).toBe('0px');
    }
    await expect(output.getByRole('button', { name: 'Audition track-2.' + originalFormat })).toBeEnabled();
    expect((await calls(page, 'preview')).at(-1).args.request).toMatchObject({
      format: originalFormat,
      splitMethod: 'exact',
      segments: [{ startFrame: 0 }, { startFrame: 144000 }],
    });
  });
}

test('the recording chooser uses inset styling and a floating close at narrow widths', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 420 });
  await page.getByRole('button', { name: 'Clear selection', exact: true }).click();
  const opener = page.getByRole('button', { name: 'Split recording', exact: true });
  await opener.click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const close = studio.getByRole('button', { name: 'Close audio studio' });
  await expect(studio.getByRole('button', { name: 'Choose recording or CUE…' })).toBeInViewport();
  await expect(close).toHaveCSS('position', 'absolute');
  await expect(close).toHaveCSS('border-top-width', '0px');
  await expect(studio.locator('header')).toHaveCSS('border-bottom-width', '0px');
  await expect(studio.locator('footer')).toHaveCSS('border-top-width', '0px');
  await expect(studio.getByRole('button', { name: 'Review & save' })).toHaveCSS('border-top-width', '0px');
  const end = await close.boundingBox();
  await page.evaluate(() => { document.body.classList.add('close-start'); });
  const start = await close.boundingBox();
  const shell = await studio.boundingBox();
  expect(end.x).toBeGreaterThan(shell.x + shell.width / 2);
  expect(start.x).toBeLessThan(shell.x + shell.width / 2);
  await close.focus();
  await close.press('Enter');
  await expect(studio).toHaveCount(0);
  await expect(opener).toBeFocused();
});

test('keyboard and pointer cuts, exact draft reopen and reviewed MP3 export', async ({ page }) => {
  const opener = page.getByRole('button', { name: 'Split recording', exact: true });
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await opener.click();
  await expect(studio.getByRole('heading', { name: 'Split recording' })).toBeFocused();
  await expect(rows(studio)).toHaveCount(1);

  const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
  await page.keyboard.press('Tab');
  await waveform.focus();
  await expect(waveform).toHaveCSS('outline-style', 'none');
  await expect(studio.locator('.playhead')).toHaveCSS('width', '2px');
  await waveform.press('ArrowRight');
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args).toMatchObject({ action: 'seek', frame: 48000 });
  await waveform.press('m');
  await expect(rows(studio)).toHaveCount(2);
  const marker = studio.getByRole('button', { name: 'Cut at 0:01.000', exact: true });
  const bounds = await marker.boundingBox();
  await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
  await page.mouse.down();
  await page.mouse.move(bounds.x + bounds.width / 2 + 35, bounds.y + bounds.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect(marker).toHaveCount(0);

  await editFromMenu(page, studio.getByRole('button', { name: /^Cut at / }), 'Edit cut time');
  const time = studio.getByRole('textbox', { name: 'Track start time' });
  await time.fill('0:01.000021');
  await time.press('Enter');
  await editFromMenu(page, studio.getByRole('button', { name: /^Cut at / }), 'Edit cut time');
  await expect(time).toHaveValue('0:01.000021');
  await time.press('Escape');
  await rows(studio).last().press('F2');
  const title = studio.getByRole('textbox', { name: 'Title for track 2' });
  await title.fill('Second track');
  await title.press('Enter');
  await expect(rows(studio).last()).toContainText('Second track');
  await studio.getByRole('button', { name: 'Undo draft change' }).click();
  await expect(rows(studio).last()).toContainText('Track 2');
  await studio.getByRole('button', { name: 'Redo draft change' }).click();
  await expect(rows(studio).last()).toContainText('Second track');
  await waveform.press('Shift+Space');
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args).toMatchObject({ action: 'audition', frame: 0, endFrame: 144001 });
  await studio.getByRole('button', { name: 'Pause audio' }).click();
  await waveform.press('Home');
  await waveform.press('ArrowRight');
  await waveform.press('ArrowRight');
  await waveformOption(page, studio, /^Zoom in/);
  await expect(studio.locator('.overview .window')).toHaveAttribute('style', /width: 50%/);
  const savedViewport = await studio.locator('.overview .window').getAttribute('style');
  await studio.getByRole('button', { name: 'Close audio studio' }).click();
  const closeDraft = page.getByRole('alertdialog', { name: 'Save split draft?' });
  await expect(closeDraft.getByRole('button', { name: 'Keep editing' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(closeDraft).toBeHidden();
  await expect(studio.getByRole('button', { name: 'Close audio studio' })).toBeFocused();
  await waveform.press('Control+s');
  await expect(studio).toContainText('Draft saved');
  await waveform.press('m');
  await expect(rows(studio)).toHaveCount(3);
  await studio.getByRole('button', { name: 'Close audio studio' }).click();
  await closeDraft.getByRole('button', { name: 'Save & close' }).click();
  await expect(opener).toBeFocused();

  await opener.click();
  await studio.getByRole('button', { name: /^(Reopen|Continue) draft$/ }).click();
  await expect(rows(studio)).toHaveCount(3);
  await expect(rows(studio).nth(1)).toContainText('Second track');
  await expect(rows(studio).last()).toHaveAttribute('aria-pressed', 'true');
  await expect(waveform).toHaveAttribute('aria-valuetext', '0:02.000');
  await expect(studio.locator('.overview .window')).toHaveAttribute('style', savedViewport);
  await reviewAndSave(studio);
  await expect(studio.getByRole('region', { name: 'Output review' })).toContainText('track-2.mp3');
  await expect(studio.getByRole('heading', { name: 'Review & save' })).toBeFocused();
  const review = (await calls(page, 'preview')).at(-1).args.request;
  expect(review).toMatchObject({
    format: 'mp3', bitrate: 192, saveMode: 'beside', destination: '',
    segments: [{ startFrame: 0 }, { startFrame: 48001, tags: { title: 'Second track' } }, { startFrame: 96000 }],
  });
  await studio.getByRole('button', { name: 'Save 3 tracks' }).click();
  await expect(studio.getByRole('region', { name: 'Completed files' })).toContainText('/music/track-3.mp3');
  await expect(studio.getByRole('heading', { name: 'Saved 3 files' })).toBeFocused();
  await studio.getByRole('button', { name: 'Open output folder' }).click();
  expect((await calls(page, 'reveal')).at(-1).args.id).toBe('review-1');
  await studio.getByRole('button', { name: 'Done' }).click();
  await expect(studio).toHaveCount(0);
  expect(await calls(page, 'cancel')).toHaveLength(0);
});

test('file menu imports a CUE with confirmation, encoding and inherited tags', async ({ page }) => {
  await page.setViewportSize({ width: 430, height: 710 });
  await page.evaluate(() => {
    window.studioFixture.picked = '/music/import.cue';
    document.documentElement.dataset.theme = 'light';
  });
  await page.locator('#tracks-body tr[data-path]').first().click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Split recording…' }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await expect(studio).toBeVisible();
  await importCuts(page, studio, 'Import CUE…');
  const importer = studio.getByRole('region', { name: 'CUE import review' });
  await expect(importer.getByRole('heading')).toBeFocused();
  await expect(importer.getByRole('button', { name: 'Use CUE markers' })).toBeDisabled();
  await importer.getByRole('combobox', { name: 'Sheet encoding' }).click();
  await page.getByRole('option', { name: 'Windows-1252' }).click();
  await expect.poll(async () => (await calls(page, 'cue')).at(-1)?.args.encoding).toBe('windows1252');
  await importer.getByRole('checkbox', { name: /as the master/ }).check();
  await importer.getByRole('button', { name: 'Use CUE markers' }).click();
  await expect(rows(studio)).toHaveCount(2);
  await expect(rows(studio).first()).toContainText('CUE first');
  await expect(studio.getByRole('button', { name: 'Start of Track 1 at 0:01.000' })).toBeVisible();
  const shared = studio.getByRole('textbox', { name: 'Recording album artist', exact: true });
  await shared.fill('Album credit');
  await shared.press('Tab');
  await editFromMenu(page, rows(studio).first(), 'Edit Artist/Title');
  const artist = studio.getByRole('textbox', { name: 'Artist for track 1' });
  await expect(artist).toHaveValue('CUE artist');
  await artist.fill('');
  await artist.press('Enter');
  await expect(studio.getByRole('checkbox', { name: 'Include', exact: true })).toHaveCount(0);
  await studio.getByRole('button', { name: 'Export CUE…' }).click();
  await expect(studio.getByRole('status')).toContainText('The saved CUE rounds to CD frames.');
  expect((await calls(page, 'write_cue')).at(-1).args).toMatchObject({
    tags: { album: 'CUE album', albumartist: 'Album credit' },
    segments: [
      { startFrame: 48000, index01: 75, tags: { title: 'CUE first', artist: '', composer: 'CUE composer', isrc: 'GBABC2312345' } },
      { postgap: 4 },
    ],
  });
  await page.keyboard.press('Escape');
  const closeDraft = page.getByRole('alertdialog', { name: 'Save split draft?' });
  await expect(closeDraft.getByRole('button', { name: 'Keep editing' })).toBeFocused();
  await closeDraft.getByRole('button', { name: 'Discard changes' }).click();
  await expect(studio).toHaveCount(0);
});

test('Discogs proposes anchored cuts and makes the remaining audio visible', async ({ page }) => {
  await page.locator('#discogs-token').evaluate(node => { node.value = ''; });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await importCuts(page, studio, 'Use Discogs…');
  const importPanel = studio.getByRole('region', { name: 'Discogs timing proposals' });
  await importPanel.getByRole('textbox', { name: 'Release ID or link' }).fill('https://www.discogs.com/release/12345-Example');
  await importPanel.getByRole('button', { name: 'Load tracklist' }).click();
  const access = page.getByRole('dialog', { name: 'Connect Discogs' });
  const token = access.getByLabel('Personal token');
  await expect(token).toBeFocused();
  await expect(access.getByRole('link', { name: 'Create a token on Discogs' }))
    .toHaveAttribute('href', 'https://www.discogs.com/settings/developers');
  await token.fill('studio-token-fixture');
  await access.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(access).toHaveCount(0);
  expect((await calls(page, 'discogs')).at(-1).args).toMatchObject({
    releaseId: '12345', token: 'studio-token-fixture',
  });
  await expect(importPanel.getByRole('link', { name: 'Data provided by Discogs.' })).toHaveAttribute('href', 'https://www.discogs.com/release/12345');
  await importPanel.getByRole('link', { name: 'Data provided by Discogs.' }).click();
  await expect.poll(() => page.evaluate(() => window.studioFixture.calls.find(call => call.command === 'open_provider_page')?.args)).toMatchObject({ source: 'discogs', entity: 'release', id: '12345' });
  await expect(importPanel.getByRole('button', { name: 'Use proposed cuts' })).toBeDisabled();
  await importPanel.getByRole('button', { name: 'Anchor at 0:00.0' }).click();
  await expect(importPanel).toContainText('Extra audio will appear as its own region.');
  await importPanel.getByRole('button', { name: 'Use proposed cuts' }).click();
  await expect(rows(studio)).toHaveCount(3);
  await expect(rows(studio).last()).toContainText('Unassigned audio');
  await reviewAndSave(studio);
  await expect(studio.getByRole('region', { name: 'Output review' })).toBeVisible();
  expect((await calls(page, 'preview')).at(-1).args.request.tags).toMatchObject({ album: 'Discogs release', genre: 'Electronic' });
  expect((await calls(page, 'discogs')).at(-1).args).toMatchObject({ releaseId: '12345', anchors: [{ startIndex: 0, endIndex: 2, frame: 0 }] });
});

test('Discogs side buttons choose contiguous tracks and allow re-anchoring an earlier side', async ({ page }) => {
  await page.setViewportSize({ width: 430, height: 710 });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await importCuts(page, studio, 'Use Discogs…');
  const importer = studio.getByRole('region', { name: 'Discogs timing proposals' });
  await importer.getByRole('textbox', { name: 'Release ID or link' }).fill('65432');
  await importer.getByRole('button', { name: 'Load tracklist' }).click();
  const sideRanges = importer.getByRole('group', { name: 'Track ranges by side or disc' });
  const sideA = sideRanges.getByRole('button', { name: 'Side A' });
  const sideB = sideRanges.getByRole('button', { name: 'Side B' });
  await expect(sideRanges.getByRole('button')).toHaveText(['Side A', 'Side B', 'Side D']);
  await sideA.press('Enter');
  await expect(sideA).toHaveAttribute('aria-pressed', 'true');
  await expect(importer.getByRole('spinbutton', { name: 'First track' })).toHaveValue('1');
  await expect(importer.getByRole('spinbutton', { name: 'Last track' })).toHaveValue('2');
  const anchor = importer.getByRole('button', { name: /^Anchor at/ });
  await anchor.click();
  await expect(importer.getByText('Tracks 1–2 · 0:00.000')).toBeVisible();

  const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
  for (let step = 0; step < 4; step++) await waveform.press('ArrowRight');
  await sideB.click();
  await expect(importer.getByRole('spinbutton', { name: 'First track' })).toHaveValue('3');
  await expect(importer.getByRole('spinbutton', { name: 'Last track' })).toHaveValue('4');
  await anchor.click();
  await expect(importer.getByText('Tracks 3–4 · 0:04.000')).toBeVisible();

  await waveform.press('Home');
  await waveform.press('ArrowRight');
  await sideA.click();
  await anchor.click();
  await expect(importer.getByText('Tracks 1–2 · 0:01.000')).toBeVisible();
  expect((await calls(page, 'discogs')).at(-1).args.anchors).toEqual([
    { startIndex: 0, endIndex: 2, frame: 48000 },
    { startIndex: 2, endIndex: 4, frame: 192000 },
  ]);
});

test('whole selection conversion supports Stop and returns to review', async ({ page }) => {
  await page.locator('#ribbon-select-all').click();
  const selected = await page.evaluate(() => [...window.tagrex.selection].length);
  await expect(page.getByRole('button', { name: 'Split recording', exact: true })).toBeDisabled();
  await page.getByRole('button', { name: 'Convert audio', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Convert audio' });
  await expect(studio.getByRole('list', { name: 'Source files' }).getByRole('listitem')).toHaveCount(selected);
  await reviewAndSave(studio);
  await studio.getByRole('region', { name: 'Output review' }).getByRole('button', { name: /^Audition / }).first().click();
  await expect.poll(async () => (await calls(page, 'audition_output')).at(-1)?.args).toMatchObject({ index: 0 });
  await studio.getByRole('button', { name: 'Save alongside original' }).click();
  await expect(studio.getByRole('textbox', { name: 'Save location' })).toBeEnabled();
  await studio.getByRole('button', { name: 'Choose output folder' }).click();
  await expect(studio.getByRole('textbox', { name: 'Save location' })).toHaveValue('/exports');
  await page.evaluate(() => window.studioFixture.slow = true);
  await studio.getByRole('checkbox', { name: 'Create a new folder' }).check();
  const outputFolder = studio.getByRole('combobox', { name: 'Folder name', exact: true });
  await outputFolder.pressSequentially('Portable copies');
  await studio.getByRole('combobox', { name: 'Output', exact: true }).click();
  await page.getByRole('option', { name: 'FLAC (lossless)' }).click();
  const save = studio.getByRole('button', { name: `Save ${selected} files` });
  await save.click();
  await expect(studio.getByRole('progressbar', { name: 'Audio export progress' })).toBeVisible();
  await studio.getByRole('button', { name: 'Stop export' }).click();
  await expect(studio.getByRole('alert')).toHaveText('Export stopped');
  const review = studio.getByRole('button', { name: 'Review files' });
  await expect(review).toBeEnabled();
  expect(await calls(page, 'open')).toHaveLength(0);
  expect((await calls(page, 'preview')).at(-1).args.request).toMatchObject({ format: 'flac', folderPattern: 'Portable copies', saveMode: 'folder', destination: '/exports' });
  await review.click();
  await expect(save).toBeEnabled();
  const cancelled = (await calls(page, 'cancel')).length;
  await studio.getByRole('button', { name: 'Back to editing' }).click();
  await expect.poll(async () => (await calls(page, 'cancel')).length).toBe(cancelled + 1);
  await reviewAndSave(studio);
  await expect(save).toBeVisible();
  await studio.getByRole('button', { name: 'Close audio studio' }).click();
  await expect.poll(async () => (await calls(page, 'cancel')).length).toBe(cancelled + 2);
});

test('save location toggles are exclusive and shared naming presets use tag chips', async ({ page }) => {
  await page.evaluate(() => {
    document.dispatchEvent(new CustomEvent('tagrex:settings-saved', { detail: {
      mask_presets: [{ name: 'My album template', mask: '%albumartist% - %album%' }],
    } }));
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await reviewAndSave(studio);
  const address = studio.getByRole('textbox', { name: 'Save location' });
  const replace = studio.getByRole('button', { name: 'Replace original' });
  const alongside = studio.getByRole('button', { name: 'Save alongside original' });
  const folder = studio.getByRole('checkbox', { name: 'Create a new folder' });
  await expect(address).toBeDisabled();
  await expect(studio.locator('.address').getByRole('button', { name: 'Replace original' })).toBeVisible();
  await expect(studio.locator('.pattern-field').getByRole('button', { name: 'Filename pattern presets' })).toBeVisible();
  await expect(alongside).toHaveAttribute('aria-pressed', 'true');
  await expect(folder).not.toBeChecked();
  await expect(studio.getByRole('button', { name: 'Save 1 track' })).toBeEnabled();
  expect((await calls(page, 'preview')).at(-1).args.request.folderPattern).toBeUndefined();

  await replace.click();
  await expect(alongside).toHaveAttribute('aria-pressed', 'false');
  await expect(replace).toHaveAttribute('aria-pressed', 'true');
  await expect(address).toBeDisabled();
  await replace.click();
  await expect(replace).toHaveAttribute('aria-pressed', 'false');
  await address.fill('/chosen-output');
  await expect.poll(async () => (await calls(page, 'preview')).at(-1).args.request.destination).toBe('/chosen-output');

  await studio.getByRole('button', { name: 'Filename pattern presets' }).click();
  await page.getByRole('menuitem', { name: 'Artist – Title' }).click();
  await expect(studio.getByRole('combobox', { name: 'Filename pattern' }).locator('.field-value-chip')).toHaveText(['Artist', 'Title']);
  await folder.check();
  await studio.getByRole('button', { name: 'Folder name presets' }).click();
  await page.getByRole('menuitem', { name: 'My album template' }).click();
  await expect(studio.getByRole('combobox', { name: 'Folder name' }).locator('.field-value-chip')).toHaveText(['Album Artist', 'Album']);
  await expect.poll(async () => (await calls(page, 'preview')).at(-1).args.request).toMatchObject({
    saveMode: 'folder', destination: '/chosen-output', namePattern: '%artist% - %title%', folderPattern: '%albumartist% - %album%',
  });
  await folder.uncheck();
  await expect(studio.getByRole('combobox', { name: 'Folder name' })).toHaveCount(0);
  await expect(studio.getByRole('button', { name: 'Save 1 track' })).toBeEnabled();
  expect((await calls(page, 'preview')).at(-1).args.request.folderPattern).toBeUndefined();
});

test('replacement checks pending edits, reviews recovery paths and updates the library on save and undo', async ({ page }) => {
  const source = '/music/set.mp3';
  await page.evaluate(path => {
    const fixture = window.studioFixture;
    fixture.picked = '/chosen-recovery';
    fixture.replaceAllowed = false;
    fixture.exportWarnings = ['A recovery artifact is still available.'];
    document.dispatchEvent(new CustomEvent('tagrex:audio-studio', { detail: {
      mode: 'split', paths: [path], opener: null,
      canReplace: () => fixture.replaceAllowed,
      refreshLibrary: async (paths, removed) => { fixture.refreshes.push({ paths, removed }); return true; },
    } }));
  }, source);
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
  await waveform.press('ArrowRight');
  await waveform.press('m');
  await reviewAndSave(studio);
  await expect(studio.getByRole('button', { name: 'Save alongside original' })).toHaveAttribute('aria-pressed', 'true');
  await expect(studio.getByRole('button', { name: 'Save 2 tracks' })).toBeEnabled();
  await studio.getByRole('button', { name: 'Replace original' }).click();
  await expect(studio.getByRole('alert')).toContainText('pending library changes');
  expect((await calls(page, 'preview')).at(-1).args.request.saveMode).toBe('beside');
  await page.evaluate(() => { window.studioFixture.replaceAllowed = true; });
  await studio.getByRole('button', { name: 'Choose recovery folder' }).click();
  await expect(studio.getByText('Originals go to chosen-recovery.')).toBeVisible();
  expect((await calls(page, 'preview')).at(-1).args.request).toMatchObject({ saveMode: 'replace', backupDirectory: '/chosen-recovery' });

  const replace = studio.getByRole('button', { name: 'Replace with 2 tracks' });
  await page.evaluate(() => { window.studioFixture.replaceAllowed = false; });
  await replace.click();
  await expect(studio.getByRole('alert')).toContainText('pending library changes');
  expect(await calls(page, 'export')).toHaveLength(0);
  await page.evaluate(() => { window.studioFixture.replaceAllowed = true; });
  await replace.click();
  await expect(studio.getByRole('region', { name: 'Completed files' })).toContainText('A recovery artifact is still available.');
  const outputPaths = ['/music/track-1.mp3', '/music/track-2.mp3'];
  await expect.poll(() => page.evaluate(() => window.studioFixture.refreshes)).toEqual([{ paths: outputPaths, removed: [source] }]);
  await studio.getByRole('button', { name: 'Undo replacement' }).click();
  await expect(studio.getByRole('heading', { name: 'Restored 1 original' })).toBeFocused();
  await expect.poll(() => page.evaluate(() => window.studioFixture.refreshes)).toEqual([
    { paths: outputPaths, removed: [source] }, { paths: [source], removed: outputPaths },
  ]);
  expect(await calls(page, 'undo_replacement')).toHaveLength(1);
});

test('plain wheel zooms around the pointer and overview navigation preserves playback position', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const overview = studio.getByRole('slider', { name: 'Waveform overview' });
  const playhead = studio.getByRole('slider', { name: 'Waveform playhead' });
  const detail = studio.locator('.detail');
  const windowInOverview = studio.locator('.overview .window');
  const view = () => windowInOverview.evaluate(node => ({ left: parseFloat(node.style.left), width: parseFloat(node.style.width) }));
  const wheel = (dy, shift = false) => detail.evaluate((node, input) => {
    const bounds = node.getBoundingClientRect();
    for (const deltaY of input.dy) {
      node.dispatchEvent(new WheelEvent('wheel', { clientX: bounds.left + bounds.width * 0.75,
        clientY: bounds.top + bounds.height / 2, deltaY, shiftKey: input.shift, cancelable: true, bubbles: true }));
    }
  }, { dy, shift });

  await expect(overview).toBeVisible();
  await wheel([0]);
  expect(await view()).toEqual({ left: 0, width: 100 });
  await wheel([-1, -1, -98]);
  await expect.poll(async () => (await view()).width).toBeLessThan(82);
  const zoomed = await view();
  expect(zoomed.width).toBeGreaterThan(75);
  expect(zoomed.left + zoomed.width * 0.75).toBeCloseTo(75, 1);
  await expect.poll(async () => (await calls(page, 'peaks')).length).toBe(1);

  await wheel([50], true);
  await expect.poll(async () => (await view()).left).toBeGreaterThan(zoomed.left);
  expect((await view()).width).toBeCloseTo(zoomed.width, 2);
  await overview.press('Home');
  await expect.poll(async () => (await view()).left).toBe(0);
  await overview.press('ArrowRight');
  await expect.poll(async () => (await view()).left).toBeGreaterThan(0);
  await expect(playhead).toHaveAttribute('aria-valuenow', '0');
  expect(await calls(page, 'transport')).toHaveLength(0);

  await waveformOption(page, studio, /^Fit recording/);
  await expect.poll(view).toEqual({ left: 0, width: 100 });
});

test('a scrub continues over other controls when native pointer capture is lost', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const playhead = studio.getByRole('slider', { name: 'Waveform playhead' });
  const detail = studio.locator('.detail');
  const outside = studio.getByRole('button', { name: 'Add cut', exact: true });
  await expect(playhead).toBeVisible();
  await playhead.evaluate(node => {
    node.addEventListener('pointerdown', event => { window.scrubPointer = event.pointerId; }, { once: true });
  });
  await outside.evaluate(node => {
    window.scrubOutsideEvents = [];
    for (const type of ['pointerup', 'click']) node.addEventListener(type, () => window.scrubOutsideEvents.push(type));
  });
  const area = await detail.boundingBox();
  const other = await outside.boundingBox();
  await page.mouse.move(area.x + area.width * 0.6, area.y + area.height / 2);
  await page.mouse.down();
  await expect(playhead).toHaveAttribute('aria-valuenow', /[1-9]/);
  await detail.evaluate(node => {
    const pointer = window.scrubPointer;
    for (const target of [node, node.querySelector('.scrubber')]) {
      if (target?.hasPointerCapture(pointer)) target.releasePointerCapture(pointer);
    }
  });
  const x = other.x + other.width / 2;
  const expected = Math.round(480000 * (x - area.x) / area.width);
  await page.mouse.move(x, other.y + other.height / 2, { steps: 6 });
  await expect.poll(async () => Math.abs(Number(await playhead.getAttribute('aria-valuenow')) - expected)).toBeLessThan(750);
  await page.mouse.up();
  await expect.poll(async () => (await calls(page, 'transport')).length).toBe(1);
  expect((await calls(page, 'transport'))[0].args.action).toBe('seek');
  expect(await page.evaluate(() => window.scrubOutsideEvents)).toEqual([]);
  await expect(rows(studio)).toHaveCount(1);
  await outside.click();
  await expect(rows(studio)).toHaveCount(2);
});

test('waveform cut actions play, edit and remove the intended cut', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const playhead = studio.getByRole('slider', { name: 'Waveform playhead' });
  const area = await playhead.boundingBox();
  await page.mouse.click(area.x + area.width / 2, area.y + area.height / 2, { button: 'right' });
  await page.getByRole('menuitem', { name: 'Add cut here' }).click();
  const marker = studio.getByRole('button', { name: /^Cut at / });
  const firstTime = await marker.getAttribute('aria-label');
  expect((await marker.boundingBox()).height).toBeCloseTo(area.height);
  await editFromMenu(page, marker, 'Edit cut time');
  const frame = Number(await studio.getByRole('textbox', { name: 'Track start time' }).inputValue()
    .then(value => value.split(':')[1])) * 48000;
  await page.keyboard.press('Escape');
  expect(frame).toBeCloseTo(240000, -3);
  expect(await calls(page, 'transport')).toHaveLength(0);

  await marker.hover();
  await expect(studio.locator('.marker:hover + .marker-time')).toBeVisible();
  await marker.click();
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args).toMatchObject({ action: 'play', frame: Math.round(frame) });
  await marker.press('Enter');
  await expect.poll(async () => (await calls(page, 'transport')).filter(call => call.args.action === 'play').length).toBe(2);

  const cut = await marker.boundingBox();
  await page.mouse.move(cut.x + cut.width / 2, cut.y + cut.height / 2);
  await page.mouse.down();
  await page.mouse.move(cut.x + cut.width / 2 + 45, cut.y + cut.height / 2);
  await page.mouse.up();
  await expect(marker).not.toHaveAttribute('aria-label', firstTime);
  expect((await calls(page, 'transport')).filter(call => call.args.action === 'play')).toHaveLength(2);

  await studio.getByRole('textbox', { name: 'Recording album', exact: true }).focus();
  await marker.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Edit cut time' }).click();
  const time = studio.getByRole('textbox', { name: 'Track start time' });
  await expect(time).toBeFocused();
  await time.fill('0:06.000000');
  await time.press('Enter');
  await expect(marker).toHaveAttribute('aria-label', 'Cut at 0:06.000');
  await marker.press('Shift+F10');
  await expect(page.getByRole('menuitem', { name: 'Remove cut' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menuitem', { name: 'Remove cut' })).toBeHidden();
  await expect(marker).toBeFocused();
  await marker.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove cut' }).click();
  await expect(rows(studio)).toHaveCount(1);
  await expect(playhead).toBeFocused();
  expect(await calls(page, 'transport')).toHaveLength(2);
});

test('middle drag pans without seeking and an edge-held scrub seeks once on release', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const playhead = studio.getByRole('slider', { name: 'Waveform playhead' });
  const overview = studio.locator('.overview .window');
  const left = () => overview.evaluate(node => parseFloat(node.style.left));
  await waveformOption(page, studio, /^Zoom in/);
  await expect(overview).toHaveAttribute('style', /width: 50%/);
  const area = await playhead.boundingBox();
  const y = area.y + area.height / 2;
  await page.mouse.move(area.x + area.width * 0.65, y);
  await page.mouse.down({ button: 'middle' });
  await page.mouse.move(area.x + area.width * 0.45, y, { steps: 5 });
  await page.mouse.up({ button: 'middle' });
  await expect.poll(left).toBeCloseTo(10, 0);
  await expect(playhead).toHaveAttribute('aria-valuenow', '0');
  expect(await calls(page, 'transport')).toHaveLength(0);

  await page.mouse.move(area.x + area.width * 0.5, y);
  await page.mouse.down();
  await page.mouse.move(area.x + area.width - 2, y);
  await expect.poll(left).toBeGreaterThan(18);
  const heldAt = Number(await playhead.getAttribute('aria-valuenow'));
  await expect.poll(async () => Number(await playhead.getAttribute('aria-valuenow'))).toBeGreaterThan(heldAt);
  expect(await calls(page, 'transport')).toHaveLength(0);
  await page.mouse.up();
  const releasedAt = Number(await playhead.getAttribute('aria-valuenow'));
  await expect.poll(async () => (await calls(page, 'transport')).map(call => [call.args.action, call.args.frame])).toEqual([['seek', releasedAt]]);

  await page.mouse.move(area.x + area.width / 2, y);
  await page.mouse.down();
  await page.mouse.move(area.x + 2, y);
  await expect.poll(left).toBeLessThan(17);
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect(playhead).toHaveAttribute('aria-valuenow', String(releasedAt));
  expect(await calls(page, 'transport')).toHaveLength(1);
});

test('the recording form shows album fields and keeps existing draft overrides', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const playhead = studio.getByRole('slider', { name: 'Waveform playhead' });
  await playhead.press('ArrowRight');
  await playhead.press('m');
  const recording = studio.getByRole('region', { name: 'Recording tags' });
  const album = recording.getByRole('textbox', { name: 'Recording album', exact: true });
  await expect(album).toHaveValue('Saved album');
  const tracks = studio.getByRole('region', { name: 'Tracks', exact: true });
  expect((await album.boundingBox()).x).toBeGreaterThan((await tracks.boundingBox()).x);
  await expect(recording.getByRole('textbox', { name: 'Recording comment' })).toBeVisible();
  await expect(recording.getByRole('textbox', { name: 'Recording bpm' })).toBeVisible();
  await expect(recording.getByText('More tags', { exact: true })).toHaveCount(0);
  const artwork = await recording.getByRole('heading', { name: 'Cover art' }).boundingBox();
  const year = await recording.getByRole('textbox', { name: 'Recording year' }).boundingBox();
  expect(artwork.y).toBeGreaterThan(year.y + year.height);
  const draft = studio.getByRole('group', { name: 'Draft actions' });
  await expect(draft.getByRole('button')).toHaveCount(4);
  const left = await tracks.boundingBox();
  const right = await recording.boundingBox();
  expect(left.y).toBeCloseTo(right.y);
  expect(left.height).toBeCloseTo(right.height);
  const tracksHeading = await tracks.getByRole('heading', { name: 'Tracks' }).boundingBox();
  const importButton = await tracks.getByRole('button', { name: 'Import splits' }).boundingBox();
  expect(Math.abs(tracksHeading.y + tracksHeading.height / 2 - importButton.y - importButton.height / 2)).toBeLessThan(2);
  await expect(studio.getByRole('button', { name: 'Zoom in', exact: true })).toHaveCount(0);
  await expect(tracks.getByRole('textbox')).toHaveCount(0);
  const defaultGenre = recording.getByRole('combobox', { name: 'Recording genre', exact: true });
  await defaultGenre.fill('Hardco');
  await expect(page.getByRole('option', { name: 'Hardcore', exact: true })).toBeVisible();
  await defaultGenre.press('ArrowDown');
  await defaultGenre.press('Enter');
  await expect(defaultGenre).toHaveValue('Hardcore');
  await defaultGenre.press('Tab');
  await page.evaluate(() => { window.studioFixture.picked = '/music/cover.png'; });
  await studio.getByRole('button', { name: 'Choose front cover…', exact: true }).click();
  await expect(recording.getByRole('img', { name: 'Front cover' })).toHaveAttribute('src', /^data:image\/png/);
  await studio.getByRole('button', { name: 'Save draft', exact: true }).click();
  const source = (await calls(page, 'open')).at(-1).args.path;
  await page.evaluate(path => {
    const key = 'tagnetic.audio-split-draft:' + path;
    const saved = JSON.parse(localStorage.getItem(key));
    saved.tracks[1].tags.genre = 'Breakbeat';
    localStorage.setItem(key, JSON.stringify(saved));
  }, source);
  await studio.getByRole('button', { name: /^(Reopen|Continue) draft$/ }).click();
  await defaultGenre.fill('Jungle');
  await defaultGenre.press('Tab');
  await studio.getByRole('button', { name: 'Review & save' }).click();
  await expect.poll(async () => (await calls(page, 'preview')).at(-1)?.args.request).toMatchObject({
    artworkPath: '/music/cover.png', tags: { genre: 'Jungle' }, segments: [{ tags: {} }, { tags: { genre: 'Breakbeat' } }],
  });
  await studio.getByRole('button', { name: 'Back to editing' }).click();
  await defaultGenre.hover();
  await studio.getByRole('button', { name: 'Reset recording genre' }).click();
  await expect(defaultGenre).toHaveValue('');
});

test('Track 1 can be trimmed and selecting a row visibly moves the playhead to its start', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const opener = page.getByRole('button', { name: 'Split recording', exact: true });
  await opener.click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
  const first = studio.getByRole('button', { name: 'Start of Track 1 at 0:00.000' });
  await expect(first).toHaveCSS('left', '0px');
  await expect(first.locator('.marker-line')).toHaveCount(0);
  await expect(studio.locator('.track-header span:first-child')).toHaveText('01');
  await expect(studio.getByRole('button', { name: 'Import splits' })).toHaveCSS('border-top-width', '0px');
  await editFromMenu(page, first, 'Edit start time');
  const time = studio.getByRole('textbox', { name: 'Track start time' });
  await time.fill('0:02');
  await time.press('Enter');
  await expect(studio.getByRole('button', { name: 'Start of Track 1 at 0:02.000' }).locator('.marker-line')).toBeVisible();
  await expect(studio.locator('.trimmed-opening')).toHaveAttribute('style', /width: 20%/);
  await waveform.press('End');
  await waveform.press('ArrowLeft');
  const nextFrame = Number(await waveform.getAttribute('aria-valuenow'));
  await waveform.press('m');
  await expect(rows(studio)).toHaveCount(2);
  await expect(studio.locator('.track-header span:first-child')).toHaveText(['01', '02']);
  const samples = await rows(studio).first().evaluate(async row => {
    const playhead = row.closest('[data-audio-studio]').querySelector('.playhead');
    const x = () => new DOMMatrixReadOnly(getComputedStyle(playhead).transform).m41;
    const frames = [x()];
    row.click();
    for (let index = 0; index < 16; index++) {
      await new Promise(resolve => requestAnimationFrame(resolve));
      frames.push(x());
    }
    return frames;
  });
  expect(samples[0]).toBeGreaterThan(samples.at(-1));
  expect(samples.some(x => x < samples[0] && x > samples.at(-1))).toBe(true);
  await expect(waveform).toHaveAttribute('aria-valuenow', '96000');
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args).toMatchObject({ action: 'seek', frame: 96000 });
  await studio.getByRole('button', { name: 'Save draft', exact: true }).click();
  await studio.getByRole('button', { name: 'Close audio studio' }).click();
  await opener.click();
  await studio.getByRole('button', { name: /^(Reopen|Continue) draft$/ }).click();
  await editFromMenu(page, studio.getByRole('button', { name: 'Start of Track 1 at 0:02.000' }), 'Edit start time');
  await expect(time).toHaveValue('0:02.000000');
  await time.press('Escape');
  await reviewAndSave(studio);
  await expect.poll(async () => (await calls(page, 'preview')).at(-1)?.args.request.segments).toMatchObject([
    { startFrame: 96000, include: true }, { startFrame: nextFrame, include: true },
  ]);
});

test('wheel zoom eases over successive frames while holding the pointer anchor', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await expect(studio.getByRole('slider', { name: 'Waveform overview' })).toBeVisible();
  const frames = await studio.locator('.audio-split-wave').evaluate(async waveform => {
    const detail = waveform.querySelector('.detail');
    const view = waveform.querySelector('.overview .window');
    const area = detail.getBoundingClientRect();
    for (const deltaY of [-60, -60, -60]) {
      detail.dispatchEvent(new WheelEvent('wheel', {
        clientX: area.left + area.width * 0.75, clientY: area.top + area.height / 2,
        deltaY, cancelable: true, bubbles: true,
      }));
    }
    const samples = [];
    for (let frame = 0; frame < 28; frame++) {
      await new Promise(resolve => requestAnimationFrame(resolve));
      samples.push({ width: parseFloat(view.style.width), left: parseFloat(view.style.left) });
    }
    return samples;
  });
  expect(new Set(frames.map(frame => frame.width)).size).toBeGreaterThan(5);
  expect(frames.at(-1).width).toBeLessThan(75);
  expect(frames.every(frame => Math.abs(frame.left + frame.width * 0.75 - 75) < 0.25)).toBe(true);
  expect(await calls(page, 'peaks')).toHaveLength(1);
});

test('row actions renumber splits and undo an adjacent merge in one step', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
  for (let index = 0; index < 6; index++) {
    await waveform.press('ArrowRight');
    await waveform.press('m');
  }
  const trackRows = rows(studio);
  await expect(trackRows).toHaveCount(7);
  const original = await trackRows.evaluateAll(items => items.map(row => row.dataset.trackId));
  await trackRows.nth(4).press('Delete');
  await expect(trackRows).toHaveCount(6);
  await expect(trackRows.nth(4)).toHaveAttribute('data-track-id', original[5]);
  await expect(trackRows.nth(4).locator('.track-number')).toHaveText('05');
  await expect(trackRows.nth(4)).toBeFocused();
  await expect(studio.locator('.track-header span:first-child')).toHaveText(['01', '02', '03', '04', '05', '06']);
  await trackRows.nth(4).press('Control+z');
  await expect(trackRows).toHaveCount(7);
  await trackRows.first().press('Delete');
  await expect(trackRows.first()).toHaveAttribute('data-track-id', original[0]);

  await trackRows.nth(1).click();
  await trackRows.nth(1).press('Shift+ArrowDown');
  await trackRows.nth(2).press('Shift+ArrowDown');
  await expect(studio.locator('.track[aria-pressed=true]')).toHaveCount(3);
  await editFromMenu(page, trackRows.nth(2), 'Merge adjacent tracks');
  await expect(trackRows).toHaveCount(5);
  expect(await trackRows.evaluateAll(items => items.map(row => row.dataset.trackId))).toEqual([original[0], original[1], ...original.slice(4)]);
  await expect(trackRows.nth(1)).toBeFocused();
  await trackRows.nth(1).press('Control+z');
  await expect(trackRows).toHaveCount(7);

  const area = await waveform.boundingBox();
  await page.mouse.click(area.x + area.width * 0.45, area.y + area.height / 2);
  const frame = Number(await waveform.getAttribute('aria-valuenow'));
  await editFromMenu(page, trackRows.nth(4), 'Move split to playhead');
  const marker = studio.locator(`[data-cut-id="${original[4]}"]`);
  expect(parseFloat(await marker.evaluate(node => node.style.left))).toBeCloseTo(frame / 4800, 4);
});

test('Repair playhead updates carry changing frames without resending a dense mask', async ({ page }, testInfo) => {
  await page.evaluate(() => {
    const fixture = window.studioFixture;
    fixture.repairUpdates = [];
    fixture.statusProbe = ({ sequence }) => {
      const retune = fixture.calls.findLast(call => call.args.action === 'retune');
      return { sequence, frame: 8_000, playing: true,
        ...(fixture.holdRetune && retune ? { retunePending: retune.args.revision } : {}) };
    };
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'Repair', exact: true }).click();
  const mask = {
    startFrame: 20_000, endFrame: 52_000, lowHz: 400, highHz: 3_200, amountDb: 18,
    mask: { version: 1, featherFrames: 0, featherHz: 0, regions: [
      { kind: 'brush', operation: 'add', radiusFrames: 20, radiusHz: 40,
        points: Array.from({ length: 256 }, (_, index) => ({ frame: 20_050 + index * 120, hz: 440 + index * 10 })) },
    ] },
  };
  const send = request => page.evaluate(request => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    kind: 'repair', sourceId: 'recording', ...request,
  }), request);
  await send({ action: 'edit', revision: 'dense-mask', patch: { spectralRepairs: [mask] } });
  await send({ action: 'play' });
  const updates = () => page.evaluate(() => window.studioFixture.repairUpdates.filter(update => !!update?.playing));
  await expect.poll(async () => new Set((await updates()).map(update => update.frame)).size).toBeGreaterThanOrEqual(5);
  const messages = await updates();
  expect(messages.every(message => !('settings' in message))).toBe(true);
  const initial = await page.evaluate(() => window.studioFixture.repairUpdates.find(update => update.revision === 'dense-mask')?.settings);
  const frameUpdate = messages.at(-1);
  const clockBytes = Buffer.byteLength(JSON.stringify(frameUpdate));
  const fullBytes = Buffer.byteLength(JSON.stringify({ ...frameUpdate, settings: initial }));
  expect(clockBytes / fullBytes).toBeLessThan(0.1);
  const editAt = await page.evaluate(async next => {
    window.studioFixture.holdRetune = true;
    const at = performance.now();
    await window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
      kind: 'repair', sourceId: 'recording', action: 'edit', revision: 'changed-mask', patch: { spectralRepairs: [next] },
    });
    return at;
  }, { ...mask, amountDb: 6 });
  await expect.poll(async () => (await updates()).some(message => message.settings?.spectralRepairs?.[0]?.amountDb === 6)).toBe(true);
  await expect.poll(async () => (await updates()).at(-1)).toMatchObject({ repairPlayback: 'updating', clockRunning: true });
  await page.evaluate(() => { window.studioFixture.holdRetune = false; });
  await expect.poll(async () => (await updates()).at(-1)?.repairPlayback).toBeUndefined();
  const transports = await calls(page, 'transport');
  expect(transports.filter(call => call.args.action === 'play')).toHaveLength(1);
  expect(transports.some(call => call.args.action === 'pause')).toBe(false);
  const retune = transports.findLast(call => call.args.action === 'retune');
  await testInfo.attach('repair-transport-metrics', {
    contentType: 'application/json',
    body: JSON.stringify({ fullBytes, clockBytes, retuneRequestMs: retune.at - editAt }),
  });
});

test('Repair plot shortcuts use the configured audition seam, return point and monitor lane', async ({ page }) => {
  await page.evaluate(() => {
    const fixture = window.studioFixture;
    fixture.stereo = true;
    fixture.statusProbe = ({ sequence }) => ({
      sequence,
      frame: fixture.calls.find(call => call.command === 'audio_split_transport' && call.args.sequence === sequence)?.args.frame ?? 0,
      playing: true,
    });
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await expect(studio.getByRole('button', { name: 'Repair', exact: true })).toBeEnabled();
  const send = request => page.evaluate(request => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    kind: 'repair', sourceId: 'recording', ...request,
  }), request);
  const lastTransport = async () => (await calls(page, 'transport')).at(-1)?.args;
  const range = { start: 96_000, end: 144_000 };
  await send({ action: 'repair-listen', command: { type: 'preferences', smooth: true, returnTo: 'start' } });
  await send({ action: 'repair-listen', command: { type: 'channel', channel: 'right' } });
  await send({ action: 'loop', range });
  await expect.poll(lastTransport).toMatchObject({
    action: 'audition', frame: range.start, endFrame: range.end, loopStartFrame: range.start,
    smoothLoop: true, monitorChannel: 'right',
  });
  await send({ action: 'audition-band', range, band: { lowHz: 400, highHz: 1_700, channel: 'left' } });
  await expect.poll(lastTransport).toMatchObject({
    action: 'audition', frame: range.start, endFrame: range.end, loopStartFrame: range.start,
    smoothLoop: true, monitorChannel: 'right', monitor: { kind: 'band', channel: 'left', lowHz: 400, highHz: 1_700 },
  });
  await send({ action: 'play' });
  await expect.poll(lastTransport).toMatchObject({ action: 'pause' });
  expect((await lastTransport()).frame).toBeGreaterThanOrEqual(range.start);
  await send({ action: 'play' });
  await expect.poll(lastTransport).toMatchObject({
    action: 'audition', endFrame: range.end, loopStartFrame: range.start,
    monitorChannel: 'right', monitor: { kind: 'band', channel: 'left', lowHz: 400, highHz: 1_700 },
  });
  await send({ action: 'repair-listen', command: { type: 'stop' } });
  await expect.poll(lastTransport).toMatchObject({ action: 'pause', frame: 0 });
});

test('Repair selection arms a filtered loop and changes its boundaries on the running transport', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.statusProbe = ({ sequence }) => ({ sequence, frame: 120_000, playing: true });
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'Repair', exact: true }).click();
  const send = request => page.evaluate(request => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    kind: 'repair', sourceId: 'recording', ...request,
  }), request);
  const listen = command => send({ action: 'repair-listen', command });
  const transport = () => calls(page, 'transport');
  const lastTransport = async () => (await transport()).at(-1)?.args;
  const selection = { startFrame: 96_000, endFrame: 144_000, lowHz: 400, highHz: 1_700, amountDb: 1 };
  await listen({ type: 'set-selection', selection });
  await expect.poll(lastTransport).toMatchObject({ action: 'seek', frame: selection.startFrame });
  await send({ action: 'play' });
  await expect.poll(lastTransport).toMatchObject({ action: 'audition', frame: selection.startFrame, repeat: true,
    loopStartFrame: selection.startFrame, endFrame: selection.endFrame, previewSelection: selection });
  const { sequence } = await lastTransport();
  const adjustment = { ...selection, startFrame: 110_000, endFrame: 160_000, highHz: 900 };
  await listen({ type: 'set-selection', selection: adjustment, adjust: true });
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', sequence, repeat: true,
    loopStartFrame: adjustment.startFrame, endFrame: adjustment.endFrame, previewSelection: adjustment });
  await listen({ type: 'clear-selection' });
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', sequence, repeat: false,
    loopStartFrame: 0, endFrame: 480_000 });
  expect(await lastTransport()).not.toHaveProperty('previewSelection');
  expect((await transport()).map(call => call.args.action)).toEqual(['seek', 'audition', 'retune', 'retune']);

  await listen({ type: 'set-selection', selection: adjustment });
  await expect.poll(lastTransport).toMatchObject({ action: 'audition', frame: adjustment.startFrame, repeat: true });
  await send({ action: 'seek', range: { start: 125_000, end: 125_001 } });
  await expect.poll(async () => (await transport()).findLast(call => call.args.action === 'seek')?.args)
    .toMatchObject({ frame: 125_000 });
  expect((await transport()).filter(call => call.args.action === 'audition')).toHaveLength(2);
  await send({ action: 'play' });
  await expect.poll(lastTransport).toMatchObject({ action: 'pause' });
  expect((await lastTransport()).frame).toBeGreaterThan(adjustment.startFrame);
  const beforeResume = (await transport()).length;
  const resumedAudition = async () => (await transport()).slice(beforeResume)
    .find(call => call.args.action === 'audition')?.args;
  await send({ action: 'play' });
  await expect.poll(resumedAudition).toMatchObject({
    action: 'audition', repeat: true, loopStartFrame: adjustment.startFrame,
    endFrame: adjustment.endFrame, previewSelection: adjustment,
  });
  expect((await resumedAudition()).frame).toBeGreaterThan(adjustment.startFrame);
  await listen({ type: 'clear-selection', frame: 88_000 });
  await expect.poll(lastTransport).toMatchObject({ action: 'play', frame: 88_000 });
  expect(await lastTransport()).not.toHaveProperty('previewSelection');
});

test('Repair compares an updated tool with bypass and isolates its changes from other edits', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.statusProbe = ({ sequence }) => ({ sequence, frame: 120_000, playing: true });
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'Repair', exact: true }).click();
  const send = request => page.evaluate(request => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    kind: 'repair', sourceId: 'recording', ...request,
  }), request);
  const listen = command => send({ action: 'repair-listen', command });
  const lastTransport = async () => (await calls(page, 'transport')).at(-1)?.args;
  const saved = { startFrame: 96_000, endFrame: 144_000, lowHz: 0, highHz: 24_000, amountDb: 1,
    tool: { kind: 'de_click', sensitivity: 40 } };
  const other = { startFrame: 25_000, endFrame: 40_000, lowHz: 200, highHz: 900, amountDb: 3 };
  const candidate = { ...saved, tool: { kind: 'de_click', sensitivity: 65 } };
  await send({ action: 'edit', revision: 'repair-fixture-1', patch: { spectralRepairs: [saved, other] } });
  await listen({ type: 'trial', strength: 'full', output: 'changes', candidate, slot: 0, play: true });
  await expect.poll(lastTransport).toMatchObject({
    action: 'audition', frame: saved.startFrame, monitor: { kind: 'repair-difference' },
    treatment: { spectralRepairs: [candidate] },
  });
  const { sequence } = await lastTransport();
  await listen({ type: 'trial-output', output: 'bypass' });
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', sequence, treatment: { spectralRepairs: [null, other] } });
  expect(await lastTransport()).not.toHaveProperty('monitor');
  await listen({ type: 'trial-output', output: 'repaired' });
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', sequence, treatment: { spectralRepairs: [candidate, other] } });
  await listen({ type: 'cancel-trial' });
  await expect.poll(lastTransport).toMatchObject({ action: 'pause' });
});

test('Repair streams native output peaks at the live meter cadence and solos without retuning audio', async ({ page }) => {
  await page.evaluate(() => {
    const fixture = window.studioFixture;
    fixture.meterUpdates = [];
    fixture.stereo = true;
    fixture.outputPeaks = [.25, .5];
    fixture.statusProbe = ({ sequence }) => ({ sequence, frame: 120_000, playing: true });
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'Repair', exact: true }).click();
  const send = data => page.evaluate(data => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    kind: 'repair', sourceId: 'recording', ...data,
  }), data);
  const selection = { startFrame: 96_000, endFrame: 144_000, lowHz: 400, highHz: 1_700, amountDb: 1 };
  await send({ action: 'repair-listen', command: { type: 'set-selection', selection } });
  await send({ action: 'play' });
  const updates = () => page.evaluate(() => window.studioFixture.meterUpdates);
  await expect.poll(async () => (await updates()).length).toBeGreaterThanOrEqual(6);
  const series = await updates();
  const intervals = series.slice(1).map((item, index) => item.time - series[index].time).sort((a, b) => a - b);
  expect(intervals[Math.floor(intervals.length / 2)]).toBeLessThan(75);
  expect(series.at(-1)).toMatchObject({ sourceId: 'recording', peaks: [.25, .5] });
  const count = (await calls(page, 'transport')).length;
  await send({ action: 'repair-listen', command: { type: 'channel', channel: 'left' } });
  await expect.poll(async () => (await calls(page, 'meter')).findLast(call => call.args.channel)?.args)
    .toMatchObject({ sequence: series.at(-1).sequence, channel: 'left' });
  expect((await calls(page, 'transport')).length).toBe(count);
  await send({ action: 'repair-listen', command: { type: 'signal', signal: 'removed' } });
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args)
    .toMatchObject({ action: 'retune', previewSelection: selection, monitor: { kind: 'repair-difference' } });
});

test('track and Shift-drag loops share playback and the waveform handles', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.evaluate(() => {
    const fixture = window.studioFixture;
    fixture.statusProbe = ({ sequence }) => ({
      sequence,
      frame: fixture.calls.find(call => call.command === 'audio_split_transport' && call.args.sequence === sequence)?.args.frame ?? 0,
      playing: true,
    });
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
  const toggle = studio.getByRole('button', { name: 'Loop preview', exact: true });
  await waveform.press('ArrowRight');
  await waveform.press('m');
  await waveform.press('ArrowRight');
  await waveform.press('m');
  await editFromMenu(page, rows(studio).nth(1), 'Loop track');
  const start = studio.getByRole('slider', { name: 'Loop start', exact: true });
  const end = studio.getByRole('slider', { name: 'Loop end', exact: true });
  const transport = () => calls(page, 'transport');
  await expect.poll(async () => (await transport()).at(-1)?.args).toMatchObject({ action: 'audition', frame: 48000, endFrame: 96000 });
  await expect(toggle).toHaveAttribute('aria-pressed', 'true');
  await expect(start).toHaveAttribute('aria-valuenow', '48000');
  await expect(end).toHaveAttribute('aria-valuenow', '96000');
  await studio.getByRole('button', { name: 'Pause audio' }).click();
  const commandCount = (await transport()).length;
  const wave = await waveform.boundingBox();
  const y = wave.y + wave.height / 2;
  await page.keyboard.down('Shift');
  await page.mouse.move(wave.x + wave.width * 0.30, y);
  await page.mouse.down();
  await page.mouse.move(wave.x + wave.width * 0.60, y, { steps: 5 });
  await page.mouse.up();
  await page.keyboard.up('Shift');
  const first = Number(await start.getAttribute('aria-valuenow'));
  const last = Number(await end.getAttribute('aria-valuenow'));
  expect(first / 48000).toBeCloseTo(3, 1);
  expect(last / 48000).toBeCloseTo(6, 1);
  expect(await transport()).toHaveLength(commandCount);
  await studio.getByRole('button', { name: 'Play audio' }).click();
  await expect.poll(async () => (await transport()).at(-1)?.args).toMatchObject({ action: 'audition', frame: first, endFrame: last });

  const handle = await end.boundingBox();
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle.x + handle.width / 2 + 30, handle.y + handle.height / 2, { steps: 5 });
  expect(await transport()).toHaveLength(commandCount + 1);
  await page.mouse.up();
  const extended = Number(await end.getAttribute('aria-valuenow'));
  expect(extended).toBeGreaterThan(last);
  await expect.poll(async () => (await transport()).at(-1)?.args).toMatchObject({ action: 'audition', frame: first, endFrame: extended });
  await waveformOption(page, studio, /^Zoom to loop/);
  await expect.poll(() => studio.locator('.overview .window').evaluate(node => parseFloat(node.style.width))).toBeLessThan(50);
  await waveform.press('l');
  await expect(toggle).toHaveAttribute('aria-pressed', 'false');
  await expect.poll(async () => (await transport()).at(-1)?.args.action).toBe('play');
});

test('choosing a track while playing keeps the editor in place and its controls mounted', async ({ page }) => {
  await page.evaluate(() => {
    const fixture = window.studioFixture;
    fixture.sourceTags = { title: 'Master title', artist: 'Source artist' };
    fixture.statusProbe = ({ sequence }) => ({
      sequence, frame: 48000, playing: true, loading: !!fixture.holdSeek,
    });
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
  for (let index = 0; index < 7; index++) {
    await waveform.press('ArrowRight');
    await waveform.press('m');
  }
  await expect(rows(studio)).toHaveCount(8);
  await studio.getByRole('button', { name: 'Play audio' }).click();
  await expect(studio.locator('button[aria-busy="true"]')).toHaveCount(0);
  const stable = await studio.evaluate(node => {
    const controls = [...node.querySelectorAll('.editor button, .editor input, .editor textarea, .audio-split-wave canvas')];
    const selector = '.editor button, .editor input, .editor textarea, .audio-split-wave canvas';
    const geometry = () => node.querySelector('.editor').getBoundingClientRect().top;
    const initialY = geometry();
    window.checkSplitSelection = () => {
      const current = node.querySelectorAll(selector);
      return {
        displacement: geometry() - initialY,
        sameControls: controls.length === current.length && controls.every((control, index) => current[index] === control),
      };
    };
    const list = node.querySelector('.track-list');
    return {
      visibleTracks: [...list.querySelectorAll('.track')].every(row => {
        const box = row.getBoundingClientRect();
        const times = [...row.querySelectorAll('.track-title, .track-time')];
        return times.every(item => item.getBoundingClientRect().bottom <= box.bottom + 0.5);
      }),
      remainingSpace: node.querySelector('.track-panel').getBoundingClientRect().bottom - list.getBoundingClientRect().bottom,
    };
  });
  expect(stable.visibleTracks).toBe(true);
  expect(stable.remainingSpace).toBeLessThanOrEqual(12);
  await page.evaluate(() => { window.studioFixture.holdSeek = true; });
  await rows(studio).nth(1).click();
  await expect(studio.getByRole('button', { name: 'Pause audio' })).toHaveAttribute('aria-busy', 'true');
  expect(await page.evaluate(() => window.checkSplitSelection())).toEqual({ displacement: 0, sameControls: true });
  await page.mouse.move(0, 0);
  const evenSelection = await rows(studio).nth(1).evaluate(row => getComputedStyle(row).backgroundColor);
  await rows(studio).first().click();
  await page.mouse.move(0, 0);
  const oddSelection = await rows(studio).first().evaluate(row => getComputedStyle(row).backgroundColor);
  expect(evenSelection).not.toBe(oddSelection);
  await page.evaluate(() => { window.studioFixture.holdSeek = false; });
  await expect(studio.locator('button[aria-busy="true"]')).toHaveCount(0);
  expect(await page.evaluate(() => window.checkSplitSelection())).toEqual({ displacement: 0, sameControls: true });
});

test('a delayed playback status cannot pull back the playhead during a new seek', async ({ page }) => {
  await page.evaluate(() => {
    const fixture = window.studioFixture;
    fixture.statusProbe = ({ sequence }) => {
      if (sequence === 1) return new Promise(resolve => { fixture.finishOldStatus = () => resolve({ sequence, frame: 0, playing: true }); });
      return { sequence, frame: 48000, playing: !!fixture.canPlay, loading: !fixture.canPlay };
    };
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const playhead = studio.getByRole('slider', { name: 'Waveform playhead' });
  await studio.getByRole('button', { name: 'Play audio' }).click();
  await expect.poll(() => page.evaluate(() => Boolean(window.studioFixture.finishOldStatus))).toBe(true);
  await playhead.press('ArrowRight');
  await expect.poll(async () => (await calls(page, 'status')).at(-1)?.args.sequence).toBe(2);
  await page.evaluate(() => window.studioFixture.finishOldStatus());
  await expect(studio.getByRole('button', { name: 'Pause audio' })).toHaveAttribute('aria-busy', 'true');
  await expect(playhead).toHaveAttribute('aria-valuenow', '48000');
  await page.evaluate(() => { window.studioFixture.canPlay = true; });
  await expect(studio.locator('button[aria-busy="true"]')).toHaveCount(0);
  await expect.poll(async () => Number(await playhead.getAttribute('aria-valuenow'))).toBeGreaterThan(48000);
});

test('Escape cancels a marker drag without changing the cut or closing the editor', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const playhead = studio.getByRole('slider', { name: 'Waveform playhead' });
  await playhead.press('ArrowRight');
  await playhead.press('m');
  const marker = studio.getByRole('button', { name: 'Cut at 0:01.000', exact: true });
  const bounds = await marker.boundingBox();
  await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
  await page.mouse.down();
  await page.mouse.move(bounds.x + bounds.width / 2 + 70, bounds.y + bounds.height / 2);
  await expect(studio.locator('.marker-time[data-dragging=true]')).toBeVisible();
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect(studio.locator('.marker-time[data-dragging=true]')).toHaveCount(0);
  await expect(marker).toBeVisible();
  await expect(page.getByRole('alertdialog', { name: 'Save split draft?' })).toBeHidden();
});

test('a long open shows coarse scan progress and can be cancelled without losing focus', async ({ page }) => {
  await page.evaluate(() => { window.studioFixture.slowOpen = true; });
  const launch = page.getByRole('button', { name: 'Split recording', exact: true });
  await launch.click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await expect(studio.getByRole('progressbar', { name: 'Recording scan progress' })).toBeVisible();
  await studio.getByRole('button', { name: 'Close audio studio' }).click();
  await expect(launch).toBeFocused();
  await expect.poll(async () => (await calls(page, 'cancel_open')).length).toBe(1);
  expect((await calls(page, 'cancel_open'))[0].args.requestId).toBe((await calls(page, 'open'))[0].args.requestId);
});

test('audio draft shortcuts and closing preserve pending library changes', async ({ page }) => {
  await openTagSource(page, 'editor');
  await page.locator('#editor-field-title').fill('Pending library tag');
  await expect.poll(() => page.evaluate(() => window.tagrex.querySession.edits)).toBe(1);
  const before = await page.evaluate(() => window.tagrex.querySession);
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await expect(studio).toContainText('Audio tools use the saved tags from disk.');
  const waveform = studio.getByRole('slider', { name: 'Waveform playhead' });
  await waveform.press('ArrowRight');
  await waveform.press('m');
  await waveform.press('Control+z');
  await expect(rows(studio)).toHaveCount(1);
  await studio.getByRole('button', { name: 'Close audio studio' }).click();
  await page.getByRole('alertdialog', { name: 'Save split draft?' }).getByRole('button', { name: 'Discard changes' }).click();
  await expect(page.locator('#editor-field-title')).toHaveValue('Pending library tag');
  expect(await page.evaluate(() => window.tagrex.querySession)).toEqual(before);
});

test('stereo waveform uses independent channel data and keeps one shared cut and playhead', async ({ page }) => {
  await page.evaluate(() => { window.studioFixture.stereo = true; });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const playhead = studio.getByRole('slider', { name: 'Waveform playhead' });
  await playhead.press('ArrowRight');
  await playhead.press('m');
  const toggle = studio.getByRole('button', { name: 'Show left and right channels' });
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-pressed', 'true');
  await expect(studio.getByText('Left', { exact: true })).toBeVisible();
  await expect(studio.getByText('Right', { exact: true })).toBeVisible();
  await expect(studio.locator('.track-header span:first-child')).toHaveText(['01', '02']);
  await expect(studio.locator('.playhead')).toHaveCount(1);
  await expect(studio.locator('.marker')).toHaveCount(2);
  const strongestRows = (fraction = 0.37) => studio.locator('.detail canvas').evaluate((canvas, fraction) => {
    const alpha = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
    const centreX = Math.round(canvas.width * fraction);
    return [0, 1].map(channel => {
      let audible = 0;
      for (let y = Math.round(channel * canvas.height / 2); y < (channel + 1) * canvas.height / 2; y++) {
        if (alpha[(y * canvas.width + centreX) * 4 + 3] > 120) audible++;
      }
      return audible;
    });
  }, fraction);
  await expect.poll(async () => (await strongestRows())[0]).toBeGreaterThan(10);
  expect((await strongestRows())[1]).toBeLessThanOrEqual(3);
  // With matching extrema, the real energy layer gets wider only where
  // the sustained signal is stronger.
  expect((await strongestRows(0.7))[0]).toBeGreaterThan((await strongestRows(0.3))[0] * 2);
  await waveformOption(page, studio, 'Zoom in');
  await expect.poll(async () => (await calls(page, 'peaks')).at(-1)?.args).toMatchObject({ stereo: true, energy: true });
  await expect.poll(async () => (await strongestRows())[0]).toBeGreaterThan(10);
  expect((await strongestRows())[1]).toBeLessThanOrEqual(3);
});

test('live treatment uses the same loop before analysis finishes and reviews the chosen settings', async ({ page }) => {
  await page.evaluate(() => { Object.assign(window.studioFixture, { stereo: true, originalFormat: 'mp3', holdTreatment: true }); });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const dynamics = studio.getByRole('button', { name: 'Dynamics', exact: true });
  const repair = studio.getByRole('button', { name: 'Repair', exact: true });
  const request = payload => page.evaluate(payload => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    sourceId: 'recording', ...payload,
  }), payload);
  await dynamics.click();
  await expect.poll(async () => (await calls(page, 'tool_window')).findLast(({ args }) => args.action === 'toggle')?.args).toEqual({ kind: 'dynamics', action: 'toggle' });
  await request({ kind: 'dynamics', action: 'loop' });
  await expect.poll(async () => (await calls(page, 'transport')).some(({ args }) => args.action === 'audition')).toBe(true);
  const initial = (await calls(page, 'transport')).find(({ args }) => args.action === 'audition');
  expect(initial.args.endFrame - initial.args.frame).toBe(8 * 48000);
  await request({ kind: 'dynamics', action: 'edit', revision: '1', patch: { normalize: true } });
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args).toMatchObject({ action: 'retune', sequence: initial.args.sequence, treatment: { normalize: true } });
  await repair.click();
  await request({ kind: 'repair', action: 'edit', revision: '2', patch: { mono: 'right', hum: 'hz50', normalize: false } });
  const recipe = { normalize: true, mono: 'right', rumble: false, hum: 'hz50' };
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args.treatment).toMatchObject(recipe);
  await expect(dynamics).toHaveAttribute('data-active', 'true');
  await expect(repair).toHaveAttribute('data-active', 'true');
  await repair.click();
  await expect(repair).toHaveAttribute('data-active', 'true');
  await request({ kind: 'dynamics', action: 'compare', original: true });
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args).toMatchObject({ action: 'retune', sequence: initial.args.sequence, treatment: { normalize: false, mono: 'off', hum: 'off' } });
  await request({ kind: 'dynamics', action: 'compare', original: false });
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args).toMatchObject({ action: 'retune', sequence: initial.args.sequence, treatment: recipe });
  expect((await calls(page, 'transport')).filter(({ args }) => args.action === 'play' || args.action === 'audition')).toHaveLength(1);
  await page.evaluate(() => {
    window.studioFixture.holdTreatment = false;
    window.studioFixture.treatmentWaiters?.forEach(resolve => resolve());
  });
  await reviewAndSave(studio);
  await expect.poll(async () => (await calls(page, 'preview')).at(-1)?.args.request).toMatchObject({
    splitMethod: 'exact', treatment: recipe, format: 'mp3',
  });
  await expect(studio.getByText('Exact cuts · Audio treated')).toBeVisible();
});

test('effect gestures undo as one change and stale tool windows cannot change a new source', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const eq = studio.getByRole('button', { name: 'EQ', exact: true });
  await eq.click();
  await expect.poll(() => page.evaluate(() => window.studioFixture.toolSnapshots?.['audio-tool-eq']?.sourceId)).toBe('recording');
  await page.evaluate(async () => {
    const edit = payload => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
      kind: 'eq', action: 'edit', gesture: 'drag', ...payload,
    });
    await edit({ sourceId: 'old-recording', revision: '1', patch: { rumble: true } });
  });
  await expect(eq).toHaveAttribute('data-active', 'false');
  await page.evaluate(async () => {
    for (const bassDb of [1, 2, 3]) {
      await window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
        kind: 'eq', action: 'edit', sourceId: 'recording', gesture: 'drag', revision: String(bassDb), patch: { bassDb },
      });
    }
  });
  await expect(eq).toHaveAttribute('data-active', 'true');
  await studio.getByRole('button', { name: 'Undo draft change' }).click();
  await expect(eq).toHaveAttribute('data-active', 'false');
  await studio.getByRole('button', { name: 'Redo draft change' }).click();
  await expect(eq).toHaveAttribute('data-active', 'true');
});

test('an open audio tool repaints when the main palette, accent and interface font change', async ({ page, context }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'EQ', exact: true }).click();
  const target = 'audio-tool-eq';
  await expect.poll(() => page.evaluate(target => window.studioFixture.toolSnapshots?.[target]?.sourceId, target)).toBe('recording');

  const tool = await context.newPage();
  await tool.route('http://tagrex.test/**', serveFixture);
  await tool.addInitScript(() => {
    const handlers = new Map();
    window.__TAURI__ = {
      event: {
        async listen(name, callback) { handlers.set(name, callback); return () => handlers.delete(name); },
        async emitTo() {},
      },
    };
    window.receiveSnapshot = payload => handlers.get('tagnetic:audio-tools-state')?.({ payload });
  });
  await tool.goto('http://tagrex.test/app/ui/audio-tools.html?tool=eq');
  await expect(tool.getByRole('button', { name: 'Play', exact: true })).toBeDisabled();
  const publish = async () => {
    const snapshot = await page.evaluate(target => window.studioFixture.toolSnapshots[target], target);
    await tool.evaluate(state => window.receiveSnapshot(state), snapshot);
  };
  await expect(async () => {
    await publish();
    await expect(tool.getByRole('button', { name: 'Play', exact: true })).toBeEnabled({ timeout: 350 });
  }).toPass();
  const before = await tool.locator('canvas').evaluate(canvas => canvas.toDataURL());
  await page.evaluate(() => {
    Object.assign(document.documentElement.dataset, { theme: 'light', palette: 'plum', uiFont: 'mono' });
    document.documentElement.style.setProperty('--accent', '#864c28');
    document.dispatchEvent(new CustomEvent('tagrex:appearance'));
  });
  await expect.poll(() => page.evaluate(target => window.studioFixture.toolSnapshots[target].theme.palette, target)).toBe('plum');
  await publish();

  const appearance = page => page.evaluate(() => {
    const root = document.documentElement;
    const style = getComputedStyle(root);
    return [root.dataset.theme, root.dataset.palette, root.dataset.uiFont, ...['--bg', '--panel', '--accent', '--text'].map(key => style.getPropertyValue(key).trim())];
  });
  expect(await appearance(tool)).toEqual(await appearance(page));
  await expect.poll(() => tool.locator('canvas').evaluate(canvas => canvas.toDataURL())).not.toBe(before);
});

test('saving a draft waits for a hidden tool to send its pending edit', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const eq = studio.getByRole('button', { name: 'EQ', exact: true });
  await eq.click();
  await page.evaluate(() => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', { kind: 'eq', action: 'sync' }));
  await eq.click();
  const save = studio.getByRole('button', { name: 'Save draft', exact: true });
  await save.click();
  await expect(save).toBeDisabled();
  await expect.poll(() => page.evaluate(() => window.studioFixture.toolFence)).toMatch(/^\d+$/);
  await page.evaluate(async () => {
    const send = args => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', { kind: 'eq', sourceId: 'recording', ...args });
    await send({ action: 'edit', revision: '1', patch: { rumble: true } });
    await send({ action: 'flushed', fence: window.studioFixture.toolFence });
  });
  await expect(save).toBeEnabled();
  await studio.getByRole('button', { name: 'Undo draft change' }).click();
  await expect(eq).toHaveAttribute('data-active', 'false');
  await studio.getByRole('button', { name: 'Reopen draft' }).click();
  await expect(eq).toHaveAttribute('data-active', 'true');
});

test('treatment recipes restore reusable settings and preserve the current repair areas', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const waveformOptions = studio.getByRole('button', { name: 'Waveform options' });
  const eq = studio.getByRole('button', { name: 'EQ', exact: true });
  const repair = studio.getByRole('button', { name: 'Repair', exact: true });
  await eq.click();
  const edit = (kind, patch) => page.evaluate(({ kind, patch }) => window.__TAURI__.event.emitTo('main',
    'tagnetic:audio-tools-command', { kind, patch, action: 'edit', sourceId: 'recording' }), { kind, patch });
  const area = { startFrame: 48000, endFrame: 96000, lowHz: 500, highHz: 1000, amountDb: 12 };
  await edit('eq', { rumble: true });
  await edit('repair', { spectralRepairs: [area] });
  await expect(eq).toHaveAttribute('data-active', 'true');
  await waveformOptions.click();
  await page.getByRole('menuitem', { name: 'Treatment recipes…' }).click();
  const recipes = page.getByRole('dialog', { name: 'Treatment recipes' });
  await recipes.getByRole('textbox', { name: 'Recipe name' }).fill('Tape cleanup');
  await recipes.getByRole('button', { name: 'Save current settings' }).click();
  await expect(recipes.getByRole('button', { name: 'Tape cleanup', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(recipes).toBeHidden();
  await expect(waveformOptions).toBeFocused();
  await edit('eq', { rumble: false });
  await edit('repair', { spectralRepairs: [{ ...area, startFrame: 72000 }] });
  await repair.click();
  await expect(eq).toHaveAttribute('data-active', 'false');
  await waveformOptions.click();
  await page.getByRole('menuitem', { name: 'Treatment recipes…' }).click();
  await recipes.getByRole('button', { name: 'Tape cleanup', exact: true }).click();
  await expect(eq).toHaveAttribute('data-active', 'true');
  await expect.poll(() => page.evaluate(() => window.studioFixture.toolSnapshots?.['audio-tool-repair']?.settings.spectralRepairs?.[0]?.startFrame)).toBe(72000);
  await expect(studio).toBeVisible();
});

test('EQ still receives peak levels when its spectrum is disabled', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.treatmentProbe = ({ spectrum }) => ({
      frequencies: spectrum ? [120, 3000] : [], inputPeak: -14, outputPeak: -5,
    });
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  await page.getByRole('dialog', { name: 'Split recording' }).getByRole('button', { name: 'EQ', exact: true }).click();
  await expect.poll(async () => (await calls(page, 'probe')).at(-1)?.args.spectrum).toBe(true);
  await page.evaluate(() => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    kind: 'eq', action: 'analyzer', sourceId: 'recording', enabled: false,
  }));
  await expect.poll(async () => (await calls(page, 'probe')).at(-1)?.args.spectrum).toBe(false);
  await expect.poll(() => page.evaluate(() => window.studioFixture.toolProbes?.['audio-tool-eq']?.probe)).toMatchObject({
    frequencies: [], inputPeak: -14, outputPeak: -5,
  });
});

test('the live analyzer keeps receiving audible spectra during EQ edits', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.treatmentProbe = ({ playback }) => {
      if (!playback) return {};
      return new Promise(resolve => { window.studioFixture.resolvePlaybackProbe ??= resolve; });
    };
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'EQ', exact: true }).click();
  await studio.getByRole('button', { name: 'Play audio', exact: true }).click();
  await page.waitForFunction(() => typeof window.studioFixture.resolvePlaybackProbe === 'function');
  await page.evaluate(async () => {
    await window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
      kind: 'eq', action: 'edit', sourceId: 'recording', patch: { presenceDb: -4 },
    });
    window.studioFixture.resolvePlaybackProbe({
      fromPlayback: true, frequencies: [120, 3000], original: [-30, -22], treated: [-32, -27],
      outputPeak: -11, dynamicEqMix: [0.6], dynamicEqDetectors: [-24],
    });
  });
  const shown = () => page.evaluate(() => window.studioFixture.toolProbes?.['audio-tool-eq']?.probe);
  await expect.poll(shown).toMatchObject({ outputPeak: -11, original: [-30, -22], treated: [-32, -27] });
  expect((await shown()).dynamicEqMix).toBeUndefined();
});

test('Dynamics keeps receiving compact audible readings during background level matching', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.holdComparison = true;
    window.studioFixture.treatmentProbe = ({ frame, playback, spectrum }) => ({
      fromPlayback: playback, playbackFrame: frame, frequencies: spectrum ? [100, 500] : [],
      original: spectrum ? [-32, -29] : [], treated: spectrum ? [-38, -34] : [],
      input: -20, output: -26, reduction: [-6], dynamicEqMix: [0.4],
    });
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'Dynamics', exact: true }).click();
  const request = (action, patch) => page.evaluate(({ action, patch }) => window.__TAURI__.event.emitTo('main',
    'tagnetic:audio-tools-command', { kind: 'dynamics', action, sourceId: 'recording', patch }), { action, patch });
  await request('edit', { compressorDb: -30 });
  await request('play');
  await expect.poll(async () => (await calls(page, 'probe')).at(-1)?.args).toMatchObject({
    dynamicsOnly: true, playback: true, spectrum: false, treatment: { gateDb: 0, compressorDb: -30, compressorEnabled: null },
  });
  await studio.getByRole('button', { name: 'EQ', exact: true }).click();
  await expect.poll(async () => (await calls(page, 'probe')).at(-1)?.args).toMatchObject({ playback: true, spectrum: true });
  expect((await calls(page, 'probe')).at(-1)?.args.dynamicsOnly).toBe(false);
  await request('level-match');
  await page.waitForFunction(() => typeof window.studioFixture.releaseComparison === 'function');
  const currentProbe = label => page.evaluate(name => window.studioFixture.toolProbes?.['audio-tool-' + name]?.probe, label);
  const first = (await currentProbe('dynamics'))?.playbackFrame ?? 0;
  try {
    await expect.poll(async () => (await currentProbe('dynamics'))?.playbackFrame ?? 0).toBeGreaterThan(first);
    await expect.poll(() => currentProbe('dynamics')).toMatchObject({ frequencies: [], original: [], treated: [], reduction: [-6] });
    await expect.poll(() => currentProbe('eq')).toMatchObject({ frequencies: [100, 500], treated: [-38, -34] });
    expect((await currentProbe('dynamics')).dynamicEqMix).toBeUndefined();
  } finally {
    await page.evaluate(() => window.studioFixture.releaseComparison());
  }
});

test('EQ threshold learning follows the active loop and is undoable', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'EQ', exact: true }).click();
  const request = payload => page.evaluate(payload => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    kind: 'eq', sourceId: 'recording', ...payload,
  }), payload);
  const settings = () => page.evaluate(() => window.studioFixture.toolSnapshots?.['audio-tool-eq']?.settings);
  await request({ action: 'edit', revision: 'a', patch: { eqBands: [{ id: 1, kind: 'bell', hz: 900, gainDb: 0, q: 130,
    dynamic: { thresholdDb: -24, amountDb: 4, ratio: 3 } }] } });
  await request({ action: 'loop', range: { start: 48000, end: 120000 } });
  await request({ action: 'learn-threshold', index: 0 });
  await expect.poll(async () => (await calls(page, 'eq_learn_threshold')).at(-1)?.args).toMatchObject({
    bandIndex: 0, range: { start: 48000, end: 120000 },
  });
  await expect.poll(settings).toMatchObject({ eqBands: [{ dynamic: { thresholdDb: -32.5, amountDb: 4, ratio: 3 } }] });
  await request({ action: 'undo', revision: 'b' });
  await expect.poll(settings).toMatchObject({ eqBands: [{ dynamic: { thresholdDb: -24 } }] });
});

test('A/B EQ curves share a measured level in preview and retain the selected EQ for export', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.treatmentProbe = ({ treatment }) => ({ input: -30, output: -30 + treatment.presenceDb });
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'EQ', exact: true }).click();
  const send = request => page.evaluate(request => window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
    kind: 'eq', sourceId: 'recording', ...request,
  }), request);
  const lastTransport = async () => (await calls(page, 'transport')).at(-1)?.args;
  const setComparison = (current, alternate) => send({
    action: 'edit', patch: { presenceDb: current, presenceHz: 1000 },
    compareEq: { presenceDb: alternate, presenceHz: 1000 },
  });
  await send({ action: 'play' });
  await setComparison(4, -6);
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', previewGainDb: -10, treatment: { presenceDb: 4 } });
  await setComparison(-6, 4);
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', treatment: { presenceDb: -6 } });
  expect(await lastTransport()).not.toHaveProperty('previewGainDb');
  await reviewAndSave(studio);
  const review = (await calls(page, 'preview')).at(-1)?.args.request;
  expect(review.treatment).toMatchObject({ presenceDb: -6 });
  expect(review).not.toHaveProperty('previewGainDb');
});

test('Space restarts a finished recording from the first cut and resumes from an ordinary pause', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.statusProbe = ({ sequence }) => window.studioFixture.finishPlayback
      ? { sequence, frame: 479999, playing: false }
      : { sequence, frame: 72000, playing: true };
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const wave = studio.getByRole('slider', { name: 'Waveform playhead' });
  const firstCut = studio.getByRole('button', { name: /^Start of Track 1 at/ });
  const transport = async () => (await calls(page, 'transport')).at(-1)?.args;
  // Shift-Right moves the first cut by 10 ms without moving the playhead.
  await firstCut.press('Shift+ArrowRight');
  await wave.press('Space');
  await expect.poll(transport).toMatchObject({ action: 'play' });
  await expect.poll(async () => Number(await wave.getAttribute('aria-valuenow'))).toBeGreaterThanOrEqual(72000);
  await wave.press('Space');
  await expect.poll(transport).toMatchObject({ action: 'pause' });
  const paused = (await transport()).frame;
  await page.evaluate(() => { window.studioFixture.finishPlayback = true; });
  await wave.press('Space');
  await expect.poll(transport).toMatchObject({ action: 'play', frame: paused });
  await expect(wave).toHaveAttribute('aria-valuenow', '479999');
  await expect(studio.getByRole('button', { name: 'Play audio' })).toBeVisible();
  await page.evaluate(() => { window.studioFixture.finishPlayback = false; });
  await wave.press('Space');
  await expect.poll(transport).toMatchObject({ action: 'play', frame: 480 });
});

test('level matching and channel audition stay in preview while EQ treatment is retained for export', async ({ page }) => {
  await page.evaluate(() => {
    window.studioFixture.stereo = true;
    window.studioFixture.treatmentProbe = ({ treatment }) => treatment.gainDb === 8
      ? { input: -30, output: -22 } : { input: -92, output: -92 };
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'Dynamics', exact: true }).click();
  const request = (action, data = {}, kind = 'dynamics') => page.evaluate(payload =>
    window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', { sourceId: 'recording', ...payload }), { action, kind, ...data });
  const lastTransport = async () => (await calls(page, 'transport')).at(-1)?.args;
  await request('edit', { patch: { gainDb: 8 } });
  await request('play');
  await request('level-match');
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', previewGainDb: -8, treatment: { gainDb: 8 } });
  await request('edit', { patch: { gainDb: 4 } });
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', treatment: { gainDb: 4 } });
  expect(await lastTransport()).not.toHaveProperty('previewGainDb');
  await request('audition-band', { range: { start: 48000, end: 96000 }, band: { lowHz: 500, highHz: 1000, channel: 'right' } }, 'repair');
  await expect.poll(lastTransport).toMatchObject({ action: 'audition', monitor: { kind: 'band', lowHz: 500, highHz: 1000, channel: 'right' }, treatment: { mono: 'off', gainDb: 0 } });
  await request('stop-audition', {}, 'repair');
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', treatment: { mono: 'off', gainDb: 4 } });
  expect(await lastTransport()).not.toHaveProperty('monitor');
  const { sequence } = await lastTransport();
  await request('solo-band', { band: { lowHz: 500, highHz: 1000, channel: 'mid' } }, 'eq');
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', sequence, monitor: { lowHz: 500, highHz: 1000, channel: 'mid' } });
  await request('retune-solo-band', { band: { lowHz: 750, highHz: 1500, channel: 'side' } }, 'eq');
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', sequence, monitor: { lowHz: 750, highHz: 1500, channel: 'side' } });
  await request('stop-audition', {}, 'eq');
  await request('retune-solo-band', { band: { lowHz: 600, highHz: 1200 } }, 'eq');
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', sequence, treatment: { gainDb: 4 } });
  expect(await lastTransport()).not.toHaveProperty('monitor');
  const eqPatch = { eqStrength: 65, eqBands: [{ id: 1, kind: 'bell', hz: 1000, gainDb: -3, q: 100, channel: 'side',
    dynamic: { amountDb: 6, thresholdDb: -30, ratio: 3, spectral: true } }] };
  await request('edit', { patch: eqPatch }, 'eq');
  await expect.poll(lastTransport).toMatchObject({ action: 'retune', sequence, treatment: eqPatch });
  await reviewAndSave(studio);
  await expect.poll(async () => (await calls(page, 'preview')).at(-1)?.args.request.treatment).toMatchObject({ gainDb: 4, mono: 'off', ...eqPatch });
});

test('reference EQ auditions without changing edits, then keeps the fit as one undo step', async ({ page }) => {
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  const eq = studio.getByRole('button', { name: 'EQ', exact: true });
  await eq.click();
  const request = (action, extra = {}) => page.evaluate(payload =>
    window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', { kind: 'eq', sourceId: 'recording', ...payload }),
    { action, ...extra });
  const snapshot = () => page.evaluate(() => window.studioFixture.toolSnapshots?.['audio-tool-eq']);
  await request('edit', { revision: '1', patch: { rumble: true } });
  await expect.poll(async () => (await snapshot()).settings.rumble).toBe(true);
  await request('reference-start');
  await expect.poll(async () => (await snapshot()).reference?.status).toBe('ready');
  await request('reference-preview');
  await expect.poll(async () => (await calls(page, 'transport')).at(-1)?.args.treatment.eqBands?.[0]?.hz).toBe(2500);
  const { settings, reference } = await snapshot();
  const fit = settings.eqBands[0];
  const trial = reference.generation;
  await request('edit', { revision: 'trial-1', trial, patch: { eqBands: [{ ...fit, gainDb: -5 }] } });
  await expect.poll(async () => (await snapshot()).settings.eqBands?.[0]?.gainDb).toBe(-5);
  await request('undo', { revision: 'trial-2', trial });
  await expect.poll(async () => (await snapshot()).settings.eqBands?.[0]?.gainDb).toBe(-4);
  await request('redo', { revision: 'trial-3', trial });
  await expect.poll(async () => (await snapshot()).settings.eqBands?.[0]?.gainDb).toBe(-5);
  await request('reference-cancel');
  await request('edit', { revision: 'late-trial', trial, patch: { eqBands: [{ ...fit, gainDb: 6 }] } });
  await expect.poll(async () => (await snapshot()).settings.rumble).toBe(true);
  await expect.poll(async () => (await snapshot()).settings.eqBands).toBeNull();
  await request('reference-start');
  await expect.poll(async () => (await snapshot()).reference?.status).toBe('ready');
  await request('reference-keep');
  await expect.poll(async () => (await snapshot()).settings.eqBands?.[0]?.gainDb).toBe(-4);
  await expect.poll(async () => (await snapshot()).undoLabel).toBe('Undo EQ reference match');
  await request('undo', { revision: '2' });
  await expect.poll(async () => (await snapshot()).settings.rumble).toBe(true);
});

test('reference EQ switches between fitted detail levels without analysing a second time', async ({ page }) => {
  await page.evaluate(() => {
    const band = (id, hz, gainDb, q) => ({ id, kind: 'bell', hz, gainDb, q });
    window.studioFixture.eqMatchResult = {
      broad: [band(1, 1250, -3, 80)],
      balanced: [band(1, 2500, -4, 140)],
      detailed: [band(1, 1250, -3, 225), band(2, 3535, 3, 225)],
      curve: [{ hz: 1250, db: -3 }, { hz: 2500, db: 4 }],
    };
  });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'EQ', exact: true }).click();
  const request = (action, extra = {}) => page.evaluate(payload =>
    window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', { sourceId: 'recording', ...payload }),
    { kind: 'eq', action, ...extra });
  const snapshot = () => page.evaluate(() => window.studioFixture.toolSnapshots?.['audio-tool-eq']);
  await request('reference-start');
  await expect.poll(async () => (await snapshot()).reference).toMatchObject({ status: 'ready', detail: 'balanced', count: 1, curve: [{ hz: 1250, db: -3 }, { hz: 2500, db: 4 }] });
  const generation = (await snapshot()).reference.generation;
  await request('reference-detail', { detail: 'broad', generation });
  await expect.poll(async () => (await snapshot()).reference.detail).toBe('broad');
  expect((await snapshot()).settings.eqBands).toBeNull();
  await request('reference-preview');
  await expect.poll(async () => (await snapshot()).settings.eqBands?.[0]).toMatchObject({ hz: 1250, q: 80 });
  await request('reference-detail', { detail: 'detailed', generation });
  await expect.poll(async () => (await snapshot()).settings.eqBands).toHaveLength(2);
  await request('undo', { revision: 'detail-undo', trial: generation });
  await expect.poll(async () => (await snapshot()).reference.detail).toBe('broad');
  await request('redo', { revision: 'detail-redo', trial: generation });
  await expect.poll(async () => (await snapshot()).reference.detail).toBe('detailed');
  await request('reference-detail', { detail: 'broad', generation: generation - 1 });
  expect((await snapshot()).reference.detail).toBe('detailed');
  expect(await calls(page, 'eq_match')).toHaveLength(1);
  await request('reference-keep');
  await expect.poll(async () => (await snapshot()).undoLabel).toBe('Undo EQ reference match');
  expect((await snapshot()).settings.eqBands).toHaveLength(2);
  await request('undo', { revision: 'keep-undo' });
  await expect.poll(async () => (await snapshot()).settings.eqBands).toBeNull();
});

test('requests the full spectrogram once and reuses it through transport seeks', async ({ page }) => {
  await page.evaluate(() => { window.studioFixture.sampleRate = 16_000; });
  await page.getByRole('button', { name: 'Split recording', exact: true }).click();
  const studio = page.getByRole('dialog', { name: 'Split recording' });
  await studio.getByRole('button', { name: 'Repair', exact: true }).click();

  const probes = async () => (await calls(page, 'probe')).filter(({ args }) => args.spectrogram);
  const wholeRecording = { start: 0, end: 480_000 };
  await expect.poll(async () => (await probes())[0]?.args).toMatchObject({
    viewport: wholeRecording, spectrogram: true, spectrogramTreated: true, spectrogramDifference: false,
  });
  const viewport = (range, options) => page.evaluate(({ range, options }) =>
    window.__TAURI__.event.emitTo('main', 'tagnetic:audio-tools-command', {
      sourceId: 'recording', kind: 'repair', action: 'viewport', range, options,
    }), { range, options });
  await viewport(wholeRecording, { overview: true, treated: true, difference: true });
  await expect.poll(async () => (await probes()).at(-1)?.args).toMatchObject({
    viewport: wholeRecording, spectrogram: true, spectrogramTreated: true, spectrogramDifference: true,
  });
  const count = (await probes()).length;
  await studio.getByRole('slider', { name: 'Waveform playhead' }).press('End');
  // Give the 125 ms tool timer multiple opportunities to run after the seek.
  await page.waitForTimeout(340);
  expect(await probes()).toHaveLength(count);

  const local = { start: 28_000, end: 72_000 };
  await viewport(local, { channel: 'combined', treated: true, difference: true });
  await expect.poll(async () => (await probes()).at(-1)?.args).toMatchObject({
    viewport: local, spectrogram: true, spectrogramTreated: true, spectrogramDifference: true,
  });
  const focus = { lowHz: 250, highHz: 700 };
  await viewport(local, { channel: 'combined', treated: true, difference: true, focus });
  await expect.poll(async () => (await probes()).at(-1)?.args).toMatchObject({ viewport: local, spectrogramFocus: focus });
});

test('the main close prompt defaults to keeping the app open and confirms explicitly', async ({ page }) => {
  await page.addInitScript(() => {
    window.__TAURI__ = { event: { async listen(name, handler) {
      if (name === 'tagnetic:quit-requested') window.requestNativeQuit = handler;
      return () => {};
    } } };
  });
  await page.reload();
  await expect.poll(() => page.evaluate(() => typeof window.requestNativeQuit)).toBe('function');
  await page.evaluate(() => {
    window.quitCommands = [];
    window.__TAURI__.core = { async invoke(command) {
      if (command === 'confirm_app_quit') window.quitCommands.push(command);
    } };
    window.requestNativeQuit();
    window.requestNativeQuit();
  });
  const prompt = page.getByRole('alertdialog', { name: 'Close TAGnetic?' });
  const stay = prompt.getByRole('button', { name: 'Keep open' });
  await expect(stay).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(prompt).toHaveCount(0);
  expect(await page.evaluate(() => window.quitCommands)).toEqual([]);
  await page.evaluate(() => window.requestNativeQuit());
  await expect(stay).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(prompt).toHaveCount(0);
  await page.evaluate(() => window.requestNativeQuit());
  await prompt.getByRole('button', { name: 'Close TAGnetic' }).click();
  await expect.poll(() => page.evaluate(() => window.quitCommands)).toEqual(['confirm_app_quit']);
});
