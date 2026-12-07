// Bridge to the Rust command layer. Inside the Tauri webview this is the real
// IPC; in a plain browser (used to develop/verify the UI) it falls back to a
// small in-memory mock so the interface can be exercised without the native
// shell.
import { mockInvoke } from "./mock.js";
import { message } from "./i18n.js";
import { recordTransformationChanges } from './staging-summary.js';
import { createPlanCodec } from "./plan-codec.js";
import { callRemoteTool, captureRemoteTools, currentRemoteSource, isRemoteWorkspaceActive } from "./workspace-source.js";
import { invokeRemoteArtwork } from "./ssh-artwork.js";

export const TAURI = window.__TAURI__ ? window.__TAURI__.core : null;
const plans = createPlanCodec();

// The remote workbench uses connection-scoped SSH commands. These legacy
// commands resolve the same absolute path against the parked Local session.
// Keep app-wide settings, provider lookups and operation cancellation available.
const LOCAL_WORKSPACE_COMMANDS = new Set([
  'open_library', 'add_library_folder', 'open_drop', 'list_tracks',
  'library_query', 'library_suggest', 'library_duplicates_start', 'library_duplicates_status', 'find_duplicates',
  'read_track', 'read_track_rows', 'trash_files', 'apply_plan', 'quick_write',
  'undo', 'redo', 'redo_count', 'history', 'take_journal_notice',
  'detect_bpm', 'render_column', 'render_columns',
  'read_text_list', 'probe_tags_from_name', 'probe_tags_from_names',
  'preview_rename', 'preview_move', 'preview_tags_from_name', 'preview_tags_from_text',
  'preview_tag_edits', 'preview_field_operations', 'preview_numbering_dialog', 'preview_live_edits',
  'preview_transform', 'preview_transform_groups', 'preview_transform_over_plan',
  'preview_remove_tag_block', 'preview_convert_tag_block', 'tag_block_targets',
  'preview_fix_encoding', 'preview_clear_tags',
  'read_cover_summary', 'read_cover_image', 'read_external_cover', 'artwork_import_sources',
  'preview_cover_embed', 'preview_cover_embed_path', 'preview_cover_set', 'preview_cover_remove',
  'scan_artwork_optimiser', 'artwork_optimiser_thumbnail', 'prepare_artwork_optimiser',
  'preview_import', 'auto_align', 'check_import_order', 'save_release_images',
  'player_play', 'player_set_next',
  'mcp_review_draft', 'mcp_adopt_draft', 'mcp_set_manual_plan', 'mcp_rebase_manual_plan',
  'mcp_shared_stage', 'mcp_shared_stage_delta', 'mcp_shared_stage_asset',
  'mcp_publish_shared_intents', 'mcp_publish_shared_stage', 'mcp_clear_shared_stage', 'mcp_reconcile_operation',
  'plugin:dialog|open', 'plugin:dialog|save',
]);

function usesLocalWorkspace(command, args) {
  return LOCAL_WORKSPACE_COMMANDS.has(command)
    || command.startsWith('export_')
    || command.startsWith('library_benchmark_')
    || (command === 'media_session_update' && Boolean(args?.now?.path));
}

// A failure the backend describes as a code and its values (#268), wrapped so
// it reads as a sentence wherever one is expected.
//
// Every caller already does `toast(String(e), true)`; `toString` is what makes
// that keep working and become translated at the same time. It renders at the
// moment the message is shown, not when the failure happened, so a language
// switched in between is the one the reader gets.
class BackendError extends Error {
  constructor(failure) {
    super(failure && failure.text ? failure.text : String(failure));
    this.name = "BackendError";
    this.failure = failure;
  }

  toString() {
    if (!this.failure || typeof this.failure !== "object") return String(this.failure);
    return message(this.failure.message) || this.failure.text || this.message;
  }
}

const SSH_MASK_COMMANDS = new Set([
  'probe_tags_from_name', 'preview_rename', 'preview_move',
  'tag_block_targets', 'preview_remove_tag_block', 'preview_convert_tag_block', 'preview_fix_encoding',
]);
const SCOPED_EXTRACTIONS = new Set([
  'probe_tags_from_names', 'preview_tags_from_name', 'preview_tags_from_text', 'preview_transform_over_plan',
]);

