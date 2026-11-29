<script lang="ts">
  import { onDestroy } from 'svelte';
  import { MoveVertical } from '@lucide/svelte';
  import { joinFadeGain, joinFadeLimit, type JoinEdgeFadePreview, type JoinFade, type JoinTimelineClip } from '../js/audio-join';

  let { clips, start, end, sampleRate, disabled, edgeFade, retainControls = false, ongesture, onfade }: {
    clips: readonly JoinTimelineClip[];
    start: number;
    end: number;
    sampleRate: number;
    disabled: boolean;
    edgeFade?: JoinEdgeFadePreview | null;
    retainControls?: boolean;
    ongesture?: (active: boolean) => void;
    onfade: (id: string, kind: JoinFade, durationMs: number | null, commit: boolean, tension?: number) => void;
  } = $props();

  type Handle = {
    id: string; kind: JoinFade; edge: number; frames: number; maxMs: number; label: string; equalPower: boolean; tension: number;
  };
  const percent = (frame: number) => 100 * (frame - start) / Math.max(1, end - start);
  const toMs = (frames: number) => Math.round(frames * 1000 / sampleRate);
  const handles = $derived(clips.flatMap((clip, index): Handle[] => {
    const prior = clips[index - 1];
    const title = clip.source.tags?.title || `clip ${index + 1}`;
    const make = (kind: JoinFade, edge: number, frames: number, label: string, tension = 0, equalPower = false) =>
      ({ id: clip.id, kind, edge, frames, maxMs: joinFadeLimit(clips, index, kind, sampleRate), label, equalPower, tension });
    return [
      ...(!clip.fadeFrames ? [make('in', clip.timelineStartFrame, clip.fadeStartFrames, `Fade in ${title}`, clip.fadeStartTension)] : []),
      ...(!clips[index + 1]?.fadeFrames ? [make('out', clip.timelineEndFrame, clip.fadeEndFrames, `Fade out ${title}`, clip.fadeEndTension)] : []),
      ...(prior ? [make('crossfade', clip.timelineStartFrame, clip.fadeFrames,
        `Crossfade into ${title}`, clip.fadeIn?.tension, clip.fadeIn?.curve !== 'linear')] : []),
    ];
  }));

  let layer: HTMLDivElement;
  let drag = $state.raw<{ handle: Handle; pointer: number; x: number; y: number; shape: boolean; msPerPixel: number; initial: number } | null>(null);
  let frame = 0;
  let pendingValue = 0;
  let projected = false;
  onDestroy(() => cancelAnimationFrame(frame));

  function change(handle: Handle, ms: number, commit: boolean, tension?: number) {
    onfade(handle.id, handle.kind, Math.min(handle.maxMs, Math.max(0, ms)), commit, tension);
  }

  function begin(event: PointerEvent, handle: Handle, shape = false) {
    if (disabled || drag || !handle.maxMs || event.button !== 0 || !layer.clientWidth) return;
    event.preventDefault();
    (event.currentTarget as HTMLElement).focus({ preventScroll: true });
    layer.setPointerCapture(event.pointerId);
    ongesture?.(true);
    projected = false;
    drag = { handle, pointer: event.pointerId, x: event.clientX, y: event.clientY, shape, initial: toMs(handle.frames),
      msPerPixel: (end - start) * 1000 / (sampleRate * layer.clientWidth) };
  }

  export function startCrossfade(event: PointerEvent, id: string) {
    const handle = handles.find(item => item.kind === 'crossfade' && item.id === id);
    if (handle) begin(event, handle);
  }

  export function crossfadeKeys(event: KeyboardEvent, id: string) {
    const handle = handles.find(item => item.kind === 'crossfade' && item.id === id);
    if (handle) keys(event, handle);
  }

  function dragValue(event: PointerEvent, active: NonNullable<typeof drag>) {
    if (active.shape) return Math.max(-1, Math.min(1, Math.round((active.handle.tension + (active.y - event.clientY) / (event.shiftKey ? 480 : 96)) * 100) / 100));
    const delta = (event.clientX - active.x) * active.msPerPixel * (active.handle.kind === 'in' ? 1 : -1);
    const step = event.shiftKey ? 1 : 10;
    return active.initial + step * Math.round(delta * (event.shiftKey ? 0.1 : 1) / step);
  }

  function applyDrag(active: NonNullable<typeof drag>, value: number, commit: boolean) {
    if (active.shape) change(active.handle, active.initial, commit, value);
    else change(active.handle, value, commit);
  }

  function move(event: PointerEvent) {
    if (!drag || drag.pointer !== event.pointerId) return;
    pendingValue = dragValue(event, drag);
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      if (drag) {
        projected = true;
        applyDrag(drag, pendingValue, false);
      }
    });
  }

  function finish(event?: PointerEvent) {
    if (!drag || event && event.pointerId !== drag.pointer) return;
    const active = drag;
    drag = null;
    ongesture?.(false);
    cancelAnimationFrame(frame);
    frame = 0;
    if (layer.hasPointerCapture(active.pointer)) layer.releasePointerCapture(active.pointer);
    if (event?.type === 'pointerup' && Math.abs(active.shape ? event.clientY - active.y : event.clientX - active.x) >= 1) {
      applyDrag(active, dragValue(event, active), true);
    } else if (projected) onfade(active.handle.id, active.handle.kind, null, false);
  }

  export function cancelDrag() {
    if (!drag) return false;
    finish();
    return true;
  }

  function keys(event: KeyboardEvent, handle: Handle, shape = false) {
    if (event.key === 'Escape' && drag) {
      event.preventDefault();
      event.stopPropagation();
      finish();
      return;
    }
    const direction = event.key === 'ArrowRight' || event.key === 'ArrowUp' ? 1
      : event.key === 'ArrowLeft' || event.key === 'ArrowDown' ? -1 : 0;
    if (disabled || (!direction && event.key !== 'Home' && event.key !== 'End')) return;
    event.preventDefault();
    event.stopPropagation();
    if (shape) {
      const tension = event.key === 'Home' ? 0 : event.key === 'End' ? 1 : handle.tension + direction * (event.shiftKey ? 0.01 : 0.1);
      change(handle, toMs(handle.frames), true, Math.max(-1, Math.min(1, Math.round(tension * 100) / 100)));
      return;
    }
    change(handle, event.key === 'Home' ? 0 : event.key === 'End' ? handle.maxMs
      : toMs(handle.frames) + direction * (event.shiftKey ? 1 : 100), true);
  }

  function curve(rising: boolean, equalPower: boolean, tension: number) {
    const points = equalPower || tension ? 32 : 1;
    return Array.from({ length: points + 1 }, (_, i) => {
      const t = i / points;
      const position = rising ? t : 1 - t;
      const gain = joinFadeGain(position, equalPower, tension);
      return `${i === 0 ? 'M' : 'L'}${100 * t},${94 - 86 * gain}`;
    }).join(' ');
  }
