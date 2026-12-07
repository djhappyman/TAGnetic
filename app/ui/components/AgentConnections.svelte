<script lang="ts">
  import { onMount, tick } from 'svelte';
  import AgentMark from './AgentMark.svelte';
  import { Bot, Pencil, Plus } from '@lucide/svelte';
  import { agentClientName, agentDisplayName, hiddenAgentSessions, liveAgentConnections, liveAgentJobs, setAgentVisible, type AgentConnection } from '$lib/agent-visibility';
  import { Button } from '$lib/components/ui/button/index.js';
  import * as Dialog from '$lib/components/ui/dialog/index.js';
  import { mcpGenericConfig, openFolderPairingGrant } from '../js/mcp-install.js';
  let invoke: typeof import('../js/invoke.js').invoke;
  type Review = { draft: string; description?: string; files: number; next_offset?: number; changes: { path: string; rename_to?: string; tags?: { field: string; old?: string; new?: string }[]; artwork?: { old_count: number; new_count: number } }[] };
  type RecoveryOperation = { operation: string; phase: string; proof: string; action?: 'accept_completed' | 'undo_correlated' | 'close_not_written'; guidance: string; batches?: { id: number; description: string; paths: string[]; files?: number }[] };
  type AgentEvent = {payload:{kind:string}};
  type Pairing = { principal_id: string; credential_file: string; profile: string; executable: string };
  type SavedPairing = { id: string; label: string; revoked?: boolean; grant?: { actions: string[] } };
  let enabled = $state(false);
  let ready = $state(false);
  let available = $state(true);
  let sharedStaging = $state(false);
  let recovery = $state.raw<{ recovery_required: boolean; operations: RecoveryOperation[]; guidance?: string }>({ recovery_required: false, operations: [] });
  let busy = $state(false);
  let error = $state('');
  let label = $state('');
  let setupOpen = $state(false);
  let setupLabel = $state('');
  let editingId = $state('');
  let editingName = $state('');
  let seen = $state.raw<Record<string, string>>({});
  const seenKey = 'tagrex.agentConnections.seen';
  let savedPairings = $state.raw<SavedPairing[]>([]);
  let paired = $state.raw<Pairing | null>(null);
  let copyNotice = $state('');
  let rowMessage = $state.raw<{id: string; text: string; fallback?: string} | null>(null);
  let activityOpen = $state(false);
  let review = $state.raw<Review | null>(null);
  let reviewOwner = $state('');
  const command = $derived(paired ? mcpGenericConfig(paired) : '');
  const agents = $derived.by(() => {
    const active = new Map<string, AgentConnection[]>();
    for (const connection of $liveAgentConnections) {
      if (connection.state === 'disconnected') continue;
      const sessions = active.get(connection.principal) ?? [];
      sessions.push(connection);
      active.set(connection.principal, sessions);
    }
    const names = new Map(savedPairings.map(({id, label}) => [id, label]));
    return [...new Set([...active.keys(), ...names.keys()])].map(id => {
      const sessions = active.get(id) ?? [];
      const first = sessions[0];
      const savedLabel = names.get(id);
      const clientName = first ? agentClientName(first) : seen[id] || 'Agent';
      const name = first ? agentDisplayName(first, savedLabel ?? first.label)
        : savedLabel && savedLabel !== 'MCP agent' ? savedLabel : clientName;
      const sessionLabels = [...new Set(sessions.map(session =>
        [agentClientName(session) === name ? '' : agentClientName(session), session.model]
          .filter(Boolean).join(' · ')).filter(Boolean))];
      return {
        id, name, clientName, sessionLabels, sessions, editable:names.has(id),
        activity: sessions.map(session => $liveAgentJobs.get(session.id)).find(Boolean),
        hidden: sessions.filter(session => $hiddenAgentSessions.has(session.id)),
        paused: sessions.length > 0 && sessions.every(session => session.state === 'paused'),
      };
    });
  });
  const connected = $derived(agents.filter(agent => agent.sessions.length));
  const disconnected = $derived(agents.filter(agent => !agent.sessions.length && seen[agent.id]));
  const hasEntries = $derived(connected.length + disconnected.length > 0);
  const native = Boolean((window as Window & { __TAURI__?: { core?: unknown } }).__TAURI__?.core);

  async function refresh() {
    if (!native) return;
    try {
      const status = await invoke('mcp_status', {});
      enabled = status.listening;
      const clients = Array.isArray(status.clients) ? status.clients : status.clients?.clients;
      savedPairings = Array.isArray(clients) ? clients.filter((client: SavedPairing) =>
        !client.revoked && client.grant?.actions.includes('open_folders')) : [];
      available = status.available !== false;
      sharedStaging = status.shared_staging === true;
      if (status.error) error = status.error;
      recovery = status.recovery || { recovery_required: false, operations: [] };
      ready = true;
    } catch (failure) { error = String(failure); }
  }

  async function action(run: () => Promise<unknown>) {
    if (busy) return;
    busy = true; error = '';
    try { await run(); }
    catch (failure) { error = String(failure); }
    finally { await refresh(); busy = false; }
  }

  async function startEdit(id: string, name: string) {
    editingId = id;
    editingName = name;
    await tick();
    const input = document.querySelector<HTMLInputElement>('#mcp-agent-edit-name');
    input?.focus();
    input?.select();
  }

  async function finishEdit() {
    const id = editingId;
    editingId = '';
    await tick();
    document.getElementById(`mcp-edit-${id}`)?.focus({preventScroll:true});
  }

  function saveEdit() {
    const label = editingName.trim();
    if (!editingId || !label) return;
    const principalId = editingId;
    void action(async () => {
      await invoke('mcp_rename_pairing', {principalId, label});
      await finishEdit();
    });
  }

  async function startSetup() {
    setupOpen = true;
    paired = null;
    label = '';
    copyNotice = '';
    await tick();
    document.getElementById('mcp-agent-label')?.focus();
  }

  async function finishSetup() {
    const restoreFocus = document.activeElement?.closest('#mcp-setup');
    setupOpen = false;
    paired = null;
    await tick();
    if (restoreFocus) document.getElementById('mcp-open-setup')?.focus({ preventScroll:true });
  }

  function pair() {
    if (!native || !ready || !available || busy) return;
    void action(async () => {
      if (!enabled) await invoke('mcp_set_enabled', { enabled: true });
      setupLabel = label.trim() || 'MCP agent';
      copyNotice = '';
      const pairing = await invoke('mcp_pair_client', {
        label: setupLabel,
        grant: openFolderPairingGrant(),
      }) as Pairing;
      if (setupOpen && $liveAgentConnections.some(session => session.state !== 'disconnected' && session.principal === pairing.principal_id)) {
        await finishSetup();
      } else if (setupOpen) {
        paired = pairing;
        await tick();
        document.getElementById('mcp-copy-install')?.focus({ preventScroll:true });
      }
    });
  }

  async function copyForAgent(id: string, text: string, notice: string) {
    try {
      await navigator.clipboard.writeText(text);
      rowMessage = {id, text:notice};
    } catch {
      rowMessage = {id, text:'Copy the text below.', fallback:text};
      await tick();
      const field = document.getElementById(`mcp-copy-${id}`) as HTMLTextAreaElement | null;
      field?.focus();
      field?.select();
    }
  }

  function copyPairing(id: string) {
    void action(async () => {
      const pairing = await invoke('mcp_pairing_configuration', {principalId:id}) as Pairing;
      await copyForAgent(id, mcpGenericConfig(pairing), 'Setup copied for this agent.');
    });
  }

  function refreshAgent(id: string, sessions: AgentConnection[]) {
    void action(async () => {
      if (!sessions.length || sessions.some(session => !session.tool_refresh)) {
        await copyForAgent(id, 'Reconnect the existing TAGnetic MCP server using its saved configuration. Refresh its tools, then call workspace.open_folders with action list and action tools for the folder you are working in.',
          'Reconnect prompt copied. Paste it into this agent’s chat.');
        return;
      }
      await Promise.all(sessions.map(session =>
        invoke('mcp_control_agent', {sessionId:session.id, action:'refresh_tools'})));
      rowMessage = {id, text:'Tool refresh requested for this agent.'};
    });
  }

  async function copyCommand(text = command) {
    try {
      await navigator.clipboard.writeText(text);
      copyNotice = 'Copied. Paste this into your client’s MCP settings.';
    } catch {
      const details = document.querySelector<HTMLDetailsElement>('#mcp-setup-details');
      if (details) details.open = true;
      const input = document.querySelector<HTMLTextAreaElement>('#mcp-connection-config');
      input?.focus();
      input?.select();
      copyNotice = 'Selected. Copy this setup and add it to your client.';
    }
  }

  onMount(() => {
    if (!native) return;
    try { seen = JSON.parse(localStorage.getItem(seenKey) || '{}') || {}; }
    catch { seen = {}; }
    const stopWatching = liveAgentConnections.subscribe(connections => {
      const observed = connections.filter(connection => connection.state !== 'disconnected');
      const next = {...seen};
      for (const session of observed) next[session.principal] = agentClientName(session);
      if (observed.some(session => seen[session.principal] !== next[session.principal])) {
        seen = next;
        try { localStorage.setItem(seenKey, JSON.stringify(next)); } catch { /* Settings can run without storage. */ }
      }
      if (paired && observed.some(session => session.principal === paired?.principal_id)) void finishSetup();
    });
    const events = (window as Window & { __TAURI__?: { event?: { listen: (name: string, handler: (event: AgentEvent) => void) => Promise<() => void> } } }).__TAURI__?.event;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let unlisten: (() => void) | undefined;
    let disposed = false;
    const settingsOpened = () => { if (typeof invoke === 'function') void refresh(); };
    const showActivity = () => { activityOpen = true; settingsOpened(); };
    const showReview = (event: Event) => {
      const detail = (event as CustomEvent).detail;
      if (typeof invoke !== 'function' || !detail?.draft || !detail?.principal_id) return;
      activityOpen = true;
      void action(async () => {
        review = await invoke('mcp_review_draft', { principalId: detail.principal_id, draftId: detail.draft });
        reviewOwner = detail.principal_id;
      });
    };
    document.addEventListener('tagrex:settings-opened', settingsOpened);
    document.addEventListener('tagrex:show-agent-recovery', showActivity);
    document.addEventListener('tagrex:review-agent-draft', showReview);
    void import('../js/invoke.js').then(async api => {
      if (disposed) return;
      invoke = api.invoke;
      await refresh();
      if (disposed) return;
      unlisten = await events?.listen('tagrex://agent-event', ({payload}) => {
        if ((activityOpen || payload.kind === 'service_changed') && !timer) timer = setTimeout(() => { timer = undefined; void refresh(); }, 250);
      });
      if (disposed) unlisten?.();
    }).catch(failure => error = String(failure));
    return () => {
      disposed = true; clearTimeout(timer); unlisten?.(); stopWatching();
      document.removeEventListener('tagrex:settings-opened', settingsOpened);
      document.removeEventListener('tagrex:show-agent-recovery', showActivity);
      document.removeEventListener('tagrex:review-agent-draft', showReview);
    };
  });
