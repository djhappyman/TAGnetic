<script lang="ts">
  import { Check, ChevronDown, HardDrive, Plus, X } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { Button } from '$lib/components/ui/button/index.js';
  import { Input } from '$lib/components/ui/input/index.js';
  import * as Dialog from '$lib/components/ui/dialog/index.js';
  import * as Popover from '$lib/components/ui/popover/index.js';
  import { createSshProfile, saveSshProfile, sshProfiles, suggestedPalette, type SshConnection, type SshProfile } from '$lib/ssh-connection-profiles';
  import { sshAccent, SSH_PALETTES, type SshPalette } from '../js/ssh-appearance.js';
  import { previewSshAppearance } from '../js/prefs.js';
  import { markWorkspaceDisconnected } from '../js/workspace-source.js';
  import { disconnectRemote, sshCore, sshMessage, type RemoteSource } from '$lib/ssh-workbench';
  import BrandWordmark from './BrandWordmark.svelte';

  let { source, online, connections, onSelect }: {
    source: RemoteSource | null, online: boolean,
    connections: { source: RemoteSource; online: boolean }[],
    onSelect: (source: RemoteSource | null) => Promise<void>
  } = $props();

  let editing = $state(false);
  let previousProfile = $state<SshProfile>();
  let name = $state('');
  let host = $state('');
  let user = $state('');
  let port = $state('');
  let palette = $state<SshPalette>('petrol');
  let useCustomAccent = $state(false);
  let customAccent = $state('#7bc7c0');
  let rememberPassword = $state(false);
  let password = $state('');
  let testing = $state(false);
  let saving = $state(false);
  let busy = $derived(testing || saving);
  let hasSavedPassword = $derived(!!previousProfile?.rememberPassword
    && host.trim() === previousProfile.target.host
    && user.trim() === (previousProfile.target.user ?? '')
    && port.trim() === String(previousProfile.target.port ?? ''));
  let connecting = $state<string>();
  let open = $state(false);
  type Progress =
    | { phase: 'connecting' | 'checking' | 'verifying' | 'starting' | 'uninstalling' }
    | { phase: 'uploading'; sentBytes: number; totalBytes: number };
  const progressText = {
    connecting: 'Connecting to SSH…',
    checking: 'Checking the server…',
    uploading: 'Uploading TAGnetic helper…',
    verifying: 'Verifying the uploaded helper…',
    starting: 'Starting TAGnetic helper…',
    uninstalling: 'Removing TAGnetic helper…',
  };
  let setupProgress = $state<Progress>();
  let result = $state<SshConnection>();
  let helperNotice = $state('');
  let confirmRemove = $state(false);
  let failedUpdate = $state<string>();
  let sourceUpdate = $state<{ profile: SshProfile; version: string }>();
  let updateVersion = $derived(result?.helper?.updateAvailable ?? failedUpdate);
  let editingExisting = $derived(!!previousProfile);
  let error = $state('');
  let hostInput = $state<HTMLInputElement | null>(null);
  let trigger = $state<HTMLButtonElement | null>(null);
  const paletteOptions = Object.entries(SSH_PALETTES) as [SshPalette, typeof SSH_PALETTES.petrol][];

  function clearTest() {
    result = undefined;
    helperNotice = '';
    confirmRemove = false;
    failedUpdate = undefined;
    error = '';
  }

  // Sync the app-wide theme tokens while the editor previews a server.
  $effect(() => {
    if (editing) previewSshAppearance({ palette, customAccent: useCustomAccent ? customAccent : undefined });
  });

  function edit(profile?: SshProfile) {
    previousProfile = profile;
    name = profile?.name ?? '';
    host = profile?.target.host ?? '';
    user = profile?.target.user ?? '';
    port = profile?.target.port?.toString() ?? '';
    palette = profile?.palette ?? suggestedPalette($sshProfiles.length);
    customAccent = profile?.customAccent ?? SSH_PALETTES[palette].dark[2];
    useCustomAccent = !!profile?.customAccent;
    rememberPassword = !!profile?.rememberPassword;
    password = '';
    clearTest();
    editing = true;
    open = false;
  }

  function closeEditor() {
    if (busy) return;
    editing = false;
    password = '';
    clearTest();
    previewSshAppearance(source?.profile ?? null);
  }

  function draft() {
    if (rememberPassword && !hasSavedPassword && !password) throw new Error('Enter the SSH password.');
    return createSshProfile({
      id: previousProfile?.id, name, host, user, port, palette, rememberPassword,
      customAccent: useCustomAccent ? customAccent : undefined,
    });
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    saving = true;
    clearTest();
    let saved = false;
    try {
      const profile = draft();
      const updatingPassword = rememberPassword && !!password;
      const forgettingPassword = !rememberPassword && previousProfile?.rememberPassword;
      if (updatingPassword || forgettingPassword) {
        await sshCore().invoke('ssh_remote_store_password', {
          profileId: profile.id,
          target: profile.target,
          password: updatingPassword ? password : null,
        });
      }
      saveSshProfile(profile);
      saved = true;
    } catch (failure) {
      error = sshMessage(failure);
    } finally {
      saving = false;
      if (saved) closeEditor();
    }
  }

  function connectionError(failure: unknown, attemptedHost: string) {
    if (failure && typeof failure === 'object' && 'code' in failure && failure.code === 'remote.host_lookup') {
      return `Couldn’t resolve “${attemptedHost}”. Enter the server’s hostname or an alias from your SSH config.`;
    }
    return sshMessage(failure);
  }

  function offeredUpdate(failure: unknown) {
    if (failure && typeof failure === 'object' && 'helperUpdate' in failure && typeof failure.helperUpdate === 'string') {
      return failure.helperUpdate;
    }
  }

  function connectionProgress() {
    setupProgress = { phase: 'connecting' };
    const channel = new (sshCore().Channel)<Progress>();
    channel.onmessage = (event) => { setupProgress = event; };
    return channel;
  }

  function draftLogin(profile: SshProfile) {
    if (!rememberPassword) return {};
    if (password) return { password };
    return hasSavedPassword ? { profileId: profile.id } : {};
  }

  async function testConnection(update = false) {
    if (busy) return;
    testing = true;
    clearTest();
    try {
      const profile = draft();
      const session = await sshCore().invoke<SshConnection>('ssh_remote_connect', {
        target: profile.target,
        ...draftLogin(profile),
        ...(update ? { updateHelper: true } : {}),
        progress: connectionProgress(),
      });
      await disconnectRemote(session.connectionId);
      result = session;
      if (update) helperNotice = `Helper updated to ${session.hello.version}.`;
    } catch (failure) {
      failedUpdate = offeredUpdate(failure);
      error = connectionError(failure, host.trim());
    } finally {
      setupProgress = undefined;
      testing = false;
    }
  }

  async function uninstallHelper() {
    if (busy) return;
    testing = true;
    clearTest();
    try {
      const profile = draft();
      const removed = await sshCore().invoke<boolean>('ssh_remote_uninstall_helper', {
        target: profile.target,
        ...draftLogin(profile),
        progress: connectionProgress(),
      });
      helperNotice = removed ? 'TAGnetic helper removed from this server.' : 'This account has no TAGnetic-managed helper to remove.';
    } catch (failure) {
      error = connectionError(failure, host.trim());
    } finally {
      setupProgress = undefined;
      testing = false;
    }
  }

  function setRememberPassword(event: Event) {
    rememberPassword = (event.currentTarget as HTMLInputElement).checked;
    if (!rememberPassword) password = '';
  }

  function setCustomAccent(event: Event) {
    useCustomAccent = (event.currentTarget as HTMLInputElement).checked;
    if (useCustomAccent) customAccent = SSH_PALETTES[palette].dark[2];
  }

  async function openRemote(profile: SshProfile, update = false) {
    if (connecting) return;
    const connected = connections.find(entry => entry.online && entry.source.profile.id === profile.id &&
      JSON.stringify(entry.source.profile.target) === JSON.stringify(profile.target));
    connecting = profile.id;
    sourceUpdate = undefined;
    error = '';
    let session: SshConnection | undefined;
    try {
      if (!update && connected) {
        await onSelect({ ...connected.source, profile });
        const version = connected.source.helper?.updateAvailable;
        if (version) sourceUpdate = { profile, version };
        else open = false;
        return;
      }
      if (update && connected) {
        const id = connected.source.connectionId;
        if (source?.connectionId === id) await onSelect(null);
        await disconnectRemote(id);
        markWorkspaceDisconnected(id);
      }
      const core = sshCore();
      if (!core.Channel) throw new Error('This desktop build does not support remote browsing.');
      session = await core.invoke<SshConnection>('ssh_remote_connect', {
        target: profile.target,
        ...(profile.rememberPassword ? { profileId: profile.id } : {}),
        ...(update ? { updateHelper: true } : {}),
        progress: connectionProgress(),
      });
      await onSelect({ ...session, profile });
      const version = session.helper?.updateAvailable;
      if (version) sourceUpdate = { profile, version };
      else open = false;
    } catch (failure) {
      if (session) void disconnectRemote(session.connectionId).catch(() => {});
      const version = offeredUpdate(failure);
      if (version) sourceUpdate = { profile, version };
      error = connectionError(failure, profile.target.host);
    } finally {
      setupProgress = undefined;
      connecting = undefined;
    }
  }

  async function openLocal() {
    error = '';
    try {
      await onSelect(null);
      open = false;
    } catch (failure) { error = sshMessage(failure); }
  }
