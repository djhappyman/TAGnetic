<script lang="ts">
  import { tick } from 'svelte';
  import { Button } from '@ui-sdk/svelte/button';
  import { createMenuController, Menu, MenuContent, MenuItem } from '@ui-sdk/svelte/menu';
  import { timeLabel, type FrameRange, type PeakTile, type Track } from '../js/audio-split';
  import { joinWaveGain, reorderJoinPeaks, type JoinWaveSlice } from '../js/audio-join';

  let {
    start, end, total, sampleRate, tile = null, overview, stereoOverview, overviewRms, stereoOverviewRms, stereo = false, playhead, tracks, selected,
    readonly = false, playing = false, coverage = 1, onmove, onseek, oncancel, onselect, onmarker, onviewport, onwheelzoom, ongesture, onkey,
    onplaymarker, onadd, oneditmarker, onremovemarker, ontrim, onrestoremarker, visualPlayhead,
    loopRegion = null, loopEnabled = false, onloop, onmovetoplayhead, canmove, ontrack, trackTitle, join, removalMotion, rebuild,
    tabOrder, tabSelection, grabbedTabs, cachedOrder, cachedClips, onTabPointer, onTabMove, onTabEnd,
    onTrimPointer, onTrimKey, clipEnds, trimWave, restoreCue, projectClips = false, originalExtent = total,
  }: {
    start: number; end: number; total: number; sampleRate: number;
    tile?: PeakTile | null; overview: Float32Array; stereoOverview?: Float32Array; stereo?: boolean;
    overviewRms?: Float32Array; stereoOverviewRms?: Float32Array;
    playhead: number; visualPlayhead?: number; ontrack?: (track: Track, event: MouseEvent) => void; trackTitle?: (track: Track) => string | undefined;
    tracks: Track[]; selected: string; readonly?: boolean; playing?: boolean; coverage?: number;
    onmove?: (frame: number) => void; onseek?: (frame: number) => void;
    oncancel?: (frame: number) => void; onselect?: (id: string) => void; onmarker?: (id: string, frame: number) => void;
    onviewport?: (start: number, span: number) => void;
    onwheelzoom?: (delta: number, fraction: number) => void;
    ongesture?: (active: boolean) => void; onkey?: (event: KeyboardEvent) => void;
    onplaymarker?: (id: string, frame: number) => void; onadd?: (frame: number) => void;
    oneditmarker?: (id: string) => void; onremovemarker?: (id: string) => void;
    ontrim?: (frame: number) => void;
    onrestoremarker?: (id: string) => void;
    loopRegion?: FrameRange | null; loopEnabled?: boolean; onloop?: (region: FrameRange) => void;
    onmovetoplayhead?: (id: string) => void; canmove?: (id: string) => boolean;
    removalMotion?: { left: number; right: number } | null;
    rebuild?: { combined?: PeakTile; stereo?: PeakTile } | null;
    tabOrder?: Track[]; tabSelection?: readonly string[]; grabbedTabs?: readonly string[];
    cachedOrder?: readonly JoinWaveSlice[];
    projectClips?: boolean;
    originalExtent?: number;
    cachedClips?: ReadonlyMap<string, { combined: PeakTile; stereo?: PeakTile }>;
    clipEnds?: ReadonlyMap<string, number>;
    trimWave?: JoinWaveSlice;
    restoreCue?: FrameRange | null;
    onTrimPointer?: (event: PointerEvent, id: string, edge: LoopEdge) => void;
    onTrimKey?: (event: KeyboardEvent, id: string, edge: LoopEdge) => void;
    onTabPointer?: (event: PointerEvent, id: string) => void;
    onTabMove?: (event: PointerEvent) => void; onTabEnd?: (event: PointerEvent) => void;
    join?: {
      range: FrameRange | null;
      disabled: boolean;
      onrange: (range: FrameRange | null) => void;
      oncut: (range: FrameRange) => void;
      ontrim: (frame?: number) => void;
      onaudition: (id: string) => void;
    };
  } = $props();

  let surface: HTMLDivElement;
  let detail = $state<HTMLCanvasElement>();
  let mini = $state<HTMLCanvasElement>();
  type GesturePointer = { pointer: number; control: HTMLElement; left: number; width: number };
  type LoopEdge = 'start' | 'end';
  type Drag = GesturePointer & {
    prior: number; frame: number; marker?: string;
    loop?: { anchor: number; edge?: LoopEdge; edit?: boolean };
    min: number; max: number; first: number; range: number; initialFirst: number;
    downX: number; downY: number; x: number; moved: boolean;
  };
  let drag = $state<Drag | null>(null);
  let panDrag = $state.raw<(GesturePointer & { start: number; offset: number; span: number; middle: boolean }) | null>(null);
  let edgeFrame = 0;
  let edgeTime = 0;
  const menuController = createMenuController();
  let menuOpen = $state(false);
  let menuTarget = $state<{ frame: number; marker?: string } | null>(null);
  let menuReturn: HTMLElement | null = null;
  let editingFromMenu = false;
  let releasedPointer: number | null = null;
  let pendingView: { start: number; span: number } | null = null;
  let viewFrame = 0;
  let moveFrame = 0;
  let detailWidth = $state(0);
  type CanvasSize = { width: number; height: number; scale: number; color: string };
  let detailSize = $state.raw<CanvasSize>();
  let miniSize = $state.raw<CanvasSize>();

  function measure(canvas: HTMLCanvasElement): CanvasSize {
    const { width, height } = canvas.getBoundingClientRect();
    return { width, height, scale: Math.min(3, window.devicePixelRatio || 1), color: getComputedStyle(canvas).color };
  }

  function draw(canvas: HTMLCanvasElement, size: CanvasSize, grid: boolean, first: number, last: number, levels: PeakTile[], lanes = 1, rebuilding = false, gainAt?: (frame: number) => number) {
    const context = canvas.getContext('2d');
    if (!context || !size.width || !size.height) return;
    const { width, height, scale, color } = size;
    const pixelsWide = Math.round(width * scale);
    const pixelsHigh = Math.round(height * scale);
    if (canvas.width !== pixelsWide) canvas.width = pixelsWide;
    if (canvas.height !== pixelsHigh) canvas.height = pixelsHigh;
    context.clearRect(0, 0, pixelsWide, pixelsHigh);
    context.strokeStyle = color;
    context.fillStyle = color;
    context.lineWidth = scale;
    context.globalAlpha = 0.16;
    context.beginPath();
    const laneHeight = pixelsHigh / lanes;
    for (let channel = 0; channel < lanes; channel++) {
      const centre = (channel + 0.5) * laneHeight;
      context.moveTo(0, centre);
      context.lineTo(pixelsWide, centre);
    }
    if (grid) {
      for (let quarter = 1; quarter < 4; quarter++) {
        context.moveTo(pixelsWide * quarter / 4, 0);
        context.lineTo(pixelsWide * quarter / 4, pixelsHigh);
      }
    }
    context.stroke();
    const toX = (frame: number) => (frame - first) * pixelsWide / Math.max(1, last - first);
    const fine = levels[1];
    for (const level of levels) {
      if (lanes === 2 && !level.stereo) continue;
      const stride = level.stereo ? 4 : 2;
      const count = level.values.length / stride;
      if (!count || level.end <= level.start) continue;
      const ghost = rebuilding && level !== fine;
      const step = (level.end - level.start) / count;
      const from = Math.max(0, Math.floor((first - level.start) / step));
      const until = Math.min(count, Math.ceil((last - level.start) / step));
      const wideBins = toX(first + step) > 7;
      const gains = gainAt && Float32Array.from({ length: until - from }, (_, index) => gainAt(level.start + (from + index + 0.5) * step));
      for (let channel = 0; channel < lanes; channel++) {
        const centre = (channel + 0.5) * laneHeight;
        const toY = (sample: number) => centre - laneHeight * Math.min(1, Math.max(-1, sample)) * 0.44;
        const amplitude = (index: number, high: boolean) => {
          const offset = index * stride + Number(high);
          const gain = gains?.[index - from] ?? 1;
          if (!level.stereo || lanes === 2) return level.values[offset + channel * 2] * gain;
          const left = level.values[offset];
          const right = level.values[offset + 2];
          return (high ? Math.max(left, right) : Math.min(left, right)) * gain;
        };
        const rms = level.rms;
        const rmsStride = level.stereo ? 2 : 1;
        const hasRms = rms && rms.length === count * rmsStride;
        const energyEdge = (index: number, high: boolean) => {
          if (!rms) return 0;
          const offset = index * rmsStride;
          // The combined view pools energy while the split view keeps each lane exact.
          const value = level.stereo && lanes === 1
            ? Math.sqrt((rms[offset] ** 2 + rms[offset + 1] ** 2) * 0.5)
            : rms[offset + channel];
          const inner = (high ? 0.72 : -0.72) * value * (gains?.[index - from] ?? 1);
          return Math.min(amplitude(index, true), Math.max(amplitude(index, false), inner));
        };
        const path = (begin: number, until: number, edge: (index: number, high: boolean) => number) => {
          const envelope = new Path2D();
          const top = (i: number) => toY(edge(i, true));
          const bottom = (i: number) => Math.max(top(i) + scale, toY(edge(i, false)));
          if (wideBins) {
            for (let i = begin; i < until; i++) {
              const frame = level.start + i * step;
              envelope.rect(toX(frame), top(i), toX(first + step), bottom(i) - top(i));
            }
            return envelope;
          }
          envelope.moveTo(toX(level.start + begin * step), top(begin));
          for (let i = begin; i < until; i++) {
            envelope.lineTo(toX(level.start + (i + 0.5) * step), top(i));
          }
          envelope.lineTo(toX(level.start + until * step), top(until - 1));
          envelope.lineTo(toX(level.start + until * step), bottom(until - 1));
          for (let i = until - 1; i >= begin; i--) {
            envelope.lineTo(toX(level.start + (i + 0.5) * step), bottom(i));
          }
          envelope.lineTo(toX(level.start + begin * step), bottom(begin));
          envelope.closePath();
          return envelope;
        };
        const plot = (begin: number, until: number) => {
          if (begin >= until) return;
          context.globalAlpha = (wideBins ? 0.17 : 0.27) * (ghost ? 0.38 : 1);
          context.fill(path(begin, until, amplitude));
          if (hasRms) {
            context.globalAlpha = (wideBins ? 0.29 : 0.43) * (ghost ? 0.38 : 1);
            context.fill(path(begin, until, energyEdge));
          }
        };
        if (ghost && fine) {
          // Clip the old envelope at the exact progress edge, even if a peak
          // bin straddles it. The rebuilt signal owns the scanned prefix.
          const edge = Math.max(0, toX(fine.end));
          if (edge >= pixelsWide) continue;
          context.save();
          context.beginPath();
          context.rect(edge, 0, pixelsWide - edge, pixelsHigh);
          context.clip();
          plot(Math.max(from, Math.floor((fine.end - level.start) / step)), until);
          context.restore();
        } else if (fine && level !== fine) {
          plot(from, Math.min(until, Math.ceil((fine.start - level.start) / step)));
          plot(Math.max(from, Math.floor((fine.end - level.start) / step)), until);
        } else plot(from, until);
      }
    }
  }

  const coarse = $derived({ start: 0, end: total * coverage, values: overview, rms: overviewRms });
  const channelCoarse = $derived(stereo && stereoOverview?.length
    ? { ...coarse, values: stereoOverview, rms: stereoOverviewRms, stereo: true }
    : coarse);
  // Reorder by position alone. Moving a canvas in the DOM can drop its
  // composited image even when its pixel buffer is still intact.
  const cachedSlices = $derived(cachedOrder?.filter(slice => slice.start < end && slice.end > start)
    .sort((a, b) => a.id.localeCompare(b.id)) ?? []);
  const projectingClips = $derived(!!cachedOrder && projectClips && (readonly || !tile));
  const miniCoarse = $derived(cachedOrder && readonly
    ? { ...coarse, values: reorderJoinPeaks(overview, originalExtent, cachedOrder, total, cachedClips), rms: undefined }
    : coarse);

  $effect(() => {
    if (mini && miniSize) draw(mini, miniSize, false, 0, total, rebuild?.combined ? [miniCoarse, rebuild.combined] : [miniCoarse], 1, !!rebuild);
  });
  $effect(() => {
    const overlay = rebuild ? stereo ? rebuild.stereo : rebuild.combined : tile;
    const levels = projectingClips ? (overlay ? [overlay] : []) : overlay ? [channelCoarse, overlay] : [channelCoarse];
    if (detail && detailSize) draw(detail, detailSize, true, start, end, levels, stereo ? 2 : 1, !!rebuild && !projectingClips);
  });

  function attachCachedSlice(canvas: HTMLCanvasElement, slice: JoinWaveSlice) {
    const track = cachedClips?.get(slice.previousId);
    const level = (stereo ? track?.stereo : track?.combined) ?? channelCoarse;
    const lanes = stereo ? 2 : 1;
    const target = Math.max(start, slice.start);
    const first = slice.sourceStart + target - slice.start;
    const last = slice.sourceStart + Math.min(end, slice.end) - slice.start;
    // Moving a slice changes its placement, not the raster in its canvas.
    const offset = target - slice.start;
    const clipLength = slice.clipEnd - slice.clipStart;
    const envelope = { ...slice, clipStart: 0, clipEnd: clipLength };
    const rasterWidth = detailWidth * (last - first) / Math.max(1, end - start);
    const themeColor = detailSize?.color;
    const gainAt = slice.gain === 1 && !slice.fadeIn && !slice.fadeOut
      ? undefined
      : (frame: number) => joinWaveGain(envelope, offset + (frame - first) + slice.start - slice.clipStart);
    const shape = gainAt ? [slice.gain, slice.fadeIn, slice.fadeOut, slice.equalPowerIn, slice.equalPowerOut, offset + slice.start - slice.clipStart, clipLength].join(':') : '';
    const paint = () => {
      const size = measure(canvas);
      if (rasterWidth) size.width = rasterWidth;
      if (themeColor) size.color = themeColor;
      const width = Math.round(size.width * size.scale);
      const height = Math.round(size.height * size.scale);
      const key = [first, last, lanes, width, height, size.scale, size.color, shape].join(':');
      const previous = cachedPaint.get(canvas);
      if (previous?.key === key && previous.level === level) return;
      cachedPaint.set(canvas, { key, level });
      draw(canvas, size, false, first, last, [level], lanes, false, gainAt);
    };
    const observer = new ResizeObserver(paint);
    observer.observe(canvas);
    paint();
    return () => observer.disconnect();
  }
  const cachedPaint = new WeakMap<HTMLCanvasElement, { key: string; level: PeakTile }>();

  function observe(node: HTMLDivElement) {
    const update = () => {
      if (mini) miniSize = measure(mini);
      if (detail) {
        detailSize = measure(detail);
        detailWidth = detailSize.width;
      }
    };
    const observer = new ResizeObserver(update);
    const colors = new MutationObserver(update);
    observer.observe(node);
    colors.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'data-palette', 'class', 'style'] });
    const listeners = new AbortController();
    const capture = { capture: true, signal: listeners.signal };
    if (!readonly) {
      window.addEventListener('pointerdown', clearReleasedPointer, capture);
      window.addEventListener('pointermove', continueGesture, capture);
      window.addEventListener('pointerup', finishGesture, capture);
      window.addEventListener('pointercancel', finishGesture, capture);
      window.addEventListener('click', suppressReleaseClick, capture);
      window.addEventListener('blur', cancelGesture, { signal: listeners.signal });
    }
    return () => {
      listeners.abort();
      observer.disconnect();
      colors.disconnect();
      if (drag || panDrag) cancelGesture();
      cancelAnimationFrame(viewFrame);
      cancelAnimationFrame(moveFrame);
    };
  }

  const span = $derived(Math.max(1, end - start));
  const percent = (frame: number) => (frame - start) / span * 100;
  const center = $derived(Math.round((start + end) / 2));
  const announceFrame = $derived(playing ? Math.min(total, Math.round(Math.floor(playhead * 10 / sampleRate) * sampleRate / 10)) : playhead);
  const visible = $derived(tracks.map((track, index) => ({ track, index }))
    .filter(({ track }) => track.startFrame >= start && track.startFrame <= end));
  const headerTracks = $derived(tabOrder ?? tracks);
  const trackHeaders = $derived(headerTracks.map((track, index) => ({
    track, index,
    start: drag?.marker === track.id ? drag.frame : track.startFrame,
    end: drag?.marker && drag.marker === headerTracks[index + 1]?.id ? drag.frame : (headerTracks[index + 1]?.startFrame ?? total),
  })).filter(region => region.start < end && region.end > start));
  const selectedHeader = $derived(!tabOrder ? trackHeaders.find(region => region.track.id === selected) : undefined);
  const firstTrack = $derived(tracks[0]);
  const opening = $derived(drag && drag.marker === firstTrack?.id ? drag.frame : firstTrack?.startFrame ?? 0);
  const shownPlayhead = $derived(visualPlayhead ?? playhead);
  const shownLoop = $derived(drag?.loop && !drag.loop.edit ? orderedRange(drag.loop.anchor, drag.frame) : loopRegion);
  const shownSelection = $derived(drag?.loop?.edit ? orderedRange(drag.loop.anchor, drag.frame) : join?.range);
  let keyboardAnchor: number | undefined;
  let keyboardEnd: number | undefined;

  function orderedRange(first: number, last: number): FrameRange {
    return { start: Math.min(first, last), end: Math.max(first, last) };
  }

  function pointerFraction(x: number, { left, width }: { left: number; width: number }) {
    return Math.min(1, Math.max(0, (x - left) / Math.max(1, width)));
  }

  function capturePointer(control: HTMLElement, pointer: number) {
    // The window handlers keep the gesture active if capture is unavailable.
    try { control.setPointerCapture(pointer); } catch { /* Window capture remains active. */ }
  }

  function begin(event: PointerEvent, marker?: Track, axis = surface, first = start, range = span, edge?: LoopEdge) {
    if (event.button !== 0 || drag || panDrag) return;
    const control = event.currentTarget as HTMLElement;
    event.preventDefault();
    control.focus({ preventScroll: true });
    capturePointer(axis, event.pointerId);
    ongesture?.(true);
    const { left, width } = axis.getBoundingClientRect();
    const at = Math.round(first + range * pointerFraction(event.clientX, { left, width }));
    const loop = edge && loopRegion ? { anchor: edge === 'start' ? loopRegion.end : loopRegion.start, edge }
      : event.shiftKey && axis === surface ? { anchor: at, edit: !!join } : undefined;
    keyboardAnchor = keyboardEnd = undefined;
    if (loop) marker = undefined;
    const frame = edge && loopRegion ? loopRegion[edge] : marker?.startFrame ?? Math.min(loop ? total : total - 1, at);
    const index = marker ? tracks.indexOf(marker) : -1;
    drag = {
      pointer: event.pointerId, control: axis, prior: marker?.startFrame ?? playhead, frame, marker: marker?.id, left, width, first, range,
      loop,
      initialFirst: first, downX: event.clientX, downY: event.clientY, x: event.clientX, moved: false,
      min: loop?.edge === 'end' ? loop.anchor + 1 : index > 0 ? tracks[index - 1].startFrame + 1 : 0,
      max: loop?.edge === 'start' ? loop.anchor - 1 : loop ? total : index >= 0 ? (tracks[index + 1]?.startFrame ?? total) - 1 : total - 1,
    };
    if (loop) drag.prior = frame;
    if (marker) onselect?.(marker.id);
    else if (!loop) {
      onmove?.(frame);
      scheduleEdgeScroll();
    }
  }

  function frameUnderPointer(active: Drag) {
    const frame = active.marker || active.loop?.edge
      ? Math.round(active.prior + active.first - active.initialFirst + (active.x - active.downX) * active.range / Math.max(1, active.width))
      : Math.round(active.first + active.range * pointerFraction(active.x, active));
    return Math.max(active.min, Math.min(active.max, frame));
  }

  let pointerTarget = 0;
  function movePlayheadOrMarker(event: PointerEvent, active: Drag) {
    if (join && active.marker) return;
    if ((active.marker || active.loop) && !active.moved) {
      const distance = active.loop ? Math.abs(event.clientX - active.downX) : Math.hypot(event.clientX - active.downX, event.clientY - active.downY);
      if (distance < 4) return;
      active.moved = true;
    }
    active.x = event.clientX;
    pointerTarget = frameUnderPointer(active);
    if (!moveFrame) moveFrame = requestAnimationFrame(() => {
      moveFrame = 0;
      if (!drag) return;
      drag.frame = pointerTarget;
      if (!drag.marker && !drag.loop) onmove?.(pointerTarget);
    });
    scheduleEdgeScroll();
  }

  function edgePressure(active: Drag) {
    const zone = Math.min(52, active.width / 10);
    if (zone <= 0) return 0;
    const x = active.x - active.left;
    if (x < zone) return Math.max(-1, (x - zone) / zone);
    return Math.max(0, Math.min(1, (x - active.width + zone) / zone));
  }

  function scheduleEdgeScroll() {
    if (edgeFrame || !drag || drag.marker || drag.control !== surface || drag.range >= total) return;
    const pressure = edgePressure(drag);
    if ((pressure < 0 && drag.first > 0) || (pressure > 0 && drag.first < total - drag.range)) {
      edgeTime = performance.now();
      edgeFrame = requestAnimationFrame(scrollWhileScrubbing);
    }
  }

  function scrollWhileScrubbing(now: number) {
    edgeFrame = 0;
    if (!drag) return;
    const pressure = edgePressure(drag);
    const elapsed = Math.max(0, Math.min(32, now - edgeTime)) / 1000;
    const direction = Math.sign(pressure);
    const nextFirst = drag.first + direction * pressure ** 2 * drag.range * 1.5 * elapsed;
    drag.first = Math.max(0, Math.min(total - drag.range, nextFirst));
    onviewport?.(Math.round(drag.first), drag.range);
    pointerTarget = frameUnderPointer(drag);
    drag.frame = pointerTarget;
    if (!drag.loop) onmove?.(pointerTarget);
    scheduleEdgeScroll();
  }

  function clearReleasedPointer(event: PointerEvent) {
    if (event.pointerId === (drag || panDrag)?.pointer) cancelGesture();
    if (!drag && !panDrag) releasedPointer = null;
  }

  function suppressReleaseClick(event: MouseEvent) {
    if (releasedPointer === null || event.detail === 0 ||
      (event instanceof PointerEvent && event.pointerId > 0 && event.pointerId !== releasedPointer)) return;
    releasedPointer = null;
    event.preventDefault();
    event.stopImmediatePropagation();
  }

  function continueGesture(event: PointerEvent) {
    const active = drag || panDrag;
    if (active?.pointer !== event.pointerId) return;
    if (event.pointerType === 'mouse' && !(event.buttons & (panDrag?.middle ? 4 : 1))) {
      endGesture(false);
      return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
    if (drag) movePlayheadOrMarker(event, drag);
    else movePan(event);
  }

  function finishGesture(event: PointerEvent) {
    if (event.pointerId !== (drag || panDrag)?.pointer) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    endGesture(event.type === 'pointercancel');
  }

  function cancelGesture() {
    endGesture(true);
  }

  export function resetJoinInteractions() {
    endGesture(true, false);
    cancelAnimationFrame(viewFrame);
    viewFrame = 0;
    pendingView = null;
    keyboardAnchor = keyboardEnd = undefined;
    if (menuOpen) menuController.close();
  }

  function endGesture(canceled: boolean, restore = true) {
    const active = drag || panDrag;
    if (!active) return;
    releasedPointer = active.pointer;
    if (drag) endDrag(canceled, restore);
    else finishPan(canceled && restore);
    if (active.control.hasPointerCapture(active.pointer)) active.control.releasePointerCapture(active.pointer);
    ongesture?.(false);
  }

  function endDrag(canceled: boolean, restore: boolean) {
    if (!drag) return;
    const { marker, loop, prior, moved, first, initialFirst, range } = drag;
    const frame = moveFrame ? pointerTarget : drag.frame;
    cancelAnimationFrame(moveFrame);
    cancelAnimationFrame(edgeFrame);
    moveFrame = 0;
    edgeFrame = 0;
    drag = null;
    if (canceled) {
      if (restore) {
        if (first !== initialFirst) onviewport?.(initialFirst, range);
        if (!marker && !loop) oncancel?.(prior);
      }
      return;
    }
    if (loop) {
      if (moved && frame !== loop.anchor && (!loop.edge || frame !== prior)) {
        const range = orderedRange(loop.anchor, frame);
        if (loop.edit) join?.onrange(range);
        else onloop?.(range);
      }
    } else if (marker) {
      if (!moved) onplaymarker?.(marker, prior);
      else if (frame !== prior) onmarker?.(marker, frame);
    }
    else onseek?.(frame);
  }

  function cancelByKey(event: KeyboardEvent) {
    if (event.key !== 'Escape' || (!drag && !panDrag)) return false;
    event.preventDefault();
    event.stopPropagation();
    cancelGesture();
    return true;
  }

  function sliderKeys(event: KeyboardEvent) {
    if (cancelByKey(event) || openMenuFromKey(event)) return;
    if (join && event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey && ['ArrowLeft', 'ArrowRight'].includes(event.key)) {
      event.preventDefault();
      if (!join.range || keyboardAnchor === undefined) keyboardAnchor = keyboardEnd = playhead;
      keyboardEnd = Math.min(total, Math.max(0, (keyboardEnd ?? playhead)
        + (event.key === 'ArrowLeft' ? -1 : 1) * Math.max(1, Math.round(sampleRate / 100))));
      join.onrange(orderedRange(keyboardAnchor, keyboardEnd));
      return;
    }
    keyboardAnchor = keyboardEnd = undefined;
    const delta = event.shiftKey ? 10 * sampleRate : sampleRate;
    const frames: Record<string, number> = {
      ArrowLeft: playhead - delta, ArrowDown: playhead - delta,
      ArrowRight: playhead + delta, ArrowUp: playhead + delta,
      Home: 0, End: total,
    };
    if (event.key in frames && !event.altKey && !event.ctrlKey && !event.metaKey) {
      event.preventDefault();
      onseek?.(Math.max(0, Math.min(total, frames[event.key])));
    } else onkey?.(event);
  }

  function markerKeys(event: KeyboardEvent, track: Track) {
    if (cancelByKey(event) || openMenuFromKey(event)) return;
    // Native button activation handles Enter and Space. Keep Shift+Space for looping.
    if (event.key === 'Enter' || (event.key === ' ' && !event.shiftKey)) return;
    if (!join && !event.altKey && !event.ctrlKey && !event.metaKey && ['ArrowLeft', 'ArrowRight'].includes(event.key)) {
      event.preventDefault();
      const step = event.shiftKey ? Math.max(1, Math.round(sampleRate / 100)) : 1;
      onmarker?.(track.id, track.startFrame + (event.key === 'ArrowLeft' ? -step : step));
    } else onkey?.(event);
  }

  function loopHandleKeys(event: KeyboardEvent, edge: LoopEdge) {
    if (cancelByKey(event) || !loopRegion) return;
    const direction = event.key === 'ArrowLeft' || event.key === 'ArrowDown' ? -1
      : event.key === 'ArrowRight' || event.key === 'ArrowUp' ? 1 : 0;
    if (!direction || event.altKey || event.ctrlKey || event.metaKey) { onkey?.(event); return; }
    event.preventDefault();
    const step = event.shiftKey ? Math.max(1, Math.round(sampleRate / 100)) : 1;
    const { start, end } = loopRegion;
    const next = loopRegion[edge] + direction * step;
    const frame = edge === 'start' ? Math.max(0, Math.min(end - 1, next)) : Math.max(start + 1, Math.min(total, next));
    if (frame !== loopRegion[edge]) onloop?.({ ...loopRegion, [edge]: frame });
  }

  function queueViewport(first: number, size: number) {
    pendingView = { start: Math.max(0, Math.min(total - size, first)), span: size };
    if (!viewFrame) viewFrame = requestAnimationFrame(() => {
      viewFrame = 0;
      const view = pendingView;
      pendingView = null;
      if (view) onviewport?.(view.start, view.span);
    });
  }

  function zoomWheel(event: WheelEvent) {
    if (readonly || (!event.deltaX && !event.deltaY)) return;
    if (drag || panDrag || menuOpen) { event.preventDefault(); return; }
    const factor = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? detailWidth : 1;
    const view = pendingView || { start, span };
    const pan = event.shiftKey || Math.abs(event.deltaX) > Math.abs(event.deltaY);
    if (pan) {
      if (view.span >= total) return;
      event.preventDefault();
      const delta = (event.shiftKey ? event.deltaY || event.deltaX : event.deltaX) * factor;
      queueViewport(view.start + delta * view.span / Math.max(1, detailWidth), view.span);
      return;
    }
    event.preventDefault();
    if (!event.deltaY) return;
    const delta = Math.max(-350, Math.min(350, event.deltaY * factor));
    onwheelzoom?.(delta, pointerFraction(event.clientX, surface.getBoundingClientRect()));
  }

  function startOverview(event: PointerEvent) {
    if (event.button !== 0 || panDrag || drag) return;
    const control = event.currentTarget as HTMLDivElement;
    if (span >= total) { begin(event, undefined, control, 0, total); return; }
    const { left, width } = control.getBoundingClientRect();
    const at = Math.round(total * pointerFraction(event.clientX, { left, width }));
    event.preventDefault();
    control.focus({ preventScroll: true });
    capturePointer(control, event.pointerId);
    ongesture?.(true);
    const offset = at >= start && at <= end ? at - start : span / 2;
    panDrag = { pointer: event.pointerId, control, start, offset, span, left, width, middle: false };
    queueViewport(at - offset, span);
  }

  function startMiddlePan(event: PointerEvent) {
    if (readonly || event.button !== 1) return;
    event.preventDefault();
    if (drag || panDrag || span >= total) return;
    surface.querySelector<HTMLElement>('.scrubber')?.focus({ preventScroll: true });
    capturePointer(surface, event.pointerId);
    ongesture?.(true);
    const { left, width } = surface.getBoundingClientRect();
    panDrag = { pointer: event.pointerId, control: surface, start, offset: event.clientX, span, left, width, middle: true };
  }

  function movePan(event: PointerEvent) {
    if (!panDrag) return;
    const { middle, start, offset, span, width } = panDrag;
    const first = middle
      ? start + (offset - event.clientX) * span / Math.max(1, width)
      : Math.round(total * pointerFraction(event.clientX, panDrag)) - offset;
    queueViewport(first, span);
  }

  function finishPan(canceled: boolean) {
    if (!panDrag) return;
    if (canceled) queueViewport(panDrag.start, panDrag.span);
    panDrag = null;
  }

  function prepareMenu(event: MouseEvent) {
    event.preventDefault();
    if (readonly || drag || panDrag) {
      return;
    }
    const marker = (event.target as HTMLElement)?.closest<HTMLElement>('[data-cut-id]');
    const track = tracks.find(track => track.id === marker?.dataset.cutId);
    const frame = Math.round(start + span * pointerFraction(event.clientX, surface.getBoundingClientRect()));
    menuTarget = track ? { frame: track.startFrame, marker: track.id } : { frame };
    menuReturn = marker ?? surface.querySelector<HTMLElement>('.scrubber');
    editingFromMenu = false;
    void menuController.open({ anchor: { x: event.clientX, y: event.clientY }, event });
  }

  function openMenuFromKey(event: KeyboardEvent) {
    if (event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10')) return false;
    event.preventDefault();
    const control = event.currentTarget as HTMLElement;
    const rect = control.getBoundingClientRect();
    const wave = surface.getBoundingClientRect();
    const fraction = Math.max(0, Math.min(1, (playhead - start) / span));
    const clientX = control.dataset.cutId ? rect.left + rect.width / 2 : wave.left + wave.width * fraction;
    control.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX, clientY: rect.top + rect.height / 2 }));
    return true;
  }

  async function closeMenuFocus(open: boolean) {
    if (open || editingFromMenu) return;
    const trigger = menuReturn;
    await tick();
    if (menuOpen || !surface.isConnected) return;
    const target = trigger?.isConnected ? trigger : surface.querySelector<HTMLElement>('.scrubber');
    target?.focus({ preventScroll: true });
  }

  function menuKeys(event: KeyboardEvent) {
    if (event.key !== 'Escape') return;
    // The surrounding dialog has its own Escape listener. Close the menu first.
    event.preventDefault();
    event.stopPropagation();
    menuController.close({ event });
  }

  function overviewKeys(event: KeyboardEvent) {
    if (cancelByKey(event)) return;
    if (event.altKey || event.metaKey || event.ctrlKey) return;
    const step = Math.max(1, Math.round(span / (event.shiftKey ? 2 : 10)));
    const from = pendingView?.start ?? start;
    const destinations: Record<string, number> = {
      ArrowLeft: from - step, ArrowDown: from - step, ArrowRight: from + step, ArrowUp: from + step,
      Home: 0, End: total - span,
    };
    if (event.key in destinations) {
      event.preventDefault();
      queueViewport(destinations[event.key], span);
    } else onkey?.(event);
  }

  function wheelControl(node: HTMLDivElement) {
    surface = node;
    node.addEventListener('wheel', zoomWheel, { passive: false });
    return () => node.removeEventListener('wheel', zoomWheel);
  }