</script>

<div class="settings-group agent-connections" data-icon="i-agent">
  <div class="mcp-heading">
    <h3>MCP connection</h3>
    {#if native && hasEntries}
      <Button id="mcp-open-setup" size="icon-sm" variant="ghost" class="agent-floating-action" aria-label="Add agent" title="Add agent"
        disabled={!ready || !available || busy || setupOpen} onclick={startSetup}><Plus aria-hidden="true" /></Button>
    {/if}
  </div>

  {#if !native}
    <p class="settings-hint">Pair agents from the Tagnetic desktop app.</p>
  {:else if !hasEntries && !setupOpen}
    <div class="mcp-empty">
      <Bot size={22} aria-hidden="true" />
      <strong>No agents connected</strong>
      <p class="settings-hint">Connect an agent to help stage edits in your open folders.</p>
      <Button id="mcp-open-setup" size="sm" disabled={!ready || !available || busy} onclick={startSetup}>Connect an agent</Button>
    </div>
  {/if}

  {#if ready && available && !enabled && disconnected.length}
    <Button variant="secondary" size="sm" class="mcp-enable" disabled={busy} onclick={() => action(() => invoke('mcp_set_enabled', { enabled: true }))}>Enable agent connections</Button>
  {/if}

  {#snippet editButton(entry: {id:string; name:string; editable:boolean})}
    {#if entry.editable}
      <Button id={`mcp-edit-${entry.id}`} size="icon-xs" variant="ghost" class="agent-floating-action"
        title="Edit connection" aria-label={`Edit ${entry.name}`} disabled={busy} onclick={() => startEdit(entry.id, entry.name)}>
        <Pencil aria-hidden="true" />
      </Button>
    {/if}
  {/snippet}

  {#snippet connectionMessage(id: string)}
    {#if rowMessage?.id === id}
      <div class="mcp-row-message">
        <small role="status">{rowMessage.text}</small>
        {#if rowMessage.fallback}
          <textarea id={`mcp-copy-${id}`} class="mcp-copy-value" aria-label="Text to copy"
            value={rowMessage.fallback} readonly rows="4" spellcheck="false"></textarea>
        {/if}
      </div>
    {/if}
  {/snippet}

  {#snippet connectionEditor(id: string)}
    {#if editingId === id}
      <form class="mcp-agent-form mcp-edit-form" onsubmit={(event) => {event.preventDefault(); saveEdit();}}>
        <label class="settings-hint" for="mcp-agent-edit-name">Display name</label>
        <input id="mcp-agent-edit-name" class="field-value" maxlength="128" required bind:value={editingName} />
        <footer class="mcp-pair-actions">
          <Button size="sm" variant="ghost" class="agent-floating-action" disabled={busy} onclick={finishEdit}>Cancel</Button>
          <Button size="sm" type="submit" disabled={busy || !editingName.trim()}>Save</Button>
        </footer>
      </form>
    {/if}
  {/snippet}

  {#if connected.length}
    <section class="mcp-section" aria-label="Connected agents">
      <h4>Connected</h4>
      <ul class="mcp-roster">
        {#each connected as entry (entry.id)}
          <li>
            <span class={['mcp-agent-dot', { paused:entry.paused }]} aria-hidden="true"></span>
            <AgentMark name={entry.clientName} />
            <div class="mcp-agent-name">
              <strong>{entry.name}</strong>
              {#each entry.sessionLabels as sessionLabel (sessionLabel)}
                <small>{sessionLabel}</small>
              {/each}
              <small class="mcp-agent-task">{entry.activity || (entry.paused ? 'Edits paused' : 'Idle')}</small>
            </div>
            <small>{entry.sessions.length > 1 ? `${entry.sessions.length} sessions` : 'Live'}</small>
            {#if entry.hidden.length}
              <Button size="sm" variant="ghost" onclick={() => entry.hidden.forEach(session => setAgentVisible(session.id, true))}>Show in Agents</Button>
            {/if}
            <Button size="sm" variant="ghost" class="agent-floating-action" disabled={busy}
              onclick={() => refreshAgent(entry.id, entry.sessions)}>
              {entry.sessions.every(session => session.tool_refresh) ? 'Refresh tools' : 'Copy reconnect prompt'}
            </Button>
            {@render editButton(entry)}
            {@render connectionEditor(entry.id)}
            {@render connectionMessage(entry.id)}
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  {#if setupOpen}
    <section class="mcp-setup" id="mcp-setup" aria-labelledby="mcp-setup-title">
      <h4 id="mcp-setup-title">{paired ? setupLabel : hasEntries ? 'Connect another agent' : 'Connect an agent'}</h4>
      {#if paired}
        <p class="settings-hint" role="status">Waiting for agent to connect</p>
        <details id="mcp-setup-details" class="mcp-details">
          <summary>View setup</summary>
          <textarea id="mcp-connection-config" class="mcp-copy-value" aria-label="MCP server configuration" value={command} readonly rows="8" spellcheck="false"></textarea>
        </details>
        {#if copyNotice}<p class="settings-hint" role="status">{copyNotice}</p>{/if}
        <footer class="mcp-pair-actions">
          <Button size="sm" variant="ghost" class="agent-floating-action" disabled={busy} onclick={finishSetup}>Done</Button>
          <Button id="mcp-copy-install" size="sm" onclick={() => copyCommand()}>Copy MCP configuration</Button>
        </footer>
      {:else}
        <form class="mcp-agent-form" onsubmit={(event) => { event.preventDefault(); pair(); }}>
          <label class="settings-hint" for="mcp-agent-label">Agent name</label>
          <input id="mcp-agent-label" class="field-value" type="text" maxlength="128" placeholder="Optional" bind:value={label} />
          <footer class="mcp-pair-actions">
            <Button size="sm" variant="ghost" class="agent-floating-action" disabled={busy} onclick={finishSetup}>Cancel</Button>
            <Button id="mcp-pair-generic" size="sm" type="submit" disabled={busy}>Connect agent</Button>
          </footer>
        </form>
      {/if}
    </section>
  {/if}

  {#if disconnected.length}
    <section class="mcp-section" aria-label="Disconnected agents">
      <h4>Disconnected</h4>
      <ul class="mcp-roster mcp-offline">
        {#each disconnected as entry (entry.id)}
          <li>
            <AgentMark name={entry.clientName} />
            <strong>{entry.name}</strong>
            <Button size="sm" variant="ghost" class="agent-floating-action" disabled={busy} onclick={() => copyPairing(entry.id)}>Copy setup</Button>
            <Button size="sm" variant="ghost" class="agent-floating-action" disabled={busy}
              onclick={() => refreshAgent(entry.id, [])}>Copy reconnect prompt</Button>
            {@render editButton(entry)}
            {@render connectionEditor(entry.id)}
            {@render connectionMessage(entry.id)}
          </li>
        {/each}
      </ul>
    </section>
  {/if}
  {#if error && !activityOpen}<p id="mcp-error" class="agent-error" role="alert">{error}</p>{/if}
</div>

<Dialog.Root bind:open={activityOpen}>
  <Dialog.Content class="agent-activity-dialog" onCloseAutoFocus={(event) => { event.preventDefault(); document.getElementById('agent-activity')?.focus({ preventScroll: true }); }}>
    <Dialog.Title>Review agent work</Dialog.Title>
    <Dialog.Description>Proposed changes and interrupted work.</Dialog.Description>
    <div class="agent-activity-body">
  {#if recovery.recovery_required}
    <section class="agent-review" aria-label="Interrupted agent work">
      <h4 class="settings-sub">Interrupted work</h4>
      <p class="settings-hint">New agent writes are paused until the interrupted operation is checked. Your other work remains available.</p>
      {#if recovery.guidance}<p>{recovery.guidance}</p>{/if}
      {#each recovery.operations as item (item.operation)}
        <div class="agent-file-change">
          <p>{item.guidance}</p>
          {#each item.batches || [] as batch (batch.id)}
            <strong>{batch.description || 'Affected files'}</strong>
            <ul>{#each (batch.paths || []).slice(0, 20) as path (path)}<li>{path}</li>{/each}</ul>
            {#if (batch.files || batch.paths?.length || 0) > 20}<p class="settings-hint">{batch.files || batch.paths.length} affected files; showing the first 20.</p>{/if}
          {/each}
          {#if item.action}
            <Button size="sm" disabled={busy} onclick={() => action(() => invoke('mcp_reconcile_operation', { operationId: item.operation, proof: item.proof, action: item.action }))}>
              {item.action === 'accept_completed' ? 'Keep completed changes' : item.action === 'undo_correlated' ? 'Restore these files' : 'Close unwritten operation'}
            </Button>
          {/if}
        </div>
      {/each}
    </section>
  {/if}
  {#if review}
    <section class="agent-review" aria-label="Agent draft review">
      <div class="settings-row"><h4 class="settings-sub">{review.description || 'Proposed changes'}</h4><Button variant="ghost" size="sm" onclick={() => review = null}>Close review</Button></div>
      <p class="settings-hint">{review.files} files{sharedStaging ? ' · changes are visible in the shared staging area.' : ' · proposed changes.'}</p>
      {#each review.changes as change (change.path)}
        <div class="agent-file-change">
          <strong>{change.path.split(/[\\/]/).pop()}</strong>
          {#if change.rename_to}<p class="settings-hint">Rename to {change.rename_to.split(/[\\/]/).pop()}</p>{/if}
          {#each change.tags || [] as tag (tag.field)}
            <div class="agent-value-change"><span class="settings-hint">{tag.field}</span><del>{tag.old || 'Empty'}</del><span>{tag.new || 'Empty'}</span></div>
          {/each}
          {#if change.artwork}<p class="settings-hint">Artwork: {change.artwork.old_count} → {change.artwork.new_count} images</p>{/if}
        </div>
      {/each}
      {#if review.next_offset}<p class="settings-hint">Showing the first {review.changes.length} files. The full draft is retained.</p>{/if}
      {#if sharedStaging}
        <Button id="mcp-view-staged" size="sm" disabled={busy} onclick={() => { activityOpen = false; document.dispatchEvent(new CustomEvent('tagrex:show-shared-stage')); }}>View staged changes</Button>
      {:else}
        <Button id="mcp-stage-draft" size="sm" disabled={busy} onclick={() => { activityOpen = false; document.dispatchEvent(new CustomEvent('tagrex:adopt-agent-draft', { detail: { principalId: reviewOwner, draftId: review?.draft } })); }}>Stage in app</Button>
      {/if}
    </section>
  {/if}
    {#if error && activityOpen}<p id="mcp-error" class="agent-error" role="alert">{error}</p>{/if}
    </div>
  </Dialog.Content>
</Dialog.Root>

<style>
  .agent-connections { gap: var(--sp-5); }
  .mcp-heading {
    display: flex; align-items: center; justify-content: space-between; gap: var(--sp-3);
  }
  .mcp-heading { min-height: 32px; }
  .mcp-heading h3 { margin: 0; font-size: var(--text-xl); font-weight: var(--fw-semibold); }
  .mcp-section, .mcp-setup { display: grid; min-width: 0; gap: var(--sp-2); }
  .mcp-section h4, .mcp-setup h4 { margin: 0; font-size: var(--text-sm); font-weight: var(--fw-semibold); }
  .mcp-empty {
    display: grid; justify-items: center; gap: var(--sp-2); text-align: center;
    padding: var(--sp-5) var(--sp-3); color: var(--text);
  }
  .mcp-empty p { margin: 0 0 var(--sp-1); }
  .mcp-roster { margin: 0; padding: 0; list-style: none; }
  .mcp-roster li {
    display: flex; flex-wrap: wrap; align-items: center; gap: var(--sp-2); min-height: 46px;
    padding: var(--sp-1) var(--sp-3); box-sizing: border-box;
  }
  .mcp-roster li + li { border-top: 1px solid color-mix(in srgb, var(--muted) 15%, transparent); }
  .mcp-agent-name { display: grid; flex: 1 1 9ch; min-width: 0; }
  .mcp-agent-name small { overflow-wrap: anywhere; }
  .mcp-roster strong { flex: 1 1 9ch; min-width: 0; overflow-wrap: anywhere; font-size: var(--text-sm); font-weight: var(--fw-medium); }
  .mcp-roster small { font-size: var(--text-xs); color: var(--muted); }
  .mcp-agent-dot { width: 6px; height: 6px; flex: none; border-radius: 50%; background: var(--add); }
  .mcp-agent-dot.paused { background: var(--muted); }
  .mcp-section:not(:has(.mcp-offline)) .mcp-roster { border-radius: var(--r-inset); background: var(--bg); }
  .mcp-offline li { padding-inline: 0; color: var(--muted); }
  .mcp-setup { padding: var(--sp-3); border-radius: var(--r-inset); background: var(--bg); }
  .mcp-setup p { margin: 0; }
  .mcp-agent-form { display: grid; gap: var(--sp-1); }
  .mcp-edit-form { flex-basis: 100%; min-width: 0; padding-block: var(--sp-2); }
  .mcp-pair-actions {
    display: flex; justify-content: flex-end; flex-wrap: wrap; align-items: center; gap: var(--sp-2);
  }
  .mcp-agent-form .mcp-pair-actions { margin-top: var(--sp-2); }
  .mcp-details { min-width: 0; color: var(--muted); font-size: var(--text-xs); }
  .mcp-details summary { cursor: pointer; width: fit-content; padding-block: var(--sp-1); }
  .mcp-details summary:focus-visible { outline: 2px solid var(--ring-color); border-radius: var(--r-compact); }
  :global(.mcp-enable) { justify-self: start; }
  :global(.agent-activity-dialog) { max-width: min(620px, calc(100vw - 24px)); background: var(--panel); color: var(--text); }
  .agent-activity-body { max-height: min(65vh, 580px); overflow: auto; }
  .mcp-row-message { flex-basis: 100%; min-width: 0; padding-inline-start: var(--sp-5); padding-bottom: var(--sp-1); }
  .mcp-copy-value {
    display: block; width: 100%; min-width: 0; min-height: 4.5em; resize: vertical;
    margin-block: var(--sp-2); padding: var(--sp-2); box-sizing: border-box;
    border: 0; border-radius: var(--input-radius); background: var(--panel); color: var(--text);
    font: 12px / 1.45 var(--font-literal); overflow-wrap: anywhere;
  }
  .mcp-copy-value:focus-visible { outline: 2px solid var(--ring-color); outline-offset: 1px; }
  .agent-review { max-height: 420px; overflow: auto; margin-top: 24px; padding: 12px; border-radius: var(--input-radius); background: var(--bg); overflow-wrap: anywhere; }
  .agent-file-change { padding-block: 12px; }
  .agent-value-change { display: grid; grid-template-columns: minmax(55px, .7fr) minmax(0, 1fr) minmax(0, 1fr); gap: 8px; margin-top: 6px; font-size: 12px; }
  .agent-value-change del { opacity: .55; }
  .agent-error { color: var(--error); margin-top: 12px; }
</style>