async function previewSSHExtraction(command, args) {
  const transforming = command === 'preview_transform_over_plan';
  const seedChanges = transforming ? new Map(args.plan.changes.map(change => [change.path, change])) : null;
  const paths = transforming ? args.plan.changes.map(change => change.path) : args.paths;
  if (!paths.length) return callRemoteTool('desktop.preview_mask', {...args, command});
  const scopes = captureRemoteTools(paths);
  const first = scopes[0].scope;
  if (scopes.length === 1) return first.call('desktop.preview_mask', {...args, command});
  if (command === 'preview_tags_from_text') {
    if (!currentRemoteSource()?.hello.capabilities.includes('workspace.text_list_scopes')) {
      throw new Error('Update the SSH helper to use From Text across approved folders.');
    }
    return first.call('connection.preview_text_list', {
      ...args, scopes:scopes.map(entry => ({root:entry.scope.root, paths:entry.paths})),
    });
  }

  const results = await Promise.all(scopes.map(async (entry, index) => {
    const request = transforming ? {...args, plan:{
      ...args.plan, changes:entry.paths.map(path => seedChanges.get(path)),
      unrendered:index === 0 ? args.plan.unrendered : [],
    }} : {...args, paths:entry.paths};
    return plans.accept(await entry.scope.call('desktop.preview_mask', {...request, command}));
  }));
  if (command === 'probe_tags_from_names') {
    const files = new Map();
    results.forEach((result, scope) => scopes[scope].paths.forEach((path, index) => files.set(path, result.files[index])));
    return {...results[0], files:paths.map(path => files.get(path))};
  }
  const changes = new Map(results.flatMap(plan => plan.changes.map(change => [change.path, change])));
  return {
    ...results[0], changes:paths.flatMap(path => changes.has(path) ? [changes.get(path)] : []),
    locked_skipped:results.flatMap(plan => plan.locked_skipped ?? []),
    unrendered:results.flatMap(plan => plan.unrendered ?? []),
  };
}

async function renderSSHColumns(command, args) {
  const {paths} = args;
  if (!paths.length) return callRemoteTool('desktop.preview_mask', {...args, command});
  const single = command === 'render_column';
  const scopes = captureRemoteTools(paths);
  const values = await Promise.all(scopes.map(async entry => {
    const rendered = await entry.scope.call('desktop.preview_mask', {...args, command, paths:entry.paths});
    return {paths:entry.paths, columns:single ? [rendered] : rendered};
  }));
  const order = new Map(paths.map((path, index) => [path, index]));
  const columns = values[0].columns.map((_, column) => {
    const output = Array(paths.length);
    for (const entry of values) {
      const cells = entry.columns[column];
      if (!cells) return null;
      entry.paths.forEach((path, index) => { output[order.get(path)] = cells[index]; });
    }
    return output;
  });
  return single ? columns[0] : columns;
}

export async function invoke(cmd, args) {
  if (isRemoteWorkspaceActive()) {
    const artwork = invokeRemoteArtwork(cmd, args);
    if (artwork) return plans.accept(await artwork);
    if (cmd === 'render_columns' || cmd === 'render_column') return renderSSHColumns(cmd, args);
    if (SCOPED_EXTRACTIONS.has(cmd)) return plans.accept(await previewSSHExtraction(cmd, args));
    if (SSH_MASK_COMMANDS.has(cmd)) return plans.accept(await callRemoteTool('desktop.preview_mask', {...args, command:cmd}));
  }
  if (isRemoteWorkspaceActive() && usesLocalWorkspace(cmd, args)) {
    throw new BackendError('Switch to Local to use this action.');
  }
  try {
    let request = TAURI ? plans.prepare(args) : args;
    if (TAURI && cmd === 'save_settings' && args?.settings?._revision) {
      const { _revision, recovery_notice, ...settings } = args.settings;
      request = { ...request, settings, expectedRevision: _revision };
    }
    const result = plans.accept(await (TAURI ? TAURI.invoke(cmd, request) : mockInvoke(cmd, request)));
    recordTransformationChanges(cmd, args, result);
    if (TAURI && cmd === 'save_settings' && typeof result === 'string') {
      args.settings._revision = result;
      document.dispatchEvent(new CustomEvent('tagrex:settings-saved', { detail: { ...args.settings } }));
    }
    return result;
  } catch (failure) {
    // The mock rejects the same shapes the backend does — including the plain
    // strings it still uses for the failures it invents itself — so the browser
    // path exercises this and not a simpler one.
    throw new BackendError(failure);
  }
}
