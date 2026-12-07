import { sshCore } from '../lib/ssh-workbench';
import { toast } from './dom.js';
import { hydratePlanResponse } from './plan-codec.js';

// These producers take independent per-file intentions. Their resulting plans
// join the connection's Stage before a single reviewed Apply.
const SCOPED_DRAFTS = new Set([
  'draft.create', 'draft.rename', 'draft.transform', 'draft.from_name',
  'draft.clear_tags', 'draft.remove_block', 'draft.artwork', 'draft.import',
  'desktop.artwork_import',
]);

const delay = milliseconds => new Promise(resolve => setTimeout(resolve, milliseconds));
const operationKey = () => Array.from(crypto.getRandomValues(new Uint8Array(16)),
  byte => byte.toString(16).padStart(2, '0')).join('');

function openRootStage(source, root, publish) {
  const contains = path => path === root || path.startsWith(root.replace(/\/$/, '') + '/');
  const call = (tool, args = {}) => sshCore().invoke('ssh_remote_workspace_call', {
    connectionId: source.connectionId, root, tool, args,
  });

  let ready = false;
  let snapshot = {revision:0, plan:null};
  let history = {entries:[], redo:null, undo:null};
  let timer = null;
  let pending = new Map();
  const invalid = new Set();
  let workflow = Promise.resolve();
  let publishing = 0;
  let admitted = null;
  let operation = null;
  let cancelRequested = false;

  function notify() {
    publish(snapshot, history);
  }
  function receive(next) {
    if (next.revision >= snapshot.revision) snapshot = hydratePlanResponse(next);
    notify();
  }
  async function refreshHistory() {
    const [historyResult, operationsResult] = await Promise.all([
      call('history.list'), call('operations.status'),
    ]);
    const entries = operationsResult.operations
      .filter(entry => entry.result?.batch)
      .sort((a, b) => b.result.batch.id - a.result.batch.id);
    const top = historyResult.batches[0]?.id;
    history = {
      entries,
      undo: entries.find(entry => entry.result.batch.id === top && !entry.result.undone)?.id ?? null,
      redo: historyResult.redo_count ? entries.find(entry => entry.result.undone)?.id ?? null : null,
      redoRevision: historyResult.redo_revision,
    };
    notify();
  }
  function enqueue(run) {
    const request = workflow.catch(() => {}).then(run);
    workflow = request;
    return request;
  }
  function flush() {
    clearTimeout(timer);
    timer = null;
    if (!pending.size) return workflow.catch(error => {
      // Failed edit batches restore their raw inputs. A completed tool error
      // should not block unrelated Stage actions or a transport reconnect.
      if (pending.size) throw error;
    });
    const edits = [...pending.values()];
    pending = new Map();
    publishing++;
    return enqueue(async () => {
      try {
        const origins = Object.fromEntries(edits.filter(edit => edit.folderOrigin).map(edit => [edit.path, edit.folderOrigin]));
        const next = await call('desktop.edit', {
          revision:snapshot.revision,
          edits:edits.map(({path, field, value}) => ({path, field, value})),
          ...(Object.keys(origins).length ? {folder_origins:origins} : {}),
        });
        receive(next);
      } catch (error) {
        // Keep the latest submitted value available for the next edit/retry.
        for (const edit of edits) {
          const key = edit.path + '\0' + edit.field;
          if (!pending.has(key)) pending.set(key, edit);
        }
        throw error;
      } finally {
        publishing--;
        notify();
      }
    });
  }
  function edit(edits) {
    for (const change of edits) {
      if (!contains(change.path)) continue;
      const key = change.path + '\0' + change.field;
      if (change.valid === false) {
        pending.delete(key);
        invalid.add(key);
      } else {
        invalid.delete(key);
        pending.set(key, change);
      }
    }
    clearTimeout(timer);
    timer = setTimeout(() => flush().catch(showError), 180);
    notify();
  }
  async function clear() {
    clearTimeout(timer);
    pending.clear();
    invalid.clear();
    await enqueue(async () => receive(await call('desktop.clear', {revision:snapshot.revision})));
  }
  async function apply(paths, progress) {
    cancelRequested = false;
    await flush();
    if (cancelRequested) throw new Error('Apply stopped before writing.');
    if (invalid.size) throw new Error('Correct the invalid tags before applying');
    const selection = [...paths].sort();
    const intent = JSON.stringify([snapshot.revision, selection]);
    if (admitted?.intent !== intent) admitted = {intent, key:operationKey()};
    const receipt = await call('desktop.apply', {
      paths:selection, revision:snapshot.revision, idempotency_key:admitted.key,
    });
    return waitForOperation(receipt, progress);
  }
  async function quick(tool, args, progress) {
    cancelRequested = false;
    await flush();
    if (cancelRequested) throw new Error('Apply stopped before writing.');
    const intent = JSON.stringify([tool, args]);
    if (admitted?.intent !== intent) admitted = {intent, key:operationKey()};
    const receipt = await call('desktop.quick', {tool, args, idempotency_key:admitted.key});
    return waitForOperation(receipt, progress);
  }
  async function waitForOperation(receipt, progress) {
    operation = receipt.operation;
    try {
      if (cancelRequested) await call('operations.cancel', {operation}).catch(showError);
      for (;;) {
        const status = (await call('operations.status', {operation})).operations[0];
        if (status.status === 'succeeded') {
          admitted = null;
          await refresh().catch(showError);
          return status.result;
        }
        if (!['queued', 'preflight', 'writing', 'rolling_back'].includes(status.status)) {
          admitted = null;
          throw new Error(status.error?.message ?? status.status);
        }
        progress(status);
        await delay(180);
      }
    } finally {
      operation = null;
    }
  }
  async function prepare(tool, args, report = false, isCurrent = () => true, onResult = () => {}, onDispatch = () => {}) {
    await flush();
    return enqueue(async () => {
      if (!isCurrent()) return null;
      onDispatch();
      const result = await call(tool, args);
      onResult(result);
      receive(await call('desktop.stage'));
      return report ? result : snapshot.plan;
    });
  }
  async function readTracks(paths) {
    const {tracks} = await call('files.read', {paths});
    return tracks;
  }
  async function historyAction(redo, mode) {
    const id = redo ? history.redo : history.undo;
    if (!id) return;
    const result = await call(redo ? 'history.redo' : 'history.undo', {
      operation:id, ...(redo ? {redo_revision:history.redoRevision} : mode ? {mode} : {}),
    });
    await refresh();
    return result;
  }
  async function refreshStage() {
    const stage = await call('desktop.stage');
    if (ready && stage.revision <= snapshot.revision) return;
    ready = true;
    receive(stage);
  }
  async function refresh() {
    await refreshStage();
    await refreshHistory();
  }
  function showError(error) {
    toast(error?.message ?? String(error), true);
  }

  return {
    root, contains, call, refresh, refreshStage, edit, flush, clear, apply, quick, historyAction, prepare, readTracks,
    cancel() {
      cancelRequested = true;
      return operation ? call('operations.cancel', {operation}) : Promise.resolve();
    },
    ready: () => ready,
    pending: () => publishing > 0 || pending.size > 0 || invalid.size > 0,
  };
}

