import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import * as state from '../../app/ui/js/state.js';
import * as live from '../../app/ui/js/live-preview.js';
import { workingField } from '../../app/ui/js/working-values.js';
import { createPlanCodec } from '../../app/ui/js/plan-codec.js';
import { recordTransformationChanges } from '../../app/ui/js/staging-summary.js';
import { isRemoteWorkspaceActive, setRemoteWorkspaceActive } from '../../app/ui/js/workspace-source.js';

test('the same absolute path in an SSH library cannot inherit the parked Local draft', () => {
  globalThis.document = new EventTarget();
  const path = '/fixture/shared/track.flac';
  const local = [{ path, tags: { title: 'Local title' } }];
  const cover = { mime: 'image/png', data_base64: 'fixture' };
  const coverChange = { old: [], new: [cover] };
  const input = { changes: [{ path, tag_changes: [{ field: 'album', new: 'Local stage' }] }] };
  const plan = { changes: [{ path, tag_changes: input.changes[0].tag_changes, cover_change: coverChange }] };
  const diff = new Map([[path, plan.changes[0]]]);
  const applySelection = new Set([path]);
  const dropFolders = ['/fixture/shared'];
  state.setTracks(local);
  state.selection.add(path);
  state.setActiveRowPath(path);
  state.setSessionRoot('/fixture/shared');
  state.setDropFolders(dropFolders);

  const imported = live.beginLiveImport();
  assert.equal(live.replaceLiveImport({
    changes: [{ path, tag_changes: [{ field: 'artist', new: 'Imported artist' }] }],
  }, cover, [path], imported), true);
  live.finishLiveImport(imported);
  live.adoptLiveCoverPlan(plan, [path]);
  live.recordLiveField([path], 'title', 'Invalid Local input', false);
  state.setDiffByPath(diff);
  state.setApplySelection(applySelection);
  state.setPendingImportCover(cover);
  state.setPreviewSource('edits');
  state.setPreviewDecorator(() => plan);
  state.setPreviewPlan(input);
  const subject = state.captureSelection();
  const staleFields = state.edits.get(path);
  const staleImport = live.beginLiveImport();
  let events = 0;
  for (const name of ['manual-plan-changed', 'live-input', 'working-fields']) {
    document.addEventListener('tagrex:' + name, () => { events++; });
  }

  const workspace = state.parkLocalWorkspaceData();
  const pending = live.parkLocalLiveInputs();
  assert.equal(state.trackAt(path), undefined);
  assert.equal(state.sessionRoot, '');
  assert.equal(state.dropFolders, null);
  assert.equal(state.activeRowPath, null);
  assert.equal(state.previewPlan, null);
  assert.equal(state.previewInputPlan, null);
  assert.equal(state.diffByPath, null);
  assert.equal(state.applySelection.size, 0);

  staleFields.set('title', 'Late Local update');
  state.setTracks([{ path, tags: { title: 'SSH title' } }]);
  state.selection.add(path);
  live.recordLiveField([path], 'artist', 'An old input callback');
  assert.equal(live.replaceLiveImport(plan, cover, [path], staleImport), false);
  assert.equal(live.importedValue(path, 'artist'), undefined);
  assert.equal(workingField(path, 'title').value, 'SSH title');
  assert.equal(workingField(path, 'title').invalid, false);
  assert.equal(live.hasLiveInputs(), false);
  assert.equal(live.hasInvalidLiveFields(), false);
  assert.deepEqual(live.liveInputs().covers, []);
  assert.equal(state.isSelectionCurrent(subject), false);

  const remotePlan = { changes: [{ path, tag_changes: [{ field: 'title', new: 'SSH stage' }] }] };
  state.setPreviewPlan(remotePlan);
  assert.equal(state.previewInputPlan, remotePlan);
  assert.equal(state.previewPlan, remotePlan);

  state.restoreLocalWorkspaceData(workspace);
  live.restoreLocalLiveInputs(pending);
  assert.equal(events, 0);
  assert.equal(state.tracks, local);
  assert.equal(state.trackAt(path), local[0]);
  assert.deepEqual(state.selectedPaths(), [path]);
  assert.equal(state.isSelectionCurrent(subject), false);
  assert.equal(state.activeRowPath, path);
  assert.equal(state.sessionRoot, '/fixture/shared');
  assert.equal(state.dropFolders, dropFolders);
  assert.equal(state.previewPlan, plan);
  assert.equal(state.previewInputPlan, input);
  assert.equal(state.diffByPath, diff);
  assert.equal(state.applySelection, applySelection);
  assert.equal(state.pendingImportCover, cover);
  assert.equal(state.previewSource, 'edits');
  assert.equal(state.edits.get(path).get('title'), 'Invalid Local input');
  assert.equal(workingField(path, 'title').value, 'Invalid Local input');
  assert.equal(workingField(path, 'title').invalid, true);
  assert.equal(live.hasInvalidLiveFields(), true);
  assert.equal(live.importedValue(path, 'artist'), 'Imported artist');
  assert.deepEqual(live.liveInputs().covers, [{ cover, paths: [path] }]);
  assert.equal(live.liveInputs().basePlan.changes[0].cover_change, coverChange);
  assert.equal(live.isLiveImportCurrent(staleImport), false);
  assert.equal(live.undoLiveImport(), true);
  assert.equal(live.importedValue(path, 'artist'), undefined);
});

test('the IPC bridge allows global and SSH commands while denying Local file and stage operations', async () => {
  globalThis.document = new EventTarget();
  const calls = [];
  const window = { __TAURI__: { core: { invoke: async name => { calls.push(name); return null; } } } };
  // The desktop resolves the browser fallback through its Svelte bundle.
  // Exercise the complete bridge with a native IPC spy in this Node fixture.
  const source = readFileSync(new URL('../../app/ui/js/invoke.js', import.meta.url), 'utf8')
    .replace(/^import .*;$/gm, '').replace(/^export /gm, '');
  const invoke = runInNewContext(source + '\ninvoke;', {
    window, isRemoteWorkspaceActive, createPlanCodec, recordTransformationChanges,
    invokeRemoteArtwork: () => undefined,
  });
  const scoped = [
    'open_drop', 'list_tracks', 'library_query', 'read_track_rows', 'preview_tag_edits',
    'preview_cover_embed_path', 'apply_plan', 'quick_write', 'trash_files', 'undo',
    'save_release_images', 'export_report', 'mcp_publish_shared_intents',
    'mcp_shared_stage', 'player_play', 'plugin:dialog|save',
  ];
  const independent = [
    'load_settings', 'save_settings', 'provider_search', 'provider_fetch_release',
    'open_mask_guide', 'player_stop_and_wait', 'player_set_volume', 'media_session_update',
    'mcp_agent_status', 'take_launch_paths', 'ssh_remote_scan_stop', 'plugin:clipboard-manager|read_text',
  ];
  const args = { path: '/fixture/shared/track.flac' };
  setRemoteWorkspaceActive(true);
  for (const command of scoped) await assert.rejects(invoke(command, args), /Switch to Local/);
  await assert.rejects(invoke('media_session_update', { now: args }), /Switch to Local/);
  assert.deepEqual(calls, []);
  for (const command of independent) await invoke(command, {});
  assert.deepEqual(calls, independent);
  setRemoteWorkspaceActive(false);
  for (const command of scoped) await invoke(command, args);
  assert.deepEqual(calls, [...independent, ...scoped]);
});
