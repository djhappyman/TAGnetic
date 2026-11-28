<script lang="ts">
  import { untrack } from 'svelte';
  import { AudioLines, ScanLine } from '@lucide/svelte';
  import * as Dialog from '$lib/components/ui/dialog/index.js';
  import Button from './AudioSplitButton.svelte';
  import { acceptNoiseProfile, noiseProfileBands, shapeNoiseProfile, type NoiseProfile, type RepairLearner, type RepairLearning } from '../js/audio-repair-tools';
  import { audioCommand, timeLabel } from '../js/audio-split';
  import type { SpectralRepair } from '../js/audio-treatment';
  import type { ToolSnapshot } from '../js/audio-tools-window';

  let { kind, snapshot, selection, playhead, existing, oncancel, onlearn }: {
    kind: RepairLearner;
    snapshot: ToolSnapshot;
    selection: SpectralRepair | undefined;
    playhead: number;
    existing?: NoiseProfile;
    oncancel: () => void;
    onlearn: (result: RepairLearning) => void;
  } = $props();

  const initialProfile = untrack(() => existing);
  let status = $state<'ready' | 'learning' | 'complete' | 'error'>(initialProfile ? 'complete' : 'ready');
  let result = $state.raw<RepairLearning | undefined>(initialProfile ? { kind: 'noise', profile: initialProfile } : undefined);
  const profilePresets = [
    { id: 'neutral', label: 'Unshaped profile', offsets: [0, 0, 0, 0] },
    { id: 'hiss', label: 'Tape hiss', offsets: [-12, -9, 0, 6] },
    { id: 'rumble', label: 'Low rumble', offsets: [6, 0, -9, -12] },
    { id: 'fan', label: 'Fan or ventilation', offsets: [0, 6, 0, -8] },
  ] as const;
  let offsets = $state.raw<readonly number[]>(profilePresets[0].offsets);
  let profilePreset = $state<string>('neutral');
  const adjustedProfile = $derived(result?.kind === 'noise' ? shapeNoiseProfile(result.profile, offsets) : undefined);

  function chooseProfilePreset(id: string) {
    const preset = profilePresets.find(item => item.id === id);
    if (!preset) return;
    profilePreset = id;
    offsets = preset.offsets;
  }

  function setBand(index: number, amount: number) {
    offsets = offsets.map((value, band) => band === index ? amount : value);
    profilePreset = 'custom';
  }
  let error = $state('');
  let generation = 0;
  type SampleSource = 'selection' | 'selection-start' | 'playhead';
  let sourceChoice = $state<SampleSource>();
  const rate = $derived(snapshot.sampleRate);
  const min = $derived(kind === 'hum' ? rate : Math.max(2048, Math.ceil(rate / 10)));
  const max = $derived(rate * (kind === 'hum' ? 2 : 4));
  const shortSelection = $derived(!!selection && selection.endFrame - selection.startFrame < min);
  const sampleSource = $derived(sourceChoice ?? (selection ? shortSelection ? 'selection-start' : 'selection' : 'playhead'));
  const sample = $derived.by(() => {
    const useSelection = sampleSource !== 'playhead' && selection;
    const start = useSelection ? selection.startFrame : playhead;
    const limit = sampleSource === 'selection' && selection ? selection.endFrame : snapshot.frames;
    const end = Math.min(limit, start + max);
    return { start, end, channel: kind === 'hum' && useSelection ? selection.channel : undefined };
  });
  const valid = $derived(sample.end - sample.start >= min);

  function chooseSample(source: SampleSource) {
    sourceChoice = source;
    result = undefined;
    error = '';
    status = 'ready';
    chooseProfilePreset('neutral');
  }

  function profilePaths(profile: NoiseProfile) {
    const { levels, sampleRate } = profile;
    const nyquist = sampleRate / 2;
    return levels.map((lane, channel) => ({
      channel,
      points: Array.from({ length: 120 }, (_, x) => {
        const hz = 20 * (nyquist / 20) ** (x / 119);
        const bin = Math.round(hz * 2048 / sampleRate);
        const level = Math.max(-110, Math.min(-28, lane[bin] / 10));
        return (x * 3).toFixed(1) + ',' + (6 + (-28 - level) * .9).toFixed(1);
      }).join(' '),
    }));
  }

  const profilePath = $derived(adjustedProfile && profilePaths(adjustedProfile));
  const originalPath = $derived(result?.kind === 'noise' && offsets.some(offset => offset !== 0) ? profilePaths(result.profile) : []);

  async function learn() {
    if (!valid || status === 'learning') return;
    const request = ++generation;
    const source = snapshot.sourceId;
    status = 'learning';
    result = undefined;
    chooseProfilePreset('neutral');
    error = '';
    try {
      const learned = await audioCommand<RepairLearning>('repair_learn', {
        id: source, range: { start: sample.start, end: sample.end }, kind, channel: sample.channel,
      });
      if (request !== generation || source !== snapshot.sourceId) return;
      if (learned.kind === 'noise') {
        const profile = acceptNoiseProfile(learned.profile);
        if (!profile) throw new Error('The noise profile could not be read.');
        result = { kind: 'noise', profile };
      } else result = learned;
      status = 'complete';
    } catch (reason) {
      if (request !== generation) return;
      status = 'error';
      error = reason instanceof Error ? reason.message : String(reason);
    }
  }

  function close() {
    generation++;
    if (status === 'learning') void audioCommand('cancel_repair_learn', {}).catch(() => {});
    oncancel();
  }
