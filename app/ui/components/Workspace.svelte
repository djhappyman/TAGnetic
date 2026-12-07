<script lang="ts">
  import PatternInput from './PatternInput.svelte';
  import { onMount, tick } from 'svelte';
  import { t } from '../js/i18n.js';
  import { FolderOpen, FolderPlus, Undo2, Redo2, ListChecks, ListX, ArrowDown, ArrowUp, Group, ChevronDown, PanelRightOpen, PanelRightClose } from '@lucide/svelte';
  import FileCommandToolbar from './FileCommandToolbar.svelte';
  import RibbonTools from './RibbonTools.svelte';
  import RemoteConnectionMenu from './RemoteConnectionMenu.svelte';
  import RemoteWorkbench from './RemoteWorkbench.svelte';
  import { disconnectRemote, type RemoteSource } from '$lib/ssh-workbench';
  import { previewSshAppearance } from '../js/prefs.js';
  import { beginWorkspaceSourceSwitch, isSourceSwitchBlocked, setRemoteWorkspaceActive, showWorkspaceSource, pickWorkspaceFolder, publishWorkspaceRows, markWorkspaceDisconnected, prepareWorkspaceSourceSwitch, crossfadeWorkspaceSource } from '../js/workspace-source.js';
  import AgentActivity from './AgentActivity.svelte';
  import { subscribeWorkspaceState, setWorkspaceMode, setWorkspaceSubtab, type WorkspaceMode, type WorkspaceSubtab } from '$lib/workspace-state';
  import DockWorkspace from './DockWorkspace.svelte';
  import CompactPlayer from './CompactPlayer.svelte';
  import DockModule from './DockModule.svelte';
  import type { WorkspaceLayout } from '$lib/workspace-layout';
  import FilterPanel from './FilterPanel.svelte';
  import QueryChips from './QueryChips.svelte';
  import QueryFeedback from './QueryFeedback.svelte';
  import DuplicateScanControls from './DuplicateScanControls.svelte';
  import ImportFields from './ImportFields.svelte';
  import OnlineSearchInput from './OnlineSearchInput.svelte';
  import NativeCheckbox from './controls/NativeCheckbox.svelte';
  import NativeSlider from './controls/NativeSlider.svelte';
  import * as Tabs from '$lib/components/ui/tabs/index.js';
  import { cn } from '$lib/utils.js';
  import { Tabs as NavigationTabs, TabsList as NavigationList, TabsTab as NavigationTab } from '@ui-sdk/svelte/tabs';
  import * as Table from '$lib/components/ui/table/index.js';
  import { Button } from '$lib/components/ui/button/index.js';
  import { Input } from '$lib/components/ui/input/index.js';
  import { Textarea } from '$lib/components/ui/textarea/index.js';
  import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select/index.js';
  let exportNameIsPattern = $state(false);
  function exportPatternMode(node: HTMLElement) {
    const update = (event: Event) => { exportNameIsPattern = !!(event as CustomEvent).detail; };
    node.addEventListener('pattern:enabled', update);
    return () => node.removeEventListener('pattern:enabled', update);
  }
  let dock = $state<WorkspaceLayout>();
  let mode = $state<WorkspaceMode>('tagger');
  let subtab = $state<WorkspaceSubtab>('online');
  // Crossing Duplicates resets the library query, so tool arrows move focus only.
  const primaryTab = $derived(mode === 'tagger' && subtab === 'online' ? 'online' : mode);
  function changePrimaryTab(value: string) {
    if (value === 'online') {
      setWorkspaceSubtab('online');
      changeTab('tagger');
    } else {
      if (value === 'tagger' && subtab === 'online') setWorkspaceSubtab('editor');
      changeTab(value);
    }
  }
  // Narrow windows show one working pane at a time. Dock modules stay mounted, so
  // a cell edit, staged field or scroll position survives the switch.
  let sidebarClosed = $state(false);
  function setSidebarClosed(value: boolean, persist = true) {
    sidebarClosed = value;
    document.body.classList.toggle('panel-collapsed', value);
    if (value) { if (dock?.snapshot().compact) dock.reveal('files'); document.getElementById('panel-toggle')?.focus({preventScroll:true}); }
    if (persist) try { localStorage.setItem('tagrex.sidebarCollapsed', value ? '1' : '0'); } catch { /* Session-only preference. */ }
  }
  onMount(() => {
    try { setSidebarClosed(localStorage.getItem('tagrex.sidebarCollapsed') === '1', false); } catch { /* Open by default. */ }
  });
  function toggleSidebar() {
    const closed = !sidebarClosed;
    setSidebarClosed(closed);
    if (!closed && dock?.snapshot().compact) dock.reveal('inspector');
  }
  let moreOpen = $state(false);
  let applying = $state(false);
  let remoteSource = $state.raw<RemoteSource | null>(null);
  let connections = $state.raw<{ source: RemoteSource; online: boolean }[]>([]);
  let adapters = $state<Record<number, ReturnType<typeof RemoteWorkbench>>>({});
  const remoteOnline = $derived(connections.some(entry => entry.source.connectionId === remoteSource?.connectionId && entry.online));
  let switchingSource = false;
  const switchBlockedMessage = 'Finish the open task before switching music sources.';

  async function switchSource(next: RemoteSource | null) {
    if (switchingSource) throw new Error('A workspace switch is already in progress.');
    if (isSourceSwitchBlocked()) {
      throw new Error(switchBlockedMessage);
    }
    if (next?.connectionId === remoteSource?.connectionId) return;
    const replaced = connections.find(entry => next && entry.source.profile.id === next.profile.id &&
      entry.source.connectionId !== next.connectionId);
    const releaseSource = beginWorkspaceSourceSwitch();
    switchingSource = true;
    try {
      let blocked = false;
      // The player belongs to the source being left. Keep the current source
      // visible if the native transport cannot confirm it has stopped.
      await prepareWorkspaceSourceSwitch();
      const update = async () => {
        if (isSourceSwitchBlocked()) {
          blocked = true;
          return;
        }
        setRemoteWorkspaceActive(Boolean(next));
        if (next && !connections.some(entry => entry.source.connectionId === next.connectionId)) {
          connections = [...connections, { source: next, online: true }];
        } else if (next) {
          connections = connections.map(entry => entry.source.connectionId === next.connectionId ? { ...entry, source:next } : entry);
        }
        remoteSource = next;
        previewSshAppearance(next?.profile ?? null);
        await tick();
        showWorkspaceSource(next, next ? adapters[next.connectionId] : undefined);
      };
      await crossfadeWorkspaceSource(update);
      if (blocked) throw new Error(switchBlockedMessage);
    } finally {
      switchingSource = false;
      releaseSource();
    }
    if (replaced) {
      const id = replaced.source.connectionId;
      connections = connections.filter(entry => entry.source.connectionId !== id);
      delete adapters[id];
      void disconnectRemote(id).catch(() => {});
    }
  }

  onMount(() => {
    const disconnected = (event: Event) => {
      const id = (event as CustomEvent<number>).detail;
      connections = connections.map(entry => entry.source.connectionId === id ? { ...entry, online: false } : entry);
    };
    document.addEventListener('tagrex:remote-disconnected', disconnected);
    return () => {
      document.removeEventListener('tagrex:remote-disconnected', disconnected);
      for (const { source } of connections) void disconnectRemote(source.connectionId).catch(() => {});
      setRemoteWorkspaceActive(false);
      previewSshAppearance(null);
    };
  });
  let generatorJob = $state<'transform' | 'number' | 'sides'>('transform');
  function attachPaneRouting(node: HTMLElement) {
    const onClick = (event: MouseEvent) => {
      // Choosing a tool is a deliberate edit/search move: on a narrow window it
      // reveals that tool instead of leaving it below an unusable table slice.
      if ((event.target as Element).closest('.mode-tab')) { setSidebarClosed(false); dock?.reveal('inspector'); }
      if ((event.target as Element).closest('#gen-job-transform')) showTransformations();
    };
    const revealModule = (event: Event) => {
      const module = (event as CustomEvent<string>).detail;
      if (module === 'transformations') { showTransformations(); return; }
      if (module !== 'files') setSidebarClosed(false);
      dock?.reveal(module);
    };
    node.addEventListener('click', onClick);
    document.addEventListener('tagrex:reveal-module', revealModule);
    return () => { node.removeEventListener('click', onClick); document.removeEventListener('tagrex:reveal-module', revealModule); };
  }
  // Keep the permanent player below the file pane without moving its native
  // controls into a dock module (which can be hidden in the compact layout).
  function selectionSummarySpacing(node: HTMLElement) {
    const pane = node.closest<HTMLElement>('.files-col');
    let previous = 0;
    const resize = new ResizeObserver(() => {
      const height = node.offsetHeight;
      if (height === previous) return;
      previous = height;
      pane?.style.setProperty('--selection-summary-space', `${height + 16}px`);
    });
    resize.observe(node);
    return () => resize.disconnect();
  }
  // The overflow panel stays in the DOM so the controller-owned buttons inside
  // keep their stable IDs. They are inert while closed rather than destroyed.
  $effect(() => {
    if (!moreOpen) return;
    const onPointer = (event: PointerEvent) => {
      const target = event.target as Element | null;
      if (target?.closest('#more-panel, #more-btn, .col-menu')) return;
      moreOpen = false;
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      if (moreOpen) { moreOpen = false; requestAnimationFrame(() => document.getElementById('more-btn')?.focus()); }
    };
    document.addEventListener('pointerdown', onPointer, true);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', onPointer, true);
      document.removeEventListener('keydown', onKey);
    };
  });
  function openPanel() {
    moreOpen = !moreOpen;
    if (!moreOpen) return;
    requestAnimationFrame(() => {
      document.getElementById('more-panel')?.querySelector<HTMLElement>('button:not([hidden]), input, select')?.focus();
    });
  }
  onMount(() => {
    const bar = document.getElementById('diff-actionbar');
    if (!bar) return;
    const sync = () => { applying = bar.classList.contains('applying'); };
    const observer = new MutationObserver(sync);
    observer.observe(bar, { attributes:true, attributeFilter:['class'] });
    sync();
    return () => observer.disconnect();
  });
  onMount(() => subscribeWorkspaceState(next => {
    mode = next.mode;
    subtab = next.subtab;
  }));
  function showTransformations() {
    setWorkspaceSubtab('editor');
    changeTab('tagger');
  }
  function changeTab(value: string, isSubtab = false) {
    if (isSubtab) setWorkspaceSubtab(value);
    else {
      setWorkspaceMode(value);
      setSidebarClosed(false);
      dock?.reveal('inspector');
    }
  }