// Mount one Staged view per connection, even when its tabs span approved
// library roots. Root leases and revision checks stay on their own helper.
export function openRemoteStage(source, publish, folder, rememberedRoots = [], importHistory = []) {
  const {roots, capabilities} = source.hello;
  if (!roots.length || !capabilities.includes('workspace.call')) return null;
  const managed = capabilities.includes('workspace.folder');
  const groupedWrites = capabilities.includes('workspace.group_apply');
  const inside = (root, path) => Boolean(path && (path === root || path.startsWith(root.replace(/\/$/, '') + '/')));
  const scopes = new Map();
  let focused = folder;
  let revision = 0;
  let combined = {revision:0, plan:null};
  let history = {entries:[], undo:null, redo:null};
  let activeOperation;
  let stopApply = false;
  let groupHistory = [];
  let groupedRedo;
  let groupAdmission;
  let pendingImport;
  let undoingImport = false;
  let importEpoch = 0;
  const callGroup = (tool, args = {}) => sshCore().invoke('ssh_remote_workspace_call', {
    connectionId:source.connectionId, root:roots[0], tool:`connection.group_${tool}`, args,
  });

  function removeImportReceipt(action, receipt) {
    const received = action.indexOf(receipt);
    if (received >= 0) action.splice(received, 1);
    const position = importHistory.indexOf(action);
    if (!action.length && position >= 0) importHistory.splice(position, 1);
  }

  async function prepareImport(request, coverUpload, isCurrent, action) {
    const positions = new Map(request.paths.map((path, index) => [path, index]));
    const hasTracks = request.import.tracks.length > 0;
    for (const [scope, selected] of partition(request.paths)) {
      if (!isCurrent()) return null;
      const paths = hasTracks ? selected.filter(path => positions.get(path) < request.import.tracks.length) : selected;
      const receipt = {root:scope.stage.root, undo:operationKey()};
      const payload = {...request, paths, selection_paths:selected, import_id:receipt.undo};
      if (hasTracks) payload.import_indices = paths.map(path => positions.get(path));
      const asset = coverUpload && paths.length
        ? (await scope.stage.call('artwork.upload', coverUpload)).asset
        : undefined;
      try {
        if (asset) payload.asset = asset;
        await scope.stage.prepare('desktop.import_release', payload, true, isCurrent, ({undo}) => {
          if (!undo) removeImportReceipt(action, receipt);
        }, () => {
          // The helper accepts this ID as its Undo token. Remember it at
          // dispatch so a lost acknowledgement remains undoable after reconnect.
          if (!action.length) {
            importHistory.push(action);
            if (importHistory.length > 20) importHistory.shift();
          }
          action.push(receipt);
        });
      } finally {
        if (asset) await scope.stage.call('handles.release', {handle:asset}).catch(() => {});
      }
    }
    return combined.plan;
  }

  function chooseRoot(path, create = false) {
    if (!path) return;
    const approved = roots.filter(root => inside(root, path)).sort((a,b) => b.length - a.length)[0];
    if (!approved) return;
    if (!managed) return approved;
    const known = [...scopes.keys()].filter(root => inside(root,path)).sort((a,b) => b.length - a.length)[0];
    if (known || !create || path === approved) return known;
    const relative = path.slice(approved.replace(/\/$/, '').length + 1);
    if (relative.split('/').some(part => !part || part.startsWith('.'))) return;
    return path;
  }
  function active() {
    return scopes.get(chooseRoot(focused)) || (!focused ? [...scopes.values()][0] : undefined);
  }
  function rebuild(planChanged) {
    if (planChanged) {
      const plans = [...scopes.values()].map(scope => scope.snapshot?.plan).filter(Boolean);
      // Each per-root plan's image pool was already hydrated before merging.
      const changeMap = new Map();
      for (const plan of plans) for (const change of plan.changes) changeMap.set(change.path, change);
      const changes = [...changeMap.values()];
      combined = {
        revision:++revision,
        plan:changes.length ? {...plans[0], changes,
          notes:plans.flatMap(plan => plan.notes || []),
          locked_skipped:plans.flatMap(plan => plan.locked_skipped || []),
          unrendered:plans.flatMap(plan => plan.unrendered || []),
        } : null,
      };
    }
    const entries = [
      ...[...scopes.values()].flatMap(scope => scope.history?.entries || []),
      ...groupHistory,
    ];
    const order = entry => entry.result.connection_order || 0;
    entries.sort((a,b) => order(b) - order(a) ||
      b.result.batch.applied_at - a.result.batch.applied_at || b.result.batch.id - a.result.batch.id);
    const groupedUndo = entries.find(entry => entry.id.startsWith('group_') && !entry.result.undone)?.id;
    const ownsHistory = (entry, action) => entry.id === (action === 'undo' ? groupedUndo : groupedRedo) ||
      [...scopes.values()].some(scope => scope.history?.[action] === entry.id);
    const undo = entries.find(entry => ownsHistory(entry, 'undo'));
    const redo = entries.filter(entry => ownsHistory(entry, 'redo') &&
      (entry.result.undo_order || 0) >= (undo ? order(undo) : 0))
      .sort((a,b) => (b.result.undo_order || 0) - (a.result.undo_order || 0))[0];
    history = {entries, undo:undo?.id ?? null, redo:redo?.id ?? null};
    publish(combined, history);
  }
  function add(root) {
    if (!root || scopes.has(root)) return scopes.get(root);
    const scope = {};
    scope.stage = openRootStage(source, root, (snapshot, nextHistory) => {
      const changed = scope.snapshot !== snapshot;
      scope.snapshot = snapshot;
      scope.history = nextHistory;
      rebuild(changed);
    });
    scopes.set(root, scope);
    return scope;
  }
  function load(scope) {
    if (!scope) return Promise.resolve();
    if (!scope.loading) scope.loading = scope.stage.refresh().finally(() => { scope.loading = null; });
    return scope.loading;
  }
  function refreshAgentStage(root) {
    const scope = scopes.get(root) ?? add(chooseRoot(root, true));
    if (!scope) return Promise.resolve();
    scope.agentStageDirty = true;
    if (!scope.agentRefresh) {
      scope.agentRefresh = (async () => {
        while (scope.agentStageDirty) {
          await delay(48);
          scope.agentStageDirty = false;
          await scope.stage.refreshStage();
        }
      })().finally(() => { scope.agentRefresh = null; });
    }
    return scope.agentRefresh;
  }
  function focusFolder(path) {
    focused = path;
    const scope = add(chooseRoot(path, true));
    rebuild(false);
    return scope?.stage.ready() ? Promise.resolve() : load(scope);
  }
  function entryForPath(path) {
    return scopes.get(chooseRoot(path));
  }
  function partition(paths, owner = entryForPath) {
    const grouped = new Map();
    for (const path of paths) {
      const scope = owner(path);
      if (!scope?.stage.ready()) throw new Error('Open the approved SSH folder for each selected file.');
      if (!grouped.has(scope)) grouped.set(scope, []);
      grouped.get(scope).push(path);
    }
    return grouped;
  }
  function partitionStaged(paths) {
    const selected = new Set(paths);
    const owners = new Map();
    for (const scope of scopes.values()) {
      for (const {path} of scope.snapshot?.plan?.changes ?? []) {
        if (!selected.has(path)) continue;
        if (owners.has(path) && owners.get(path) !== scope) {
          throw new Error('The same track has staged changes in more than one SSH workspace.');
        }
        owners.set(path, scope);
      }
    }
    // Opening a nested tab can change the default writer for future edits.
    // Apply follows the workspace that already holds each reviewed change.
    return partition(paths, path => owners.get(path) ?? entryForPath(path));
  }
  function requested(args) {
    const paths = args?.paths || args?.targets?.map(target => target.path) || (args?.path ? [args.path] : []);
    if (!paths.length) {
      const scope = active();
      if (!scope?.stage.ready()) throw new Error('Open a writable SSH music folder.');
      return scope;
    }
    const groups = [...partition(paths).keys()];
    if (groups.length !== 1) throw new Error('This command uses one approved SSH folder at a time.');
    return groups[0];
  }
  function folderArtwork(groups, paths, stage) {
    if (!capabilities.includes('workspace.folder_artwork_scopes')) {
      throw new Error('Update the SSH helper to embed folder artwork across approved folders.');
    }
    return groups[0][0].stage.call(stage ? 'connection.stage_folder_artwork' : 'connection.folder_artwork', {
      paths, scopes:groups.map(([scope, selected]) => ({root:scope.stage.root, paths:selected})),
    });
  }
  async function refreshGroupHistory(recover = false) {
    if (!groupedWrites) return;
    let current = await callGroup('history');
    if (recover && current.pending?.length) {
      for (const operation of current.pending) {
        const status = await callGroup('status', {operation});
        if (status.status === 'recovery_required') {
          try {
            const result = await callGroup('recover', {operation});
            if (result.status === 'failed' && result.error) toast(result.error, true);
          } catch (error) { toast(error?.message ?? String(error), true); }
        }
      }
      current = await callGroup('history');
    }
    groupHistory = current.entries;
    groupedRedo = current.redo;
    rebuild(false);
  }
  async function moveDestinationGroups(groups) {
    const included = new Map(groups.map(([scope]) => [scope.stage.root, scope]));
    let reviewedMove = false;
    for (const [scope, paths] of groups) {
      if (!scope.snapshot.reorganize_targets) continue;
      const selected = new Set(paths);
      for (const {path, root} of scope.snapshot.reorganize_targets) {
        if (!selected.has(path)) continue;
        reviewedMove = true;
        if (!included.has(root)) included.set(root, add(root));
      }
    }
    const destinations = [...included.values()].filter(scope => !groups.some(([origin]) => origin === scope));
    await Promise.all(destinations.map(load));
    return {groups:[...groups, ...destinations.map(scope => [scope, []])], reviewedMove};
  }
  async function prepareMove(groups, request, stage, isCurrent) {
    const destinationRoot = request.destination ? chooseRoot(request.destination, true) : null;
    if (request.destination && !destinationRoot) throw new Error('Choose a destination inside an approved SSH folder.');
    const crossRoot = destinationRoot && groups.some(([scope]) => scope.stage.root !== destinationRoot);
    const supportsReview = capabilities.includes('workspace.reorganize_scopes');
    if (crossRoot && !supportsReview) {
      throw new Error('Update the TAGnetic helper to reorganize across approved SSH folders.');
    }
    const plans = [];
    for (const [scope, paths] of groups) {
      if (!isCurrent()) return null;
      const payload = {...request, paths};
      if (stage && !supportsReview) {
        plans.push(await scope.stage.prepare('draft.move', payload));
      } else {
        payload.destination_root = destinationRoot || scope.stage.root;
        payload.destination ||= scope.stage.root;
        if (stage) {
          plans.push(await scope.stage.prepare('desktop.reorganize_to', payload, true));
        } else {
          await scope.stage.flush();
          if (!isCurrent()) return null;
          plans.push(hydratePlanResponse(await scope.stage.call('desktop.preview_reorganize_to', payload)));
        }
      }
    }
    const present = plans.filter(Boolean);
    return present.length ? {
      ...present[0],
      changes:present.flatMap(plan => plan.changes),
      unrendered:present.flatMap(plan => plan.unrendered || []),
    } : null;
  }
  async function applyGroup(groups, progress, quick) {
    if (!groupedWrites) throw new Error('Update the SSH helper to apply changes across multiple approved folders.');
    await Promise.all(groups.map(([scope]) => scope.stage.flush()));
    if (stopApply) throw new Error('Apply stopped before writing.');
    const reviewed = groups.map(([scope, paths]) => ({
      root:scope.stage.root, revision:scope.snapshot.revision, paths:[...paths].sort(),
    })).sort((a,b) => a.root.localeCompare(b.root));
    const intent = JSON.stringify([reviewed, quick]);
    if (groupAdmission?.intent !== intent) groupAdmission = {intent,key:operationKey()};
    const receipt = await callGroup('apply', {scopes:reviewed,idempotency_key:groupAdmission.key, quick});
    const operation = receipt.operation;
    activeOperation = {cancel:() => callGroup('cancel', {operation})};
    try {
      if (stopApply) await activeOperation.cancel();
      for (;;) {
        const status = await callGroup('status', {operation});
        if (status.status === 'succeeded') {
          groupAdmission = undefined;
          await Promise.all(groups.map(([scope]) => load(scope)));
          await refreshGroupHistory();
          return status.result;
        }
        if (!['queued','writing','settling'].includes(status.status)) {
          if (status.status !== 'recovery_required') groupAdmission = undefined;
          throw new Error(status.error || `Grouped Apply ${status.status.replaceAll('_', ' ')}.`);
        }
        progress(status);
        await delay(180);
      }
    } finally { activeOperation = undefined; }
  }
  if (managed) {
    for (const path of rememberedRoots) add(chooseRoot(path,true));
    add(chooseRoot(folder,true));
  } else {
    for (const root of roots) add(root);
  }
  return {
    get root() { return active()?.stage.root; },
    roots: () => [...scopes.keys()],
    contains: path => Boolean(entryForPath(path)?.stage.ready()),
    ready: () => Boolean(active()?.stage.ready()),
    hasReadyRoot: () => [...scopes.values()].some(scope => scope.stage.ready()),
    focusFolder,
    ensureFolder: path => load(add(chooseRoot(path,true))),
    refreshAgentStage,
    scoped(path) { return (path ? entryForPath(path) : active())?.stage; },
    async refresh(root) {
      if (root) return load(scopes.get(root));
      await refreshGroupHistory(true);
      for (const scope of scopes.values()) await load(scope);
    },
    call(tool, args = {}) {
      if (tool === 'desktop.folder_artwork') {
        const groups = [...partition(args.paths)];
        if (groups.length > 1) return folderArtwork(groups, args.paths, false);
      }
      return requested(args).stage.call(tool, args);
    },
    async previewNumbers(args) {
      const selected = [...partition(args.paths)];
      if (selected.length <= 1) return requested(args).stage.call('desktop.preview_numbers', args);
      if (!capabilities.includes('workspace.group_numbering')) {
        throw new Error('Update the SSH helper to number tracks across approved folders.');
      }
      return callGroup('preview_numbers', {
        ...args,
        scopes:selected.map(([scope, paths]) => ({
          root:scope.stage.root, revision:scope.snapshot.revision, paths,
        })),
      });
    },
    edit(edits) {
      const paths = [...new Set(edits.map(edit => edit.path))];
      for (const [scope, selected] of partition(paths)) {
        const names = new Set(selected);
        scope.stage.edit(edits.filter(edit => names.has(edit.path)));
      }
    },
    async flush() {
      for (const scope of scopes.values()) await scope.stage.flush();
    },
    async clear() {
      importEpoch++;
      await pendingImport?.task.catch(() => {});
      for (const scope of scopes.values()) if (scope.stage.ready()) await scope.stage.clear();
      importHistory.length = 0;
    },
    clearImportHistory() { importHistory.length = 0; },
    importPending: () => Boolean(pendingImport || undoingImport),
    hasImportUndo: () => capabilities.includes('workspace.import_history') &&
      Boolean(pendingImport || undoingImport || importHistory.length),
    async undoImport(isCurrent) {
      if (undoingImport) return null;
      undoingImport = true;
      rebuild(false);
      try {
        const pending = pendingImport;
        if (pending) pending.cancelled = true;
        await pending?.task.catch(() => {});
        const action = pending?.action ?? importHistory.at(-1);
        if (!action?.length || !isCurrent()) return null;
        let reverted = 0;
        let skipped = 0;
        while (action.length && isCurrent()) {
          const receipt = action.at(-1);
          const scope = scopes.get(receipt.root);
          if (!scope) {
            removeImportReceipt(action, receipt);
            skipped++;
            continue;
          }
          if (!scope.stage.ready()) await load(scope);
          const result = await scope.stage.prepare('desktop.undo_release_import', {undo:receipt.undo}, true, isCurrent,
            () => removeImportReceipt(action, receipt));
          if (!result) break;
          reverted += result.reverted;
          skipped += result.skipped || Number(Boolean(result.expired));
        }
        return {reverted, skipped};
      } finally {
        undoingImport = false;
        rebuild(false);
      }
    },
    async apply(paths, progress) {
      stopApply = false;
      const selectedGroups = [...partitionStaged(paths)];
      const {groups, reviewedMove} = await moveDestinationGroups(selectedGroups);
      if (groups.length > 1 || reviewedMove) return applyGroup(groups, progress);
      const [scope, selected] = groups[0];
      activeOperation = scope.stage;
      try {
        const result = await scope.stage.apply(selected, progress);
        await refreshGroupHistory();
        return result;
      } finally { activeOperation = undefined; }
    },
    async quick(tool, args, progress) {
      stopApply = false;
      const groups = args.paths?.length ? [...partition(args.paths)] : [];
      if (groups.length > 1) {
        if (!capabilities.includes('workspace.quick_scopes')) {
          throw new Error('Update the TAGnetic helper to write across approved SSH folders.');
        }
        const quick = groups.map(([scope, paths]) => {
          const selected = new Set(paths);
          const request = {...args, paths};
          if (args.edits) request.edits = args.edits.filter(edit => selected.has(edit.path));
          if (args.expected) request.expected = args.expected.filter(edit => selected.has(edit.path));
          return {root:scope.stage.root, tool, args:request};
        });
        return applyGroup(groups, progress, quick);
      }
      const scope = requested(args);
      activeOperation = scope.stage;
      try {
        const result = await scope.stage.quick(tool, args, progress);
        await refreshGroupHistory();
        return result;
      } finally { activeOperation = undefined; }
    },
    async prepare(tool, args, report, isCurrent = () => true) {
      if (!isCurrent()) return null;
      const {coverUpload, ...request} = args;
      if (tool === 'draft.import' && capabilities.includes('workspace.import_history')) {
        if (undoingImport) throw new Error('Wait for the current release Undo to finish.');
        const previous = pendingImport;
        const action = [];
        const epoch = importEpoch;
        const pending = {action, cancelled:false, task:null};
        pending.task = (async () => {
          await previous?.task.catch(() => {});
          return prepareImport(request, coverUpload, () => epoch === importEpoch && !pending.cancelled && isCurrent(), action);
        })();
        pendingImport = pending;
        rebuild(false);
        try {
          return await pending.task;
        } finally {
          if (pendingImport === pending) pendingImport = null;
          rebuild(false);
        }
      }
      if (tool === 'desktop.preview_reorganize' || tool === 'draft.move') {
        return prepareMove([...partition(request.paths)], request, tool === 'draft.move', isCurrent);
      }
      if (tool === 'desktop.stage_folder_artwork') {
        const groups = [...partition(request.paths)];
        if (groups.length > 1) {
          await Promise.all(groups.map(([scope]) => scope.stage.flush()));
          if (!isCurrent()) return null;
          let staged = false;
          try {
            await folderArtwork(groups, request.paths, true);
            staged = true;
          } finally {
            const refreshed = await Promise.allSettled(groups.map(([scope]) => load(scope)));
            const failure = refreshed.find(result => result.status === 'rejected');
            if (staged && failure) throw failure.reason;
          }
          return combined.plan;
        }
      }
      if (!request.paths?.length || !SCOPED_DRAFTS.has(tool) || request.draft || request.ssh_review) {
        return requested(request).stage.prepare(tool, request, report);
      }

      const groups = [...partition(request.paths)];
      const artworkImport = tool === 'desktop.artwork_import';
      if (groups.length > 1 && ((report && !artworkImport) || request.asset || request.release)) {
        throw new Error('This review belongs to one approved SSH folder.');
      }
      const positions = new Map(request.paths.map((path, index) => [path, index]));
      let result;
      const artworkReport = {matched:0, missing:0, skipped_existing:0};
      for (const [scope, paths] of groups) {
        if (!isCurrent()) return null;
        const payload = {...request, paths};
        if (groups.length > 1 && payload.edits) {
          const included = new Set(paths);
          payload.edits = payload.edits.filter(edit => included.has(edit.path));
        }
        if (groups.length > 1 && tool === 'draft.import') {
          const tracks = payload.import.tracks;
          if (tracks.length) {
            payload.paths = paths.filter(path => positions.get(path) < tracks.length);
            if (!payload.paths.length) continue;
            payload.import_indices = payload.paths.map(path => positions.get(path));
          }
        }
        const asset = coverUpload ? (await scope.stage.call('artwork.upload', coverUpload)).asset : undefined;
        try {
          if (!isCurrent()) return null;
          if (asset) payload.asset = asset;
          result = await scope.stage.prepare(tool, payload, report);
          if (artworkImport && report) {
            for (const key of Object.keys(artworkReport)) artworkReport[key] += result[key];
          }
        } finally {
          if (asset) await scope.stage.call('handles.release', {handle:asset}).catch(() => {});
        }
      }
      if (artworkImport && report) return artworkReport;
      return groups.length > 1 ? combined.plan : result;
    },
    async readTracks(paths) {
      const rows = [];
      for (const [scope, selected] of partition(paths)) rows.push(...await scope.stage.readTracks(selected));
      return rows;
    },
    async historyAction(redo, mode) {
      const action = redo ? 'redo' : 'undo';
      const operation = history[action];
      if (operation?.startsWith('group_')) {
        const entry = history.entries.find(entry => entry.id === operation);
        const result = await callGroup(action, {
          operation, expected_batch:entry?.result.batch.id, ...(mode ? {mode} : {}),
        });
        await refreshGroupHistory();
        await Promise.all([...scopes.values()].map(load));
        return result;
      }
      const scope = [...scopes.values()].find(entry => entry.history?.[action] === operation);
      const result = await scope?.stage.historyAction(redo, mode);
      await refreshGroupHistory();
      return result;
    },
    cancel() {
      stopApply = true;
      return activeOperation?.cancel() ?? Promise.resolve();
    },
    pending: () => Boolean(pendingImport || undoingImport) || [...scopes.values()].some(scope => scope.stage.pending()),
  };
}