</script>

<Dialog.Root open onOpenChange={open => { if (!open) close(); }}>
  <Dialog.Content class="repair-learn-dialog" overlayProps={{ class: 'controller-dialog-overlay repair-learn-overlay' }}>
    <Dialog.Title>{kind === 'hum' ? 'Learn mains hum' : initialProfile ? 'Edit noise profile' : 'Learn noise profile'}</Dialog.Title>
    <Dialog.Description>
      {kind === 'hum' ? 'Use 1–2 seconds where the steady hum is clearest.' : 'Use up to 4 seconds of steady noise without music or speech.'}
    </Dialog.Description>
    <label class="sample-source">
      <span>Sample source</span>
      <select value={sampleSource} disabled={status === 'learning'}
        onchange={event => chooseSample(event.currentTarget.value as SampleSource)}>
        <option value="selection" disabled={!selection}>Selection</option>
        {#if shortSelection}<option value="selection-start">From selection start</option>{/if}
        <option value="playhead">From playhead</option>
      </select>
    </label>
    <div class="sample">
      <AudioLines size={20} aria-hidden="true"/>
      <div>
        <strong>{sample.channel ? (sample.channel === 'left' ? 'Left' : 'Right') + ' channel' : 'Source audio'}</strong>
        <span>{timeLabel(sample.start, rate, 3)} – {timeLabel(sample.end, rate, 3)}</span>
      </div>
    </div>
    <div class="learn-status" role="status">
      {#if status === 'learning'}
        <progress aria-label="Analysing source audio"></progress>
        <span>Analysing source audio…</span>
      {:else if result}
        <span>{result.kind === 'hum' ? 'Steady hum detected' : initialProfile ? 'Profile ready to edit' : 'Noise profile captured'}</span>
      {:else if valid && status === 'ready'}
        <span>{sampleSource === 'selection-start' ? 'This short selection uses the shown range from its start.'
          : sampleSource === 'selection' && selection && sample.end < selection.endFrame
            ? 'Learning uses the beginning of this selection.' : 'Ready to analyse this sample'}</span>
      {/if}
    </div>
    {#if profilePath}
      <div class="profile">
        <svg role="img" aria-label="Learned noise level by frequency" viewBox="0 0 360 84" preserveAspectRatio="none">
          <path d="M0 30H360 M0 55H360 M0 80H360 M75 0V84 M180 0V84 M275 0V84"/>
          {#each originalPath as line (line.channel)}
            <polyline points={line.points} class="original"/>
          {/each}
          {#each profilePath as line (line.channel)}
            <polyline points={line.points} class={{ second: line.channel === 1 }}/>
          {/each}
        </svg>
        <div><span>20 Hz</span><span>{Math.round(snapshot.sampleRate / 2000)} kHz</span></div>
        {#if originalPath.length}
          <div class="profile-key"><span>╌ Before adjustments</span><span>━ Edited profile</span></div>
        {/if}
        <label class="sample-source profile-preset">
          <span>Profile shape</span>
          <select value={profilePreset} onchange={event => chooseProfilePreset(event.currentTarget.value)}>
            {#each profilePresets as preset (preset.id)}<option value={preset.id}>{preset.label}</option>{/each}
            {#if profilePreset === 'custom'}<option value="custom">Custom</option>{/if}
          </select>
        </label>
        <fieldset class="profile-bands">
          <legend>Noise profile offsets</legend>
          {#each noiseProfileBands as band, i (band.hz)}
            <label>
              <span>{band.label} · {band.hz >= 1000 ? band.hz / 1000 + ' kHz' : band.hz + ' Hz'}</span>
              <input type="range" min="-18" max="12" step="1" value={offsets[i]}
                aria-valuetext={offsets[i] + ' dB'} oninput={event => setBand(i, event.currentTarget.valueAsNumber)}/>
              <output>{offsets[i] > 0 ? '+' : ''}{offsets[i]} dB</output>
            </label>
          {/each}
        </fieldset>
        <small>Raising a band tells De-noise to treat more of that band as noise.</small>
      </div>
    {:else if result?.kind === 'hum'}
      <output class="frequency">{result.frequencyHz} <span>Hz</span></output>
    {/if}
    {#if error}<p class="issue" role="alert">{error}</p>
    {:else if !valid}<p class="issue" role="status">The sample needs at least {(min / rate).toFixed(1)} seconds. Choose a longer range or move the playhead earlier.</p>
    {/if}
    <div class="actions">
      <Button variant="ghost" size="sm" onclick={close}>{status === 'learning' ? 'Cancel analysis' : 'Cancel'}</Button>
      {#if result}
        <Button variant="ghost" size="sm" disabled={!valid} onclick={learn}>Learn again</Button>
        <Button size="sm" onclick={() => {
          if (result?.kind === 'hum') onlearn(result);
          else if (adjustedProfile) onlearn({ kind: 'noise', profile: adjustedProfile });
        }}>{result.kind === 'hum' ? 'Use frequency' : 'Use profile'}</Button>
      {:else}
        <Button size="sm" disabled={!valid || status === 'learning'} onclick={learn}><ScanLine size={14} aria-hidden="true"/>{status === 'learning' ? 'Analysing…' : status === 'error' ? 'Try again' : 'Learn sample'}</Button>
      {/if}
    </div>
  </Dialog.Content>
</Dialog.Root>

<style>
  :global(.repair-learn-overlay[data-slot=dialog-overlay]) { z-index:144; }
  :global(.repair-learn-dialog[data-slot=dialog-content]) {
    z-index:145; width:min(420px, calc(100vw - 32px)); max-width:none; max-height:calc(100dvh - 32px); overflow:auto;
    padding:var(--sp-4); border:1px solid var(--ui-muted-border); border-radius:var(--r-dialog-compact);
    background:var(--panel); color:var(--text);
  }
  .sample-source,.learn-status { display:flex; align-items:center; gap:var(--sp-2); font-size:var(--text-xs); }
  .sample-source { justify-content:space-between; }
  .sample-source select { color:var(--text); background:var(--row-hover); border:1px solid var(--border); border-radius:var(--r-compact); padding:var(--sp-1); }
  .learn-status { min-block-size:1.2em; color:var(--muted); }
  .learn-status progress { inline-size:64px; accent-color:var(--accent); }
  .sample { display:flex; gap:var(--sp-3); align-items:center; padding:var(--sp-3); border-radius:var(--r-inset); background:var(--row-hover); color:var(--accent-ink); }
  .sample div { display:grid; gap:var(--sp-1); flex:1; }
  .sample strong { font-size:var(--text-sm); color:var(--text); }
  .sample span, .profile div { color:var(--muted); font:var(--text-xs) var(--font-literal); }
  .profile { display:grid; gap:var(--sp-1); }
  .profile svg { width:100%; height:84px; background:var(--row-stripe); border-radius:var(--r-compact); }
  .profile path { stroke:var(--border); vector-effect:non-scaling-stroke; }
  .profile polyline { stroke:var(--accent-ink); stroke-width:1.4px; fill:none; vector-effect:non-scaling-stroke; }
  .profile polyline.original { stroke:var(--muted); stroke-dasharray:3 3; opacity:.8; }
  .profile-bands { display:grid; gap:var(--sp-1); margin:0; padding:0; border:0; }
  .profile-bands legend,.profile small { color:var(--muted); font-size:var(--text-xs); }
  .profile-bands label { display:grid; grid-template-columns: minmax(90px, auto) minmax(0, 1fr) 5ch; align-items:center; gap:var(--sp-2); font-size:var(--text-xs); }
  .profile-bands input { min-inline-size:0; inline-size:100%; margin:0; accent-color:var(--accent); }
  .profile-bands output { justify-self:end; font-variant-numeric:tabular-nums; }
  .profile polyline.second { stroke:var(--text); opacity:.65; }
  .profile div { display:flex; justify-content:space-between; }
  .frequency { font:var(--text-lg) var(--font-literal); color:var(--accent-ink); }
  .frequency span, .issue { color:var(--muted); font-size:var(--text-sm); }
  .actions { display:flex; justify-content:flex-end; gap:var(--sp-2); }
</style>
