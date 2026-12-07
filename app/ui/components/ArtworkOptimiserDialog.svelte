<script lang="ts">
  import { currentRemoteSource, isRemoteWorkspaceActive } from "../js/workspace-source.js";
  import { ChevronDown, Disc3, Image, Maximize2, X } from '@lucide/svelte';
  import ArtworkCanvas from './ArtworkCanvas.svelte';
  import ControllerDialog from './ControllerDialog.svelte';
  import NativeCheckbox from './controls/NativeCheckbox.svelte';
  import { decodeArtwork, type CoverArt } from './artwork';
  import { SvelteMap } from 'svelte/reactivity';
  import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select/index.js';
  import { artworkLightboxMotion } from '$lib/artwork-lightbox-motion';
  import { readRemoteTrackArtwork } from '$lib/ssh-workbench';
  import * as Dialog from '$lib/components/ui/dialog/index.js';
  import * as Popover from '$lib/components/ui/popover/index.js';
  import { Checkbox } from '$lib/components/ui/checkbox/index.js';
  import { Button } from '$lib/components/ui/button/index.js';
  import { liveInputRevision, liveInputs } from '../js/live-preview.js';
  import { runRibbonAction } from '../js/ribbon-actions.js';
  import { captureSelection, diffByPath, isSelectionCurrent, trackAt } from '../js/state.js';

  let { busy = false, hiddenSelected = 0 }: { busy?: boolean; hiddenSelected?: number } = $props();

  type Format = 'keep' | 'jpeg' | 'png';
  type Settings = {
    max_edge: number; jpeg_quality: number; format: Format;
    target_bytes?: number; jpeg_background?: number[];
  };
  type Group = {
    hash: string; paths: string[]; before: number; format: Exclude<Format, 'keep'>; has_alpha: boolean;
    width: number; height: number;
  };
  type Scan = {
    groups: Group[]; missing: number; unsafe_pictures: number;
    unsupported: number; unreadable: number;
  };
  type Outcome = { hash: string; after: number | null; reason: string | null };
  type Progress = { phase: 'scan' | 'encode' | 'prepare'; done: number; total: number; percent: number };
  type Picture = CoverArt & { kind: string };
  type Comparison = { original: Picture; optimised: Picture };
  type Plan = { changes: { path: string; cover_change?: { old: Picture[]; new: Picture[] } }[] };
  type StagedChange = { cover_change?: unknown; block_changes?: unknown[] };
  type Phase = 'scan' | 'review' | 'optimise' | 'results' | 'done';
  const eventName = 'tagrex://artwork-optimiser';
  const edgeOptions = ['256', '500', '800', '1000', '1200', '1600', '2000', '2400', '3000', '4096'];
  const qualityOptions = ['40', '50', '60', '70', '75', '80', '85', '90', '95', '100'];
  const targetOptions = ['32', '64', '100', '128', '200', '256', '300', '400', '500', '768', '1024', '2048', '4096'];

  let root: HTMLElement;
  let subject: ReturnType<typeof captureSelection>;
  let paths: string[] = [];
  let revision = 0;
  let phase = $state<Phase>('scan');
  let scan = $state.raw<Scan | null>(null);
  let outcomes = $state.raw(new Map<string, Outcome>());
  let excluded = $state.raw(new Set<string>());
  let maxEdge = $state('1200');
  let quality = $state('85');
  let format = $state<Format>('keep');
  let targetKiB = $state('300');
  let targetEnabled = $state(false);
  let backgroundColor = $state('#ffffff');
  let flattenAlpha = $state(false);
  let conversionPlan = $state.raw<Plan | null>(null);
  const thumbnails = new SvelteMap<string, string | null>();
  const watchedThumbnails = new Map<Element, Group>();
  const pendingThumbnails = new Map<string, Group>();
  let thumbnailObserver: IntersectionObserver;
  let thumbnailJobs = 0;
  let thumbnailSession = 0;
  let progress = $state.raw<Progress | null>(null);
  let scannedCount = $state(0);
  let hiddenCount = $state(0);
  let pendingCount = $state(0);
  let staged = $state(0);
  let cancelling = $state(false);
  let error = $state('');
  let request = 0;
  let running = false;
  let comparisons = new Map<string, Comparison>();
  let previewOpen = $state(false);
  let previewTitle = $state('');
  let previewError = $state('');
  let previewImages = $state.raw<{ original: string; optimised?: string; width: number; height: number } | null>(null);
  let showOptimised = $state(false);
  let previewOpener: HTMLButtonElement | null = null;
  let previewRequest = 0;
  let previewClosing = false;
  let previewMotion: ReturnType<typeof artworkLightboxMotion> | undefined;

  const active = $derived(phase === 'scan' || phase === 'optimise');
  const measured = $derived(phase === 'results' || phase === 'done');
  const settings: Settings = $derived({
    max_edge: Number(maxEdge), jpeg_quality: Number(quality), format,
    target_bytes: targetEnabled ? Number(targetKiB) * 1024 : undefined,
    jpeg_background: flattenAlpha ? [1, 3, 5].map(offset => parseInt(backgroundColor.slice(offset, offset + 2), 16)) : undefined,
  });
  const candidates = $derived((scan?.groups ?? []).filter(group => {
    const converting = format !== 'keep' && format !== group.format;
    return converting || Math.max(group.width, group.height) > settings.max_edge
      || (settings.target_bytes !== undefined && group.before > settings.target_bytes);
  }));
  const included = $derived(candidates.filter(group => !excluded.has(group.hash)));
  const needsBackground = $derived(format === 'jpeg' && included.some(group => group.has_alpha));
  const review = $derived(candidates.map(group => ({ ...group, albums: albumUsage(group.paths) })));
  const totals = $derived.by(() => {
    let before = 0, after = 0, tracks = 0, covers = 0;
    for (const group of included) {
      const size = measured ? outcomes.get(group.hash)?.after : estimate(group);
      if (size == null) continue;
      covers++;
      tracks += group.paths.length;
      before += group.before * group.paths.length;
      after += size * group.paths.length;
    }
    return { tracks, covers, saved: before - after, percent: reduction(before, after) };
  });
  const skipped = $derived([
    [(scan?.groups ?? []).reduce((sum, group) => sum + group.paths.length, 0) - candidates.reduce((sum, group) => sum + group.paths.length, 0), 'already meet the settings'],
    [scan?.missing, 'without a front cover'],
    [scan?.unsupported, 'with unsupported images or protected image metadata'],
    [scan?.unsafe_pictures, 'with picture roles the writer cannot preserve exactly'],
    [scan?.unreadable, 'unreadable'],
    [pendingCount, 'with artwork or tag-block edits already staged'],
  ].filter(([count]) => count));

  function reduction(before: number, after: number) {
    return before ? Math.round(100 * (before - after) / before) : 0;
  }
  function sizeChange(percent: number) {
    return percent ? `${percent > 0 ? '−' : '+'}${Math.abs(percent)}%` : '0%';
  }
  function outputFormat(group: Group) { return format === 'keep' ? group.format : format; }
  function estimate(group: Group) {
    const scale = Math.min(1, settings.max_edge / Math.max(group.width, group.height));
    const output = outputFormat(group);
    const dimensionRatio = scale * scale;
    const base = output === 'png' && group.format === 'jpeg'
      ? group.width * group.height * 1.8
      : output === 'jpeg' && group.format === 'png'
        ? Math.min(group.before * .65, group.width * group.height * .7)
        : group.before;
    const qualityFactor = output === 'jpeg' ? settings.jpeg_quality / 85 : 1;
    const value = Math.max(512, Math.round(base * dimensionRatio * qualityFactor));
    return Math.min(value, settings.target_bytes ?? Infinity);
  }
  function bytes(size: number) {
    if (size < 1000) return size.toLocaleString() + ' B';
    const unit = size < 1_000_000 ? 1000 : 1_000_000;
    return (size / unit).toLocaleString(undefined, { maximumFractionDigits: 1 }) + (unit === 1000 ? ' KB' : ' MB');
  }
  function albumUsage(files: string[]) {
    const albums = new Map<string, { album: string; artist: string; discs: Map<string, number> }>();
    for (const path of files) {
      const tags = trackAt(path)?.tags;
      const folder = path.split(/[\\/]/).slice(0, -1);
      const name = tags?.album?.trim();
      const album = name || folder.at(-1) || 'Unknown album';
      const artist = tags?.albumartist?.trim() || '';
      const key = name ? JSON.stringify([name, artist]) : folder.join('/');
      let usage = albums.get(key);
      if (!usage) {
        usage = { album, artist, discs: new Map() };
        albums.set(key, usage);
      }
      const disc = tags?.disc?.split('/')[0]?.trim() || '';
      usage.discs.set(disc, (usage.discs.get(disc) ?? 0) + 1);
    }
    return [...albums].map(([key, { album, artist, discs }]) => ({
      key, album, artist, discs: [...discs].sort(([a], [b]) => a.localeCompare(b, undefined, { numeric: true })),
    }));
  }
  function tracks(count: number) { return count === 1 ? '1 track' : `${count.toLocaleString()} tracks`; }
  function unavailable() { return !isSelectionCurrent(subject) || busy || liveInputRevision() !== revision; }

  function pendingArtwork() {
    const pending = new Set<string>();
    const inputs = liveInputs();
    for (const assignment of inputs.covers) for (const path of assignment.paths) pending.add(path);
    for (const change of inputs.basePlan?.changes ?? []) if (change.cover_change) pending.add(change.path);
    for (const [path, change] of (diffByPath as Map<string, StagedChange> | null) ?? []) {
      if (change.cover_change || change.block_changes?.length) pending.add(path);
    }
    return pending;
  }
  function connect(node: HTMLElement) {
    root = node.closest('.controller-dialog-root')!;
    const guard = (event: Event) => { if (running) { event.preventDefault(); void cancel(); } };
    thumbnailObserver = new IntersectionObserver(entries => {
      for (const entry of entries) {
        const group = watchedThumbnails.get(entry.target);
        if (!group || thumbnails.has(group.hash)) continue;
        if (entry.isIntersecting) pendingThumbnails.set(group.hash, group);
        else pendingThumbnails.delete(group.hash);
      }
      fillThumbnails();
    });
    root.addEventListener('controller:before-close', guard);
    document.addEventListener('tagrex:artwork-optimiser-entry', open);
    return () => {
      thumbnailObserver.disconnect();
      root.removeEventListener('controller:before-close', guard);
      document.removeEventListener('tagrex:artwork-optimiser-entry', open);
    };
  }
  function closed(open: boolean) {
    if (open) return;
    request++;
    scan = null;
    outcomes = new Map();
    comparisons.clear();
    conversionPlan = null;
    thumbnailSession++;
    thumbnails.clear();
    pendingThumbnails.clear();
    closePreview();
    paths = [];
  }

  function observeThumbnail(node: HTMLElement, group: Group) {
    watchedThumbnails.set(node, group);
    thumbnailObserver?.observe(node);
    return () => {
      thumbnailObserver?.unobserve(node);
      watchedThumbnails.delete(node);
      pendingThumbnails.delete(group.hash);
    };
  }
  function fillThumbnails() {
    for (const [hash, group] of pendingThumbnails) {
      if (thumbnailJobs >= 2) break;
      pendingThumbnails.delete(hash);
      if (thumbnails.has(hash)) continue;
      thumbnails.set(hash, null);
      thumbnailJobs++;
      const session = thumbnailSession;
      void import('../js/invoke.js').then(({ invoke }) =>
        invoke('artwork_optimiser_thumbnail', { target: { path: group.paths[0], hash } })
      ).then(url => {
        if (session !== thumbnailSession) return;
        if (thumbnails.size >= 256) {
          const first = thumbnails.keys().next().value;
          if (first !== undefined && first !== hash) thumbnails.delete(first);
        }
        thumbnails.set(hash, url);
      }).catch(() => {}).finally(() => {
        thumbnailJobs--;
        fillThumbnails();
      });
    }
  }

  function closePreview() {
    previewRequest++;
    previewOpen = false;
    previewImages = null;
  }

  function animatePreview(stage: HTMLDivElement) {
    const origin = previewOpener?.querySelector('img');
    if (!origin) return;
    let motion: ReturnType<typeof artworkLightboxMotion> | undefined;
    stage.style.opacity = '0';
    const frame = requestAnimationFrame(() => {
      motion = artworkLightboxMotion(stage, origin);
      previewMotion = motion;
      void motion.enter();
      stage.style.removeProperty('opacity');
    });
    return () => {
      cancelAnimationFrame(frame);
      motion?.destroy();
      if (previewMotion === motion) previewMotion = undefined;
    };
  }

  async function dismissPreview() {
    if (!previewOpen || previewClosing) return;
    previewClosing = true;
    const id = ++previewRequest;
    await previewMotion?.exit();
    if (id === previewRequest) closePreview();
    previewClosing = false;
  }

  function outsidePreviewImage(event: MouseEvent) {
    if (event.detail === 0 || !(event.target instanceof Element) || !(event.currentTarget instanceof HTMLElement)) return;
    if (event.target.closest('.aw-tools, .optimiser-preview-toggle, [data-slot="dialog-close"]')) return;
    const image = event.currentTarget.querySelector('.aw-hero')?.getBoundingClientRect();
    if (!image || event.clientX < image.left || event.clientX > image.right || event.clientY < image.top || event.clientY > image.bottom) {
      void dismissPreview();
    }
  }

  async function preview(group: Group, title: string, opener: HTMLButtonElement) {
    const id = ++previewRequest;
    const remote = currentRemoteSource();
    const remoteSelected = isRemoteWorkspaceActive();
    const current = () => id === previewRequest && isSelectionCurrent(subject) &&
      remote === currentRemoteSource() && remoteSelected === isRemoteWorkspaceActive();
    previewTitle = title;
    previewOpener = opener;
    previewImages = null;
    previewError = '';
    showOptimised = false;
    previewOpen = true;
    try {
      const comparison = comparisons.get(group.hash);
      let original: CoverArt | undefined = comparison?.original;
      if (!original) {
        if (remoteSelected) {
          if (remote) original = (await readRemoteTrackArtwork(remote.connectionId, group.paths[0])) ?? undefined;
        } else {
          const { invoke } = await import('../js/invoke.js');
          const result: { samples: Picture[] } = await invoke('read_cover_summary', { paths: group.paths.slice(0, 1) });
          original = result.samples.find(image => image.kind === 'front');
        }
      }
      if (!current()) return;
      if (!original) throw new Error('This cover is no longer available. Open the optimiser again.');
      const image = await decodeArtwork(original);
      const optimised = comparison ? await decodeArtwork(comparison.optimised) : null;
      if (current()) previewImages = {
        original: image.src, optimised: optimised?.src, width: image.naturalWidth, height: image.naturalHeight,
      };
    } catch (reason) {
      if (current()) previewError = String(reason);
    }
  }
  function open(event: Event) {
    const opener = (event as CustomEvent<HTMLElement>).detail;
    if (!root?.hidden || busy) return;
    subject = captureSelection();
    if (!subject.paths.length) return;
    opener?.focus({ preventScroll: true });
    revision = liveInputRevision();
    const pending = pendingArtwork();
    paths = subject.paths.filter((path: string) => !pending.has(path));
    scannedCount = subject.paths.length;
    pendingCount = scannedCount - paths.length;
    hiddenCount = hiddenSelected;
    maxEdge = '1200';
    quality = '85';
    format = 'keep';
    targetEnabled = false;
    targetKiB = '300';
    backgroundColor = '#ffffff';
    flattenAlpha = false;
    root.hidden = false;
    void refresh();
  }

  async function background<T>(command: string, args: object): Promise<T | undefined> {
    const id = ++request;
    running = true;
    progress = null;
    error = '';
    cancelling = false;
    let unlisten: (() => void) | undefined;
    let cleanup: (() => void) | undefined;
    const update = ([job, value]: [number, Progress]) => { if (job === id && id === request) progress = value; };
    try {
      const native = (window as Window & { __TAURI__?: { event: {
        listen: (event: string, handler: (event: { payload: [number, Progress] }) => void) => Promise<() => void>;
      } } }).__TAURI__?.event;
      if (native && !isRemoteWorkspaceActive()) unlisten = await native.listen(eventName, event => update(event.payload));
      else {
        const handler = (event: Event) => update((event as CustomEvent).detail);
        document.addEventListener(eventName, handler);
        cleanup = () => document.removeEventListener(eventName, handler);
      }
      if (cancelling) return;
      const { invoke } = await import('../js/invoke.js');
      if (cancelling) return;
      const data = await invoke(command, { ...args, request: id });
      if (id === request && !cancelling) {
        if (unavailable()) throw new Error('The selection or pending edits changed. Reopen the optimiser to review the current files.');
        return data;
      }
    } catch (reason) {
      if (id === request && !cancelling) error = String(reason);
    } finally {
      unlisten?.();
      cleanup?.();
      running = false;
      if (cancelling && id === request) root.hidden = true;
    }
  }
  async function refresh() {
    if (running) return;
    phase = 'scan';
    scan = null;
    staged = 0;
    excluded = new Set();
    scan = (await background<Scan>('scan_artwork_optimiser', { paths })) ?? null;
    phase = 'review';
  }
  async function optimise() {
    if (running || !included.length || needsBackground && !flattenAlpha) return;
    if (unavailable()) {
      error = 'The selection or pending edits changed. Reopen the optimiser to review the current files.';
      return;
    }
    const targets = included.flatMap(group => group.paths.map(path => ({ path, hash: group.hash })));
    phase = 'optimise';
    const result = await background<{ plan: Plan; outcomes: Outcome[] }>(
      'prepare_artwork_optimiser', { targets, settings },
    );
    if (!result) { phase = 'review'; return; }
    outcomes = new Map(result.outcomes.map(outcome => [outcome.hash, outcome]));
    comparisons.clear();
    const changes = new Map(result.plan.changes.map(change => [change.path, change.cover_change]));
    for (const group of included) {
      const change = changes.get(group.paths[0]);
      const original = change?.old.find(image => image.kind === 'front');
      const optimised = change?.new.find(image => image.kind === 'front');
      if (original && optimised) comparisons.set(group.hash, { original, optimised });
    }
    if (format !== 'keep' && result.plan.changes.length) {
      conversionPlan = result.plan;
      phase = 'results';
    } else {
      await stage(result.plan);
    }
  }
  async function stage(plan: Plan) {
    try {
      if (unavailable()) throw new Error('The selection or pending edits changed. Reopen the optimiser to review the current files.');
      if (plan.changes.length) await runRibbonAction('stage-optimised-artwork', { plan });
    } catch (reason) {
      error = String(reason);
      if (!conversionPlan) phase = 'review';
      return;
    }
    staged = plan.changes.length;
    conversionPlan = null;
    phase = 'done';
  }
  async function stageConversion() {
    if (!conversionPlan || !totals.tracks) return;
    const allowed = new Set(included.flatMap(group => group.paths));
    const changes = conversionPlan.changes.filter(change => allowed.has(change.path));
    await stage({ ...conversionPlan, changes });
  }
  function backToSettings() {
    conversionPlan = null;
    comparisons.clear();
    outcomes = new Map();
    error = '';
    phase = 'review';
  }
  async function cancel() {
    if (!running) { root.hidden = true; return; }
    if (cancelling) return;
    cancelling = true;
    try {
      const { invoke } = await import('../js/invoke.js');
      await invoke('cancel_artwork_optimiser', {});
    }
    catch (reason) { cancelling = false; error = String(reason); }
  }
  function toggle(hash: string) {
    const next = new Set(excluded);
    if (!next.delete(hash)) next.add(hash);
    excluded = next;
  }

  const activity = $derived(cancelling ? 'Stopping…' : progress?.phase === 'encode'
    ? `Optimising cover ${progress.done} of ${progress.total}`
    : progress?.phase === 'prepare' ? `Preparing track ${progress.done} of ${progress.total}`
    : progress?.phase === 'scan' ? `Checking track ${progress.done} of ${progress.total}`
    : phase === 'scan' ? 'Scanning embedded artwork…' : 'Preparing optimised artwork…');