</script>
<div class="controller-tabs-layout" {@attach attachPaneRouting}>
<Tabs.Root bind:value={mode} class="controller-tabs-root" onValueChange={(value) => changeTab(value)}>

<header class="topbar" data-tauri-drag-region>
  <div class="topbar-main" data-tauri-drag-region>
    <RemoteConnectionMenu source={remoteSource} online={remoteOnline} {connections} onSelect={switchSource} />

    <NavigationTabs value={primaryTab} activation="manual" onValueChange={(value) => { if (value) changePrimaryTab(value); }} class="primary-navigation">
    <NavigationList class={cn(Tabs.tabsListVariants({}), "mode-tabs")} data-slot="tabs-list" data-variant="default" aria-label="Tools">
      <NavigationTab value="tagger">
{#snippet render({ props })}
<Button {...props} data-slot="button" variant="ghost" size="sm" class="mode-tab" id="workspace-tags-tab" aria-controls="panel-tagger" data-mode="tagger" data-i18n-title="mode.tagger.title" title="Edit tags manually and manage cover art" data-i18n-aria-label="mode.tagger.label" aria-label="Tags"><svg class="ico"><use href="#i-tag"/></svg><span class="lbl" data-i18n="mode.tagger.label">Tags</span></Button>
{/snippet}
</NavigationTab>
      <NavigationTab value="online">
{#snippet render({ props })}
<Button {...props} data-slot="button" variant="ghost" size="sm" class="mode-tab" id="workspace-online-tab" aria-controls="panel-tagger" data-mode="online" data-i18n-title="inspector.onlineHeading" title="Find a release" data-i18n-aria-label="tagger.online" aria-label="Online"><svg class="ico"><use href="#i-search"/></svg><span class="lbl" data-i18n="tagger.online">Online</span></Button>
{/snippet}
</NavigationTab>
      <NavigationTab value="renamer">
{#snippet render({ props })}
<Button {...props} data-slot="button" variant="ghost" size="sm" class="mode-tab" id="workspace-renamer-tab" aria-controls="panel-renamer" data-mode="renamer" data-i18n-title="mode.renamer.title" title="Rename files and move them into folders" data-i18n-aria-label="mode.renamer.label" aria-label="Rename"><svg class="ico"><use href="#i-rename"/></svg><span class="lbl" data-i18n="mode.renamer.label">Rename</span></Button>
{/snippet}
</NavigationTab>
      <NavigationTab value="deduplicator">
{#snippet render({ props })}
<Button {...props} data-slot="button" variant="ghost" size="sm" class="mode-tab" id="query-mode-toggle" aria-controls="panel-deduplicator" aria-pressed={mode === 'deduplicator'} data-mode="deduplicator" data-i18n-title="mode.deduplicator.title" title="Find likely duplicate files in the open library" data-i18n-aria-label="mode.deduplicator.label" aria-label="Duplicates"><svg class="ico"><use href="#i-dedup"/></svg><span class="lbl" data-i18n="mode.deduplicator.label">Duplicates</span></Button>
{/snippet}
</NavigationTab>
      <NavigationTab value="exporter">
{#snippet render({ props })}
<Button {...props} data-slot="button" variant="ghost" size="sm" class="mode-tab" id="workspace-exporter-tab" aria-controls="panel-exporter" data-mode="exporter" data-i18n-title="mode.exporter.title" title="Export playlists, tables, and reports" data-i18n-aria-label="mode.exporter.label" aria-label="Export"><svg class="ico"><use href="#i-export"/></svg><span class="lbl" data-i18n="mode.exporter.label">Export</span></Button>
{/snippet}
</NavigationTab>
    </NavigationList>
    </NavigationTabs>
    <FilterPanel>
      <div class="filter-ctl field is-empty">
        <span class="query-mode-label" aria-hidden="true"><svg class="ico"><use href="#i-search"/></svg></span>
        <QueryChips />
        <Input id="filter" type="search" placeholder="Start typing…" aria-label="Search files" spellcheck="false" />
        <div class="field-tools">
          <Button variant="ghost" size="icon-sm" id="filter-clear" class="icon field-clear" type="button" data-i18n-title="toolbar.clearFilter" title="Clear the filter" data-i18n-aria-label="toolbar.clearFilter" aria-label="Clear the filter"><svg class="ico"><use href="#i-close"/></svg></Button>
      <div class="filter-presets">
        <div class="col-picker">
          <Button variant="ghost" size="icon-sm" id="presets-btn" class="tray-action" data-i18n-title="toolbar.presetsTitle" title="Save and reuse filter and sort presets" data-i18n-aria-label="toolbar.presets" aria-label="Filter and sort presets"><svg class="ico"><use href="#i-presets"/></svg></Button>
          <div id="presets-menu" class="col-menu" hidden></div>
        </div>
      </div>
        </div>
      </div>
      {#if mode !== 'deduplicator'}<QueryFeedback />{/if}
    </FilterPanel>
    <div class="topbar-actions" data-tauri-drag-region>
    <span id="update-pill" class="update-pill" hidden>
      <Button variant="outline" size="sm" id="update-open" class="update-open" type="button"></Button>
      <Button variant="ghost" size="icon-sm" id="update-notes" class="update-notes icon" type="button" hidden data-i18n-title="update.notes" title="What's new in this version" data-i18n-aria-label="update.notes" aria-label="What's new in this version"><svg class="ico"><use href="#i-doc"/></svg></Button>
      <Button variant="ghost" size="icon-sm" id="update-skip" class="update-skip icon" type="button" data-i18n-title="update.skip" title="Don't tell me about this version" data-i18n-aria-label="update.skip" aria-label="Don't tell me about this version"><svg class="ico"><use href="#i-close"/></svg></Button>
    </span>

    <AgentActivity />
    <Button variant="ghost" size="icon-sm" id="settings-open" class="icon gear" data-i18n-title="topbar.settings" title="Settings" data-i18n-aria-label="topbar.settings" aria-label="Settings"><svg class="ico"><use href="#i-settings"/></svg></Button>
    <Button variant="ghost" size="icon-sm" id="panel-toggle" class="icon" aria-expanded={!sidebarClosed} aria-controls="mode-col" disabled={applying} onclick={toggleSidebar} data-i18n-title={sidebarClosed ? 'topbar.expandPanelTitle' : 'topbar.collapsePanelTitle'} title={t(sidebarClosed ? 'topbar.expandPanelTitle' : 'topbar.collapsePanelTitle')} data-i18n-aria-label={sidebarClosed ? 'topbar.expandPanel' : 'topbar.collapsePanel'} aria-label={t(sidebarClosed ? 'topbar.expandPanel' : 'topbar.collapsePanel')}>{#if sidebarClosed}<PanelRightOpen class="ico" size={17}/>{:else}<PanelRightClose class="ico" size={17}/>{/if}</Button>
    </div>
  </div>
  <!-- Legacy controller targets stay mounted during ribbon iteration. -->
  <div hidden inert aria-hidden="true">
    <Button variant="ghost" size="sm" id="detect-bpm" class="toolbar-command search-toggle" title="Detect BPM" aria-label="Detect BPM"><svg class="ico glyph-search"><use href="#i-metronome"/></svg><svg class="ico glyph-stop"><use href="#i-stop"/></svg><span class="tray-label" data-i18n="toolbar.bpmShort">BPM</span></Button>

    <div class="toolbar-overflow">
      <Button id="more-btn" variant="ghost" size="icon-sm" class="toolbar-trigger" aria-expanded={moreOpen} aria-controls="more-panel" onclick={openPanel} data-i18n-aria-label="toolbar.more" aria-label="More"><svg class="ico"><use href="#i-more"/></svg></Button>
      <div id="more-panel" class={['toolbar-panel more-panel', { open: moreOpen }]} role="group" aria-label="Selection actions" data-i18n-aria-label="toolbar.morePanel" aria-hidden={!moreOpen} inert={!moreOpen}>
        <div class="tray-row transform-row">
          <Button variant="ghost" size="sm" id="transform-btn" class="tray-action" data-i18n-title="toolbar.transformTitle" title="Rules to run on the values this panel produces" data-i18n-aria-label="toolbar.transform" aria-label="Transform values"><svg class="ico"><use href="#i-wand"/></svg><span class="tray-label" data-i18n="toolbar.transform">Transform values</span></Button>
        </div>

        <div class="tray-row">
          <Button variant="ghost" size="sm" id="clear-tags" class="tray-action danger" data-i18n-title="toolbar.clearTagsTitle" title="Clears text tags on the selected files. Cover art and DJ cue points are kept. Previewed before anything is written." data-i18n-aria-label="toolbar.clearTags" aria-label="Clear text tags on the selected files"><svg class="ico"><use href="#i-eraser"/></svg><span class="tray-label" data-i18n="editor.clearTags">Clear tags</span></Button>
        </div>
      </div>
    </div>

  </div>
</header>

<main class="workarea">

  <DockWorkspace bind:controller={dock} drawer closed={sidebarClosed}>
  <DockModule moduleId="files" title="Files" defaultArea="left" headerless movable={false}>
  <div class="ribbon-strip">
  <FileCommandToolbar>
    <div class="ribbon-group" role="group" aria-label="Folders">
      <Button id="ribbon-open-folder" variant="ghost" size="icon-sm" class="icon ribbon-command" title="Open folder" aria-label="Open folder" disabled={applying}><FolderOpen class="ico" size={17} strokeWidth={1.7} /></Button>
      <Button id="ribbon-add-folder" variant="ghost" size="icon-sm" class="icon ribbon-command" title="Add folder to the current list" aria-label="Add folder" disabled={applying}><FolderPlus class="ico" size={17} strokeWidth={1.7} /></Button>
    </div>
    <div class="ribbon-group" role="group" aria-label="History">
      <span class="ribbon-divider" aria-hidden="true"></span>
    <Button variant="ghost" size="icon-sm" id="undo" class="icon ribbon-command" disabled data-i18n-title="topbar.undo" title="Undo the last applied batch" data-i18n-aria-label="topbar.undo" aria-label="Undo the last applied batch"><Undo2 class="ico" size={17} strokeWidth={1.7} /></Button>
    <Button variant="ghost" size="icon-sm" id="redo" class="icon ribbon-command" disabled data-i18n-title="topbar.redo" title="Redo the last undone batch" data-i18n-aria-label="topbar.redo" aria-label="Redo the last undone batch"><Redo2 class="ico" size={17} strokeWidth={1.7} /></Button>
    </div>
    <div class="ribbon-group" role="group" aria-label="Selection">
      <span class="ribbon-divider" aria-hidden="true"></span>
      <Button id="ribbon-select-all" variant="ghost" size="icon-sm" class="icon ribbon-command" title="Select all listed files" aria-label="Select all listed files" disabled><ListChecks class="ico" size={17} strokeWidth={1.7} /></Button>
      <Button id="ribbon-clear-selection" variant="ghost" size="icon-sm" class="icon ribbon-command" title="Clear selection" aria-label="Clear selection" disabled><ListX class="ico" size={17} strokeWidth={1.7} /></Button>
    </div>
    <div class="ribbon-group" role="group" aria-label="File order">
      <span class="ribbon-divider" aria-hidden="true"></span>
      <Button id="ribbon-move-down" variant="ghost" size="icon-sm" class="icon ribbon-command" title="Move selected files down within their group" aria-label="Move selected files down" disabled><ArrowDown class="ico" size={17} strokeWidth={1.7} /></Button>
      <Button id="ribbon-move-up" variant="ghost" size="icon-sm" class="icon ribbon-command" title="Move selected files up within their group" aria-label="Move selected files up" disabled><ArrowUp class="ico" size={17} strokeWidth={1.7} /></Button>
    </div>
    <div class="ribbon-group" role="group" aria-label="List organisation">
      <span class="ribbon-divider" aria-hidden="true"></span>
      <div class="col-picker group-ctl">
        <Button id="group-btn" variant="ghost" size="icon-sm" class="icon ribbon-command ribbon-menu-trigger" title="Group files" aria-label="Group files" aria-expanded="false" aria-controls="group-menu"><Group class="ico" size={17} strokeWidth={1.7} /><ChevronDown class="ribbon-chevron" size={10} /></Button>
        <Button variant="ghost" size="icon-sm" id="toggle-groups" class="icon ribbon-command" hidden data-i18n-title="toolbar.collapseGroups" title="Collapse every group" data-i18n-aria-label="toolbar.collapseGroups" aria-label="Collapse every group"><svg class="ico"><use href="#i-collapse-all"/></svg></Button>
        <div id="group-menu" class="col-menu" hidden></div>
      </div>

    </div>
    <RibbonTools />
  </FileCommandToolbar>
  </div>
  <section class="files-col">
    <div class="file-view-tabs" role="tablist" aria-label="File views" data-i18n-aria-label="staging.views">
      <div id="folder-tab-strip" class="folder-tab-strip" role="presentation">
        <Button id="files-tab" variant="ghost" size="sm" class="folder-tab-button" role="tab" aria-selected="true" aria-controls="files-view" aria-labelledby="files-tab-label" aria-describedby="status-sel"><span id="files-tab-label" class="folder-tab-label">Files</span><span class="files-tab-counts" aria-hidden="true"><span id="files-total-count">0</span></span><span id="status-sel" class="sr-only"></span></Button>
      </div>
      <Button id="folder-tab-add" variant="ghost" size="icon-sm" type="button" data-i18n-aria-label="staging.openFolderTab" aria-label="Open a folder tab" data-i18n-title="staging.openFolderTab" title="Open a folder tab"><svg class="ico" aria-hidden="true"><use href="#i-plus"/></svg></Button>
      <Button id="staged-tab" variant="ghost" size="sm" type="button" class="folder-tab-button staged-view-tab" role="tab" aria-selected="false" aria-controls="files-view" tabindex={-1}><span data-i18n="staging.tab">Staged</span><span id="staged-tab-count" class="staged-tab-count"></span></Button>
    </div>
    <div class="library-header">
      <div class="lib">

        <div id="root-field" class="field">
          <Button variant="ghost" size="icon-sm" id="lib-action" class="icon" data-i18n-title="topbar.chooseFolder" title="Choose a folder to open" data-i18n-aria-label="topbar.chooseFolder" aria-label="Choose a folder to open"><svg class="ico"><use id="lib-action-glyph" href="#i-folder"/></svg></Button>
          <div id="root-box" class="path">
            <Button variant="ghost" size="sm" id="root-display" class="path-open field-value" type="button" data-i18n-title="topbar.chooseFolder" title="Choose a folder to open">
              <span class="path-parent"></span><span class="path-name">No folder open</span>
            </Button>
          </div>
          <Input id="root" type="text" data-i18n-placeholder="topbar.pathPlaceholder" placeholder="/path/to/music/library" spellcheck="false" hidden />
          <span id="remote-source-address" hidden></span>
          <div class="field-tools">
            <Button variant="ghost" size="icon-sm" id="open-folders-button" class="icon" type="button" title="Manage open folders" aria-label="Manage open folders" aria-expanded="false" aria-controls="open-folders-menu" hidden><svg class="ico" aria-hidden="true"><use href="#i-folder"/></svg></Button>
            <Button variant="ghost" size="icon-sm" id="root-recent" class="icon" type="button" data-i18n-title="topbar.recent" title="Recently opened folders" data-i18n-aria-label="topbar.recent" aria-label="Recently opened folders" aria-expanded="false" hidden><svg class="ico"><use href="#i-caret-down"/></svg></Button>

            <Button variant="ghost" size="icon-sm" id="lib-refresh" class="icon" data-i18n-title="topbar.reread" title="Re-read the open folder" data-i18n-aria-label="topbar.reread" aria-label="Re-read the open folder" disabled><svg class="ico"><use href="#i-refresh"/></svg></Button>
          </div>
          <div id="root-recent-menu" class="col-menu" hidden></div>
          <div id="open-folders-menu" class="col-menu" hidden></div>
        </div>

      </div>

    </div>

    <div id="files-view" class="table-wrap" role="tabpanel" aria-labelledby="files-tab">
      <Table.Root id="tracks" containerClass="contents">
        <Table.Header>
          <tr>
            <th class="sel"><NativeCheckbox id="select-all" /></th>
            <th data-sort="file" class="sortable"><span data-i18n="column.file">File</span><span class="sort-ind"></span></th>
            <th data-sort="artist" class="sortable"><span data-i18n="field.artist">Artist</span><span class="sort-ind"></span></th>
            <th data-sort="title" class="sortable"><span data-i18n="field.title">Title</span><span class="sort-ind"></span></th>
            <th data-sort="album" class="sortable"><span data-i18n="field.album">Album</span><span class="sort-ind"></span></th>
            <th data-sort="year" class="sortable"><span data-i18n="field.year">Year</span><span class="sort-ind"></span></th>
          </tr>
        </Table.Header>
        <Table.Body id="tracks-body" />
      </Table.Root>
      <p id="tracks-empty" class="empty inert-panel" data-i18n="table.empty">Open a folder to list its tracks.</p>
    </div>



    <div id="selection-summary" class="table-selection-summary" hidden {@attach selectionSummarySpacing}>
      <span class="selection-summary-text" role="status" aria-live="polite" aria-atomic="true"><span class="selection-summary-primary"><span id="files-selected-count">0</span> <span id="selection-summary-kind">selected</span></span><span id="selection-summary-detail" class="selection-summary-detail"></span></span>
      <Button id="selection-summary-clear" variant="ghost" size="icon-sm" class="icon" type="button" title="Clear selection" aria-label="Clear selection"><svg class="ico"><use href="#i-close"/></svg></Button>
    </div>

    <div id="duplicates-view" hidden>
      <div class="dup-bar">
        <span id="dup-summary" class="hint muted" style="padding: 0"></span>
        <div class="spacer"></div>
        <span class="ro-note"><svg class="ico"><use href="#i-lock"/></svg> <span data-i18n="dedup.readonly">Read-only. Nothing is changed.</span></span>
      </div>
      <div id="dup-results" class="dup-wrap"></div>
    </div>


  </section>
  {#each connections as entry (entry.source.connectionId)}
    {@const connectionId = entry.source.connectionId}
    <RemoteWorkbench bind:this={adapters[connectionId]} source={entry.source} online={entry.online}
      active={remoteSource?.connectionId === connectionId}
      onFolderPicked={(path, append) => pickWorkspaceFolder(connectionId, path, append)}
      onRows={(rows, state) => publishWorkspaceRows(connectionId, rows, state)}
      onDisconnected={() => markWorkspaceDisconnected(connectionId)} />
  {/each}

  </DockModule>

  <Button variant="ghost" id="col-splitter" hidden class="col-splitter" role="separator" tabindex={0} aria-valuenow={480} aria-valuemin={240} aria-valuemax={1200} aria-orientation="vertical" aria-label="Resize editor panel" aria-controls="panel-tagger panel-renamer panel-generator panel-deduplicator panel-exporter" data-i18n-title="toolbar.dragResize" title="Drag to resize" />

  <DockModule moduleId="inspector" title="Inspector" defaultArea="right" defaultIndex={1} headerless movable={false}>
  <aside class="mode-col" id="mode-col">


    <Tabs.Content value="renamer" id="panel-renamer" aria-labelledby="workspace-renamer-tab" class="mode-panel" hidden>
      <div class="panel-block rename-workspace">
        <div class="rename-heading">
          <h2 id="rename-filename-heading" data-i18n="renamer.heading">Rename filenames</h2>
          <Button variant="ghost" size="sm" id="mask-builder-open" class="rename-builder" type="button" data-i18n-title="maskBuilder.open" title="Open the mask builder"><svg class="ico" aria-hidden="true"><use href="#i-builder"/></svg><span data-i18n="renamer.builder">Mask builder</span></Button>
        </div>
        <section class="rename-section" aria-labelledby="rename-filename-heading">
          <div class="mask-row">
            <div class="field">
              <PatternInput id="mask" label="Rename pattern" value="%artist% - %title%" />
              <div class="field-tools">
                <Button variant="ghost" size="icon-sm" class="icon ph-btn" type="button" data-ph-target="mask" data-i18n-title="mask.placeholders" title="Placeholders" data-i18n-aria-label="mask.placeholdersAria" aria-label="Placeholder reference"><svg class="ico"><use href="#i-help"/></svg></Button>
                <Button variant="ghost" size="icon-sm" class="icon preset-btn" type="button" data-preset-target="mask" data-i18n-title="preset.title" title="Mask presets" data-i18n-aria-label="preset.title" aria-label="Mask presets"><svg class="ico"><use href="#i-presets"/></svg></Button>
              </div>
            </div>
          </div>
          <div class="rename-example" role="group" aria-label="Filename preview" data-i18n-aria-label="renamer.filenamePreview">
            <span id="mask-example" class="rename-example-value" aria-live="polite"></span>
            <p id="mask-example-note" class="rename-example-note" hidden></p>
          </div>
        </section>

        <section class="rename-section" aria-labelledby="rename-destination-heading">
          <h3 id="rename-destination-heading" data-i18n="renamer.destination">Destination</h3>
          <NativeSelect id="rename-destination-mode" aria-label="Destination mode" data-i18n-aria-label="renamer.destinationMode">
            <NativeSelectOption value="keep" data-i18n="renamer.keepFolders">Keep current folders</NativeSelectOption>
            <NativeSelectOption value="move" data-i18n="renamer.moveTo">Move to folder</NativeSelectOption>
            <NativeSelectOption value="copy" data-i18n="renamer.copyTo">Copy to folder</NativeSelectOption>
          </NativeSelect>
          <p id="rename-destination-note" class="rename-help" data-i18n="renamer.folderMaskHint">Use / in the mask to create subfolders.</p>
          <div id="reorganize-options" hidden>
            <div class="field is-path">
              <Input id="move-dest" type="text" aria-label="Destination folder" data-i18n-aria-label="renamer.destinationFolder" spellcheck="false" data-i18n-placeholder="renamer.intoPlaceholder" placeholder="the opened library" readonly data-i18n-title="renamer.chooseTitle" title="Choose a destination folder" />
              <div class="field-tools">
                <Button variant="ghost" size="icon-sm" id="move-dest-clear" class="icon field-clear" type="button" data-i18n-title="renamer.backToLibrary" title="Back to the opened library" data-i18n-aria-label="renamer.backToLibrary" aria-label="Back to the opened library"><svg class="ico"><use href="#i-close"/></svg></Button>
                <span class="field-sep" aria-hidden="true"></span>
                <Button variant="ghost" size="icon-sm" id="move-dest-pick" class="icon" type="button" data-i18n-title="renamer.chooseTitle" title="Choose a destination folder" data-i18n-aria-label="renamer.chooseTitle" aria-label="Choose a destination folder"><svg class="ico"><use href="#i-folder"/></svg></Button>
              </div>
            </div>
            <label id="move-prune-option" class="rule-flag" data-i18n-title="renamer.pruneTitle" title="Remove folders this move leaves empty. Undo puts them back.">
              <NativeCheckbox id="move-prune" /><span data-i18n="renamer.prune">Tidy up empty folders</span>
            </label>
          </div>
        </section>

        <section class="rename-section rename-related" aria-labelledby="rename-related-heading">
          <h3 id="rename-related-heading" data-i18n="renamer.related">Related files</h3>
          <label class="rule-flag" data-i18n-title="settings.sidecarsHint" title="Same-named files move or copy with the track. Existing destination files are never overwritten.">
            <NativeCheckbox id="carry-sidecars" checked />
            <span class="rename-option-copy"><span data-i18n="renamer.companionFiles">Same-named companion files</span><span class="rename-help" data-i18n="renamer.companionHint">Lyrics, cue sheets and per-track artwork</span></span>
          </label>
          <label id="carry-extras-option" class="rule-flag carry-extras-flag" hidden data-i18n-title="settings.extrasHint" title="When a whole folder can move together, include its artwork, rip logs and scans. Folders that still contain other music stay untouched.">
            <NativeCheckbox id="carry-extras" checked />
            <span class="rename-option-copy"><span data-i18n="renamer.folderFiles">Folder artwork and other files</span><span class="rename-help" data-i18n="renamer.folderFilesHint">Carry the rest of the folder when it can travel together</span></span>
          </label>
        </section>
      </div>
    </Tabs.Content>

    <Tabs.Content value="tagger" id="panel-tagger" aria-labelledby={subtab === 'online' ? 'workspace-online-tab' : 'workspace-tags-tab'} class="mode-panel">
<Tabs.Root bind:value={subtab} class="controller-tabs-root" onValueChange={(value) => changeTab(value, true)}>
      <div class="source-navigation" hidden={subtab === 'online'}>
      <NavigationTabs value={subtab} onValueChange={(value) => { if (value) changeTab(value, true); }} class="controller-tabs-root">
      <NavigationList class={cn(Tabs.tabsListVariants({}), "subtabs")} data-slot="tabs-list" data-variant="default" data-i18n-aria-label="tagger.mode" aria-label="Tagging mode">
        <NavigationTab value="editor">
{#snippet render({ props })}
<Button {...props} data-slot="button" variant="ghost" size="sm" class="subtab" id="source-editor-tab" aria-controls="subtab-editor" data-subtab="editor" type="button" data-i18n="tagger.editor">Editor</Button>
{/snippet}
</NavigationTab>
        <NavigationTab value="filename">
{#snippet render({ props })}
<Button {...props} data-slot="button" variant="ghost" size="sm" class="subtab" id="source-filename-tab" aria-controls="subtab-filename" data-subtab="filename" type="button" data-i18n="tagger.fromName">From name</Button>
{/snippet}
</NavigationTab>
        <NavigationTab value="fromtext">
{#snippet render({ props })}
<Button {...props} data-slot="button" variant="ghost" size="sm" class="subtab" id="source-fromtext-tab" aria-controls="subtab-fromtext" data-subtab="fromtext" type="button" data-i18n="tagger.fromText">From text</Button>
{/snippet}
</NavigationTab>

      </NavigationList>
      </NavigationTabs>

      </div>



      <Tabs.Content value="online" id="subtab-online" aria-labelledby="workspace-online-tab" class="subtab-panel online">
        <div class="online-head">
          <div class="inspector-heading"><h2 data-i18n="inspector.onlineHeading">Find a release</h2></div>
          <div class="online-head-row">
            <div class="source-label">
              <NativeSelect size="sm" id="online-source" data-i18n-aria-label="online.source" aria-label="Source" data-i18n-title="online.sourceTitle" title="Metadata source">
                <NativeSelectOption value="discogs">Discogs</NativeSelectOption>
                <NativeSelectOption value="musicbrainz">MusicBrainz</NativeSelectOption>
                <NativeSelectOption value="beatport">Beatport</NativeSelectOption>
                <NativeSelectOption value="bandcamp">Bandcamp</NativeSelectOption>
                <NativeSelectOption value="soundeo">Soundeo</NativeSelectOption>
              </NativeSelect>
            </div>

            <NativeSelect size="sm" id="search-format" data-i18n-aria-label="online.mediaFilter" aria-label="Filter results by media type" data-i18n-title="online.mediaFilter" title="Filter results by media type">
              <NativeSelectOption value="" data-i18n="online.allMedia">All media</NativeSelectOption>
              <NativeSelectOption value="CD">CD</NativeSelectOption>
              <NativeSelectOption value="Vinyl" data-i18n="media.vinyl">Vinyl</NativeSelectOption>
              <NativeSelectOption value="LP">LP</NativeSelectOption>
              <NativeSelectOption value="Cassette" data-i18n="media.cassette">Cassette</NativeSelectOption>
              <NativeSelectOption value="File" data-i18n="media.file">File</NativeSelectOption>
            </NativeSelect>
          </div>
          <div class="mask-row">

            <div id="query-box" class="query field">
              <ImportFields />
              <OnlineSearchInput />
              <div class="field-tools">
                <Button variant="ghost" size="icon-sm" id="discogs-clear" class="icon query-clear" type="button" data-i18n-title="online.clearSearch" title="Clear search and results" data-i18n-aria-label="online.clearSearch" aria-label="Clear search and results" hidden><svg class="ico" aria-hidden="true"><use href="#i-close"/></svg></Button>
                <Button variant="ghost" size="icon-sm" id="query-presets" class="icon" type="button" data-i18n-title="online.presets" title="Queries this selection can build" data-i18n-aria-label="online.presets" aria-label="Queries this selection can build" aria-expanded="false"><svg class="ico"><use href="#i-caret-down"/></svg></Button>
                <Button variant="ghost" size="icon-sm" id="discogs-search" class="icon search-toggle" data-i18n-title="online.search" title="Search" data-i18n-aria-label="online.search" aria-label="Search">
                  <svg class="glyph glyph-search" viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="4.3" fill="none" stroke="currentColor" stroke-width="1.5"/><line x1="10.3" y1="10.3" x2="14" y2="14" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>
                  <svg class="glyph glyph-stop" viewBox="0 0 16 16" aria-hidden="true"><rect x="4" y="4" width="8" height="8" rx="1" fill="currentColor"/></svg>
                </Button>
              </div>
            </div>
          </div>
          <div class="release-toolbar" id="release-toolbar" hidden>
            <span class="hint muted" id="release-found" data-i18n="online.foundNone">Found 0 entries</span>
          </div>
        </div>
        <div class="online-scroll">

          <div id="release-list" class="release-list"></div>
          <div class="online-empty" role="status">
            <svg class="ico online-empty-icon" aria-hidden="true"><use href="#i-search" /></svg>
            <h3 id="online-empty-heading" data-i18n="inspector.searchEmptyHeading">Find the right release</h3>
            <p id="discogs-empty" class="empty" data-i18n="online.empty">Search by artist, album or catalogue number.</p>
          </div>
          <div id="release-more" class="release-more" hidden>
            <span id="release-loading" class="release-loading muted" role="status" hidden><span class="release-loading-spinner" aria-hidden="true"></span><span data-i18n="online.loadingMore">Loading more releases…</span></span>
            <Button variant="ghost" size="sm" id="load-more" type="button" data-i18n="online.retry" hidden>Retry</Button>
          </div>
        </div>

      </Tabs.Content>

      <Tabs.Content value="editor" id="subtab-editor" aria-labelledby="source-editor-tab" class="subtab-panel editor" hidden>
        <div class="editor-scroll">
        <div id="transformation-pane" class="transformations-scroll docked-transformations">
      <div id="transform-home"></div>
      <div id="transform-block" class="panel-block">
        <span id="transform-count" hidden></span>
        <p id="transform-context-note" class="hint inert-panel" style="padding: 6px 8px" hidden></p>

        <span id="transform-over-plan" hidden></span>

        <div class="transform-heading">
          <h3><Button id="transform-collapse" variant="ghost" size="sm" aria-expanded="true" aria-controls="transform-scroll"><svg class="ico transform-heading-caret" aria-hidden="true"><use href="#i-chevron-right"/></svg><span data-i18n="workbench.transformations">Transformations</span></Button></h3>
          <div class="transform-heading-actions">
            <Button id="transform-add" variant="ghost" size="icon-sm" aria-label="Add transformation" data-i18n-aria-label="workbench.addTransformation" title="Add transformation" aria-expanded="false" aria-controls="transform-library"><svg class="ico" aria-hidden="true"><use href="#i-plus"/></svg></Button>
            <Button id="transform-options" variant="ghost" size="icon-sm" aria-label="Transformation options" data-i18n-aria-label="workbench.options" title="Transformation options" aria-expanded="false" aria-controls="transform-options-menu"><svg class="ico" aria-hidden="true"><use href="#i-more"/></svg></Button>
          </div>
        </div>
        <section id="transform-library" class="transform-library" aria-label="Add transformation" data-i18n-aria-label="workbench.addTransformation" hidden>
          <label class="sr-only" for="transform-search" data-i18n="presets.search">Search transformations</label>
          <Input id="transform-search" type="search" data-i18n-placeholder="presets.search" placeholder="Search transformations" />
          <div id="transform-library-list" class="transform-library-list"></div>
          <div class="transform-library-actions">
            <Button id="transform-new" variant="ghost" size="sm" data-i18n="workbench.newTransformation">New transformation…</Button>
          </div>
        </section>
        <div id="transform-options-menu" class="transform-options-menu" hidden>
          <Button id="presets-edit" variant="ghost" size="sm" data-i18n="workbench.advancedEditor">Advanced editor…</Button>
        </div>
        <div id="transform-scroll" class="transform-workspace-scroll overlay-scrollport" role="region" aria-label="Transformation chain" data-i18n-aria-label="workbench.chain">
          <div id="groups-menu" class="groups-list"></div>
        </div>
        <div class="transform-table-footer">
          <Button id="transform-resize" variant="ghost" role="separator" aria-orientation="horizontal" aria-label="Resize transformations table" data-i18n-aria-label="workbench.resize" aria-valuemin={124} aria-valuemax={2000} aria-valuenow={240}><span aria-hidden="true"></span></Button>
        </div>
        <div class="panel-actions" hidden>

          <div class="spacer"></div>
          <Button variant="default" size="sm" id="transform-preview" class="primary" hidden data-i18n="generator.previewChanges">Preview</Button>
        </div>
      </div>

        </div>

          <div class="panel-block">
            <span id="fields-count" hidden></span>

            <div id="fields-body" class="fe"></div>

          </div>

          <div class="panel-block">
            <div id="cover-well"></div>

          </div>
        </div>

      </Tabs.Content>

      <Tabs.Content value="filename" id="subtab-filename" aria-labelledby="source-filename-tab" class="subtab-panel from-name" hidden>
        <div class="from-name-scroll"><div class="panel-block">
          <div class="mask-row">
            <div class="field">
              <PatternInput id="from-name-mask" label="From Name pattern" value="%artist% - %title%" direction="extract" />
              <div class="field-tools">
                <Button variant="ghost" size="icon-sm" class="icon ph-btn" type="button" data-ph-target="from-name-mask" data-i18n-title="mask.placeholders" title="Placeholders" data-i18n-aria-label="mask.placeholdersAria" aria-label="Placeholder reference"><svg class="ico"><use href="#i-help"/></svg></Button>
                <Button variant="ghost" size="icon-sm" class="icon preset-btn" type="button" data-preset-target="from-name-mask" data-i18n-title="preset.title" title="Mask presets" data-i18n-aria-label="preset.title" aria-label="Mask presets"><svg class="ico"><use href="#i-presets"/></svg></Button>

                <Button variant="ghost" size="icon-sm" id="from-name-builder-open" class="icon" type="button" data-i18n-title="maskBuilder.open" title="Open the mask builder" data-i18n-aria-label="maskBuilder.open" aria-label="Open the mask builder"><svg class="ico"><use href="#i-builder"/></svg></Button>
              </div>
            </div>
          </div>

          <div id="from-name-probe" class="probe"></div>


        </div></div>
        <div class="panel-actions from-name-actions">
          <Button variant="default" size="sm" id="from-name-preview" class="primary" data-i18n="fromName.preview">Preview</Button>
        </div>
      </Tabs.Content>

      <Tabs.Content value="fromtext" id="subtab-fromtext" aria-labelledby="source-fromtext-tab" class="subtab-panel from-name" hidden>
        <div class="from-name-scroll"><div class="panel-block">
          <div class="mask-row">
            <div class="field">
              <PatternInput id="from-text-mask" label="From Text pattern" value="%track%. %artist% - %title%" direction="text" />
              <div class="field-tools">
                <Button variant="ghost" size="icon-sm" class="icon ph-btn" type="button" data-ph-target="from-text-mask" data-i18n-title="mask.placeholders" title="Placeholders" data-i18n-aria-label="mask.placeholdersAria" aria-label="Placeholder reference"><svg class="ico"><use href="#i-help"/></svg></Button>
                <Button variant="ghost" size="icon-sm" class="icon preset-btn" type="button" data-preset-target="from-text-mask" data-i18n-title="preset.title" title="Mask presets" data-i18n-aria-label="preset.title" aria-label="Mask presets"><svg class="ico"><use href="#i-presets"/></svg></Button>

                <Button variant="ghost" size="icon-sm" id="from-text-builder-open" class="icon" type="button" data-i18n-title="maskBuilder.open" title="Open the mask builder" data-i18n-aria-label="maskBuilder.open" aria-label="Open the mask builder"><svg class="ico"><use href="#i-builder"/></svg></Button>
              </div>
            </div>
          </div>
          <div class="from-text-input">
            <div class="from-text-head">
              <label for="from-text-lines" data-i18n="inspector.trackList">Track list</label>
              <Button variant="ghost" size="sm" id="from-text-load" type="button" data-i18n="fromText.load">Open file</Button>
            </div>
            <Textarea id="from-text-lines" class="from-text-lines" spellcheck="false" wrap="off" data-i18n-placeholder="fromText.placeholder" placeholder="Paste a tracklist, one line per track" />
            <div class="from-text-meta">
              <span id="from-text-count" class="muted" role="status"></span>
              <Button variant="ghost" size="sm" id="from-text-suggest" type="button" data-i18n="fromText.suggest" data-i18n-title="fromText.suggestTitle" title="Builds a pattern from the list layout.">Detect pattern</Button>
            </div>
          </div>
          <div id="from-text-probe" class="probe"></div>


        </div></div>
        <div class="panel-actions from-name-actions">
          <Button variant="default" size="sm" id="from-text-preview" class="primary" data-i18n="fromName.preview">Preview</Button>
        </div>
      </Tabs.Content>
    </Tabs.Root>
</Tabs.Content>

    <Tabs.Content value="generator" id="panel-generator" class="mode-panel" hidden>

      <Tabs.Root bind:value={generatorJob} class="generator-jobs-root" style="display: contents">
      <NavigationTabs value={generatorJob} onValueChange={(value) => {
        if (value === 'transform' || value === 'number' || value === 'sides') generatorJob = value;
      }} class="controller-tabs-root">
        <NavigationList class={cn(Tabs.tabsListVariants({}), "gen-jobs")} data-slot="tabs-list" data-variant="default" aria-label="Generator job" data-i18n-aria-label="generator.jobs">
          <NavigationTab value="transform">
            {#snippet render({ props })}<Button {...props} id="gen-job-transform" aria-controls="gen-panel-transform" variant="ghost" size="sm" class="gen-job" data-i18n="generator.job.transform">Transform</Button>{/snippet}
          </NavigationTab>
          <NavigationTab value="number">
            {#snippet render({ props })}<Button {...props} id="gen-job-number" aria-controls="gen-panel-number" variant="ghost" size="sm" class="gen-job" data-i18n="generator.job.number">Number</Button>{/snippet}
          </NavigationTab>
          <NavigationTab value="sides">
            {#snippet render({ props })}<Button {...props} id="gen-job-sides" aria-controls="gen-panel-sides" variant="ghost" size="sm" class="gen-job" data-i18n="generator.job.sides">Vinyl sides</Button>{/snippet}
          </NavigationTab>
        </NavigationList>
      </NavigationTabs>

      <Tabs.Content value="transform" id="gen-panel-transform" aria-labelledby="gen-job-transform" hidden={generatorJob !== 'transform'}><p class="hint muted">Choose transformations from the Tags sidebar.</p></Tabs.Content>

      <Tabs.Content value="number" id="gen-panel-number" aria-labelledby="gen-job-number" class="panel-block" hidden={generatorJob !== 'number'}>
        <Button variant="outline" onclick={() => { const dialog = document.getElementById('ribbon-number-dialog'); if (dialog) dialog.hidden = false; }}>Open Autonumber</Button>
      </Tabs.Content>

      <Tabs.Content value="sides" id="gen-panel-sides" aria-labelledby="gen-job-sides" class="panel-block" hidden={generatorJob !== 'sides'}>
        <h2><span data-i18n="generator.vinylSides">Vinyl sides</span> <span id="vinyl-count" class="muted"></span></h2>

        <div class="panel-actions">
          <p class="panel-note" data-i18n="generator.vinylHint" data-i18n-html>Side A becomes disc 1, side B disc 2. <b>A1</b> becomes track 1. Rows without a side letter stay as they are.</p>
          <Button variant="default" size="sm" id="vinyl-split" class="primary" data-i18n="generator.splitSide">Split</Button>
        </div>
      </Tabs.Content>
      </Tabs.Root>
    </Tabs.Content>

    <Tabs.Content value="deduplicator" id="panel-deduplicator" class="mode-panel" hidden>
      <div class="panel-block">
        <div class="duplicate-heading"><h2>Find duplicates</h2></div>
        {#if mode === 'deduplicator'}<DuplicateScanControls />{/if}
        <Button id="dup-scan" hidden>Scan</Button>
      </div>
    </Tabs.Content>

    <Tabs.Content value="exporter" id="panel-exporter" aria-labelledby="workspace-exporter-tab" class="mode-panel" hidden>
      <div class="panel-block">
        <h2><span data-i18n="exporter.heading">Export</span> <span id="export-count" class="muted"></span></h2>

        <div class="exp-format">
          <span class="exp-format-label" data-i18n="exporter.format">Format</span>
          <div class="exp-seg" id="export-kind" role="tablist" data-i18n-aria-label="exporter.format.aria" aria-label="Export format">
            <Button variant="ghost" size="sm" class="seg-btn active" type="button" data-fmt="playlist" data-i18n="exporter.format.playlist">Playlist</Button>
            <Button variant="ghost" size="sm" class="seg-btn" type="button" data-fmt="cue" data-i18n="exporter.format.cue">CUE</Button>
            <Button variant="ghost" size="sm" class="seg-btn" type="button" data-fmt="csv" data-i18n="exporter.format.csv">CSV</Button>
            <Button variant="ghost" size="sm" class="seg-btn" type="button" data-fmt="html" data-i18n="exporter.format.html">HTML</Button>
            <Button variant="ghost" size="sm" class="seg-btn" type="button" data-fmt="xml" data-i18n="exporter.format.xml">XML</Button>
            <Button variant="ghost" size="sm" class="seg-btn" type="button" data-fmt="report" data-i18n="exporter.format.report">Report</Button>
          </div>
          <p class="exp-format-hint" id="export-hint"></p>
        </div>

        <div class="exp-fields">

          <div class="exp-mask" id="export-split-row">
            <label for="export-split" data-i18n="exporter.split">One per</label>
            <NativeSelect size="sm" id="export-split">
              <NativeSelectOption value="" data-i18n="exporter.split.selection">Selection</NativeSelectOption>
              <NativeSelectOption value="folder" data-i18n="exporter.split.folder">Folder</NativeSelectOption>
              <NativeSelectOption value="album" data-i18n="exporter.split.album">Album</NativeSelectOption>
            </NativeSelect>
          </div>

          <div class="exp-mask" id="export-mask-row">
            <label for="export-mask" data-i18n="exporter.mask">Mask</label>

            <div class="field">
              <PatternInput id="export-mask" label="Report pattern" value="%artist% - %title%" />
              <div class="field-tools">
                <Button variant="ghost" size="icon-sm" class="icon ph-btn" type="button" data-ph-target="export-mask" data-i18n-title="mask.placeholders" title="Placeholders" data-i18n-aria-label="mask.placeholdersAria" aria-label="Placeholder reference"><svg class="ico"><use href="#i-help"/></svg></Button>
                <Button variant="ghost" size="icon-sm" class="icon preset-btn" type="button" data-preset-target="export-mask" data-i18n-title="preset.title" title="Mask presets" data-i18n-aria-label="preset.title" aria-label="Mask presets"><svg class="ico"><use href="#i-presets"/></svg></Button>
              </div>
            </div>
          </div>
          <div class="exp-row" {@attach exportPatternMode}>
            <label for="export-name" id="export-name-label">File name</label>
            <PatternInput id="export-name" label="Export filename" enabled={exportNameIsPattern} />
          </div>
        </div>

        <div class="panel-actions">
          <p class="exp-note panel-note" data-i18n="exporter.note" data-i18n-html><b>Read-only.</b> Writes into the opened library folder. Your audio files are not modified.</p>
          <Button variant="default" size="sm" id="export-run" class="primary" data-i18n="exporter.run">Export</Button>
        </div>
      </div>
    </Tabs.Content>


    <section id="staged-edits" class="staged-edits" tabindex="-1" aria-label="Staged edits and save activity" data-i18n-aria-label="apply.surface" hidden>
      <div id="staged-draft">
      <div class="staged-head"><div><h3 id="staged-heading" data-i18n="staging.heading">Staged edits</h3><span id="staged-count" class="staged-count"></span><select id="staging-author" aria-label="Filter staged files by author" hidden></select></div><Button id="diff-discard" variant="ghost" size="icon-sm" class="icon staged-remove" data-i18n-aria-label="staging.clear" aria-label="Clear staged edits" data-i18n-title="staging.clear" title="Clear staged edits"><svg class="ico"><use href="#i-close"/></svg></Button></div>
      <div class="staged-details">
        <span id="staged-transformations" hidden></span>
        <span id="staged-tags" hidden></span>
      </div>
      </div>
      <div id="staged-activity" class="staged-activity" hidden>
        <div class="activity-head">
          <span class="activity-indicator" aria-hidden="true">
            <svg class="ico activity-check"><use href="#i-check"/></svg>
            <svg class="ico activity-alert"><use href="#i-info"/></svg>
          </span>
          <h3 id="activity-title" role="status" aria-live="polite">Checking files…</h3>
          <span id="activity-percent" aria-hidden="true"></span>
          <Button id="activity-stop" variant="ghost" size="sm" type="button" data-i18n="action.stop">Stop</Button>
          <Button id="activity-dismiss" variant="ghost" size="icon-sm" type="button" aria-label="Dismiss activity" data-i18n-aria-label="apply.dismiss" hidden><svg class="ico"><use href="#i-close"/></svg></Button>
        </div>
        <div id="activity-meter" class="activity-meter" role="progressbar" aria-label="Applying changes" aria-valuemin="0" aria-valuemax="100"><span id="activity-fill"></span></div>
        <p id="activity-detail" class="activity-detail"></p>
      </div>
    </section>
  </aside>
  </DockModule>

  </DockWorkspace>

</main>

<div id="columns-menu" class="col-menu" hidden></div>

<input id="cover-file" type="file" accept="image/*" hidden />

<footer class="statusbar">

  <div class="sb-left">

    <CompactPlayer />
  </div>
  <div class="sb-right">
    <div id="diff-actionbar" class="diff-actionbar">
      <span class="ab-summary sr-only"><span id="ab-state">files ready</span><span class="ab-plan" id="ab-plan"></span></span>
      <Button variant="outline" size="sm" id="preview" class="btn" hidden={mode !== 'renamer'} disabled data-i18n="renamer.previewRename">Preview</Button>
      <Button variant="outline" size="sm" id="diff-preview" class="btn" hidden={mode === 'renamer'} disabled data-i18n="staging.preview">Preview</Button>
      <Button variant="default" size="sm" id="diff-apply" class="btn primary" disabled><span id="ab-apply-label">Apply changes</span><span id="ab-count" class="sr-only">0</span></Button>
    </div>

    <div class="footer-feedback">
      <span class="ab-locked" id="ab-locked" hidden></span>
      <span id="status-transform-scope" class="muted" hidden aria-live="polite"></span>
    </div>

  </div>
</footer>

</Tabs.Root>

</div>
