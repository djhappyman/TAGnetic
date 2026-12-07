<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { ArrowUp, ChevronRight, FileMusic, Folder } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button/index.js';
  import * as Popover from '$lib/components/ui/popover/index.js';
  import {
    browseRemote,
    isApprovedRemoteFolder,
    remoteLeaf,
    remoteParent,
    sshDisconnected,
    sshMessage,
    streamRemote,
    type RemoteFolder,
    type RemoteSource,
    type RemoteTrack,
    type StudioFileKind,
  } from '$lib/ssh-workbench';

  type ScanState = { loading: boolean; scanned: number; skipped: number; error?: string };
  let { source, online, active, onFolderPicked, onRows, onDisconnected }: {
    source: RemoteSource;
    online: boolean;
    active: boolean;
    onFolderPicked: (path: string, append: boolean) => void;
    onRows: (tracks: RemoteTrack[], state: ScanState) => void;
    onDisconnected: () => void;
  } = $props();

  let scanPath = '';
  let tracks: RemoteTrack[] = [];
  let stop: (() => void) | undefined;
  let scanGeneration = 0;
  let scanned = 0;
  let skipped = 0;
  let complete = false;
  let showingPrevious = false;

  let chooserOpen = $state(false);
  let anchor = $state<HTMLElement>();
  let chooser = $state<HTMLElement | null>(null);
  let chooserInvoker: HTMLElement | undefined;
  let dialogPortal = $state<HTMLElement>();
  let dialogSelection: ((path: string | null) => void) | undefined;
  let fileSelection: ((paths: string[] | null) => void) | undefined;
  let dialogRoot = $state('');
  let fileRoots = $state.raw<string[]>([]);
  let saveName = $state<string>();
  let fileChoice = $state.raw<{kind: StudioFileKind; multiple: boolean}>();
  let selectedFiles = $state.raw<string[]>([]);
  let files = $state.raw<RemoteFolder[]>([]);
  const validSaveName = $derived(saveName === undefined ||
    (/^[^/\\\u0000-\u001f]+\.cue$/i.test(saveName.trim())));
  let appendFolder = $state(false);
  let browsePath = $state('');
  let folderList = $state<HTMLDivElement>();
  const currentFolder = $derived(remoteLeaf(browsePath));
  const parentPath = $derived(remoteParent(browsePath));
  const parentLabel = $derived.by(() => {
    if (parentPath === browsePath) return '';
    const parts = parentPath.split('/').filter(Boolean);
    if (parts.length > 2) return '…/' + parts.slice(-2).join('/') + '/';
    return parentPath.endsWith('/') ? parentPath : parentPath + '/';
  });
  let folders = $state.raw<RemoteFolder[]>([]);
  let nextOffset = $state<number>();
  let browseLoading = $state(false);
  let browseError = $state('');
  let browseGeneration = 0;

  function cancelScan() {
    scanGeneration++;
    stop?.();
    stop = undefined;
  }

  function resetRows() {
    tracks = [];
    scanned = 0;
    skipped = 0;
  }

  function publishRows(loading: boolean, error?: string) {
    onRows(tracks, { loading, scanned, skipped, ...(error ? { error } : {}) });
  }

  export function startRemoteScan(path: string) {
    if (!isApprovedRemoteFolder(source, path)) return;
    cancelScan();
    const token = scanGeneration;
    showingPrevious = path === scanPath && tracks.length > 0 && (complete || showingPrevious);
    complete = false;
    scanPath = path;
    if (!showingPrevious) resetRows();

    if (!online) {
      publishRows(false, 'Reconnect to scan this folder.');
      return;
    }

    publishRows(true);
    const fail = (failure: unknown) => {
      if (token !== scanGeneration) return;
      stop = undefined;
      publishRows(false, sshMessage(failure));
      if (sshDisconnected(failure)) onDisconnected();
    };

    try {
      stop = streamRemote(source.connectionId, path, event => {
        if (token !== scanGeneration) return;
        if (event.kind === 'failed') { fail(event.error); return; }
        if (event.kind === 'stopped') {
          stop = undefined;
          publishRows(false);
          return;
        }
        if (showingPrevious && (event.files.length || event.done)) {
          tracks = [];
          showingPrevious = false;
        }
        tracks.push(...event.files);
        scanned = event.scanned;
        skipped = event.skipped;
        complete = event.done;
        if (complete) stop = undefined;
        publishRows(!complete);
      }, fail);
    } catch (failure) {
      fail(failure);
    }
  }

  export function clearRemoteView() {
    cancelScan();
    scanPath = '';
    complete = false;
    showingPrevious = false;
    resetRows();
    changeChooser(false);
    publishRows(false);
  }

  async function browse(path: string, offset?: number, focusList = false) {
    if (!online || !isApprovedRemoteFolder(source, path) || !insideDialogRoot(path)) return;
    const token = ++browseGeneration;
    browsePath = path;
    browseLoading = true;
    browseError = '';
    if (offset === undefined) {
      if (folderList) folderList.scrollTop = 0;
      folders = [];
      files = [];
      nextOffset = undefined;
    }
    try {
      const page = await browseRemote(source.connectionId, path, offset, fileChoice?.kind);
      if (token !== browseGeneration) return;
      folders = [...folders, ...page.folders.filter(folder => isApprovedRemoteFolder(source, folder.path) && insideDialogRoot(folder.path))];
      files = [...files, ...(page.files ?? []).filter(file => isApprovedRemoteFolder(source, file.path) && insideDialogRoot(file.path))];
      nextOffset = page.nextOffset ?? undefined;
    } catch (failure) {
      if (token !== browseGeneration) return;
      browseError = sshMessage(failure);
      if (sshDisconnected(failure)) onDisconnected();
    } finally {
      if (token === browseGeneration) {
        browseLoading = false;
        if (focusList) {
          await tick();
          if (token === browseGeneration && document.activeElement === document.body) {
            (folderList?.querySelector<HTMLElement>('.remote-folder') ?? chooser?.querySelector<HTMLElement>('.remote-parent'))?.focus();
          }
        }
      }
    }
  }

  function changeChooser(open: boolean) {
    if (open === chooserOpen) return;
    chooserOpen = open;
    if (!open) {
      browseGeneration++;
      browseLoading = false;
      const finish = dialogSelection;
      const finishFiles = fileSelection;
      dialogSelection = undefined;
      fileSelection = undefined;
      dialogRoot = '';
      fileRoots = [];
      dialogPortal = undefined;
      saveName = undefined;
      fileChoice = undefined;
      selectedFiles = [];
      files = [];
      finish?.(null);
      finishFiles?.(null);
    }
  }

  function visibleElement(element: Element | null): HTMLElement | undefined {
    return element instanceof HTMLElement && element.getClientRects().length ? element : undefined;
  }

  export function closeFolderChooser() { changeChooser(false); }

  export function openFolderChooser(append = false, currentPath = '') {
    if (!online) return;
    if (chooserOpen && append === appendFolder) {
      changeChooser(false);
      return;
    }
    const action = visibleElement(document.getElementById('lib-action'));
    chooserInvoker = visibleElement(document.activeElement) ?? action;
    anchor = visibleElement(document.getElementById('root-field')) ?? action ?? chooserInvoker
      ?? visibleElement(document.getElementById('dock-module-files'));
    if (!anchor) return;
    appendFolder = append;
    changeChooser(true);

    if (isApprovedRemoteFolder(source, currentPath)) void browse(currentPath);
    else if (source.hello.roots.length === 1) void browse(source.hello.roots[0]);
    else browsePath = '';
  }

  function insideDialogRoot(path: string) {
    const inside = (root: string) => path === root || path.startsWith(root.replace(/\/$/, '') + '/');
    return !dialogRoot || (fileRoots.length ? fileRoots.some(inside) : inside(dialogRoot));
  }

  export function pickDialogFolder(root: string, currentPath: string, defaultName?: string, peers: string[] = []) {
    const invoker = visibleElement(document.activeElement);
    const container = invoker?.closest<HTMLElement>('[data-slot="dialog-content"]');
    if (!online || !invoker) return Promise.resolve(null);
    changeChooser(false);
    chooserInvoker = anchor = invoker;
    appendFolder = false;
    dialogPortal = container ?? undefined;
    dialogRoot = root;
    if (peers.length) fileRoots = [...new Set([root, ...peers])];
    saveName = defaultName;
    const selection = new Promise<string | null>(resolve => { dialogSelection = resolve; });
    changeChooser(true);
    void browse(insideDialogRoot(currentPath) && isApprovedRemoteFolder(source, currentPath) ? currentPath : root);
    return selection;
  }

  export function pickDialogFiles(root: string, currentPath: string, kind: StudioFileKind, multiple: boolean, peers: string[] = []) {
    const studio = visibleElement(document.querySelector('.audio-split-dialog[data-state="open"]'));
    const focused = visibleElement(document.activeElement);
    const invoker = focused && studio?.contains(focused) ? focused : studio?.querySelector<HTMLElement>('#audio-split-title');
    if (!active || !online || !invoker) return Promise.resolve(null);
    changeChooser(false);
    chooserInvoker = anchor = invoker;
    dialogPortal = studio;
    dialogRoot = root;
    fileRoots = [...new Set([root, ...peers])];
    fileChoice = {kind, multiple};
    const selection = new Promise<string[] | null>(resolve => { fileSelection = resolve; });
    changeChooser(true);
    void browse(insideDialogRoot(currentPath) && isApprovedRemoteFolder(source, currentPath) ? currentPath : root);
    return selection;
  }

  function selectFile(path: string) {
    if (!online || !fileChoice || !insideDialogRoot(path) || !isApprovedRemoteFolder(source, path)) return;
    if (!fileChoice.multiple) {
      selectedFiles = [path];
      return;
    }
    selectedFiles = selectedFiles.includes(path) ? selectedFiles.filter(selected => selected !== path) : [...selectedFiles, path];
  }

  function confirmFiles() {
    if (!active || !online || !selectedFiles.length || !fileSelection) return;
    const done = fileSelection;
    const selection = selectedFiles;
    fileSelection = undefined;
    changeChooser(false);
    done(selection);
  }

  function browseParent() {
    const parent = remoteParent(browsePath);
    if (dialogRoot && fileRoots.length <= 1 && (parent === browsePath || !insideDialogRoot(parent))) return;
    if (parent !== browsePath && isApprovedRemoteFolder(source, parent) && insideDialogRoot(parent)) {
      void browse(parent);
    } else {
      browseGeneration++;
      browsePath = '';
      browseLoading = false;
    }
  }

  function pickFolder() {
    if (browseLoading || browseError || !validSaveName || !isApprovedRemoteFolder(source, browsePath)) return;
    const finish = dialogSelection;
    const path = saveName === undefined ? browsePath : browsePath.replace(/\/$/, '') + '/' + saveName.trim();
    dialogSelection = undefined;
    changeChooser(false);
    if (finish) finish(path);
    else onFolderPicked(browsePath, appendFolder);
  }

  function restoreChooserFocus(event: Event) {
    event.preventDefault();
    if (document.activeElement === document.body || chooser?.contains(document.activeElement)) {
      chooserInvoker?.focus({ preventScroll: true });
    }
  }

  onDestroy(() => {
    dialogSelection?.(null);
    fileSelection?.(null);
    cancelScan();
    browseGeneration++;
  });