</script>

<div class="audio-split-wave" {@attach observe}>
  {#if trackHeaders.length}
    <div class="track-headers" aria-label="Timeline tracks" role="group" data-reordering={!!tabOrder} data-join={!!join}
      onpointermove={onTabMove} onpointerup={onTabEnd} onpointercancel={onTabEnd} onlostpointercapture={onTabEnd}>
      {#each trackHeaders as region (region.track.id)}
        {@const title = trackTitle?.(region.track) || ''}
        {@const clipEnd = clipEnds?.get(region.track.id) ?? region.end}
        {@const duration = timeLabel(clipEnd - region.start, sampleRate, 0)}
        <Button type="button" class="track-header" aria-pressed={tabSelection?.includes(region.track.id) ?? (region.track.id === selected)}
          disabled={readonly && !onTabPointer} data-muted={!!grabbedTabs && !grabbedTabs.includes(region.track.id)}
          data-grabbed={grabbedTabs?.includes(region.track.id) || undefined}
          aria-label={`Go to track ${region.index + 1}${title ? ', ' + title : ''}, duration ${duration}`}
          title={join ? undefined : `${title || 'Track ' + (region.index + 1)} · ${duration}`}
          style={`left:${Math.max(0, percent(region.start))}%;right:${Math.max(0, 100 - percent(region.end))}%`}
          onpointerdown={event => onTabPointer?.(event, region.track.id)}
          onclick={event => ontrack?.(region.track, event)}>
          <span class="tab-number">{String(region.index + 1).padStart(2, '0')}</span>
          <span class="tab-title">{title}</span><span class="tab-duration">{duration}</span>
        </Button>
        {#if join && onTrimKey}
          {#each (['start', 'end'] as const) as edge (edge)}
            {@const frame = edge === 'start' ? region.start : clipEnd}
            {#if frame >= start && frame <= end}
              <button type="button" class="clip-edge" data-edge={edge} style:left={`${percent(frame)}%`}
                aria-label={`Trim ${edge} of ${title || `clip ${region.index + 1}`}`}
                aria-disabled={join.disabled}
                onkeydown={event => onTrimKey?.(event, region.track.id, edge)}
                onpointerdown={event => onTrimPointer?.(event, region.track.id, edge)}></button>
            {/if}
          {/each}
        {/if}
      {/each}
    </div>
  {/if}
  <Menu controller={menuController} bind:open={menuOpen} onOpenChangeComplete={closeMenuFocus}>
        <!-- The waveform owns pointer gestures, including touch scrubbing. -->
        <div class={['detail', { panning: panDrag?.middle, 'stereo-detail': stereo }]} role="group" aria-label="Waveform detail" {@attach wheelControl}
          onpointerdowncapture={startMiddlePan} oncontextmenu={prepareMenu}
          onauxclick={event => { if (event.button === 1) event.preventDefault(); }}>
          {#if selectedHeader && !projectingClips}
            <div class="selected-region" style:left={`${Math.max(0, percent(selectedHeader.start))}%`}
              style:right={`${Math.max(0, 100 - percent(selectedHeader.end))}%`} aria-hidden="true"></div>
          {/if}
          <canvas bind:this={detail} aria-hidden="true"></canvas>
          {#if cachedOrder}
            {@const built = stereo ? rebuild?.stereo?.end : rebuild?.combined?.end}
            <div class="cached-waves" data-ghost={!!rebuild} data-visible={projectingClips} aria-hidden="true">
              {#each cachedSlices as slice (slice.id)}
                {@const first = Math.max(start, slice.start)}
                {@const last = Math.min(end, slice.end)}
                {@const scanned = built === undefined ? 0 : (built - first) / (last - first)}
                <div class="cached-wave" data-clip-id={slice.id} data-muted={!!grabbedTabs && !grabbedTabs.includes(slice.id)}
                  data-selected={tabSelection?.includes(slice.id) || undefined}
                  data-grabbed={grabbedTabs?.includes(slice.id) || undefined}
                  data-scanned={scanned >= 1 || undefined}
                  style:clip-path={scanned > 0 && scanned < 1 ? `inset(0 0 0 ${scanned * 100}%)` : undefined}
                  style:left={`${Math.max(0, percent(slice.start))}%`} style:right={`${Math.max(0, 100 - percent(slice.end))}%`}>
                  <canvas {@attach node => attachCachedSlice(node, slice)}></canvas>
                </div>
              {/each}
            </div>
          {/if}
          {#if removalMotion}
            <div class="removed-region" style:left={`${removalMotion.left}%`} style:right={`${removalMotion.right}%`} aria-hidden="true"></div>
          {/if}
          {#if trimWave && trimWave.start < end && trimWave.end > start}
            <div class="trim-ghost" style:left={`${Math.max(0, percent(trimWave.start))}%`}
              style:right={`${Math.max(0, 100 - percent(trimWave.end))}%`} aria-hidden="true">
              <canvas {@attach node => attachCachedSlice(node, trimWave!)}></canvas>
            </div>
          {/if}
          {#if restoreCue}
            <div class="restore-cue" style:left={`${Math.max(0, percent(restoreCue.start))}%`}
              style:right={`${Math.max(0, 100 - percent(restoreCue.end))}%`} aria-hidden="true"></div>
          {/if}
          {#if stereo}
            <div class="channel-label left">Left</div>
            <div class="channel-label right">Right</div>
          {/if}
          {#if !readonly}<div class="scrubber" role="slider" tabindex="0" aria-label="Waveform playhead"
            aria-valuemin={0} aria-valuemax={total} aria-valuenow={announceFrame} aria-valuetext={timeLabel(announceFrame, sampleRate)}
            onkeydown={sliderKeys} onpointerdown={event => begin(event)}></div>{/if}
          {#if !overview.length && !tile?.values.length}<span class="hint">Preparing waveform…</span>{/if}
          {#if opening > start}
            <div class="trimmed-opening" style:width={`${Math.min(100, percent(opening))}%`} aria-hidden="true"></div>
          {/if}
          {#if shownLoop && shownLoop.start < shownLoop.end && shownLoop.start < end && shownLoop.end > start}
            <div class="loop-region" data-active={loopEnabled || (!!drag?.loop && !drag.loop.edit)}
              style:left={`${Math.max(0, percent(shownLoop.start))}%`} style:right={`${Math.max(0, 100 - percent(shownLoop.end))}%`} aria-hidden="true">
              {#if percent(shownLoop.end) - percent(shownLoop.start) > 8}<span>Loop</span>{/if}
            </div>
          {/if}
          {#if join && shownSelection && shownSelection.start < shownSelection.end && shownSelection.start < end && shownSelection.end > start}
            <div class="join-selection" style:left={`${Math.max(0, percent(shownSelection.start))}%`}
              style:right={`${Math.max(0, 100 - percent(shownSelection.end))}%`} aria-hidden="true"></div>
          {/if}
          {#each visible as { track, index } (track.id)}
            {@const position = drag?.marker === track.id ? drag.frame : track.startFrame}
            {@const sourceEdge = position === 0 ? 'start' : position === total ? 'end' : undefined}
            <Button class={['marker', { selected: track.id === selected }]} type="button" disabled={readonly}
              style={`left:${percent(position)}%`}
              data-cut-id={track.id} data-dragging={drag?.marker === track.id} data-source-edge={sourceEdge}
              aria-label={`${join ? index === 0 ? 'Start of clip 1' : 'Join' : index === 0 ? 'Start of Track 1' : 'Cut'} at ${timeLabel(track.startFrame, sampleRate)}`} aria-pressed={track.id === selected}
              aria-haspopup="menu"
              onclick={event => { if (event.detail === 0) onplaymarker?.(track.id, track.startFrame); }}
              ondblclick={join && index > 0 ? () => join?.onaudition(track.id) : undefined}
              onkeydown={event => markerKeys(event, track)}
              onpointerdown={event => begin(event, track)}>
              {#if !sourceEdge}<span class="marker-line" aria-hidden="true"></span>{/if}
            </Button>
            {#if !sourceEdge}
              <span class="marker-time" data-dragging={drag?.marker === track.id}
                style:left={`clamp(45px, ${percent(position)}%, calc(100% - 45px))`} aria-hidden="true">{timeLabel(position, sampleRate)}</span>
            {/if}
          {/each}
          {#if shownLoop && shownLoop.start < shownLoop.end}
            {#each ['start', 'end'] as edge (edge)}
              {@const key = edge as LoopEdge}
              {@const frame = shownLoop[key]}
              {#if frame >= start && frame <= end && (loopRegion || drag?.loop?.edge)}
                <div class="loop-handle" data-edge={edge} role="slider" tabindex="0" aria-label={`Loop ${edge}`}
                  aria-valuemin={key === 'start' ? 0 : shownLoop.start + 1} aria-valuemax={key === 'start' ? shownLoop.end - 1 : total}
                  aria-valuenow={frame} aria-valuetext={timeLabel(frame, sampleRate)}
                  style:left={`${percent(frame)}%`}
                  onkeydown={event => loopHandleKeys(event, key)} onpointerdown={event => begin(event, undefined, surface, start, span, key)}></div>
              {/if}
            {/each}
          {/if}
          {#if !readonly && (shownPlayhead >= start && shownPlayhead <= end || shownPlayhead !== playhead)}
            <div class="playhead" style:transform={`translateX(${Math.min(100, Math.max(0, percent(shownPlayhead))) / 100 * detailWidth}px)`} aria-hidden="true"></div>
          {/if}
        </div>
    <MenuContent class="app-select-menu studio-wave-context" finalFocus="none" aria-label="Waveform commands" onkeydowncapture={menuKeys}>
      {#if menuTarget}
        {@const target = menuTarget}
        {#if join}
          {@const range = join.range}
          {#if target.marker && tracks.findIndex(track => track.id === target.marker) > 0}
            <MenuItem disabled={join.disabled} onSelect={() => join?.onaudition(target.marker!)}>Audition this join</MenuItem>
          {/if}
          <MenuItem disabled={join.disabled || !range || range.start >= range.end || range.end - range.start >= total}
            onSelect={() => { if (range) join?.oncut(range); }}>Cut selected range</MenuItem>
          <MenuItem disabled={join.disabled} onSelect={() => join?.ontrim(target.frame)}>Remove edge silence from clip</MenuItem>
          <MenuItem disabled={join.disabled} onSelect={() => join?.ontrim()}>Remove edge silence from all clips</MenuItem>
          {#if range && range.start < range.end}
            <MenuItem onSelect={() => onloop?.(range)}>Loop selected range</MenuItem>
            <MenuItem onSelect={() => join?.onrange(null)}>Clear selection</MenuItem>
          {/if}
        {:else if target.marker}
          {@const id = target.marker}
          {#if id === firstTrack?.id}
            <MenuItem onSelect={() => { editingFromMenu = true; oneditmarker?.(id); }}>Edit start time</MenuItem>
            <MenuItem disabled={!firstTrack.startFrame} onSelect={() => ontrim?.(0)}>Reset start to beginning</MenuItem>
          {:else}
            <MenuItem onSelect={() => { editingFromMenu = true; oneditmarker?.(id); }}>Edit cut time</MenuItem>
            <MenuItem onSelect={() => onremovemarker?.(id)}>Remove cut</MenuItem>
          {/if}
          {#if tracks.some(track => track.id === id && !track.include)}
            <MenuItem onSelect={() => onrestoremarker?.(id)}>Restore track</MenuItem>
          {/if}
          {#if onmovetoplayhead}
            <MenuItem disabled={!canmove?.(id)} onSelect={() => onmovetoplayhead(id)}>Move split to playhead</MenuItem>
          {/if}
        {:else}
          <MenuItem disabled={!firstTrack || target.frame <= firstTrack.startFrame || target.frame >= total || tracks.some(track => track.startFrame === target.frame)}
            onSelect={() => onadd?.(target.frame)}>Add cut here</MenuItem>
          {#if firstTrack && target.frame < (tracks[1]?.startFrame ?? total)}
            <MenuItem disabled={target.frame === firstTrack.startFrame} onSelect={() => ontrim?.(target.frame)}>Start Track 1 here</MenuItem>
          {/if}
        {/if}
      {/if}
    </MenuContent>
  </Menu>
  <div class="ruler" aria-hidden="true">
    {#each [0, 1, 2, 3, 4] as division (division)}
      <span>{timeLabel(start + span * division / 4, sampleRate, span < sampleRate * 12 ? 1 : 0)}</span>
    {/each}
  </div>
  <div class="overview">
    <canvas bind:this={mini} aria-hidden="true"></canvas>
    <div class="window" style:left={`${start / Math.max(1,total) * 100}%`} style:width={`${span / Math.max(1,total) * 100}%`}></div>
    {#if rebuild}
      <div class="rebuild-progress" role="progressbar" aria-label="Updating waveform" aria-valuemin={0} aria-valuemax={total}
        aria-valuenow={rebuild.combined?.end}>
        <span style:width={`${(rebuild.combined?.end ?? 0) / Math.max(1, total) * 100}%`}></span>
      </div>
    {/if}
    {#if !readonly}<div class="overview-pan" role="slider" tabindex="0" aria-label="Waveform overview"
      title="Drag to move the visible range" aria-valuemin={0} aria-valuemax={Math.max(0,total - span)} aria-valuenow={start}
      aria-valuetext={`View centred at ${timeLabel(center, sampleRate)}`}
      onpointerdown={startOverview}
      onkeydown={overviewKeys}></div>{/if}
  </div>
</div>

<style>
  .audio-split-wave { position:relative; display:grid; gap:var(--sp-1); }
  .track-headers { position:relative; height:28px; overflow:hidden; background:var(--panel); border-radius:var(--r-media) var(--r-media) 0 0; margin-bottom:calc(-1 * var(--sp-1)); }
  .track-headers :global(.track-header) { position:absolute; inset-block:0; display:flex; align-items:center; justify-content:flex-start; gap:var(--sp-1); overflow:hidden; padding:0; border:0; border-radius:0; font:var(--fw-medium) var(--text-xs)/1.2 var(--font-ui); color:var(--muted); background:transparent; white-space:nowrap; container:timeline-tab / inline-size; }
  .tab-number { flex:none; margin-inline-start:var(--sp-2); font-variant-numeric:tabular-nums; }
  .tab-title { min-width:0; overflow:hidden; text-overflow:ellipsis; }
  .tab-duration { flex:none; margin-inline-start:auto; margin-inline-end:var(--sp-2); color:var(--muted); font-variant-numeric:tabular-nums; }
  @container timeline-tab (max-width:112px) { .tab-duration { display:none; } }
  .track-headers[data-reordering=true] :global(.track-header) { opacity:1; transition:left 160ms ease, right 160ms ease, opacity 140ms ease; }
  .track-headers[data-reordering=true] :global(.track-header[data-muted=true]) { opacity:.44; }
  .track-headers[data-reordering=true] :global(.track-header[data-grabbed=true]) { z-index:1; }
  .track-headers[data-join=true] :global(.track-header:not(:disabled)) { touch-action:none; }
  .clip-edge { position:absolute; z-index:2; inset-block:0; width:7px; padding:0; border:0; background:transparent; cursor:ew-resize; touch-action:none; }
  .clip-edge[data-edge=end] { transform:translateX(-100%); }
  .clip-edge:is(:hover,:focus-visible) { background:var(--sel-tint); box-shadow:inset 0 0 0 1px var(--accent); outline:0; }
  .trim-ghost,.restore-cue { position:absolute; inset-block:0; pointer-events:none; }
  .trim-ghost { opacity:.55; background:var(--sel-tint); border-inline-end:1px solid var(--accent); overflow:hidden; }
  .restore-cue { background:var(--sel-tint); transform-origin:left; animation:restore-audio 550ms ease-out both; }
  @keyframes restore-audio { 0% { opacity:.8; transform:scaleX(.04); } 45% { opacity:.55; transform:scaleX(1); } 100% { opacity:0; } }
  @media (prefers-reduced-motion:reduce) { .restore-cue { animation:none; } }
  .cached-waves { position:absolute; inset:0; pointer-events:none; transition:opacity 130ms ease; }
  .cached-waves[data-visible=false], .cached-wave[data-scanned=true] { visibility:hidden; }
  .cached-waves[data-ghost=true] { opacity:.38; }
  .cached-wave { position:absolute; inset-block:0; min-width:0; overflow:hidden; transition:left 160ms ease,right 160ms ease,opacity 140ms ease; }
  .cached-wave[data-selected=true] { background:color-mix(in srgb,var(--sel-tint) 65%,transparent); }
  .cached-wave[data-muted=true] { opacity:.38; animation:dim-cached-wave 140ms ease; }
  .cached-wave[data-grabbed=true] { z-index:1; }
  @keyframes dim-cached-wave { from { opacity:1; } to { opacity:.38; } }
  @media (prefers-reduced-motion:reduce) { .track-headers[data-reordering=true] :global(.track-header),.cached-wave,.cached-waves { transition:none; animation:none; } }
  .track-headers :global(.track-header[aria-pressed=true]) { color:var(--text); background:var(--sel-tint); }
  .track-headers :global(.track-header:hover) { color:var(--text); background:var(--row-hover); }
  .track-headers :global(.track-header:focus-visible) { color:var(--text); outline:2px solid var(--accent); outline-offset:-2px; }
  .track-headers + .detail { border-start-start-radius:0; border-start-end-radius:0; }
  .selected-region { position:absolute; inset-block:0; background:color-mix(in srgb,var(--accent) 6%,transparent); pointer-events:none; }
  .channel-label { position:absolute; inset-inline-start:var(--sp-2); color:var(--text); font-size:var(--text-xs); pointer-events:none; }
  .channel-label.left { inset-block-start:var(--sp-1); }
  .channel-label.right { inset-block-start:calc(50% + var(--sp-1)); }
  .overview, .detail { position:relative; overflow:hidden; border-radius:var(--r-media); }
  .overview { height:20px; margin-top:var(--sp-1); background:var(--panel); }
  .overview-pan, .scrubber { position:absolute; inset:0; width:100%; background:transparent; border:0; border-radius:inherit; touch-action:none; }
  .scrubber { cursor:crosshair; }
  .panning :is(.scrubber, :global(.marker)) { cursor:grabbing; }
  .overview-pan { cursor:grab; }
  .overview-pan:active { cursor:grabbing; }
  .overview-pan:focus-visible { outline:2px solid var(--accent); outline-offset:-3px; }
  .scrubber:focus-visible { outline:none; }
  .window { position:absolute; inset-block:1px; background:color-mix(in srgb,var(--accent) 15%,transparent); border:1px solid var(--accent); border-radius:4px; pointer-events:none; }
  .detail { height:clamp(112px, 24dvh, 208px); background:var(--panel); }
  .detail.stereo-detail { height:clamp(152px, 31dvh, 256px); }
  canvas { width:100%; height:100%; display:block; color:var(--muted); }
  .detail canvas { position:relative; }
  .overview canvas { opacity:.76; }
  .hint { position:absolute; inset:0; display:grid; place-items:center; pointer-events:none; color:var(--muted); }
  .loop-region { position:absolute; inset-block:0; pointer-events:none; background:color-mix(in srgb,var(--accent) 9%,transparent); }
  .loop-region[data-active=true] { background:color-mix(in srgb,var(--accent) 12%,transparent); border-inline:1px solid color-mix(in srgb,var(--accent) 65%,transparent); }
  .join-selection { position:absolute; inset-block:0; pointer-events:none; background:color-mix(in srgb,var(--accent) 20%,transparent); border-inline:1px solid var(--accent); }
  .removed-region { position:absolute; inset-block:0; pointer-events:none; background:color-mix(in srgb,var(--error) 24%,transparent); transform-origin:left; animation:remove-audio 160ms cubic-bezier(.2,.7,.3,1) both; }
  .rebuild-progress { position:absolute; inset-inline:0; inset-block-end:0; height:2px; pointer-events:none; }
  .rebuild-progress span { display:block; height:100%; background:var(--accent-ink); }
  @keyframes remove-audio { from { opacity:1; transform:scaleX(1); } to { opacity:0; transform:scaleX(0); } }
  @media (prefers-reduced-motion:reduce) { .removed-region { display:none; } }
  .loop-region span { margin-inline-start:var(--sp-1); color:var(--text); font-size:var(--text-xs); }
  .loop-handle { position:absolute; bottom:1px; z-index:2; width:18px; height:24px; translate:-50% 0; cursor:ew-resize; touch-action:none; }
  .loop-handle[data-edge=start] { translate:-30% 0; }
  .loop-handle[data-edge=end] { translate:-70% 0; }
  .loop-handle::after { content:''; position:absolute; inset:4px 5px; border:1px solid var(--accent); border-radius:var(--r-compact); background:var(--panel); }
  .loop-handle:is(:hover,:focus-visible)::after { background:var(--accent); }
  .trimmed-opening { position:absolute; inset-block:0; left:0; background:color-mix(in srgb,var(--panel) 68%,transparent); pointer-events:none; }
  .detail :global(.marker) { position:absolute; top:0; height:100%; width:24px; transform:translateX(-50%); background:transparent; border:0; padding:0; cursor:pointer; touch-action:none; }
  .detail :global(.marker[data-dragging=true]) { cursor:ew-resize; }
  .marker-line { position:absolute; top:3px; bottom:0; left:50%; width:1px; background:var(--muted); }
  .marker-line::before { content:''; position:absolute; top:-3px; left:-3px; width:7px; height:7px; background:inherit; clip-path:polygon(0 0,100% 0,100% 50%,50% 100%,0 50%); }
  .detail :global(.marker.selected .marker-line) { background:var(--accent); width:2px; }
  .detail :global(.marker:is(:hover, :focus-visible, [data-dragging=true]) .marker-line) { background:color-mix(in srgb, var(--accent) 55%, var(--text)); width:2px; }
  .marker-time { position:absolute; bottom:var(--sp-2); z-index:1; translate:-50% 0; border-radius:var(--r-compact); padding:var(--sp-1) var(--sp-2); color:var(--text); background:var(--bg); font:var(--text-xs)/1.4 var(--font-literal); pointer-events:none; visibility:hidden; }
  .detail :global(.marker:is(:hover, :focus-visible) + .marker-time), .marker-time[data-dragging=true] { visibility:visible; }
  .detail :global(.marker:not([data-source-edge]):focus-visible) { outline:2px solid var(--accent); outline-offset:-2px; }
  .detail :global(.marker[data-source-edge]:focus-visible) { outline:none; }
  :global(.app-select-menu.studio-wave-context [data-slot='menu-item']) { display:flex; align-items:center; min-height:32px; border-radius:var(--r-menu-item); padding:var(--sp-1) var(--sp-3); cursor:default; outline:none; }
  .playhead { position:absolute; inset-block:0; left:0; width:1px; pointer-events:none; background:var(--text); }
  .playhead::before { content:''; position:absolute; top:0; left:-4px; border:4px solid transparent; border-top-color:var(--text); }
  .scrubber:focus-visible ~ .playhead { width:2px; }
  .ruler { display:flex; justify-content:space-between; color:var(--muted); font:var(--text-xs)/1.4 var(--font-literal); }
  .detail:has(.scrubber:focus-visible):not(:has(.playhead)) + .ruler { color:var(--text); }
  .detail:has(:global(.marker[data-source-edge=start]:focus-visible)) + .ruler span:first-child,
  .detail:has(:global(.marker[data-source-edge=end]:focus-visible)) + .ruler span:last-child {
    color:var(--text); text-decoration:underline; text-underline-offset:2px;
  }
</style>
