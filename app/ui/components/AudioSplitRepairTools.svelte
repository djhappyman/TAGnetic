<script lang="ts">
  import { onDestroy } from 'svelte';
  import { AudioLines, AudioWaveform, Clipboard, Eraser, Filter, Focus, Minus, Play, ScanLine, Volume2, Waves, Zap } from '@lucide/svelte';
  import { createPopoverController } from '@ui-sdk/svelte/popover';
  import { Input } from '@ui-sdk/svelte/input';
  import Button from './AudioSplitButton.svelte';
  import EqDial from './AudioSplitEqDial.svelte';
  import RepairPopup from './AudioSplitRepairPopup.svelte';
  import RepairLearn from './AudioSplitRepairLearn.svelte';
  import { conflictingRepair, createToolEdit, defaultRepairControls, repairToolNames, type FadeDirection, type NoiseProfile, type RepairLearning, type RepairToolControls, type RepairToolId } from '../js/audio-repair-tools';
  import { frameAtTime, timeLabel } from '../js/audio-split';
  import type { SpectralRepair } from '../js/audio-treatment';
  import type { RepairListenCommand, RepairTrialOutput, ToolSnapshot } from '../js/audio-tools-window';

  let { snapshot, selection, saved, slot, available, onlisten, onapply }: {
    snapshot: ToolSnapshot | null;
    selection?: SpectralRepair;
    saved?: SpectralRepair;
    slot?: number;
    available: boolean;
    onlisten: (command: RepairListenCommand) => void;
    onapply: (edit: SpectralRepair, slot?: number) => void;
  } = $props();

  const tools = [
    { id: 'reduce', icon: Minus },
    { id: 'interpolate', icon: Focus },
    { id: 'de_click', icon: Zap },
    { id: 'de_hum', icon: AudioLines },
    { id: 'de_noise', icon: Eraser },
    { id: 'de_rumble', icon: Waves },
    { id: 'de_plosive', icon: AudioWaveform },
    { id: 'de_ess', icon: Volume2 },
    { id: 'donor', icon: Clipboard },
    { id: 'fade', icon: Filter },
  ] as const;
  const descriptions: Record<RepairToolId, string> = {
    reduce: 'Turn down the selected frequencies and shapes.',
    interpolate: 'Rebuild a tiny click or gap from the samples on either side.',
    de_click: 'Detect and repair short, isolated clicks.',
    de_hum: 'Reduce a steady tone and its harmonics.',
    de_noise: 'Reduce steady hiss or room noise using a learned sample.',
    de_rumble: 'Turn down persistent low-end vibration.',
    de_plosive: 'Tame short low-frequency pops in close-miked speech.',
    de_ess: 'Tame sharp S and SH sounds in speech.',
    donor: 'Cover a short defect with a nearby piece of clean audio.',
    fade: 'Fade to or from silence at the range edges.',
  };
  const controllers = Object.fromEntries(tools.map(({ id }) => [id, createPopoverController()])) as
    Record<RepairToolId, ReturnType<typeof createPopoverController<unknown, string>>>;
  const preferences: Partial<Record<RepairToolId, RepairToolControls>> = {};
  let current = $state<RepairToolId>();
  let controls = $state.raw<RepairToolControls>(defaultRepairControls('reduce'));
  let allFrequencies = $state(false);
  let learning = $state<'hum' | 'noise'>();
  let previewing = $state(false);
  let output = $state<RepairTrialOutput>('repaired');
  type RepairTarget = 'selection' | 'playhead' | 'recording';
  let targetMode = $state<RepairTarget>('playhead');
  let playheadStart = $state(0);
  let learnStart = $state(0);
  let learnProfile = $state.raw<NoiseProfile>();
  let preLearnTarget: { id: RepairToolId; mode: typeof targetMode; start: number } | undefined;
  let learnedHum = $state<number>();
  let donorText = $state('');
  let donorInvalid = $state(false);
  let learnedPatch: { id: 'de_hum' | 'de_noise'; controls: Partial<RepairToolControls> } | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const rate = $derived(snapshot?.sampleRate || 44100);
  const frames = $derived(snapshot?.frames ?? 0);
  const color = 'var(--accent)';
  const savedId = $derived(saved?.tool?.kind ?? (saved?.interpolate ? 'interpolate' : saved ? 'reduce' : undefined));
  const replace = $derived(targetMode === 'selection' && current === savedId ? slot : undefined);
  const targetRange = $derived.by(() => {
    if (targetMode === 'selection') return selection;
    if (!current) return;
    if (targetMode === 'recording') {
      return { startFrame: 0, endFrame: frames, lowHz: 0, highHz: Math.ceil(rate / 2), amountDb: 1 };
    }
    if (playheadStart >= frames) return;
    const duration = current === 'interpolate' ? Math.max(1, Math.round(rate / 1000))
      : current === 'donor' ? Math.round(rate / 10) : frames;
    return { startFrame: playheadStart, endFrame: Math.min(frames, playheadStart + duration),
      lowHz: 0, highHz: Math.ceil(rate / 2), amountDb: 1 };
  });
  const candidate = $derived.by(() => {
    if (!current || !snapshot) return {};
    if (!targetRange) return { issue: targetMode === 'selection' ? 'Select an area to repair.' : 'Move the playhead before the end of the recording.' };
    const target = createToolEdit(current, controls, targetRange, rate, frames, allFrequencies);
    const conflict = target.edit && conflictingRepair(target.edit, snapshot.settings.spectralRepairs, replace);
    return conflict ? { issue: 'Adjust the range or bypass the overlapping ' + repairToolNames[conflict.tool!.kind] + ' repair.' } : target;
  });
  const scope = $derived(targetRange
    ? timeLabel(targetRange.startFrame, rate, 3) + ' – ' + timeLabel(targetRange.endFrame, rate, 3)
      + (targetRange.channel ? ' · ' + (targetRange.channel === 'left' ? 'Left' : 'Right') + ' only' : '')
    : '');
  const previewMessage = $derived(!previewing ? (candidate.edit ? (output === 'changes' ? 'Ready to preview changes only' : output === 'bypass' ? 'Ready to preview with this tool bypassed' : 'Ready to preview') : '')
    : snapshot?.repairPlayback === 'failed' ? 'Could not switch preview. The previous sound may still be playing.'
    : snapshot?.repairPlayback === 'buffering' ? 'Preparing preview…'
    : snapshot?.repairPlayback === 'updating' ? 'Updating preview…'
    : !snapshot?.playing ? 'Preview stopped'
    : output === 'changes' ? 'Playing changes only · silence means no change here'
    : output === 'bypass' ? 'Playing with this tool bypassed'
    : 'Playing repaired audio');

  function changeTarget(mode: RepairTarget) {
    cancelPreview();
    targetMode = mode;
    playheadStart = Math.max(0, Math.min(frames, Math.round(snapshot?.frame ?? 0)));
  }

  function changeOutput(mode: RepairTrialOutput) {
    output = mode;
    if (previewing) onlisten({ type: 'trial-output', output });
  }

  function restoreControls(id: RepairToolId) {
    const previous = preferences[id] ?? defaultRepairControls(id);
    if (id !== savedId || !saved) return previous;
    const tool = saved.tool;
    const stored = { ...previous, amountDb: saved.amountDb };
    switch (tool?.kind) {
      case 'de_click': return { ...stored, sensitivity: tool.sensitivity };
      case 'de_hum': return { ...stored, frequencyHz: tool.frequencyHz, harmonics: tool.harmonics };
      case 'de_noise': return { ...stored, profile: tool.profile };
      case 'de_rumble': return { ...stored, cutoffHz: tool.cutoffHz };
      case 'de_plosive': return { ...stored, cutoffHz: tool.cutoffHz, sensitivity: tool.sensitivity };
      case 'de_ess': return { ...stored, frequencyHz: tool.frequencyHz, sensitivity: tool.sensitivity };
      case 'donor': return { ...stored, fadeMs: tool.fadeMs, donorFrame: tool.donorFrame };
      case 'fade': return { ...stored, fadeMs: tool.fadeMs, direction: tool.direction };
      default: return stored;
    }
  }

  function cancelPreview() {
    clearTimeout(timer);
    if (previewing) onlisten({ type: 'cancel-trial' });
    previewing = false;
  }

  function openChange(id: RepairToolId, open: boolean) {
    if (open) {
      if (current && current !== id) controllers[current].close();
      current = id;
      if (preLearnTarget?.id === id) {
        targetMode = preLearnTarget.mode;
        playheadStart = preLearnTarget.start;
        preLearnTarget = undefined;
      } else {
        targetMode = selection ? 'selection' : 'playhead';
        playheadStart = Math.max(0, Math.min(frames, Math.round(snapshot?.frame ?? 0)));
        output = 'repaired';
      }
      controls = { ...restoreControls(id), ...(learnedPatch?.id === id ? learnedPatch.controls : {}) };
      if (id === 'de_ess' && controls.frequencyHz >= rate / 2) {
        controls = { ...controls, frequencyHz: Math.max(3000, Math.floor(rate / 2) - 1) };
      }
      if (learnedPatch?.id === id) learnedPatch = undefined;
      allFrequencies = false;
      donorInvalid = false;
      donorText = controls.donorFrame === undefined ? '' : timeLabel(controls.donorFrame, rate, 6);
    } else if (current === id) {
      preferences[id] = controls;
      cancelPreview();
      current = undefined;
    }
  }

  function update(patch: Partial<RepairToolControls>) {
    controls = { ...controls, ...patch };
    if (!previewing) return;
    clearTimeout(timer);
    timer = setTimeout(() => {
      if (candidate.edit) preview(candidate.edit, true);
      else cancelPreview();
    }, 160);
  }

  function preview(edit: SpectralRepair, preservePosition = false) {
    clearTimeout(timer);
    const { startFrame, endFrame, lowHz, highHz, mask, channel } = edit;
    // Sample-size repairs are heard with a little surrounding audio so the
    // click and the repaired transition can actually be compared.
    const fullBand = lowHz === 0 && highHz === Math.ceil(rate / 2);
    const contextual = edit.interpolate || (fullBand && endFrame - startFrame < rate / 15);
    const range = contextual ? { start: Math.max(0, startFrame - Math.round(rate * .18)),
      end: Math.min(frames, endFrame + Math.round(rate * .18)) } : undefined;
    const audition = targetMode === 'selection' && selection ? contextual
      ? { startFrame: range!.start, endFrame: range!.end, lowHz: 0, highHz: Math.ceil(rate / 2), channel,
        amountDb: 1, mask: { version: 1 as const, featherFrames: 0, featherHz: 0, regions: [{ kind: 'rectangle' as const,
          operation: 'add' as const, startFrame: range!.start, endFrame: range!.end, lowHz: 0, highHz: Math.ceil(rate / 2) }] } }
      : { startFrame, endFrame, lowHz, highHz, channel, amountDb: 1, mask: mask ??
        { version: 1 as const, featherFrames: 0, featherHz: 0, regions: [{ kind: 'rectangle' as const,
          operation: 'add' as const, startFrame, endFrame, lowHz, highHz }] } } : undefined;
    onlisten({ type: 'trial', candidate: edit, strength: 'full', slot: replace, play: !preservePosition || snapshot?.playing === true, preservePosition, audition, range, output });
    previewing = true;
  }

  function apply(edit: SpectralRepair, id: RepairToolId) {
    clearTimeout(timer);
    previewing = false;
    onapply(edit, replace);
    onlisten({ type: 'cancel-trial', applied: true });
    controllers[id].close();
  }

  function startLearn(id: 'de_hum' | 'de_noise', profile?: NoiseProfile) {
    learnProfile = profile;
    preLearnTarget = { id, mode: targetMode, start: playheadStart };
    learnStart = Math.max(0, Math.min(frames, Math.round(snapshot?.frame ?? 0)));
    controllers[id].close();
    learning = id === 'de_hum' ? 'hum' : 'noise';
  }

  function finishLearn(result: RepairLearning) {
    const id = result.kind === 'hum' ? 'de_hum' : 'de_noise';
    if (result.kind === 'hum') learnedHum = result.frequencyHz;
    const patch = result.kind === 'hum' ? { frequencyHz: result.frequencyHz } : { profile: result.profile };
    preferences[id] = { ...(preferences[id] ?? defaultRepairControls(id)), ...patch };
    learnedPatch = { id, controls: patch };
    closeLearn();
  }

  function closeLearn() {
    const id = learning === 'hum' ? 'de_hum' : 'de_noise';
    learning = undefined;
    requestAnimationFrame(() => controllers[id].open());
  }

  function chooseDonor(frame: number) {
    donorText = timeLabel(frame, rate, 6);
    donorInvalid = false;
    update({ donorFrame: frame });
  }

  function parseDonor(value: string) {
    const frame = frameAtTime(value, rate);
    if (frame === null || frame < 0 || frame >= frames) {
      donorInvalid = true;
      update({ donorFrame: undefined });
    } else chooseDonor(frame);
  }

  onDestroy(cancelPreview);
