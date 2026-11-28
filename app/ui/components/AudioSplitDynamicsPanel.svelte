<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { prefersReducedMotion } from 'svelte/motion';
  import { devicePixelRatio } from 'svelte/reactivity/window';
  import EqDial from './AudioSplitEqDial.svelte';
  import { createDynamicsHistoryClock, dynamicsHistoryOverscan, dynamicsHistorySeconds, type DynamicsHistoryPoint } from '../js/audio-dynamics';
  import { noTreatment, treatmentNumbers, type AudioTreatment } from '../js/audio-treatment';
  import { describeDynamicsMeters, drawTreatmentPlot, moveDynamicsHistory, type TreatmentProbe } from '../js/audio-treatment-plot';
  import type { ToolSnapshot } from '../js/audio-tools-window';

  let { snapshot, probe, enabled, onedit }: {
    snapshot: ToolSnapshot | null;
    probe: TreatmentProbe | null;
    enabled: boolean;
    onedit: (patch: Partial<AudioTreatment>, gesture?: string) => void;
  } = $props();

  type Field = 'compressorDb' | 'compressorRatio' | 'compressorInputDb' | 'compressorAttackMs'
    | 'compressorReleaseMs' | 'compressorKneeDb' | 'compressorMix' | 'compressorMakeupDb'
    | 'compressorRangeDb' | 'compressorSidechainHz';

  const id = $props.id();
  const historyClock = createDynamicsHistoryClock();
  const history: DynamicsHistoryPoint[] = [];
  let historySource: string | undefined;
  let historyFrame = 0;
  let historySurface = $state<HTMLCanvasElement>();
  let paintHistory: ((time: number) => boolean) | undefined;
  let historyInputTransition: { start: number; offset: number } | undefined;
  let lastReading: { frame: number; sequence?: number; signal: string; detector: boolean } | undefined;
  let dialStart: { sourceId?: string; value: number; field: Field; patch: Partial<AudioTreatment> } | undefined;
  let heldPeaks = $state.raw<{ output?: number; stereo?: [number, number] }>({});
  let width = $state(0);
  let height = $state(0);
  let meterSource: string | undefined;

  const settings = $derived(snapshot?.settings ?? noTreatment);
  const threshold = $derived(settings.compressorEnabled === null
    ? settings.compressorDb || treatmentNumbers.compressorDb.initial : settings.compressorDb);
  const clockRunning = $derived(!!(snapshot?.clockRunning ?? snapshot?.playing));
  const measured = $derived.by(() => {
    if (!probe) return null;
    if (snapshot?.playing || snapshot?.monitor || snapshot?.original) {
      if (!probe.fromPlayback || probe.playbackSequence !== snapshot.transportSequence
        || probe.playbackMonitor !== snapshot.monitor || probe.playbackOriginal !== snapshot.original) return null;
    }
    return probe;
  });
  const ratio = $derived(settings.compressorRatio || treatmentNumbers.compressorRatio.initial);
  const detectorHistory = $derived(enabled && settings.compressorMix !== 0
    && (ratio !== 1 || settings.compressorMakeupDb !== 0)
    && (!snapshot?.monitor || snapshot.monitor === 'difference-compressor'));
  const outputStereo = $derived(Boolean(snapshot?.stereo && (snapshot.original || settings.mono === 'off')));

  $effect(() => {
    const source = snapshot?.sourceId;
    const output = measured?.outputPeak;
    const stereo = measured?.outputChannelPeaks;
    untrack(() => {
      if (source !== meterSource) {
        meterSource = source;
        heldPeaks = {};
      }
      if (!source) return;
      const peak = output === undefined ? heldPeaks.output : Math.max(heldPeaks.output ?? -96, output);
      const channels: [number, number] | undefined = stereo
        ? [Math.max(heldPeaks.stereo?.[0] ?? -96, stereo[0]), Math.max(heldPeaks.stereo?.[1] ?? -96, stereo[1])]
        : heldPeaks.stereo;
      if (peak !== heldPeaks.output || channels?.[0] !== heldPeaks.stereo?.[0] || channels?.[1] !== heldPeaks.stereo?.[1]) {
        heldPeaks = { output: peak, stereo: channels };
      }
    });
  });

  function collectHistory(reading: TreatmentProbe | null, source: string | undefined, running: boolean, sequence: number | undefined, sampleRate: number, listen: string, useDetector: boolean) {
    if (source !== historySource) {
      historySource = source;
      lastReading = undefined;
      history.length = 0;
      historyClock.reset();
      historyInputTransition = undefined;
    }
    if (!running || !reading || !reading.fromPlayback || reading.playbackFrame === undefined) return;
    const frame = reading.playbackFrame;
    const previous = lastReading;
    const detector = useDetector ? reading.detector : undefined;
    if (previous?.frame === frame && previous.sequence === sequence && previous.signal === listen) return;
    const elapsed = previous ? (frame - previous.frame) / sampleRate : 0;
    const changedSignal = !previous || previous.sequence !== sequence || previous.signal !== listen;
    const loop = snapshot?.loop ? snapshot.loopRange : undefined;
    const wrapped = loop && previous && frame < previous.frame && previous.frame >= loop.start && previous.frame < loop.end
      && frame >= loop.start && frame < loop.end && previous.frame - frame > (loop.end - loop.start) / 2;
    if (!changedSignal && elapsed <= 0 && !wrapped) return;
    const interval = wrapped ? (loop.end - previous.frame + frame - loop.start) / sampleRate : elapsed;
    const discontinuity = changedSignal || interval >= dynamicsHistorySeconds;
    const lastPoint = history.at(-1);
    const time = (lastPoint?.time ?? 0) + (discontinuity ? 1 / 30 : interval);
    let input = detector ?? reading.inputPeak ?? reading.input;
    if (discontinuity) historyInputTransition = undefined;
    else if (lastPoint && previous?.detector !== (detector !== undefined)) {
      historyInputTransition = { start: time, offset: lastPoint.input - input };
    }
    if (historyInputTransition) {
      const progress = Math.min(1, (time - historyInputTransition.start) / 0.1);
      input += historyInputTransition.offset * (1 - progress);
      if (progress === 1) historyInputTransition = undefined;
    }
    history.push({ time, input, reduction: reading.reduction.at(-1) ?? 0, discontinuity });
    lastReading = { frame, sequence, signal: listen, detector: detector !== undefined };
    const oldest = time - dynamicsHistorySeconds - dynamicsHistoryOverscan;
    while (history[1] && history[1].time <= oldest) history.shift();
  }

  function drawHistoryFrame(now: number) {
    historyFrame = paintHistory?.(now) ? requestAnimationFrame(drawHistoryFrame) : 0;
  }

  function paint(canvas: HTMLCanvasElement) {
    void devicePixelRatio.current;
    const chart = { width, height, settings, sampleRate: snapshot?.sampleRate || 44100 };
    const reading = measured;
    collectHistory(reading, snapshot?.sourceId, clockRunning, snapshot?.transportSequence, chart.sampleRate,
      snapshot?.monitor ?? (snapshot?.original ? 'original' : 'treated'), detectorHistory);
    const options = { mode: 'compressor' as const, appearance: snapshot?.theme, history,
      historyThreshold: snapshot ? threshold : undefined, historySurface, outputStereo,
      outputPeakHold: heldPeaks.output, channelPeakHold: heldPeaks.stereo };
    const animate = clockRunning && !prefersReducedMotion.current;
    // Keep the same frame scheduler and history while power and controls change.
    let redraw = true;
    paintHistory = now => {
      const { end, rolling } = historyClock.advance(history.at(-1)?.time ?? 0, now, animate);
      if (redraw || !options.historySurface) {
        drawTreatmentPlot(canvas, chart.width, chart.height, 'dynamics', chart.settings, chart.sampleRate, reading, { ...options, historyEnd: end });
        redraw = false;
      } else moveDynamicsHistory(options.historySurface, end);
      return rolling;
    };
    if (!historyFrame) historyFrame = requestAnimationFrame(drawHistoryFrame);
  }

  function stored(key: Field) {
    if (key === 'compressorDb') return threshold;
    if (key === 'compressorRatio') return ratio;
    if (key === 'compressorAttackMs' || key === 'compressorReleaseMs') return settings[key] || treatmentNumbers[key].initial;
    return settings[key];
  }

  function change(key: Field, value: number, gesture?: string) {
    if (!enabled) return;
    const amount = key === 'compressorSidechainHz' && value !== 0 ? Math.max(treatmentNumbers[key].min, value) : value;
    if (key === 'compressorDb' && amount === 0 || key === 'compressorRatio' && amount < 2) {
      onedit({ compressorDb: threshold, [key]: amount, compressorEnabled: true }, gesture);
    } else {
      onedit({ [key]: amount }, gesture);
    }
  }

  function dialGesture(field: Field, active: boolean) {
    dialStart = active
      ? { field, value: stored(field), sourceId: snapshot?.sourceId, patch: { compressorDb: settings.compressorDb, [field]: settings[field], compressorEnabled: settings.compressorEnabled } }
      : undefined;
  }

  function setDial(field: Field, value: number, gesture?: string) {
    if (!enabled) return;
    if (gesture && dialStart?.field === field) {
      if (dialStart.sourceId !== snapshot?.sourceId) return;
      if (value === dialStart.value) {
        onedit(dialStart.patch, gesture);
        return;
      }
    }
    change(field, value, gesture);
  }

  onDestroy(() => {
    if (historyFrame) cancelAnimationFrame(historyFrame);
    paintHistory = undefined;
  });