</script>

{#snippet progressFeedback()}
  {#if setupProgress}
    <div class="source-progress">
      <p role="status">{progressText[setupProgress.phase]}</p>
      {#if setupProgress.phase === 'uploading'}
        <progress aria-label="Helper upload progress" max={setupProgress.totalBytes} value={setupProgress.sentBytes}></progress>
        <span>{Math.floor(setupProgress.sentBytes * 100 / setupProgress.totalBytes)}%</span>
      {/if}
    </div>
  {/if}
{/snippet}

<Popover.Root bind:open>
  <Popover.Trigger bind:ref={trigger} class="brand source-trigger" type="button" aria-label="TAGnetic music sources" title={source ? (online ? 'Music sources · SSH connected' : 'Music sources · SSH disconnected') : 'Music sources'}>
    <BrandWordmark />
    <span class="source-swatch source-online" class:online aria-hidden="true"></span>
    <ChevronDown class="source-chevron" size={13} aria-hidden="true" />
  </Popover.Trigger>
  <Popover.Content class="controller-popover-content source-options" align="start" aria-label="Music sources"
    onCloseAutoFocus={(event) => { if (editing) event.preventDefault(); }}>
      <div class="source-list">
        <button type="button" class="source-row" aria-current={source ? undefined : 'true'} onclick={openLocal} disabled={!!connecting}>
          <HardDrive size={15} aria-hidden="true" /><span class="source-name">Local</span>
          {#if !source}<Check size={14} aria-hidden="true" />{/if}
        </button>
        {#each $sshProfiles as profile (profile.id)}
          {@const session = connections.find(entry => entry.source.profile.id === profile.id)}
          <div class="source-entry">
            <button type="button" class="source-row" disabled={!!connecting}
              aria-current={source?.profile.id === profile.id ? 'true' : undefined} onclick={() => openRemote(profile)}>
              <span class="source-swatch" style:background-color={sshAccent(profile, true)} aria-hidden="true"></span>
              <span class="source-name" title={profile.name}>{connecting === profile.id ? 'Connecting…' : profile.name}</span>
              {#if session && !session.online && !connecting}<span>Reconnect</span>{/if}
              {#if source?.profile.id === profile.id}<Check size={14} aria-hidden="true" />{/if}
            </button>
            <button id={`ssh-profile-${profile.id}`} type="button" class="source-edit"
              onclick={() => edit(profile)} aria-label={`Edit ${profile.name}`}
              disabled={!!connecting || (online && source?.profile.id === profile.id)}
              title={online && source?.profile.id === profile.id ? 'Switch music sources before editing this server' : undefined}>Edit</button>
          </div>
        {/each}
        {#if connecting}
          {@render progressFeedback()}
        {:else if sourceUpdate}
          {@const { profile, version } = sourceUpdate}
          <div class="source-update">
            <p>Helper {version} is available for {profile.name}.</p>
            <Button size="sm" variant="ghost" onclick={() => { sourceUpdate = undefined; open = false; }}>Later</Button>
            <Button size="sm" onclick={() => openRemote(profile, true)}>Update</Button>
          </div>
        {/if}
        {#if error}<p class="source-error" role="alert">{error}</p>{/if}
        <button id="ssh-profile-add" type="button" class="source-row" onclick={() => edit()} disabled={!!connecting}>
          <Plus size={15} aria-hidden="true" /> Add SSH server…
        </button>
      </div>
  </Popover.Content>
</Popover.Root>

<Dialog.Root open={editing} onOpenChange={(value) => { if (!value) closeEditor(); }}>
  <Dialog.Content class="controller-dialog-content" showCloseButton={false}
    overlayProps={{ class: 'controller-dialog-overlay' }}
    onOpenAutoFocus={(event) => { event.preventDefault(); hostInput?.focus({ preventScroll: true }); }}
    onCloseAutoFocus={(event) => { event.preventDefault(); trigger?.focus({ preventScroll: true }); }}
    onEscapeKeydown={(event) => { event.stopPropagation(); if (busy) event.preventDefault(); }}
    onInteractOutside={(event) => { if (busy) event.preventDefault(); }}>
    <form class="modal ssh-dialog" onsubmit={save} oninput={clearTest}>
      <header class="ribbon-tool-header">
        <div>
          <Dialog.Title class="ssh-dialog-title">{previousProfile ? 'Edit SSH server' : 'Add SSH server'}</Dialog.Title>
          <Dialog.Description class="ssh-dialog-description">Connect to a remote music library.</Dialog.Description>
        </div>
        <Button type="button" variant="ghost" size="icon-sm" aria-label="Close" onclick={closeEditor} disabled={busy}>
          <X size={16} aria-hidden="true" />
        </Button>
      </header>

      <div class="ribbon-dialog-fields ssh-dialog-body">
        <div class="source-fields">
          <label>SSH host or alias <Input bind:ref={hostInput} bind:value={host} required placeholder="music.example.com" spellcheck="false" disabled={busy} /></label>
          <label>Display name <Input bind:value={name} placeholder="Use SSH host" disabled={busy} /></label>
          <label>Username <Input bind:value={user} placeholder="From SSH config" disabled={busy} /></label>
          <label>Port <Input type="text" bind:value={port} inputmode="numeric" placeholder="Default" disabled={busy} /></label>
        </div>

        <label class="ssh-checkbox">
          <input type="checkbox" checked={rememberPassword} onchange={setRememberPassword} disabled={busy} /> Remember SSH password
        </label>
        {#if rememberPassword}
          <label class="ssh-field">SSH password
            <Input type="password" bind:value={password} maxlength={1022} autocomplete="off" spellcheck="false"
              aria-describedby="ssh-password-help" placeholder={hasSavedPassword ? 'Password saved' : 'Enter password'} disabled={busy} />
          </label>
          <p class="ssh-help" id="ssh-password-help">
            {hasSavedPassword ? 'Leave blank to keep the saved password.' : 'Saved in your system credential store.'}
          </p>
        {/if}

        <fieldset class="ssh-palette">
          <legend>Server palette</legend>
          <div class="ssh-palette-grid">
            {#each paletteOptions as [id, preset] (id)}
              <label class="ssh-preset">
                <input type="radio" name="ssh-palette" value={id} bind:group={palette} disabled={busy} />
                <span class="ssh-preset-tile" style:--sample-dark-shell={preset.dark[0]} style:--sample-dark-pane={preset.dark[1]} style:--sample-dark-accent={preset.dark[2]}
                  style:--sample-light-shell={preset.light[0]} style:--sample-light-pane={preset.light[1]} style:--sample-light-accent={preset.light[2]}>
                  <span class="ssh-preset-sample" aria-hidden="true">
                    <span></span>{#if palette === id}<Check size={14} />{/if}
                  </span>
                  <span>{preset.label}</span>
                </span>
              </label>
            {/each}
          </div>
          <div class="ssh-custom">
            <label class="ssh-checkbox">
              <input type="checkbox" checked={useCustomAccent} onchange={setCustomAccent} disabled={busy} /> Custom accent
            </label>
            {#if useCustomAccent}
              <input type="color" bind:value={customAccent} aria-label="Custom accent colour" disabled={busy} />
            {/if}
          </div>
        </fieldset>

        {@render progressFeedback()}
        {#if result}
          <div role="status" class="source-result">
            <strong>Connection test passed</strong>
            <span>TAGnetic helper {result.hello.version} · {result.hello.homeFallback ? 'Choose a folder to start' : `${result.hello.roots.length} approved ${result.hello.roots.length === 1 ? 'folder' : 'folders'}`}</span>
          </div>
        {/if}
        {#if helperNotice}<p class="ssh-help helper-notice" role="status">{helperNotice}</p>{/if}
        {#if !busy && (result?.helper?.managed || editingExisting || updateVersion)}
          <div class="source-helper-actions">
            {#if confirmRemove}
              <p>Remove the installed helper from this server?</p>
              <Button size="sm" variant="ghost" type="button" onclick={() => confirmRemove = false}>Keep helper</Button>
              <Button size="sm" variant="destructive" type="button" onclick={uninstallHelper}>Remove helper</Button>
            {:else}
              {#if updateVersion}
                <Button size="sm" variant="secondary" type="button" onclick={() => testConnection(true)}>Update helper to {updateVersion}</Button>
              {/if}
              {#if result?.helper?.managed || editingExisting}
                <Button size="sm" variant="ghost" type="button" onclick={() => confirmRemove = true}>Uninstall helper</Button>
              {/if}
            {/if}
          </div>
        {/if}
        {#if error}<p class="source-error" role="alert">{error}</p>{/if}
      </div>

      <footer class="modal-actions ssh-actions">
        <Button type="button" variant="ghost" onclick={closeEditor} disabled={busy}>Cancel</Button>
        <Button type="button" variant="secondary" onclick={() => testConnection()} disabled={busy}>{testing ? 'Connecting…' : 'Test connection'}</Button>
        <Button type="submit" disabled={busy}>{saving ? 'Saving…' : 'Save'}</Button>
      </footer>
    </form>
  </Dialog.Content>
</Dialog.Root>

<style>
  :global(button.source-trigger),
  :global(button.source-trigger:hover:not(:disabled)),
  :global(button.source-trigger:active) {
    gap: 4px;
    border: 0;
    border-radius: 0;
    background: transparent;
    box-shadow: none;
    cursor: pointer;
  }
  :global(button.source-trigger) { padding-block: 0; padding-inline-start: 0; }
  :global(button.source-trigger:focus-visible) { outline: 2px solid var(--accent); outline-offset: 2px; }
  :global(.source-chevron) { color: var(--muted); }
  :global(.source-trigger:hover .source-chevron),
  :global(.source-trigger[aria-expanded='true'] .source-chevron) { color: var(--accent-ink); }
  :global(.source-options.controller-popover-content) { width: min(264px, calc(100vw - 16px)); }
  .source-list { display: grid; gap: 2px; max-height: min(420px, 60dvh); overflow: auto; }
  .source-error { margin: 0; color: var(--del); }
  .source-result { display: grid; gap: 2px; }
  .source-progress { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: var(--sp-1) var(--sp-2); }
  .source-progress p, .source-update p, .source-helper-actions p { grid-column: 1 / -1; margin: 0; }
  .source-progress p, .source-progress span { font-size: var(--type-help-size); color: var(--muted); }
  .source-progress progress { width: 100%; height: 8px; accent-color: var(--accent); }
  .source-list > .source-progress, .source-update { padding: var(--sp-2); }
  .source-update, .source-helper-actions { display: flex; flex-wrap: wrap; align-items: center; gap: var(--sp-2); }
  .source-update p, .source-helper-actions p { flex-basis: 100%; }
  .helper-notice { margin: 0; }
  .source-result span, .ssh-help { color: var(--muted); font-size: var(--type-help-size); }

  .ssh-dialog.modal {
    box-sizing: border-box;
    width: min(540px, calc(100vw - 24px));
    max-width: none;
    max-height: calc(100dvh - 24px);
    margin: 0;
    color: var(--text);
    background: var(--panel);
    border-radius: var(--r-dialog);
  }
  :global(.ssh-dialog-title) { font-size: 1.125rem; }
  :global(.ssh-dialog-description) { margin-top: var(--sp-2); color: var(--muted); }
  .ssh-dialog-body {
    min-height: 0;
    display: grid;
    gap: var(--sp-3);
    padding: var(--sp-4);
    overflow: auto;
    background: var(--bg);
    border-radius: var(--r-inset);
  }
  .source-fields { display: grid; grid-template-columns: minmax(0, 1.55fr) minmax(0, 1fr); gap: var(--sp-3); }
  .source-fields label, .ssh-field { display: grid; gap: var(--sp-1); font-size: var(--type-body-size); }
  .ssh-checkbox { display: inline-flex; align-items: center; gap: var(--sp-2); width: fit-content; }
  .ssh-checkbox input { margin: 0; accent-color: var(--accent); }
  .ssh-help { margin: calc(-1 * var(--sp-2)) 0 0; }
  .ssh-palette { min-width: 0; margin: 0; padding: 0; border: 0; }
  .ssh-palette legend { margin-bottom: var(--sp-2); padding: 0; font-weight: var(--fw-medium); }
  .ssh-palette-grid { display: grid; grid-template-columns: repeat(6, minmax(0, 1fr)); gap: var(--sp-2); }
  .ssh-preset { position: relative; min-width: 0; cursor: pointer; }
  .ssh-preset input { position: absolute; width: 1px; height: 1px; opacity: 0; }
  .ssh-preset-tile {
    display: grid; gap: var(--sp-1); justify-items: center;
    padding: var(--sp-1) 0;
    border-radius: var(--r-control);
    color: var(--muted);
    font-size: var(--type-help-size);
  }
  .ssh-preset:hover .ssh-preset-tile { background: var(--row-hover); color: var(--text); }
  .ssh-preset input:checked + .ssh-preset-tile { background: var(--row-hover); color: var(--text); }
  .ssh-preset input:focus-visible + .ssh-preset-tile {
    outline: 2px solid var(--accent-ink);
    outline-offset: -2px;
  }
  .ssh-preset-sample {
    --sample-shell: var(--sample-dark-shell);
    --sample-pane: var(--sample-dark-pane);
    --sample-accent: var(--sample-dark-accent);
    box-sizing: border-box; width: 44px; height: 29px; padding: 4px;
    display: flex; align-items: center; gap: 3px;
    border-radius: 6px; background: var(--sample-shell); color: var(--sample-accent);
    border: 1px solid color-mix(in srgb, var(--sample-accent) 42%, var(--sample-shell));
  }
  :global(html[data-theme='light']) .ssh-preset-sample {
    --sample-shell: var(--sample-light-shell);
    --sample-pane: var(--sample-light-pane);
    --sample-accent: var(--sample-light-accent);
  }
  .ssh-preset-sample span {
    flex: 1; align-self: stretch; border-radius: 3px;
    background: var(--sample-pane);
    border-bottom: 3px solid var(--sample-accent);
  }
  .ssh-custom { display: flex; align-items: center; gap: var(--sp-2); margin-top: var(--sp-2); }
  .ssh-custom input[type='color'] { width: 36px; height: 24px; padding: 2px; }
  .ssh-actions { flex-wrap: wrap; gap: var(--sp-2); }
  @media (max-width: 460px) {
    .ssh-palette-grid { grid-template-columns: repeat(3, minmax(0, 1fr)); }
    .ssh-dialog.modal { padding: var(--sp-4); }
  }
  .source-entry { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 2px; }
  .source-row, .source-edit {
    display: flex; align-items: center; gap: 8px; min-height: 32px; min-width: 0;
    padding: 4px 8px; border: 0; border-radius: var(--r-menu-item);
    background: transparent; box-shadow: none; color: var(--text); font: inherit; text-align: left;
  }
  .source-row[aria-current] { color: var(--accent-ink); }
  .source-row:hover:not(:disabled), .source-edit:hover:not(:disabled) { background: var(--row-hover); }
  .source-row:focus-visible, .source-edit:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .source-edit { color: var(--muted); font-size: var(--type-help-size); }
  .source-swatch { width: 10px; height: 10px; border-radius: 50%; flex: none; }
  .source-online { width: 7px; height: 7px; }
  .source-online.online { background: var(--add); }
  .source-name { min-width: 0; flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; text-align: left; }
</style>
