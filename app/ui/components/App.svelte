<script lang="ts">
  import { onMount, tick } from 'svelte';
  import * as Dialog from '$lib/components/ui/dialog/index.js';
  import Button from './AudioSplitButton.svelte';
  import IconSprite from './IconSprite.svelte';
  import Workspace from './Workspace.svelte';
  import UtilityOverlays from './UtilityOverlays.svelte';
  import SettingsPanel from './SettingsPanel.svelte';
  import { recoverAudioSplitSession, type Launch } from '../js/audio-split';

  let launch = $state.raw<Launch | null>(null);
  let Studio = $state<typeof import('./AudioSplitStudio.svelte').default>();
  let loadError = $state('');
  let studio: { requestClose: () => Promise<boolean> } | undefined = $state();
  let quitOpen = $state(false);
  let quitError = $state('');
  let quitting = $state(false);
  let quitAfterStudio = false;
  let quitOpener: HTMLElement | undefined;

  function native() {
    return (window as Window & { __TAURI__?: {
      event?: { listen: (name: string, handler: () => void) => Promise<() => void> };
      core?: { invoke: (command: string) => Promise<unknown> };
    } }).__TAURI__;
  }

  let quitFiles = $state(0);
  let prepareQuit: ((keep: boolean) => Promise<void>) | undefined;
  let keepStage = true;

  function requestQuit() {
    if (quitOpen || quitting || quitAfterStudio) return;
    quitOpener = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
    quitError = '';
    const request: { files?: number; prepare?: (keep: boolean) => Promise<void> } = {};
    document.dispatchEvent(new CustomEvent('tagrex:agent-quit', {detail:request}));
    quitFiles = request.files ?? 0;
    prepareQuit = request.prepare;
    quitOpen = true;
  }

  function keepOpen() {
    if (!quitting) quitOpen = false;
  }

  async function quitApp() {
    if (quitting) return;
    quitting = true;
    try {
      const core = native()?.core;
      if (!core) throw new Error();
      await prepareQuit?.(keepStage);
      await core.invoke('confirm_app_quit');
    } catch (error) {
      quitError = error instanceof Error ? error.message : 'Could not close TAGnetic. Try again.';
      quitOpen = true;
      quitting = false;
    }
  }

  async function confirmQuit(keep = true) {
    keepStage = keep;
    if (!studio) { await quitApp(); return; }
    quitAfterStudio = true;
    quitOpen = false;
    // Let the Studio reuse its existing save/discard dialog and tool flush.
    await tick();
    if (!await studio?.requestClose() && quitAfterStudio) {
      quitAfterStudio = false;
      requestQuit();
      quitError = 'Finish the current audio operation before closing.';
    }
  }

  onMount(() => {
    void recoverAudioSplitSession().catch(console.error);
    async function open(event: Event) {
      if (launch) return;
      launch = (event as CustomEvent<Launch>).detail;
      loadError = '';
      try {
        Studio ??= (await import('./AudioSplitStudio.svelte')).default;
      } catch {
        launch = null;
        loadError = 'Audio tools could not open. Try opening them again.';
      }
    }
    document.addEventListener('tagrex:audio-studio', open);
    let disposed = false;
    let unlisten: (() => void) | undefined;
    native()?.event?.listen('tagnetic:quit-requested', requestQuit).then(dispose => {
      if (disposed) dispose();
      else unlisten = dispose;
    }).catch(console.error);
    return () => {
      disposed = true;
      unlisten?.();
      document.removeEventListener('tagrex:audio-studio', open);
    };
  });

  async function close() {
    if (!launch) return;
    const { opener, mode } = launch;
    launch = null;
    await tick();
    if (quitAfterStudio) {
      quitAfterStudio = false;
      await quitApp();
      return;
    }
    const target = opener?.isConnected && opener.getClientRects().length
      && opener !== document.body && opener.tabIndex >= -1
      ? opener
      : document.getElementById('ribbon-audio-' + mode);
    target?.focus({ preventScroll: true });
  }
</script>

<IconSprite />
<Workspace />
<UtilityOverlays />
<SettingsPanel />

{#if Studio && launch}
  <Studio bind:this={studio} {launch} onclose={close} onclosecancel={() => { quitAfterStudio = false; }} />
{/if}
{#if loadError}
  <div role="alert" class="toast">{loadError}</div>
{/if}

<Dialog.Root open={quitOpen} onOpenChange={open => { if (!open) keepOpen(); }}>
  <Dialog.Content class="app-quit-dialog" role="alertdialog" showCloseButton={false}
    overlayProps={{ class: 'app-quit-overlay' }} onInteractOutside={event => event.preventDefault()}
    onOpenAutoFocus={event => { event.preventDefault(); document.getElementById('app-keep-open')?.focus(); }}
    onCloseAutoFocus={event => { event.preventDefault(); if (!quitAfterStudio) quitOpener?.focus({ preventScroll: true }); }}
    onEscapeKeydown={event => { event.preventDefault(); event.stopPropagation(); keepOpen(); }}>
    <Dialog.Title>Close TAGnetic?</Dialog.Title>
    <Dialog.Description>{quitFiles ? `${quitFiles} ${quitFiles === 1 ? 'file has' : 'files have'} staged changes across your open folders.` : 'Your current session will end.'}</Dialog.Description>
    {#if quitError}<p class="app-quit-error" role="alert">{quitError}</p>{/if}
    <footer class="app-quit-actions">
      <Button id="app-keep-open" size="sm" onclick={keepOpen} disabled={quitting}>Keep open</Button>
      {#if quitFiles}
        <Button variant="ghost" size="sm" onclick={() => confirmQuit(false)} disabled={quitting}>Discard and quit</Button>
        <Button size="sm" onclick={() => confirmQuit(true)} disabled={quitting}>Keep for next launch</Button>
      {:else}
        <Button variant="ghost" size="sm" onclick={() => confirmQuit(true)} disabled={quitting}>Close TAGnetic</Button>
      {/if}
    </footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  :global(.app-quit-overlay[data-slot="dialog-overlay"]) { z-index:1000; }
  :global(.app-quit-dialog[data-slot="dialog-content"]) {
    z-index:1001; border:1px solid var(--border); border-radius:var(--r-dialog-compact);
    background:var(--panel); color:var(--text); box-shadow:0 18px 56px rgb(0 0 0 / 36%);
  }
  :global(.app-quit-dialog [data-slot="dialog-title"]) { font-size:var(--type-dialog-size); font-weight:var(--fw-strong); }
  :global(.app-quit-dialog [data-slot="dialog-description"]) { color:var(--muted); }
  .app-quit-actions { display:flex; justify-content:flex-end; flex-wrap:wrap; gap:var(--sp-2); }
  .app-quit-error { color:var(--del); }
</style>