</script>

{#snippet dial(key: Field, label: string, variant: 'compressor' | 'compressor-trim', logarithmic = false)}
  {@const spec = treatmentNumbers[key]}
  {@const detector = key === 'compressorSidechainHz'}
  <EqDial {label} {variant} {logarithmic} value={stored(key)} min={detector ? 0 : spec.min}
    max={spec.max} step={spec.step ?? 1} unit={spec.unit} zeroLabel={detector ? 'Off' : undefined}
    color="var(--accent-ink)" disabled={!enabled} ondragchange={active => dialGesture(key, active)}
    onvalue={(value, gesture) => setDial(key, value, gesture)}/>
{/snippet}

<div class="compressor-plot" class:inactive={!enabled} role="group" aria-label="Compressor response and gain reduction"
  aria-describedby={id + '-meters'}>
  <div class="compressor-content">
    <div class="plot-view" bind:clientWidth={width} bind:clientHeight={height}>
      <span class="sr-only" id={id + '-meters'}>{describeDynamicsMeters(measured, 'compressor')}</span>
      <div class="history-track" aria-hidden="true"><canvas bind:this={historySurface} class="history-signal"></canvas></div>
      <canvas class="history-guide" {@attach paint} aria-hidden="true"></canvas>
      {#if clockRunning && !measured}<span class="history-status" role="status">Waiting for live playback</span>{/if}
    </div>
    <div class="compressor-dials" role="group" aria-label="Compressor controls" aria-disabled={!enabled} data-tooltip-side="top">
      <div class="dial-bank">
        {@render dial('compressorDb', 'Threshold', 'compressor')}
        {@render dial('compressorKneeDb', 'Knee', 'compressor-trim')}
      </div>
      <div class="dial-bank">
        {@render dial('compressorRatio', 'Ratio', 'compressor', true)}
        {@render dial('compressorRangeDb', 'Range', 'compressor-trim')}
      </div>
      <div class="dial-bank">
        {@render dial('compressorAttackMs', 'Attack', 'compressor', true)}
      </div>
      <div class="dial-bank">
        {@render dial('compressorReleaseMs', 'Release', 'compressor', true)}
      </div>
      <div class="dial-bank secondary">
        {@render dial('compressorMakeupDb', 'Makeup', 'compressor')}
        {@render dial('compressorInputDb', 'Input gain', 'compressor-trim')}
      </div>
      <div class="dial-bank secondary">
        {@render dial('compressorMix', 'Mix', 'compressor')}
        {@render dial('compressorSidechainHz', 'Detector', 'compressor-trim')}
      </div>
    </div>
  </div>
</div>

<style>
  .compressor-plot {
    position:relative; min-width:0; min-height:254px; overflow:hidden; overflow:clip; isolation:isolate; container-type:inline-size;
    border-radius:var(--r-inset); background:color-mix(in srgb,var(--panel) 88%,var(--border));
  }
  .plot-view { position:relative; height:100%; min-width:0; }
  .history-track { position:absolute; overflow:hidden; overflow:clip; pointer-events:none; }
  .history-signal { position:absolute; top:0; will-change:transform; }
  .history-guide { position:absolute; inset:0; width:100%; height:100%; pointer-events:none; }
  .compressor-content { position:absolute; inset:0; opacity:1; }
  .inactive .compressor-content { opacity:.38; }
  @media (prefers-reduced-motion:no-preference) {
    .compressor-content { will-change:opacity; transition:opacity 180ms ease; }
  }
  .history-status { position:absolute; top:var(--sp-1); left:var(--sp-3); color:var(--muted); font-size:var(--text-xs); pointer-events:none; }
  .compressor-dials {
    --eq-dial-width:100%; --eq-dial-size:clamp(36px, 10cqi, 62px);
    position:absolute; inset:auto 94px 31px 28px; margin-inline:auto; max-inline-size:556px;
    display:grid; grid-template-columns:repeat(6, minmax(0,1fr)); gap:2px; padding:var(--sp-1) 0;
    border-radius:var(--r-inset); pointer-events:none;
    background:linear-gradient(transparent, color-mix(in srgb, var(--panel) 62%, transparent));
  }
  .dial-bank {
    display:grid; grid-template-rows:calc(clamp(36px, 10cqi, 62px) + 40px) auto; align-content:start;
    align-items:end; gap:var(--sp-1); pointer-events:auto;
  }
  .secondary { --eq-dial-size:clamp(30px, 8cqi, 48px); }
  @container (max-width:440px) {
    .compressor-dials { --compressor-dial-label-size:10px; inset-inline-start:20px; }
  }
</style>