</script>

<ControllerDialog id="artwork-optimiser-dialog" labelledby="artwork-optimiser-title" onOpenChange={closed}>
  <div class="modal ribbon-tool-body optimiser" {@attach connect}>
    <div class="ribbon-tool-header">
      <div>
        <h2 id="artwork-optimiser-title">Optimise artwork</h2>
        <p class="ribbon-tool-description">{tracks(scannedCount)} selected{hiddenCount ? ` · ${hiddenCount} hidden by the filter` : ''}</p>
      </div>
      <Button variant="ghost" size="icon-sm" aria-label="Close dialog" disabled={cancelling} onclick={cancel}><X size={17}/></Button>
    </div>

    <div class="ribbon-dialog-fields optimiser-content">
      {#if active}
        <div class="optimiser-progress">
          <p role="status">{activity}</p>
          <progress value={progress?.percent} max={100} aria-label={phase === 'scan' ? 'Scanning artwork' : 'Optimising artwork'}></progress>
        </div>
      {:else}
        {#if phase === 'review'}
          <div class="optimiser-settings">
            <label class="ribbon-field" for="optimiser-edge">Maximum edge
              <NativeSelect id="optimiser-edge" bind:value={maxEdge}>
                {#each edgeOptions as size (size)}<NativeSelectOption value={size}>{size} px</NativeSelectOption>{/each}
              </NativeSelect>
            </label>
            <label class="ribbon-field" for="optimiser-format">Output format
              <NativeSelect id="optimiser-format" bind:value={format}>
                <NativeSelectOption value="keep">Keep format</NativeSelectOption>
                <NativeSelectOption value="jpeg">JPEG</NativeSelectOption>
                <NativeSelectOption value="png">PNG</NativeSelectOption>
              </NativeSelect>
            </label>
            {#if format !== 'png'}
              <label class="ribbon-field" for="optimiser-quality">JPEG quality
                <NativeSelect id="optimiser-quality" bind:value={quality}>
                  {#each qualityOptions as level (level)}<NativeSelectOption value={level}>{level}</NativeSelectOption>{/each}
                </NativeSelect>
              </label>
            {/if}
            <div class="ribbon-field">
              <label for="optimiser-target">Target size</label>
              <div class="optimiser-target-field">
                <NativeSelect id="optimiser-target" disabled={!targetEnabled} bind:value={targetKiB}>
                  {#each targetOptions as size (size)}<NativeSelectOption value={size}>{size} KiB</NativeSelectOption>{/each}
                </NativeSelect>
                <NativeCheckbox id="optimiser-target-switch" toggle checked={targetEnabled}
                  aria-label="Enable target size" onchange={event => { targetEnabled = event.currentTarget.checked; }}/>
              </div>
            </div>
          </div>
          {#if targetEnabled}
            <p class="ribbon-field-help">Larger covers may be resized further. JPEG quality stays at 60 or your chosen quality, whichever is lower.</p>
          {/if}
          {#if needsBackground}
            <div class="optimiser-background">
              <div class="optimiser-option">
                <Checkbox id="optimiser-flatten" checked={flattenAlpha} onCheckedChange={value => { flattenAlpha = value; }} aria-labelledby="optimiser-flatten-label"/>
                <label id="optimiser-flatten-label" for="optimiser-flatten">Fill transparent areas for JPEG</label>
              </div>
              <input id="optimiser-background" type="color" bind:value={backgroundColor} aria-label="JPEG background colour" disabled={!flattenAlpha}/>
            </div>
          {/if}
        {/if}
        {#if scan}
          <div class="optimiser-summary" role="status">
            {#if totals.tracks}
              <span class="optimiser-summary-label">
                {#if totals.saved < 0}{measured ? 'Size increase' : 'Estimated size increase'}
                {:else}{measured ? 'Savings' : 'Estimated savings'}{/if}
              </span>
              <div class="optimiser-savings">
                <strong>{bytes(Math.abs(totals.saved))}</strong>
                <span class={['optimiser-reduction', { improved: totals.percent > 0 }]}>{sizeChange(totals.percent)}</span>
              </div>
              <span class="optimiser-summary-scope">
                {#if phase === 'done'}Artwork staged for {tracks(staged)}
                {:else}{totals.covers.toLocaleString()} {totals.covers === 1 ? 'cover' : 'covers'} · {tracks(totals.tracks)}{/if}
              </span>
            {:else}
              <strong>{measured ? 'No artwork changes to stage' : candidates.length ? 'No covers selected' : 'No front covers match these settings'}</strong>
            {/if}
          </div>
          {#if review.length}
            <ul class="optimiser-list" aria-label="Unique covers">
              {#each review as group (group.hash)}
                {@const album = group.albums[0]}
                {@const title = album?.album || 'Unknown album'}
                {@const result = outcomes.get(group.hash)}
                {@const after = measured ? result?.after : estimate(group)}
                {@const output = outputFormat(group)}
                {@const converting = output !== group.format}
                <li class="optimiser-row">
                  <button class="optimiser-thumbnail" type="button" aria-label={`Preview artwork for ${title}`}
                    title={`Preview artwork for ${title}`} onclick={event => preview(group, title, event.currentTarget)} {@attach node => observeThumbnail(node, group)}>
                    {#if thumbnails.get(group.hash)}<img src={thumbnails.get(group.hash)} alt="" loading="lazy"/>
                    {:else}<Image size={24} aria-hidden="true"/>{/if}
                    <span class="optimiser-zoom" aria-hidden="true"><Maximize2 size={13}/></span>
                  </button>
                  <div class="optimiser-row-copy">
                    <strong class="optimiser-line" title={title}>{title}</strong>
                    {#if album?.artist}<span class="optimiser-artist optimiser-line" title={album.artist}>{album.artist}</span>{/if}
                    <div class="optimiser-row-meta">
                      <span>{tracks(group.paths.length)}</span>
                      <span aria-hidden="true">·</span>
                      <span>{group.width} × {group.height}</span>
                      {#if group.albums.length > 1 || album?.discs.some(([disc]) => disc)}
                        {@const usage = group.albums.length > 1
                          ? `+${group.albums.length - 1} ${group.albums.length === 2 ? 'album' : 'albums'}`
                          : album.discs.length === 1 ? `Disc ${album.discs[0][0]}` : `${album.discs.length} discs`}
                        <Popover.Root>
                          <Popover.Trigger class="optimiser-usage" aria-label={`${usage} for ${title}`}>
                            <Disc3 size={13} aria-hidden="true"/>{usage}<ChevronDown size={12} aria-hidden="true"/>
                          </Popover.Trigger>
                          <Popover.Content align="start" sideOffset={6} class="optimiser-usage-popover" role="dialog"
                            aria-label={`Albums and discs for ${title}`} trapFocus={false} onOpenAutoFocus={event => event.preventDefault()}>
                            {#each group.albums as entry (entry.key)}
                              <section class="optimiser-usage-album">
                                <strong class="optimiser-line" title={entry.album}>{entry.album}</strong>
                                {#if entry.artist}<span class="optimiser-artist optimiser-line" title={entry.artist}>{entry.artist}</span>{/if}
                                <dl>
                                  {#each entry.discs as [disc, count] (disc)}
                                    <div><dt>{disc ? `Disc ${disc}` : 'Disc unspecified'}</dt><dd>{tracks(count)}</dd></div>
                                  {/each}
                                </dl>
                              </section>
                            {/each}
                          </Popover.Content>
                        </Popover.Root>
                      {/if}
                    </div>
                  </div>
                  <div class="optimiser-size">
                    {#if after != null}
                      {@const percent = reduction(group.before, after)}
                      {#if converting}<span class="optimiser-format-change">{group.format.toUpperCase()} → {output.toUpperCase()}</span>{/if}
                      <span class="optimiser-size-values"><span>{bytes(group.before)}</span><span aria-hidden="true">→</span><strong>{bytes(after)}</strong></span>
                      <span class={['optimiser-reduction', { improved: percent > 0 }]} aria-label={`${measured ? '' : 'Estimated '}${percent >= 0 ? 'reduction' : 'increase'} ${Math.abs(percent)}%`}>{sizeChange(percent)}</span>
                    {:else}
                      <span>{bytes(group.before)}</span>
                      <small>{result?.reason || (measured ? 'Excluded' : 'Check settings')}</small>
                    {/if}
                  </div>
                  {#if phase === 'review' || phase === 'results'}
                    <span class="optimiser-check"><Checkbox disabled={measured && after == null} class="optimiser-select" checked={!excluded.has(group.hash)} aria-label={`Optimise ${title}, ${tracks(group.paths.length)}`} onCheckedChange={() => toggle(group.hash)}/></span>
                  {/if}
                </li>
              {/each}
            </ul>
          {/if}
          {#if skipped.length}<p class="optimiser-skipped">Skipped {skipped.map(([count, reason]) => `${count} ${reason}`).join(' · ')}</p>{/if}
        {/if}
      {/if}
    </div>

    {#if error}<p class="ribbon-tool-error" role="alert">{error}</p>{/if}
    <div class="ribbon-tool-footer">
      {#if phase === 'done' && staged}<span>Use Apply to save the embedded artwork.</span>
      {:else if phase === 'results'}<span>Review the measured sizes before staging.</span>
      {:else if phase === 'review' && scan?.groups.length}<span>Savings count every embedded copy.</span>{/if}
      <div>
        {#if phase === 'done'}
          <Button onclick={cancel}>Done</Button>
        {:else}
          <Button variant="ghost" disabled={cancelling} onclick={cancel}>{cancelling ? 'Stopping…' : 'Cancel'}</Button>
          {#if phase === 'results'}
            <Button variant="secondary" onclick={backToSettings}>Back to settings</Button>
            <Button disabled={busy || !totals.tracks} onclick={stageConversion}>Stage artwork</Button>
          {:else if phase === 'review'}
            {#if scan}
              <Button disabled={busy || !included.length || needsBackground && !flattenAlpha} onclick={optimise}>
                {format === 'keep' ? 'Optimise artwork' : 'Preview conversion'}
              </Button>
            {:else}
              <Button disabled={busy} onclick={refresh}>Scan again</Button>
            {/if}
          {/if}
        {/if}
      </div>
    </div>
  </div>
</ControllerDialog>

<Dialog.Root open={previewOpen} onOpenChange={open => { if (!open) void dismissPreview(); }}>
  <Dialog.Content class="cover-lightbox optimiser-lightbox" overlayProps={{ class: 'cover-lightbox-veil optimiser-lightbox-veil' }}
    data-artwork-ui onclick={outsidePreviewImage}
    onEscapeKeydown={event => { event.preventDefault(); event.stopPropagation(); void dismissPreview(); }}
    onCloseAutoFocus={event => { event.preventDefault(); if (previewOpener?.isConnected) previewOpener.focus({ preventScroll: true }); }}>
    <Dialog.Title class="sr-only">{previewTitle} artwork</Dialog.Title>
    <Dialog.Description class="sr-only">Inspect and zoom the artwork.</Dialog.Description>
    {#if previewImages?.optimised}
      <div class="optimiser-preview-toggle" role="group" aria-label="Compare artwork">
        <Button variant="ghost" size="sm" aria-pressed={!showOptimised} onclick={() => { showOptimised = false; }}>Original</Button>
        <Button variant="ghost" size="sm" aria-pressed={showOptimised} onclick={() => { showOptimised = true; }}>Optimised</Button>
      </div>
    {/if}
    {#if previewImages}
      <div class="cover-lightbox-stage optimiser-lightbox-stage" {@attach animatePreview}>
        <ArtworkCanvas src={showOptimised && previewImages.optimised ? previewImages.optimised : previewImages.original}
          width={previewImages.width} height={previewImages.height} label={previewTitle} fitOnMount onrotate={() => {}} />
      </div>
    {:else}
      <div class="cover-lightbox-stage optimiser-lightbox-stage">
        {#if previewError}<p role="alert">{previewError}</p>
        {:else}<p role="status">Loading artwork…</p>{/if}
      </div>
    {/if}
  </Dialog.Content>
</Dialog.Root>

<style>
  .optimiser.modal { --controller-modal-width: 680px; }
  .optimiser-content { min-height: 0; }
  .optimiser-settings { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--sp-3); }
  .optimiser-target-field { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: var(--sp-2); }
  .optimiser-background, .optimiser-option { display: flex; gap: var(--sp-2); align-items: center; }
  .optimiser-option { min-height: 20px; }
  .optimiser-background input { width: 38px; height: 26px; padding: 2px; border-radius: var(--r-control); }
  .optimiser-progress { display: grid; gap: var(--sp-2); }
  .optimiser-progress p, .optimiser-skipped { margin: 0; }
  progress { width: 100%; accent-color: var(--accent); }
  .optimiser-summary { display: grid; gap: var(--sp-1); }
  .optimiser-summary-label, .optimiser-summary-scope, .optimiser-skipped, .optimiser-artist,
  .optimiser-row-meta, .optimiser-size, .optimiser-size small { color: var(--muted); }
  .optimiser-summary-label, .optimiser-summary-scope, .optimiser-row-meta, .optimiser-skipped { font-size: var(--text-xs); }
  .optimiser-savings { display: flex; align-items: baseline; gap: var(--sp-2); }
  .optimiser-savings strong { font-size: clamp(22px, 4vw, 28px); line-height: 1.1; color: var(--text); }
  .optimiser-reduction { font-variant-numeric: tabular-nums; font-weight: 600; }
  .optimiser-reduction.improved { color: color-mix(in srgb, var(--add) 80%, var(--text)); }
  .optimiser-list { min-height: 76px; max-height: min(42dvh, 420px); overflow: auto; margin: 0; padding: 2px var(--sp-2) 2px 2px; list-style: none; }
  .optimiser-row {
    display: grid; grid-template-columns: 68px minmax(0, 1fr) minmax(0, auto) 24px;
    grid-template-areas: "cover copy size check"; align-items: center; column-gap: var(--sp-3);
    min-width: 0; padding: var(--sp-2); border-radius: var(--r-compact);
  }
  .optimiser-row:nth-child(odd) { background: var(--panel); }
  .optimiser-thumbnail {
    grid-area: cover; position: relative; display: grid; place-items: center; padding: 0;
    width: 68px; height: 68px; border-radius: var(--r-media); overflow: hidden;
    color: var(--muted); background: var(--bg); border: 0; cursor: zoom-in;
  }
  .optimiser-thumbnail img { max-width: 100%; max-height: 100%; object-fit: contain; }
  .optimiser-zoom { position: absolute; inset: auto 4px 4px auto; display: grid; place-items: center; width: 22px; height: 22px;
    border-radius: var(--r-compact); background: rgb(0 0 0 / .72); color: white; opacity: 0; }
  .optimiser-thumbnail:is(:hover, :focus-visible) .optimiser-zoom { opacity: 1; }
  .optimiser-thumbnail:focus-visible, .optimiser-row-meta :global(.optimiser-usage:focus-visible) { outline: 2px solid var(--accent-ink); outline-offset: 2px; }
  .optimiser-row-copy { grid-area: copy; display: grid; gap: 2px; min-width: 0; }
  .optimiser-line { display: block; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .optimiser-artist { font-size: var(--text-xs); }
  .optimiser-row-meta { display: flex; flex-wrap: wrap; align-items: center; gap: 2px var(--sp-1); }
  .optimiser-row-meta :global(.optimiser-usage) {
    min-height: 24px; display: inline-flex; align-items: center; gap: 3px; flex: none; padding: 2px 5px;
    border: 0; border-radius: var(--r-compact); color: var(--text); background: transparent;
  }
  .optimiser-row-meta :global(.optimiser-usage:is(:hover, [data-state="open"])) { background: var(--row-hover); }
  .optimiser-size { grid-area: size; display: grid; gap: 2px; text-align: end; min-width: 0; font-variant-numeric: tabular-nums; font-size: var(--text-xs); }
  .optimiser-size-values { display: flex; align-items: baseline; justify-content: flex-end; gap: var(--sp-1); white-space: nowrap; }
  .optimiser-format-change { color: var(--text); font-weight: 500; }
  .optimiser-size-values strong { color: var(--text); }
  .optimiser-size small { max-width: 13em; overflow-wrap: anywhere; }
  .optimiser-check { grid-area: check; display: grid; justify-items: center; }
  .optimiser-check :global(button.optimiser-select) { width: 20px; min-width: 20px; height: 20px; padding: 0; }
  .optimiser-check :global(button.optimiser-select::after) { inset: -4px; }
  :global(.optimiser-usage-popover[data-slot="popover-content"]) {
    width: min(310px, calc(100vw - 32px)); max-height: min(320px, var(--bits-popover-content-available-height, 45vh));
    overflow: auto; z-index: 92; padding: var(--sp-3); border-radius: var(--r-menu);
    color: var(--text); background: var(--panel); border: 1px solid var(--border);
  }
  .optimiser-usage-album { min-width: 0; }
  .optimiser-usage-album + .optimiser-usage-album { margin-top: var(--sp-2); padding-top: var(--sp-2); border-top: 1px solid var(--border); }
  .optimiser-usage-album dl { margin: var(--sp-2) 0 0; font-size: var(--text-xs); }
  .optimiser-usage-album dl div { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: var(--sp-2); padding: var(--sp-1) 0; }
  .optimiser-usage-album dd { margin: 0; color: var(--muted); font-variant-numeric: tabular-nums; }
  :global(.optimiser-lightbox-veil[data-slot="dialog-overlay"]) { z-index: 98; }
  :global(.optimiser-lightbox[data-slot="dialog-content"]) { z-index: 99; }
  :global(.optimiser-lightbox > [data-slot="dialog-close"]) { z-index: 2; background: var(--panel); }
  .optimiser-lightbox-stage { inset-block-start: 56px; }
  .optimiser-lightbox-stage p { color: white; }
  .optimiser-preview-toggle {
    position: absolute; z-index: 2; top: var(--sp-3); left: 50%; translate: -50%;
    display: flex; gap: var(--sp-1); padding: 4px; background: var(--panel); border-radius: var(--r-pill);
  }
  .optimiser-preview-toggle :global(button[aria-pressed="true"]) { background: var(--sel-tint); color: var(--text); }
  @media (max-width: 520px) {
    .optimiser-row { grid-template-columns: 60px minmax(0, 1fr) 24px; grid-template-areas: "cover copy check" "cover size check"; gap: var(--sp-1) var(--sp-2); }
    .optimiser-thumbnail { width: 60px; height: 60px; align-self: start; }
    .optimiser-size { text-align: start; display: flex; flex-wrap: wrap; gap: var(--sp-1) var(--sp-2); align-items: baseline; }
    .optimiser-check { align-self: start; padding-top: var(--sp-1); }
  }
</style>