</script>

{#snippet folderRow(path: string, name: string)}
  <button class="remote-folder tk-menu-item" type="button" onclick={(event) => browse(path, undefined, event.detail === 0)}>
    <Folder size={16} aria-hidden="true" />
    <span>{name}</span>
    <ChevronRight size={14} aria-hidden="true" />
  </button>
{/snippet}

<Popover.Root open={active && chooserOpen} onOpenChange={changeChooser}>
  <Popover.Content
    bind:ref={chooser}
    customAnchor={anchor}
    portalProps={dialogPortal ? { to: dialogPortal } : undefined}
    class="controller-popover-content remote-chooser"
    align="start"
    role="dialog"
    aria-label={fileChoice ? 'Choose files on the server' : 'Browse remote folders'}
    onCloseAutoFocus={restoreChooserFocus}
  >
    <div class="remote-browser-top">
      {#if browsePath}
        <button class="remote-parent" type="button" aria-label="Parent folder" title="Parent folder" disabled={!!dialogRoot && fileRoots.length <= 1 && (parentPath === browsePath || !insideDialogRoot(parentPath))} onclick={browseParent}>
          <ArrowUp size={16} aria-hidden="true" />
        </button>
        <div class="remote-location" title={browsePath}>
          {#if parentLabel}<span class="remote-location-parent">{parentLabel}</span>{/if}
          <span class="remote-location-name">{currentFolder}</span>
        </div>
      {:else}
        <span class="remote-location-name">Available folders</span>
      {/if}
    </div>

    <div class="remote-folder-list" bind:this={folderList}>
      {#if browsePath}
        {#each folders as folder (folder.path)}
          {@render folderRow(folder.path, folder.name)}
        {/each}
        {#each files as file (file.path)}
          <button class="remote-folder tk-menu-item" type="button" aria-pressed={selectedFiles.includes(file.path)} onclick={() => selectFile(file.path)}>
            <FileMusic size={16} aria-hidden="true" />
            <span>{file.name}</span>
          </button>
        {/each}
        {#if browseError}
          <p class="remote-folder-message remote-error" role="alert">{browseError}</p>
        {:else if browseLoading}
          <p class="remote-folder-message" role="status">{fileChoice ? 'Loading files…' : 'Loading folders…'}</p>
        {:else if nextOffset !== undefined}
          <button class="remote-folder remote-more tk-menu-item" type="button" onclick={() => browse(browsePath, nextOffset)}>{fileChoice ? 'Load more entries' : 'Load more folders'}</button>
        {:else if !folders.length && !files.length}
          <p class="remote-folder-message">{fileChoice ? 'No matching files or subfolders' : 'No subfolders'}</p>
        {/if}
      {:else}
        {#each (fileRoots.length ? fileRoots : source.hello.roots) as root (root)}
          {@render folderRow(root, root)}
        {:else}
          <p class="remote-folder-message">There are no folders available on this server.</p>
        {/each}
      {/if}
    </div>

    {#if saveName !== undefined}
      <label class="remote-save-name">
        CUE filename
        <input type="text" bind:value={saveName} spellcheck="false" onkeydown={(event) => {
          if (event.key === 'Enter') { event.preventDefault(); pickFolder(); }
        }} />
      </label>
    {/if}

    <div class="remote-chooser-actions">
      <button class="remote-cancel" type="button" onclick={() => changeChooser(false)}>Cancel</button>
      {#if fileChoice}
        <Button size="sm" onclick={confirmFiles} disabled={!online || !selectedFiles.length}>
          {selectedFiles.length > 1 ? `Choose ${selectedFiles.length} files` : 'Choose file'}
        </Button>
      {:else if browsePath}
        <Button size="sm" onclick={pickFolder} disabled={!!browseError || browseLoading || !online || !validSaveName}>
          {saveName !== undefined ? 'Save CUE' : dialogRoot ? 'Choose this folder' : appendFolder ? 'Add this folder' : 'Open this folder'}
        </Button>
      {/if}
    </div>
  </Popover.Content>
</Popover.Root>

<style>
  .remote-save-name {
    display: grid;
    gap: var(--sp-1);
  }

  .remote-save-name input {
    box-sizing: border-box;
    width: 100%;
  }

  :global(.remote-chooser.controller-popover-content) {
    width: min(440px, calc(100vw - 16px));
    max-height: min(440px, var(--bits-popover-content-available-height, calc(100dvh - 16px)));
    gap: var(--sp-2);
  }
  .remote-browser-top {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--sp-2);
    min-height: 36px;
    padding: var(--sp-1) var(--sp-2);
    border-radius: var(--r-menu-item);
    background: var(--panel);
  }
  .remote-parent {
    display: grid;
    flex: none;
    place-items: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: var(--r-compact);
    background: transparent;
    color: var(--muted);
  }
  .remote-location { display: flex; align-items: baseline; min-width: 0; line-height: var(--lh-tight); }
  .remote-location-parent, .remote-location-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .remote-location-parent {
    max-width: 48%;
    color: var(--muted);
    font-size: var(--type-help-size);
  }
  .remote-location-name { font-weight: var(--fw-semibold, 600); }
  .remote-folder-list {
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    overscroll-behavior: contain;
    scrollbar-gutter: stable;
    scrollbar-width: thin;
    scrollbar-color: var(--border) transparent;
    padding-block-end: var(--sp-2);
    mask-image: linear-gradient(to bottom, #000 0, #000 calc(100% - var(--sp-2)), transparent 100%);
  }
  .remote-folder {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    width: 100%;
    min-height: 32px;
    padding: var(--sp-1) var(--sp-2);
    border-radius: var(--r-menu-item);
    font-size: var(--type-body-size);
  }
  .remote-folder span { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .remote-folder :global(svg) { flex: none; color: var(--muted); }
  .remote-folder:hover, .remote-parent:hover {
    background: var(--row-hover);
    color: var(--text);
  }
  .remote-folder[aria-pressed="true"] { background: var(--row-sel); color: var(--text); }
  .remote-folder:focus-visible, .remote-parent:focus-visible, .remote-cancel:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .remote-more, .remote-folder-message { color: var(--muted); }
  .remote-folder-message { margin: 0; padding: var(--sp-2); }
  .remote-error { color: var(--del); }
  .remote-chooser-actions {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: var(--sp-1);
    padding-inline: var(--sp-1);
  }
  .remote-cancel {
    min-height: 28px;
    padding: 0 var(--sp-2);
    border: 0;
    border-radius: var(--r-compact);
    background: transparent;
    color: var(--muted);
    font: inherit;
  }
  .remote-cancel:hover { color: var(--text); }
  @media (prefers-reduced-motion: no-preference) {
    .remote-folder, .remote-parent { transition: background-color 120ms ease-out, color 120ms ease-out; }
  }
</style>