</script>

{#snippet dial(field: 'amountDb' | 'sensitivity' | 'frequencyHz' | 'cutoffHz' | 'harmonics' | 'fadeMs', label: string,
  min: number, max: number, unit: string)}
  <EqDial {label} value={controls[field]} {min} {max} step={1} {unit} {color}
    resetValue={Math.max(min, Math.min(max, defaultRepairControls(current ?? 'reduce')[field]))} onvalue={value => update({ [field]: value })}/>
{/snippet}

<div class="module-rail" role="group" aria-label="Repair modules">
  {#each tools as item (item.id)}
    {@const id = item.id}
    <RepairPopup label={repairToolNames[id]} disabled={!snapshot} active={savedId === id && !saved?.bypassed}
      controller={controllers[id]} onopenchange={open => openChange(id, open)}>
      {#snippet icon()}<item.icon size={15} aria-hidden="true"/>{/snippet}
      {#if current === id}
        <div class="module">
          <p class="help">{descriptions[id]}</p>
          <label class="module-row direction">
            <span>Target</span>
            <select value={targetMode} onchange={event => changeTarget(event.currentTarget.value as RepairTarget)}>
              <option value="selection" disabled={!selection}>Selection</option>
              <option value="playhead">From playhead</option>
              <option value="recording">Entire track</option>
            </select>
          </label>
          {#if scope}<p class="scope">{scope}</p>{/if}
          {#if id !== 'interpolate'}
            <div class="dials">
              {#if id !== 'de_click' && id !== 'donor' && id !== 'fade'}
                {@render dial('amountDb', 'Reduction', 1, id === 'de_noise' ? 24 : 36, 'dB')}
              {/if}
              {#if id === 'de_click' || id === 'de_plosive' || id === 'de_ess'}
                {@render dial('sensitivity', 'Sensitivity', 0, 100, '%')}
              {/if}
              {#if id === 'de_hum'}
                {@render dial('frequencyHz', 'Fundamental', 40, 400, 'Hz')}
                {@render dial('harmonics', 'Harmonics', 1, 16, '')}
              {:else if id === 'de_rumble' || id === 'de_plosive'}
                {@render dial('cutoffHz', 'Cutoff', id === 'de_rumble' ? 15 : 50, id === 'de_rumble' ? 160 : 250, 'Hz')}
              {:else if id === 'de_ess'}
                {@render dial('frequencyHz', 'Crossover', 3000, Math.max(3000, Math.min(12000, Math.floor(rate / 2) - 1)), 'Hz')}
              {:else if id === 'donor' || id === 'fade'}
                {@render dial('fadeMs', id === 'donor' ? 'Crossfade' : 'Fade length', 1, id === 'donor' ? 100 : 10000, 'ms')}
              {/if}
            </div>
          {/if}
          {#if id === 'de_hum' || id === 'de_noise'}
            <div class="module-row">
              <Button variant="outline" size="sm" onclick={() => startLearn(id)}><ScanLine size={13} aria-hidden="true"/>Learn…</Button>
              {#if id === 'de_noise' && controls.profile}
                <Button variant="ghost" size="sm" onclick={() => startLearn(id, controls.profile)}>Edit profile</Button>
                <span class="help" role="status">Noise profile ready</span>
              {:else if id === 'de_hum' && controls.frequencyHz === learnedHum}
                <span class="help" role="status">Learned {controls.frequencyHz} Hz</span>
              {/if}
            </div>
          {/if}
          {#if id === 'de_hum'}
            <div class="module-row" role="group" aria-label="Mains hum presets">
              <Button variant="ghost" size="sm" aria-pressed={controls.frequencyHz === 50} onclick={() => update({ frequencyHz: 50 })}>50 Hz</Button>
              <Button variant="ghost" size="sm" aria-pressed={controls.frequencyHz === 60} onclick={() => update({ frequencyHz: 60 })}>60 Hz</Button>
            </div>
          {/if}
          {#if id === 'donor'}
            <div class="module-row">
              <Input class="donor-time" aria-label="Donor start time" placeholder="Donor time" value={donorText}
                aria-invalid={donorInvalid} onchange={event => parseDonor(event.currentTarget.value)}/>
              <Button variant="outline" size="sm" onclick={() => { if (snapshot) chooseDonor(Math.round(snapshot.frame)); }}>Use playhead</Button>
            </div>
          {/if}
          {#if id === 'fade'}
            <label class="module-row direction">
              <span>Fade edges</span>
              <select value={controls.direction} onchange={event => update({ direction: event.currentTarget.value as FadeDirection })}>
                <option value="in">Start</option><option value="out">End</option><option value="both">Both</option>
              </select>
            </label>
          {/if}
          {#if targetMode === 'selection' && selection && id !== 'reduce' && (allFrequencies || candidate.issue?.startsWith('Use a time selection'))}
            <Button variant="ghost" size="sm" role="switch" aria-checked={allFrequencies}
              onclick={() => { allFrequencies = !allFrequencies; cancelPreview(); }}>Include all frequencies</Button>
          {/if}
          {#if candidate.issue}
            <p class="help" role="status">{candidate.issue}</p>
          {:else if !available && replace === undefined}
            <p class="help" role="status">Remove an existing edit to make room for another repair.</p>
          {/if}
          <div class="audition-options" role="group" aria-label="Preview output">
            <Button variant="ghost" size="sm" aria-pressed={output === 'repaired'} onclick={() => changeOutput('repaired')}>Repaired</Button>
            <Button variant="ghost" size="sm" aria-pressed={output === 'bypass'} onclick={() => changeOutput('bypass')}>Bypass</Button>
            <Button variant="ghost" size="sm" aria-pressed={output === 'changes'} onclick={() => changeOutput('changes')}>Changes only</Button>
          </div>
          {#if previewMessage}<p class="help" role="status">{previewMessage}</p>{/if}
          <div class="actions">
            <Button variant="ghost" size="sm" disabled={!candidate.edit || (!available && replace === undefined)}
              onclick={() => {
                if (previewing && snapshot?.playing) cancelPreview();
                else if (candidate.edit) preview(candidate.edit);
              }}><Play size={13} aria-hidden="true"/>{previewing && snapshot?.playing ? 'End preview' : 'Preview'}</Button>
            <Button size="sm" disabled={!candidate.edit || (!available && replace === undefined)}
              onclick={() => { if (candidate.edit) apply(candidate.edit, id); }}>{replace === undefined ? 'Apply' : 'Update'}</Button>
          </div>
        </div>
      {/if}
    </RepairPopup>
  {/each}
</div>

{#if learning && snapshot}
  <RepairLearn kind={learning} {snapshot} {selection} playhead={learnStart} existing={learnProfile} oncancel={closeLearn} onlearn={finishLearn}/>
{/if}

<style>
  .module-rail { display:grid; justify-items:center; gap:2px; }
  .module { display:grid; gap:var(--sp-2); width:clamp(184px, 28vw, 298px); }
  .help,.scope { margin:0; color:var(--muted); font-size:var(--text-xs); }
  .scope { color:var(--text); font-weight:var(--fw-semibold,600); }
  .dials { --eq-dial-width:58px; --eq-dial-size:34px; display:flex; flex-wrap:wrap; align-items:start; justify-content:center; gap:var(--sp-3); padding-block:var(--sp-1); }
  .module-row,.actions,.audition-options { display:flex; align-items:center; gap:var(--sp-2); }
  .audition-options { flex-wrap:wrap; gap:var(--sp-1); }
  .audition-options :global(button[aria-pressed=true]) { background:var(--sel-tint); color:var(--accent-ink); }
  .actions { justify-content:flex-end; padding-block-start:var(--sp-2); border-block-start:1px solid var(--border); }
  .module-row :global(.donor-time) { width:0; flex:1; }
  .direction { justify-content:space-between; font-size:var(--text-sm); }
  .direction select { color:var(--text); background:var(--row-hover); border:1px solid var(--border); border-radius:var(--r-compact); padding:var(--sp-1); }
</style>