</script>

<div class="fades" bind:this={layer} role="group" aria-label="Clip fades" data-tooltip-disabled data-retain-controls={retainControls}
  onpointermove={move} onpointerup={finish} onpointercancel={finish} onlostpointercapture={finish}>
  {#each handles as original (`${original.id}:${original.kind}`)}
    {@const handle = edgeFade?.id === original.id && edgeFade.kind === original.kind ? { ...original, frames: edgeFade.frames, tension: edgeFade.tension ?? original.tension } : original}
    {@const first = handle.kind === 'out' ? handle.edge - handle.frames : handle.edge}
    {@const last = handle.kind === 'out' ? handle.edge : handle.edge + handle.frames}
    {@const anchor = handle.kind === 'in' ? last : first}
    {@const active = drag?.handle.id === handle.id && drag.handle.kind === handle.kind}
    {#if handle.frames && first < end && last > start}
      {@const rising = curve(true, handle.equalPower, handle.tension)}
      {@const falling = curve(false, handle.equalPower, handle.tension)}
      <svg class="fade-curve" data-kind={handle.kind} aria-hidden="true" viewBox="0 0 100 100" preserveAspectRatio="none"
        style:left={`${percent(first)}%`} style:width={`${percent(last) - percent(first)}%`}>
        {#if handle.kind !== 'out'}<path d={rising} vector-effect="non-scaling-stroke" />{/if}
        {#if handle.kind !== 'in'}<path d={falling} vector-effect="non-scaling-stroke" />{/if}
      </svg>
      {@const middle = (first + last) / 2}
      {#if active || middle >= start && middle <= end}
        <button type="button" class="fade-tension" data-slot="waveform-tension" data-active={active}
          style:left={`clamp(12px, ${percent(middle)}%, calc(100% - 12px))`}
          style:top={`${94 - 86 * joinFadeGain(0.5, handle.equalPower, handle.tension)}%`}
          role="slider" aria-label={`${handle.label} tension`} aria-orientation="vertical" aria-valuemin={-100} aria-valuemax={100}
          aria-valuenow={Math.round(handle.tension * 100)} aria-disabled={disabled}
          onpointerdown={event => begin(event, handle, true)} onkeydown={event => keys(event, handle, true)}
          ondblclick={() => { if (!disabled) change(handle, toMs(handle.frames), true, 0); }}>
          <MoveVertical size={15}/>
        </button>
      {/if}
    {/if}
    {#if handle.kind !== 'crossfade' && handle.maxMs && (active || anchor >= start && anchor <= end)}
      <button type="button" class="fade-handle" data-slot="waveform-fade" data-kind={handle.kind} data-active={active} data-set={!!handle.frames}
        data-fade-clip={handle.id}
        style:left={`clamp(1px, ${percent(anchor)}%, calc(100% - 1px))`}
        role="slider" aria-label={handle.label} aria-valuemin={0} aria-valuemax={handle.maxMs}
        aria-valuenow={toMs(handle.frames)} aria-valuetext={`${toMs(handle.frames)} milliseconds`} aria-disabled={disabled}
        onpointerdown={event => begin(event, handle)} onkeydown={event => keys(event, handle)}
        ondblclick={() => { if (!disabled) change(handle, 0, true); }}>
        <span></span>
      </button>
    {/if}
  {/each}
</div>

<style>
  .fades { position:absolute; inset:0; pointer-events:none; z-index:4; }
  .fade-curve { position:absolute; inset-block:0; height:100%; color:var(--accent-ink); background:color-mix(in srgb,var(--accent) 9%,transparent); }
  .fade-curve[data-kind=crossfade] { background:color-mix(in srgb,var(--accent) 14%,transparent); }
  path { fill:none; stroke:currentColor; stroke-width:1.3; }
  .fade-handle { position:absolute; inset-block-start:0; width:16px; height:21px; padding:0; border:0; border-radius:var(--r-compact);
    background:transparent; color:var(--text); pointer-events:auto; cursor:ew-resize; touch-action:none; }
  .fade-handle[data-kind=out] { translate:-100% 0; }
  .fade-handle span { display:block; width:10px; height:9px; margin:auto; background:currentColor; opacity:0;
    clip-path:polygon(0 0,100% 0,0 100%); transition:opacity 120ms ease; }
  .fade-handle[data-kind=out] span { scale:-1 1; }
  .fade-handle[data-set=true] span { opacity:.62; }
  .fade-handle:is(:hover,:focus-visible,[data-active=true]) span { opacity:1; }
  .fade-handle:focus-visible { outline:1px solid var(--accent-ink); outline-offset:-1px; }
  .fade-tension { position:absolute; display:grid; place-items:center; width:24px; height:24px; translate:-50% -50%;
    color:var(--accent-ink); background:transparent; border:0; padding:0; cursor:ns-resize; touch-action:none; pointer-events:auto; opacity:.7; }
  .fade-tension:is(:hover,:focus-visible,[data-active=true]) { background:transparent; opacity:1; color:var(--text); }
  .fade-tension:focus-visible { outline:1px solid var(--accent-ink); }
  .fades[data-retain-controls=false] :is(.fade-tension, .fade-handle)[aria-disabled=true] { pointer-events:none; }
  @media (hover:none) { .fade-handle span { opacity:.72; } }
  @media (prefers-reduced-motion:reduce) { .fade-handle span { transition:none; } }
</style>
