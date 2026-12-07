import { test, expect } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { resolve, sep } from 'node:path';
import { openTagSource } from './navigation.js';

const fixture = resolve(process.env.TAGNETIC_SSH_FIXTURE ?? '.test-dist');
const sourceButton = 'TAGnetic music sources';
const trackRows = page => page.locator('#tracks-body tr[data-path]');
const titleEditor = page => page.locator('#fields-body input[data-key="title"]');

async function remoteFixture(page, root = '/remote/Music', capabilities = [], secondRoot = null) {
  await page.addInitScript(() => {
    localStorage.setItem('tagrex.sshProfiles', JSON.stringify([{
      id: 'fixture-profile', name: 'Test server', primary: '#347d76', target: { host: 'fixture-host' },
    }]));
    const listeners = new Map();
    window.__TAURI__ = { event: {
      listen: async (name, callback) => {
        listeners.set(name, callback);
        return () => listeners.delete(name);
      },
      emitTo: async () => {},
    } };
    window.emitNative = (name, payload) => listeners.get(name)?.({ payload });
  });
  await page.route('http://tagrex.test/**', async route => {
    const path = resolve(fixture, '.' + new URL(route.request().url()).pathname);
    if (!path.startsWith(fixture + sep)) return route.abort();
    try {
      const body = await readFile(path);
      const contentType = path.endsWith('.js') ? 'text/javascript'
        : path.endsWith('.css') ? 'text/css'
          : path.endsWith('.woff2') ? 'font/woff2' : 'text/html';
      await route.fulfill({ body, contentType });
    } catch {
      await route.fulfill({ status: 404, body: 'Missing fixture' });
    }
  });
  await page.goto('http://tagrex.test/app/ui/index.html');
  await expect.poll(() => page.evaluate(() => typeof window.tagrex?.openLibrary)).toBe('function');
  await page.evaluate(({root, capabilities, secondRoot}) => {
    const scans = new Map();
    const requests = [];
    let next = 0;
    let nextConnection = 10;
    window.remoteFixture = { scans, requests, acceptAck: true, artwork: [], artworkSelections: [] };
    const roots = secondRoot ? [root, secondRoot] : [root];
    const stages = new Map(roots.map(path => [path, {revision:0, plan:null}]));
    if (secondRoot) {
      const key = 'tagrex.sshFolders.' + JSON.stringify(['fixture-profile','fixture-host',null,null]);
      localStorage.setItem(key, JSON.stringify({tabs:roots.map(path => ({path})), active:0}));
    }
    let operation = null;
    let groupedOperation = null;
    const tempoJobs = new Map();
    const coverJobs = new Map();
    const importUndos = new Map();
    const recording = (id, path) => ({
      id, path, frames:480000, sampleRate:48000, channels:2, sourceStamp:'fixture',
      overview:Array.from({length:512}, (_, index) => index % 2 ? 0.5 : -0.5),
    });
    let opening;
    window.__TAURI__.core = {
      Channel: class {},
      invoke: async (command, args) => {
        requests.push([command, args]);
        if (command === 'ssh_remote_connect') {
          if (window.remoteFixture.holdSetup) {
            return new Promise((resolve, reject) => {
              window.remoteFixture.setup = { channel: args.progress, resolve, reject };
            });
          }
          return { connectionId: nextConnection++, hello: { roots, protocol: 1, version: 'test', capabilities: ['scan', 'browse', 'track.artwork', ...capabilities] } };
        }
        if (command === 'ssh_remote_play') return null;
        if (command === 'ssh_remote_prepare_release_image') return 'provider-image-fixture';
        if (command === 'ssh_remote_workspace_call') {
          let stage = stages.get(args.root);
          switch(args.tool) {
            case 'desktop.stage':
              if (window.remoteFixture.delayNextStage) {
                window.remoteFixture.delayNextStage = false;
                return new Promise(resolve => {
                  window.remoteFixture.releaseStage = () => resolve(stage);
                });
              }
              return stage;
            case 'desktop.preview_reorganize_to':
            case 'desktop.reorganize_to': {
              const {paths, destination, destination_root, copy} = args.args;
              if (!roots.includes(destination_root) || !destination.startsWith(destination_root)) {
                throw new Error('Missing approved destination');
              }
              const changes = paths.map(path => ({
                path, rename_to:destination + '/Prepared.flac', rename_root:destination,
                tag_changes:[], cover_change:null, sidecar_renames:[], block_changes:[], copy, folder_extras:[],
              }));
              const plan = {description:'Copy selected tracks', notes:[], changes, locked_skipped:[]};
              if (args.tool === 'desktop.reorganize_to') {
                stages.set(args.root, {revision:stage.revision+1, plan,
                  reorganize_targets:paths.map(path => ({path,root:destination_root}))});
              }
              return plan;
            }
            case 'desktop.preview_mask': {
              const request = args.args;
              const paths = request.paths ?? request.plan?.changes.map(change => change.path);
              if (paths?.some(path => !path.startsWith(args.root + '/'))) throw new Error('Mask crossed an SSH scope');
              const folder = args.root.split('/').at(-1);
              if (request.command === 'probe_tags_from_names') {
                return {fields:['title'],files:paths.map(() => ({
                  subject:folder + '/track-0', fields:[['title',folder]], matched:true, invalid:[],
                }))};
              }
              if (request.command === 'preview_tags_from_name') {
                return {description:'From Name',changes:paths.map(path => ({
                  path, tag_changes:[{field:'title',old:'Song 0',new:folder}],
                }))};
              }
              if (request.command === 'preview_transform_over_plan') {
                return {...request.plan, changes:request.plan.changes.map(change => ({
                  ...change, tag_changes:change.tag_changes.map(edit => ({...edit,new:edit.new.toUpperCase()})),
                }))};
              }
              if (request.command === 'tag_block_targets') return {
                kinds:[{kind:'id3v2',label:'ID3v2'}, {kind:'id3v1',label:'ID3v1'},
                  {kind:args.root === root ? 'ape' : 'vorbis', label:args.root === root ? 'APE' : 'Vorbis'}],
                revisions:[{kind:'id3v24',label:'2.4'}],
              };
              if (request.command === 'preview_convert_tag_block') return {
                description:'Convert tag block', ssh_review:'block-review:' + args.root,
                changes:paths.map(path => ({path, tag_changes:[], block_changes:[{
                  kind:'id3v1', label:'ID3v1', exact:false, lost_fields:['comment'], lost_pictures:1,
                }]})),
              };
              throw new Error('Unexpected mask preview ' + request.command);
            }
            case 'connection.preview_text_list': return {
              description:'From Text',changes:args.args.paths.map((path, index) => ({
                path, tag_changes:[{field:'title',old:'Song 0',new:['First title','Second title'][index]}],
              })),
            };
            case 'connection.group_preview_numbers': {
              const {paths} = args.args;
              const edits = paths.map((path, index) => ({path, field:'track', value:['7','8'][index]}));
              const changes = edits.map(({path, field, value}) => ({
                path, tag_changes:[{field, old:null, new:value}],
              }));
              return {plan:{description:'Numbering', changes, locked_skipped:[]}, edits, matched:paths.length, skipped:0};
            }
            case 'connection.trash': {
              if (!args.args.confirmation) return {review:'fixture-trash-review'};
              if (args.args.review !== 'fixture-trash-review') throw new Error('Missing Trash review');
              return {trashed:args.args.scopes.flatMap(scope => scope.paths), undo_available:false};
            }
            case 'files.save_release_images': return args.args.overwrite
              ? {written:[root + '/folder.gif'], conflicts:[]}
              : {written:[], conflicts:['folder.gif']};
            case 'handles.release': return {released:args.args.handle};
            case 'studio.open_start': opening = recording('server-recording', args.args.path); return null;
            case 'studio.open_status': return {phase:'complete', source:opening};
            case 'studio.close': return null;
            case 'studio.join_inspect': return args.args.paths.map(path => recording(path, path));
            case 'studio.join_open': return {...recording('server-join', '/server/private/join.wav'), frames:960000};
            case 'studio.import_cue': return {sourceName:'master.wav', markers:[{frame:0}], tags:{}, warnings:[]};
            case 'studio.eq_match': return [];
            case 'studio.preview': return {
              id:'server-review', splitMethod:'exact', warnings:[], backups:[],
              outputs:[{path:args.root + '/converted.wav', tags:{}}],
            };
            case 'studio.cancel': return null;
            case 'connection.import_order': return null;
            case 'draft.import': return {};
            case 'desktop.import_release': {
              const {paths, selection_paths: selected, import_indices: indices, import: release} = args.args;
              if (selected.some(path => !path.startsWith(args.root + '/'))) throw new Error('Import crossed its root');
              const undo = args.args.import_id;
              importUndos.set(undo, {root:args.root, plan:stage.plan});
              const changes = (stage.plan?.changes ?? []).filter(change => !selected.includes(change.path));
              paths.forEach((path, index) => changes.push({path, tag_changes:[{
                field:'title', old:'Song 0', new:release.tracks[indices[index]].title,
              }]}));
              stages.set(args.root, {revision:stage.revision + 1, plan:changes.length ? {description:'Online import',changes} : null});
              const count = requests.filter(([command, call]) => command === 'ssh_remote_workspace_call' &&
                call.tool === 'desktop.import_release').length;
              const policy = window.remoteFixture.importReply;
              if (policy?.at === count) {
                if (policy.lost) throw {code:'remote.disconnected', message:'Import reply was lost.', sessionClosed:true};
                await new Promise(resolve => { policy.resume = resolve; });
              }
              return {undo};
            }
            case 'desktop.undo_release_import': {
              const prior = importUndos.get(args.args.undo);
              if (prior?.root !== args.root) throw new Error('Undo receipt crossed its root');
              importUndos.delete(args.args.undo);
              stages.set(args.root, {revision:stage.revision + 1, plan:prior.plan});
              return {reverted:1, skipped:0};
            }
            case 'draft.convert_block': {
              if (args.args.ssh_review !== 'block-review:' + args.root) throw new Error('Wrong tag-format review');
              const changes = args.args.paths.map(path => ({
                path, tag_changes:[], block_changes:[{kind:'id3v1', label:'ID3v1'}],
              }));
              stages.set(args.root, {revision:stage.revision + 1, plan:{description:'Convert tag block',changes}});
              return {};
            }
            case 'desktop.artwork_job': {
              const {action, request, paths, targets} = args.args;
              if (action === 'thumbnail') return null;
              if (action === 'scan' || action === 'prepare') {
                coverJobs.set(request, {action, paths:paths ?? targets.map(target => target.path)});
                return {status:'running'};
              }
              const job = coverJobs.get(request);
              const image = {
                mime:'image/png', kind:'front',
                data_base64:'iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==',
              };
              return {status:'complete', output:job.action === 'scan' ? {
                groups:[{hash:'same-cover',paths:job.paths,before:1800000,format:'png',has_alpha:false,width:2400,height:2400}],
                missing:0, unsafe_pictures:0, unsupported:0, unreadable:0,
              } : {
                plan:{changes:job.paths.map(path => ({
                  path, tag_changes:[], cover_change:{old:[image],new:[image]},
                })), sshArtworkReview:{draft:'art-review:' + args.root,revision:stage.revision}},
                outcomes:[{hash:'same-cover',after:450000,reason:null}],
              }};
            }
            case 'connection.folder_artwork': return true;
            case 'connection.stage_folder_artwork': {
              const image = {
                mime:'image/png', kind:'front',
                data_base64:'iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==',
              };
              for (const scope of args.args.scopes) {
                const changes = scope.paths.map(path => ({
                  path, tag_changes:[], cover_change:{old:[],new:[image]},
                }));
                stages.set(scope.root, {revision:1,plan:{description:'Folder artwork',changes}});
              }
              return {matched:args.args.paths.length};
            }
            case 'desktop.folder_artwork': return true;
            case 'artwork.upload': return {asset:'cover:' + args.root};
            case 'draft.artwork':
              if (args.args.asset !== 'cover:' + args.root || args.args.paths.some(path => !path.startsWith(args.root + '/'))) {
                throw new Error('Image and tracks belong to different SSH folders');
              }
              // Fall through to the same stage projection used for an external cover.
            case 'desktop.artwork_stage':
            case 'desktop.stage_folder_artwork': {
              if (args.tool === 'desktop.artwork_stage' &&
                  (args.args.draft !== 'art-review:' + args.root || args.args.revision !== stage.revision)) {
                throw new Error('Unexpected artwork optimisation review');
              }
              const image = {
                mime:'image/png', kind:'front',
                data_base64:'iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==',
              };
              const changes = args.args.paths.map(path => ({
                path, rename_to:null, tag_changes:[], cover_change:{old:[], new:[image]},
                sidecar_renames:[], block_changes:[], copy:false, folder_extras:[],
              }));
              stage = {revision:stage.revision+1, plan:{description:'Staged edits',notes:[],changes,locked_skipped:[]}};
              stages.set(args.root, stage);
              return {matched:changes.length};
            }
            case 'desktop.edit': {
              const changes = args.args.edits.map(({path, field, value}) => ({
                path, rename_to:null, tag_changes:[{field,old:'Song 0',new:value}],
                cover_change:null, sidecar_renames:[], block_changes:[], copy:false, folder_extras:[],
              }));
              stage = {revision:stage.revision+1, plan:{description:'Staged edits',notes:[],changes,locked_skipped:[]}};
              stages.set(args.root, stage);
              return stage;
            }
            case 'draft.create': {
              const changes = new Map(stage.plan?.changes.map(change => [change.path, change]));
              for (const {path, field, value} of args.args.edits) {
                const existing = changes.get(path);
                changes.set(path, {
                  path, rename_to:null, cover_change:null, sidecar_renames:[], block_changes:[], copy:false,
                  folder_extras:[], ...existing,
                  tag_changes:[...(existing?.tag_changes ?? []).filter(change => change.field !== field),
                    {field, old:null, new:value}],
                });
              }
              stage = {revision:stage.revision+1, plan:{description:'Staged edits',notes:[],changes:[...changes.values()],locked_skipped:[]}};
              stages.set(args.root, stage);
              return {};
            }
            case 'draft.clear_tags': {
              const complete = () => {
                const changes = args.args.paths.map(path => ({
                  path, rename_to:null, tag_changes:[{field:'title',old:'Song 0',new:null}],
                  cover_change:null, sidecar_renames:[], block_changes:[], copy:false, folder_extras:[],
                }));
                stages.set(args.root, {revision:stage.revision+1,
                  plan:{description:'Clear tags',notes:[],changes,locked_skipped:[]}});
                return {};
              };
              if (window.remoteFixture.holdClearTags) {
                return new Promise(resolve => { window.remoteFixture.finishClearTags = () => resolve(complete()); });
              }
              return complete();
            }
            case 'analysis.bpm': {
              const {action, job, paths} = args.args;
              if (!action) {
                if (paths.some(path => !path.startsWith(args.root + '/'))) throw new Error('Track is outside the tempo scope');
                const job = 'tempo:' + args.root;
                tempoJobs.set(job, paths);
                return {job};
              }
              if (action === 'status') {
                const paths = tempoJobs.get(job);
                const bpm = window.remoteFixture.tempo?.[args.root];
                const detected = bpm ? paths.map(path => ({path,bpm})) : [];
                const result = {status:'complete', processed:paths.length, total:paths.length, skipped:0, errors:0,
                  no_tempo:paths.length - detected.length, detected};
                if (window.remoteFixture.holdTempo) {
                  return new Promise(resolve => { window.remoteFixture.finishTempo = () => resolve(result); });
                }
                return result;
              }
              if (action === 'release' || action === 'discard') tempoJobs.delete(job);
              return {};
            }
            case 'history.list': return {batches:operation?.result ? [operation.result.batch] : [], redo_count:0};
            case 'desktop.apply': {
              if (args.args.revision !== stage.revision) throw new Error('Unexpected review revision');
              const batch = {id:1};
              operation = {id:'fixture-operation',status:'succeeded',result:{batch,files:args.args.paths.length}};
              stages.set(args.root, {revision:stage.revision+1, plan:null});
              return {operation:operation.id};
            }
            case 'operations.status': return {operations:operation ? [operation] : []};
            case 'history.undo': operation = null; return {};
            case 'connection.group_history': return {entries:groupedOperation ? [groupedOperation] : [], pending:[]};
            case 'connection.group_apply': {
              let files = 0;
              for (const {root, revision, paths} of args.args.scopes) {
                if (revision !== stages.get(root).revision) throw new Error('Unexpected group revision');
                if (paths.length) stages.set(root, {revision:revision+1, plan:null});
                files += paths.length;
              }
              groupedOperation = {id:'group_fixture', status:'succeeded', result:{files, batch:{id:2, applied_at:1}}};
              return {operation:groupedOperation.id};
            }
            case 'connection.group_status': return groupedOperation;
            case 'connection.group_undo': groupedOperation.result.undone = true; return {};
            default: throw new Error('Unexpected remote workspace tool '+args.tool);
          }
        }
        if (command === 'ssh_remote_prepare_studio_file') return args.outputIndex === undefined ? '/private/recording.wav' : '/private/convert-preview.flac';
        if (command === 'audio_split_transport') return null;
        if (command === 'audio_split_status') return {playing:true, loading:false, sequence:args.sequence};
        if (command === 'audio_split_open') {
          const source = opening ?? {...recording('server-join', args.path), frames:960000};
          return {...source, id:'native-studio', path:args.path};
        }
        if (['audio_split_close', 'ssh_remote_release_studio_file', 'audio_tools_set_visible'].includes(command)) return null;
        if (command === 'ssh_remote_track_artwork') {
          return new Promise(resolve => window.remoteFixture.artwork.push(resolve));
        }
        if (command === 'ssh_remote_artwork_selection') {
          if (!args.selection) return null;
          return new Promise(resolve => window.remoteFixture.artworkSelections.push(resolve));
        }
        if (command === 'ssh_remote_uninstall_helper') return true;
        if (command === 'ssh_remote_browse') {
          if (args.files) {
            const files = args.files === 'cue' ? ['tracks.CUE'] : args.files === 'recording' ? ['master.wav', 'reference.flac']
              : ['master.wav', 'reference.flac', 'tracks.CUE'];
            return {folders:[], files:files.map(name => ({name, path:args.path + '/' + name}))};
          }
          if (args.path === 'C:/Users/Music') {
            const folders = window.remoteFixture.windowsFolders ?? ['Library'];
            return { path: args.path, folders: folders.map(name => ({ name, path: args.path + '/' + name })) };
          }
          return { folders: args.path === root ? [{ name: 'EP', path: root + '/EP' }] : [] };
        }
        if (command === 'ssh_remote_scan_start') {
          return new Promise(finish => {
            const id = ++next;
            scans.set(id, { ...args, finish: () => finish(id) });
            if (id !== 1) finish(id);
          });
        }
        if (command === 'ssh_remote_scan_ack') return window.remoteFixture.acceptAck;
        if (['ssh_remote_scan_stop', 'ssh_remote_disconnect', 'ssh_remote_store_password', 'ssh_remote_select_workspace'].includes(command)) return;
        throw new Error('Unexpected SSH fixture command ' + command);
      },
    };
  }, {root, capabilities, secondRoot});
}

async function emitPage(page, id, { offset, count, sequence, done = false, ackRequired = false, firstPath, hasCover }) {
  await page.evaluate(({ id, offset, count, sequence, done, ackRequired, firstPath, hasCover }) => {
    const { path, onEvent } = window.remoteFixture.scans.get(id);
    const files = Array.from({ length: count }, (_, index) => ({
      path: index === 0 && firstPath ? firstPath : path + '/track-' + (offset + index) + '.flac',
      format: 'flac', has_cover:hasCover,
      tags: { artist: 'Fixture artist', title: 'Song ' + (offset + index), album: 'Fixture album' },
      tag_blocks: window.remoteFixture.tagBlocks,
    }));
    onEvent.onmessage({ kind: 'page', scanId: id, sequence, files, scanned: offset + count, skipped: 0, done, ackRequired });
  }, { id, offset, count, sequence, done, ackRequired, firstPath, hasCover });
}

const commands = (page, command) => page.evaluate(command =>
  window.remoteFixture.requests.filter(([name]) => name === command).map(([, args]) => {
    const result = { ...args };
    delete result.onEvent;
    delete result.progress;
    return result;
  }), command
);

test('remote tabs suppress abandoned scans and leave the local stage untouched', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await remoteFixture(page);
  await page.evaluate(async () => {
    await window.tagrex.invoke('open_drop', { paths: ['Pack'] });
    document.getElementById('root').value = '/dropped/Pack';
    await window.tagrex.openLibrary();
  });
  const localCell = page.locator('#tracks-body tr[data-path]').first().locator('[data-field="title"]');
  const localPaths = () => page.evaluate(() => window.tagrex.previewPlan?.changes.map(change => change.path));
  await localCell.dblclick();
  await localCell.fill('Local pending edit');
  await localCell.press('Enter');
  await expect.poll(async () => (await localPaths())?.length).toBe(1);
  const localDraft = await localPaths();

  const switcher = page.getByRole('button', { name: sourceButton });
  await switcher.hover();
  await expect(switcher).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  await expect(switcher).toHaveCSS('box-shadow', 'none');
  await switcher.click();
  const sources = page.locator('.source-options');
  const localOption = sources.getByRole('button', { name: 'Local', exact: true });
  await expect(localOption).toHaveAttribute('aria-current', 'true');
  for (const option of [localOption, sources.getByRole('button', { name: 'Add SSH server…' })]) {
    await expect(option).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
    await expect(option).toHaveCSS('border-top-width', '0px');
  }
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  const rows = trackRows(page);
  await expect(page.getByRole('tab', { name: 'Music' })).toHaveAttribute('aria-selected', 'true');
  await expect(page.locator('#tracks-empty')).toHaveText('Reading folder…');
  await expect(page.locator('#files-view')).toHaveAttribute('aria-busy', 'true');
  await expect(rows).toHaveCount(0);
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toEqual([{ connectionId: 10, path: '/remote/Music' }]);

  await page.getByRole('button', { name: 'Open a folder tab' }).click();
  await expect(page.getByRole('tab', { name: 'New Tab' })).toHaveAttribute('aria-selected', 'true');
  await expect(rows).toHaveCount(0);
  await expect(page.locator('#lib-refresh')).toBeDisabled();
  expect(await commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.locator('#lib-action').click();
  await page.getByRole('button', { name: 'EP', exact: true }).click();
  await page.getByRole('button', { name: 'Open this folder' }).click();
  await expect(page.getByRole('tab', { name: 'EP' })).toHaveAttribute('aria-selected', 'true');
  await emitPage(page, 1, { offset: 0, count: 3, sequence: 1, ackRequired: true });
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await expect.poll(() => commands(page, 'ssh_remote_scan_stop')).toEqual([{ connectionId: 10, scanId: 1 }]);
  await expect(rows).toHaveCount(0);

  await emitPage(page, 2, { offset: 0, count: 16, sequence: 1, ackRequired: true });
  await expect(rows).toHaveCount(16);
  await expect(page.locator('#files-view')).toHaveAttribute('aria-busy', 'true');
  await expect(rows.first()).toHaveAttribute('data-path', '/remote/Music/EP/track-0.flac');
  await expect.poll(() => commands(page, 'ssh_remote_scan_ack')).toEqual([{ connectionId: 10, scanId: 2, sequence: 1 }]);

  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+Enter');
  await page.keyboard.press('Control+Backspace');
  await page.evaluate(() => {
    window.emitNative('tauri://drag-drop', { paths: ['/other-local-folder'] });
    window.emitNative('tagrex://open-paths');
    window.emitNative('tagrex://media-control', { action: 'play' });
  });
  expect(await localPaths()).toBeUndefined();
  await expect(page.getByText('Switch to Local before dropping files from this computer.')).toBeVisible();
  await expect(rows).toHaveCount(16);

  await page.getByRole('button', { name: 'Stop reading this folder' }).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_stop')).toEqual([
    { connectionId: 10, scanId: 1 }, { connectionId: 10, scanId: 2 },
  ]);
  await expect(page.locator('#files-view')).not.toHaveAttribute('aria-busy', 'true');
  await expect(rows).toHaveCount(16);
  await emitPage(page, 2, { offset: 16, count: 1, sequence: 2, done: true });
  await expect(rows).toHaveCount(16);

  await page.getByRole('button', { name: sourceButton }).click();
  await page.getByRole('button', { name: 'Local', exact: true }).click();
  await expect(page.locator('#remote-source-address')).toBeHidden();
  await expect(localCell).toHaveText('Local pending edit');
  expect(await localPaths()).toEqual(localDraft);
  expect(await commands(page, 'ssh_remote_disconnect')).toEqual([]);

  await page.getByRole('button', { name: sourceButton }).click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await expect(page.getByRole('tab', { name: 'Music' })).toBeVisible();
  await expect(page.getByRole('tab', { name: 'EP' })).toHaveAttribute('aria-selected', 'true');
  await expect(rows).toHaveCount(16);
  expect(await commands(page, 'ssh_remote_connect')).toHaveLength(1);
  expect(await commands(page, 'ssh_remote_scan_start')).toHaveLength(2);
  expect(errors).toEqual([]);
});

test('SSH changes the library inside the shared TAGnetic workspace', async ({ page }) => {
  await remoteFixture(page, '/dropped/Pack');
  await page.evaluate(async () => {
    await window.tagrex.invoke('open_drop', { paths: ['Pack'] });
    document.getElementById('root').value = '/dropped/Pack';
    await window.tagrex.openLibrary();
  });
  const localCell = page.locator('#tracks-body tr[data-path]').first().locator('[data-field="title"]');
  await localCell.dblclick();
  await localCell.fill('Local staged title');
  await localCell.press('Enter');
  const localDraft = () => page.evaluate(() => window.tagrex.previewPlan?.changes.map(change => change.path));
  await expect.poll(localDraft).toHaveLength(1);
  const stagedPaths = await localDraft();
  const player = page.locator('#player');
  const playingPath = () => page.evaluate(async () => (await window.tagrex.invoke('player_status', {})).path);
  await expect(player).toBeVisible();
  await localCell.click();
  await page.locator('#pl-toggle').click();
  await expect.poll(playingPath).toBe(stagedPaths[0]);

  const stagedTab = page.locator('#staged-tab');
  await stagedTab.click();
  await expect(stagedTab).toHaveAttribute('aria-selected', 'true');
  const history = () => page.evaluate(() => window.tagrex.invoke('history', {}));
  const beforeHistory = await history();
  const group = page.locator('#group-btn');
  const localGrouping = await group.getAttribute('aria-label');
  const sharedControlIds = [
    'tracks', 'filter', 'group-btn', 'group-menu', 'files-view', 'lib-action',
    'lib-refresh', 'mode-col', 'player', 'folder-tab-add', 'staged-tab',
  ];
  await page.evaluate(ids => {
    window.remoteFixture.sharedControls = new Map(ids.map(id => [id, document.getElementById(id)]));
    const filter = document.getElementById('filter').getBoundingClientRect();
    window.remoteFixture.filterBounds = [filter.left, filter.width];
  }, sharedControlIds);
  const sharedControls = () => page.evaluate(() =>
    [...window.remoteFixture.sharedControls].filter(([id, node]) => node && node === document.getElementById(id))
      .map(([id]) => id));

  const tools = page.getByRole('tablist', { name: 'Tools', exact: true });
  const settings = page.getByRole('button', { name: 'Settings', exact: true });
  const ribbon = page.getByRole('toolbar', { name: 'File commands' });
  await expect(tools).toBeVisible();
  await expect(ribbon).toBeVisible();

  const switcher = page.getByRole('button', { name: sourceButton });
  await switcher.click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await expect(page.locator('.source-options')).toBeHidden();
  await expect(tools).toBeVisible();
  for (const name of ['Tags', 'Online', 'Rename', 'Duplicates', 'Export']) {
    await expect(tools.getByRole('tab', { name, exact: true })).toBeVisible();
  }
  await expect(tools.getByRole('tab', { name: 'Online', exact: true })).toHaveAttribute('aria-selected', 'true');
  await tools.getByRole('tab', { name: 'Tags', exact: true }).click();
  await expect(ribbon).toBeVisible();
  await expect(player).toBeVisible();
  await expect.poll(playingPath).toBeNull();
  await expect.poll(sharedControls).toEqual(sharedControlIds);
  expect(await page.evaluate(() => {
    const filter = document.getElementById('filter').getBoundingClientRect();
    return [filter.left, filter.width].every((value, index) => Math.abs(value - window.remoteFixture.filterBounds[index]) < 1);
  })).toBe(true);
  await expect(settings).toBeEnabled();
  await settings.click();
  const settingsDialog = page.getByRole('dialog', { name: 'Settings', exact: true });
  await expect(settingsDialog).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(settingsDialog).toBeHidden();

  const rows = trackRows(page);
  await expect(page.locator('#remote-source-address')).toHaveText('Test server');
  await expect(page.locator('#tracks')).toBeVisible();
  await expect(stagedTab).toHaveAttribute('aria-selected', 'false');
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, { offset: 0, count: 3, sequence: 1, done: true, firstPath: stagedPaths[0] });
  await expect(rows).toHaveCount(3);

  await group.click();
  const groupMenu = page.locator('#group-menu');
  await expect(groupMenu).toBeVisible();
  await groupMenu.locator('[data-group="album"]').click();
  await expect(page.locator('#tracks-body .group-label')).toHaveText('Fixture album');
  await expect(groupMenu).toBeHidden();

  const search = page.getByRole('combobox', { name: 'Search files', exact: true });
  await expect(search).toBeVisible();
  await search.fill('Song 0');
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toHaveAttribute('data-path', stagedPaths[0]);
  const remoteTitle = rows.first().locator('[data-field="title"]');
  await expect(remoteTitle).toHaveText('Song 0');
  await remoteTitle.click();
  const title = titleEditor(page);
  const artist = page.locator('#fields-body input[data-key="artist"]');
  await expect(title).toHaveValue('Song 0');
  await expect(artist).toHaveValue('Fixture artist');
  await expect(title).not.toBeEditable();
  await expect(artist).not.toBeEditable();
  await remoteTitle.dblclick();
  await expect.poll(() => remoteTitle.evaluate(node => node.isContentEditable)).toBe(false);
  await page.keyboard.press('Control+Enter');
  await page.keyboard.press('Control+Backspace');
  await expect(remoteTitle).toHaveText('Song 0');
  await search.fill('');
  await expect(rows).toHaveCount(3);

  const open = ribbon.getByRole('button', { name: 'Open folder', exact: true });
  await open.click();
  await expect(page.getByRole('button', { name: 'EP', exact: true })).toBeVisible();
  await expect.poll(async () => (await commands(page, 'ssh_remote_browse'))
    .map(({ connectionId, path }) => ({ connectionId, path }))).toContainEqual({
    connectionId: 10, path: '/dropped/Pack',
  });
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', { name: 'EP', exact: true })).toBeHidden();
  expect(await localDraft()).toBeUndefined();

  await switcher.click();
  await page.getByRole('button', { name: 'Local', exact: true }).click();
  await expect(page.locator('#remote-source-address')).toBeHidden();
  await expect.poll(sharedControls).toEqual(sharedControlIds);
  await expect(stagedTab).toBeVisible();
  await expect(stagedTab).toHaveAttribute('aria-selected', 'true');
  await expect(localCell).toContainText('Local staged title');
  await expect(group).toHaveAttribute('aria-label', localGrouping);
  await expect.poll(playingPath).toBeNull();
  expect(await localDraft()).toEqual(stagedPaths);
  expect(await history()).toEqual(beforeHistory);
});


test('large remote streams stay virtualized and preserve the end of the recursive list', async ({ page }) => {
  await remoteFixture(page);
  await page.getByRole('button', { name: sourceButton }).click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await page.getByRole('tablist', { name: 'Tools', exact: true }).getByRole('tab', { name: 'Tags', exact: true }).click();
  const rows = trackRows(page);
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  for (let sequence = 1; sequence <= 20; sequence++) {
    await emitPage(page, 1, {
      offset: (sequence - 1) * 500, count: 500, sequence,
      done: sequence === 20, ackRequired: sequence % 4 === 0 && sequence !== 20,
    });
  }
  await expect(page.locator('#files-total-count')).toHaveText('10,000');
  await expect.poll(() => rows.count()).toBeLessThan(70);
  const viewport = page.locator('#files-view');
  await viewport.evaluate(node => { node.scrollTop = node.scrollHeight; });
  await expect(rows.last()).toHaveAttribute('data-path', '/remote/Music/track-9999.flac');
  await expect.poll(() => rows.count()).toBeLessThan(70);
  await rows.last().locator('.file').click();
  const detailsTitle = titleEditor(page);
  await expect(detailsTitle).toHaveValue('Song 9999');
  const priorOffset = await viewport.evaluate(node => node.scrollTop);

  await page.getByRole('button', { name: 'Open a folder tab' }).click();
  await expect(page.getByRole('tab', { name: 'New Tab' })).toHaveAttribute('aria-selected', 'true');
  await page.locator('#lib-action').click();
  await page.getByRole('button', { name: 'EP', exact: true }).click();
  await page.getByRole('button', { name: 'Open this folder' }).click();
  await expect(page.getByRole('tab', { name: 'EP' })).toHaveAttribute('aria-selected', 'true');
  await expect.poll(() => detailsTitle.evaluateAll(fields => fields.map(field => field.value))).not.toContain('Song 9999');
  await page.getByRole('tab', { name: 'Music' }).click();

  await expect(detailsTitle).toHaveValue('Song 9999');
  await expect.poll(() => viewport.evaluate(node => node.scrollTop)).toBe(priorOffset);
  await expect(rows.last()).toHaveAttribute('data-path', '/remote/Music/track-9999.flac');
  expect(await commands(page, 'ssh_remote_scan_start')).toEqual([
    { connectionId: 10, path: '/remote/Music' }, { connectionId: 10, path: '/remote/Music/EP' },
  ]);
});

test('existing editor, Apply, Undo and double-click address the remote backend', async ({page}) => {
  await remoteFixture(page, '/remote/Music', ['workspace.call','media.open','media.read','media.close']);
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Tags', exact:true}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, {offset:0,count:2,sequence:1,done:true});
  const first = trackRows(page).first();
  const path = await first.getAttribute('data-path');
  await first.locator('.file').dblclick();
  await expect.poll(() => commands(page, 'ssh_remote_play')).toEqual([
    expect.objectContaining({path, connectionId:10, next:false}),
  ]);
  await first.locator('.file').click();
  await expect(titleEditor(page)).toBeEditable();
  await titleEditor(page).fill('Remote title');
  await titleEditor(page).press('Tab');
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  await expect.poll(() => calls('desktop.edit')).toEqual([
    expect.objectContaining({root:'/remote/Music',args:expect.objectContaining({edits:[{path,field:'title',value:'Remote title'}]})}),
  ]);
  await page.getByRole('tab', {name:/^Staged/}).click();
  await expect(trackRows(page)).toHaveCount(1);
  const apply = page.locator('#diff-apply');
  await expect(apply).toBeEnabled();
  await page.keyboard.press('ControlOrMeta+Enter');
  await expect.poll(() => calls('desktop.apply')).toEqual([
    expect.objectContaining({args:expect.objectContaining({paths:[path],revision:1})}),
  ]);
  await expect(page.locator('#undo')).toBeEnabled();
  await page.keyboard.press('ControlOrMeta+Z');
  await expect.poll(() => calls('history.undo')).toHaveLength(1);
});

test('incoming SSH artwork appears in Staged without rereading history or moving editor focus', async ({page}) => {
  const root = '/remote/Music';
  await remoteFixture(page, root, ['workspace.call']);
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Tags', exact:true}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, {offset:0,count:3,sequence:1,done:true});
  await trackRows(page).first().locator('.file').click();
  const title = titleEditor(page);
  await expect(title).toBeEditable();
  await title.focus();

  const stage = count => page.evaluate(async ({root, count}) => {
    const paths = Array.from({length:count}, (_, index) => root + '/track-' + (index + 1) + '.flac');
    await window.__TAURI__.core.invoke('ssh_remote_workspace_call', {
      root, tool:'draft.artwork', args:{asset:'cover:' + root, paths},
    });
    window.emitNative('tagrex://remote-agent-stage-changed', {connectionId:10, root});
  }, {root, count});
  const readCalls = () => page.evaluate(() => window.remoteFixture.requests
    .filter(([name, args]) => name === 'ssh_remote_workspace_call' &&
      ['desktop.stage','history.list','operations.status'].includes(args.tool))
    .map(([, args]) => args.tool));
  await expect.poll(readCalls).toEqual(expect.arrayContaining(['history.list','operations.status']));
  const before = (await readCalls()).length;
  await page.evaluate(() => { window.remoteFixture.delayNextStage = true; });
  await stage(1);
  await expect.poll(() => page.evaluate(() => typeof window.remoteFixture.releaseStage)).toBe('function');
  await stage(2);
  await page.evaluate(() => {
    for (let i = 0; i < 5; i++) {
      window.emitNative('tagrex://remote-agent-stage-changed', {connectionId:10, root:'/remote/Music'});
    }
    window.remoteFixture.releaseStage();
  });
  await expect(page.locator('#staged-tab-count')).toHaveText('2');
  await expect(title).toBeFocused();
  await expect(title).toHaveValue('Song 0');
  expect((await readCalls()).slice(before)).toEqual(['desktop.stage','desktop.stage']);
  await page.locator('#staged-tab').click();
  await expect(trackRows(page)).toHaveCount(2);
});

test('one Staged Apply and Undo cover both approved SSH folder tabs', async ({page}) => {
  const roots = ['/remote/Music', '/archive/Records'];
  await remoteFixture(page, roots[0], ['workspace.call','workspace.group_apply'], roots[1]);
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Tags', exact:true}).click();
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  for (let index = 0; index < roots.length; index++) {
    if (index) {
      await page.getByRole('tab', {name:'Records'}).click();
      await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(index + 1);
    }
    await emitPage(page, index + 1, {offset:0,count:1,sequence:1,done:true});
    await trackRows(page).first().locator('.file').click();
    await expect(titleEditor(page)).toBeEditable();
    await titleEditor(page).fill('Draft ' + index);
    await titleEditor(page).press('Tab');
    await expect.poll(() => calls('desktop.edit')).toHaveLength(index + 1);
  }
  await page.getByRole('tab', {name:/^Staged/}).click();
  await expect(trackRows(page)).toHaveCount(2);
  await page.locator('#diff-apply').click();
  await expect.poll(() => calls('connection.group_apply')).toEqual([
    expect.objectContaining({args:expect.objectContaining({
      scopes:[
        {root:roots[1],revision:1,paths:[roots[1] + '/track-0.flac']},
        {root:roots[0],revision:1,paths:[roots[0] + '/track-0.flac']},
      ],
    })}),
  ]);
  expect(await calls('desktop.apply')).toEqual([]);
  await expect(page.locator('#undo')).toBeEnabled();
  await page.locator('#undo').click();
  await expect.poll(() => calls('connection.group_undo')).toEqual([
    expect.objectContaining({args:{operation:'group_fixture',expected_batch:2}}),
  ]);
});

test('Apply uses the staged writer after opening a nested SSH tab', async ({page}) => {
  const parent = '/remote/Music';
  const child = parent + '/Nested';
  const path = child + '/track-0.flac';
  await remoteFixture(page, parent, ['workspace.call', 'workspace.group_apply'], child);
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call'))
    .filter(call => call.tool === tool);
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await page.evaluate(async ({parent, path}) => {
    await window.__TAURI__.core.invoke('ssh_remote_workspace_call', {
      root:parent, tool:'desktop.edit', args:{revision:0, edits:[{path, field:'title', value:'Parent draft'}]},
    });
    window.emitNative('tagrex://remote-agent-stage-changed', {connectionId:10, root:parent});
  }, {parent, path});
  await expect(page.locator('#staged-tab-count')).toHaveText('1');
  await page.getByRole('tab', {name:'Nested', exact:true}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(2);
  await emitPage(page, 2, {offset:0,count:1,sequence:1,done:true});
  await page.getByRole('tab', {name:/^Staged/}).click();
  await expect(trackRows(page)).toHaveCount(1);
  await page.locator('#diff-apply').click();
  await expect.poll(() => calls('desktop.apply')).toEqual([
    expect.objectContaining({root:parent, args:expect.objectContaining({paths:[path], revision:1})}),
  ]);
});

test('unreadable SSH files stay in the group with a red filename and no editable tags', async ({page}) => {
  await remoteFixture(page);
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => {
    const scan = window.remoteFixture.scans.get(1);
    scan.finish();
    const parent = scan.path + '/Album';
    scan.onEvent.onmessage({
      kind: 'page', scanId: 1, sequence: 1, done: true, scanned: 2, skipped: 0,
      files: [
        { path:parent + '/valid.flac', format:'FLAC', tags:{title:'Readable title'} },
        { path:parent + '/unreadable.flac', format:'FLAC', tags:{}, unreadable:true,
          read_error:{text:'The audio file is not readable'} },
      ],
    });
  });
  await expect(trackRows(page)).toHaveCount(2);
  await expect(page.locator('#tracks-body .group-count')).toHaveText('2 files');
  const bad = trackRows(page).filter({hasText:'unreadable.flac'});
  const file = bad.locator('td.file');
  await expect(file).toHaveText('unreadable.flac');
  await expect(bad.locator('.unreadable-note')).toHaveText('The audio file is not readable');
  const colours = await bad.evaluate(row => [...row.querySelectorAll('.file, .unreadable-note')].map(cell => getComputedStyle(cell).color));
  expect(colours[0]).toBe(colours[1]);
  await expect(bad.locator('td.editable')).toHaveCount(0);
  await file.click();
  const selected = await page.evaluate(() => [...window.tagrex.selection]);
  expect(selected.some(path => path.endsWith('/unreadable.flac'))).toBe(false);
});

test('SSH tempo analysis stages one reviewed BPM per approved root and discards a stale run', async ({page}) => {
  const roots = ['/remote/Music', '/archive/Records'];
  await remoteFixture(page, roots[0], ['workspace.call','workspace.group_apply'], roots[1]);
  const source = page.getByRole('button', {name:sourceButton});
  const tempo = page.locator('#detect-bpm');
  const detectTempo = () => page.keyboard.press('ControlOrMeta+Shift+B');
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  const starts = async () => (await calls('analysis.bpm')).filter(({args}) => !args.action);
  await source.click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Tags', exact:true}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, {offset:0,count:1,sequence:1,done:true});
  await expect(trackRows(page)).toHaveCount(1);
  if (await page.locator('#ribbon-clear-selection').isEnabled()) await page.locator('#ribbon-clear-selection').click();
  await detectTempo();
  expect(await starts()).toEqual([]);

  await page.locator('#ribbon-add-folder').click();
  await page.getByRole('button', {name:'Parent folder'}).click();
  await page.getByRole('button', {name:roots[1], exact:true}).click();
  await page.getByRole('button', {name:'Add this folder'}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(2);
  await emitPage(page, 2, {offset:0,count:1,sequence:1,done:true});
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(3);
  await emitPage(page, 3, {offset:0,count:1,sequence:1,done:true});
  await expect(trackRows(page)).toHaveCount(2);
  await page.locator('#ribbon-select-all').click();

  await detectTempo();
  await expect.poll(async () => (await calls('analysis.bpm')).filter(({args}) => args.action === 'release')).toHaveLength(2);
  await expect(tempo).not.toHaveClass(/busy/);
  expect(await calls('draft.create')).toEqual([]);

  await page.evaluate(([first, second]) => { window.remoteFixture.tempo = {[first]:129, [second]:173}; }, roots);
  await detectTempo();
  await expect.poll(async () => (await calls('draft.create')).sort((a, b) => a.root.localeCompare(b.root)))
    .toEqual([1,0].map(index => {
      const path = roots[index] + '/track-0.flac';
      return {
        connectionId:10, root:roots[index], tool:'draft.create',
        args:{paths:[path], edits:[{path,field:'bpm',value:index ? '173' : '129'}]},
      };
    }));
  await expect(tempo).not.toHaveClass(/busy/);
  for (const [root, value] of [[roots[0], '129'], [roots[1], '173']]) {
    await expect(page.locator(`#tracks-body tr[data-path="${root}/track-0.flac"] td[data-field="bpm"]`)).toContainText(value);
  }
  await expect(page.locator('#diff-apply')).toBeEnabled();
  expect(await calls('desktop.apply')).toEqual([]);
  expect(await calls('connection.group_apply')).toEqual([]);

  await page.evaluate(() => { window.remoteFixture.holdTempo = true; });
  await detectTempo();
  await expect.poll(() => page.evaluate(() => typeof window.remoteFixture.finishTempo)).toBe('function');
  await source.click();
  await page.getByRole('button', {name:'Local', exact:true}).click();
  await expect(page.locator('#remote-source-address')).toBeHidden();
  await page.evaluate(() => window.remoteFixture.finishTempo());
  await expect(tempo).not.toHaveClass(/busy/);
  await expect.poll(async () => (await calls('analysis.bpm')).filter(({args}) => args.action === 'release')).toHaveLength(5);
  expect(await calls('draft.create')).toHaveLength(2);
});

async function selectAppendedRemoteFiles(page, capabilities = [], tagBlocks, hasCover) {
  const roots = ['/remote/Music', '/archive/Records'];
  await remoteFixture(page, roots[0], ['workspace.call','workspace.group_apply', ...capabilities], roots[1]);
  if (tagBlocks) await page.evaluate(blocks => { window.remoteFixture.tagBlocks = blocks; }, tagBlocks);
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Tags', exact:true}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, {offset:0,count:1,sequence:1,done:true,hasCover});
  await expect(trackRows(page)).toHaveCount(1);
  await page.locator('#ribbon-add-folder').click();
  await page.getByRole('button', {name:'Parent folder'}).click();
  await page.getByRole('button', {name:roots[1], exact:true}).click();
  await page.getByRole('button', {name:'Add this folder'}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(2);
  await emitPage(page, 2, {offset:0,count:1,sequence:1,done:true,hasCover});
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(3);
  await emitPage(page, 3, {offset:0,count:1,sequence:1,done:true,hasCover});
  await expect(trackRows(page)).toHaveCount(2);
  await page.locator('#ribbon-select-all').click();
  return roots;
}

test('Reorganize chooses the other approved SSH folder and applies the staged copy through both scopes', async ({page}) => {
  const [origin, destination] = await selectAppendedRemoteFiles(page, ['workspace.reorganize_scopes']);
  const path = origin + '/track-0.flac';
  await page.locator(`#tracks-body tr[data-path="${path}"]`).click();
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Rename', exact:true}).click();
  await page.locator('[data-proxy-id="rename-destination-mode"]').click();
  await page.getByRole('option', {name:'Copy to folder', exact:true}).click();
  await page.locator('#move-dest-pick').click();
  await page.getByRole('button', {name:'Parent folder'}).click();
  await page.getByRole('button', {name:destination, exact:true}).click();
  await page.getByRole('button', {name:'Choose this folder', exact:true}).click();
  await expect(page.locator('#move-dest')).toHaveValue(destination);

  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  await expect(page.locator('#mask-example')).toHaveAttribute('aria-description', destination + '/Prepared.flac');
  expect(await calls('desktop.reorganize_to')).toEqual([]);
  await page.locator('#preview').click();
  await expect(page.locator('#diff-apply')).toBeEnabled();
  const prepared = await calls('desktop.reorganize_to');
  expect(prepared).toEqual([expect.objectContaining({root:origin, args:expect.objectContaining({
    paths:[path], destination, destination_root:destination, copy:true, prune_empty_dirs:false,
  })})]);
  expect(await calls('connection.group_apply')).toEqual([]);

  await page.locator('#diff-apply').click();
  await expect.poll(async () => (await calls('connection.group_apply')).at(-1)?.args.scopes).toEqual([
    {root:destination, revision:0, paths:[]},
    {root:origin, revision:1, paths:[path]},
  ]);
  expect(await calls('desktop.apply')).toEqual([]);
});

test('Autonumber sends one ordered review and stages its edits across approved SSH folders', async ({page}) => {
  const roots = await selectAppendedRemoteFiles(page, ['workspace.group_numbering']);
  const paths = await trackRows(page).evaluateAll(rows => rows.map(row => row.dataset.path));
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  await page.locator('#ribbon-autonumber').click();
  await page.locator('#autonum-start').fill('7');
  await page.getByRole('button', {name:'Stage Edits', exact:true}).click();
  await expect(page.locator('#ribbon-number-dialog')).toBeHidden();
  const previews = await calls('connection.group_preview_numbers');
  expect(previews.at(-1)?.args).toEqual({
    paths,
    groups:expect.arrayContaining([expect.any(String), expect.any(String)]),
    options:expect.objectContaining({kind:'tracks', start:'7'}),
    scopes:expect.arrayContaining(roots.map(root => ({root, revision:0, paths:[root + '/track-0.flac']}))),
  });
  expect(await calls('desktop.preview_numbers')).toEqual([]);
  await expect.poll(async () => (await calls('desktop.edit')).flatMap(({args}) => args.edits)
    .sort((left, right) => left.value.localeCompare(right.value))).toEqual(
    paths.map((path, index) => ({path, field:'track', value:['7','8'][index]})),
  );
  await page.getByRole('tab', {name:/^Staged/}).click();
  await expect(trackRows(page)).toHaveCount(2);
});

test('From Name and From Text preview and stage an appended SSH selection in mapping order', async ({page}) => {
  const roots = await selectAppendedRemoteFiles(page, ['workspace.text_list_scopes']);
  const paths = await page.evaluate(() => window.tagrex.selectedPaths());
  const expectedTitles = paths.map(path => roots.find(root => path.startsWith(root + '/')).split('/').at(-1));
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  const stagedTitles = async () => (await calls('draft.create'))
    .flatMap(({args}) => args.edits).map(({path, value}) => [path, value]);
  await openTagSource(page, 'filename');
  await page.locator('#from-name-mask').fill('%title%/%skip%');
  const samples = page.locator('#from-name-probe .probe-track');
  await expect(samples).toHaveCount(2);
  await expect(samples.nth(0)).toContainText(expectedTitles[0]);
  await expect(samples.nth(1)).toContainText(expectedTitles[1]);
  const transformed = await page.evaluate(async paths => {
    const plan = await window.tagrex.invoke('preview_tags_from_name', {mask:'%title%/%skip%', paths});
    return window.tagrex.invoke('preview_transform_over_plan', {plan, groups:[]});
  }, paths);
  expect(transformed.changes.map(change => [change.path, change.tag_changes[0].new]))
    .toEqual(paths.map((path, index) => [path, expectedTitles[index].toUpperCase()]));
  await page.locator('#from-name-preview').click();
  await expect.poll(stagedTitles).toEqual(paths.map((path, index) => [path, expectedTitles[index]]));

  await openTagSource(page, 'fromtext');
  const mask = '%track%. %artist% - %title%';
  const text = 'Side A\n01. Écho - First title\nInterlude\n02. Artist - Second title';
  await page.locator('#from-text-mask').fill(mask);
  await page.locator('#from-text-lines').fill(text);
  await expect(page.locator('#from-text-count')).toContainText('2 lines skipped');
  await expect(page.locator('#from-text-probe .probe-track')).toHaveCount(2);
  await page.locator('#from-text-preview').click();
  await expect.poll(() => calls('connection.preview_text_list')).toEqual([
    expect.objectContaining({args:{
      mask,text,paths,scopes:expect.arrayContaining(roots.map(root => ({root,paths:[root + '/track-0.flac']}))),
    }}),
  ]);
  await expect.poll(async () => (await stagedTitles()).slice(-2)).toEqual(
    paths.map((path, index) => [path, ['First title','Second title'][index]]));
  expect(await calls('connection.group_apply')).toEqual([]);
});

test('one dropped cover stages on the selected files across approved SSH folders', async ({page}) => {
  const roots = await selectAppendedRemoteFiles(page);
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  const dataTransfer = await page.evaluateHandle(base64 => {
    const bytes = Uint8Array.from(atob(base64), byte => byte.charCodeAt(0));
    const transfer = new DataTransfer();
    transfer.items.add(new File([bytes], 'cover.png', {type:'image/png'}));
    return transfer;
  }, 'iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==');
  await page.locator('#cover-well').dispatchEvent('drop', {dataTransfer});
  await expect.poll(async () => (await calls('draft.artwork')).sort((a,b) => a.root.localeCompare(b.root)))
    .toEqual(roots.toSorted().map(root => ({
      connectionId:10, root, tool:'draft.artwork',
      args:{paths:[root + '/track-0.flac'],asset:'cover:' + root},
    })));
  await expect.poll(async () => (await calls('handles.release')).map(call => call.args.handle).sort())
    .toEqual(roots.toSorted().map(root => 'cover:' + root));
  await page.getByRole('tab', {name:/^Staged/}).click();
  await expect(trackRows(page)).toHaveCount(2);
  await expect(page.locator('#diff-apply')).toBeEnabled();
  expect(await calls('desktop.apply')).toEqual([]);
  expect(await calls('connection.group_apply')).toEqual([]);
});

test('SSH Online Import keeps the release mapping across roots and skips a surplus file', async ({page}) => {
  const roots = await selectAppendedRemoteFiles(page, ['workspace.release_match']);
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Online', exact:true}).click();
  await page.locator('#discogs-token').evaluate(node => node.value = 'fixture');
  await page.locator('#discogs-query').fill('La Bush');
  await page.locator('#discogs-search').click();
  const card = page.locator('.release-card').first();
  await card.locator('.release-head').click();
  const selectAll = card.getByRole('checkbox', {name:'Select all tracks', exact:true});
  await selectAll.click();
  const slots = card.locator('tbody [role="checkbox"]');
  await slots.nth(0).click();
  const requests = async () => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === 'draft.import');

  await card.locator('.release-import').click();
  await expect.poll(requests).toHaveLength(1);
  const [one] = await requests();
  expect(one.args.import_indices).toEqual([0]);
  expect(one.args.import.tracks).toHaveLength(1);

  await slots.nth(1).click();
  await card.locator('.release-import').click();
  await expect.poll(requests).toHaveLength(3);
  const [, first, second] = await requests();
  expect(first.root).toBe(one.root);
  expect(second.root).toBe(roots.find(root => root !== one.root));
  expect(first.args.import_indices).toEqual([0]);
  expect(second.args.import_indices).toEqual([1]);
  expect(second.args.import.tracks).toEqual(first.args.import.tracks);
  expect(await commands(page, 'preview_import')).toEqual([]);
});

test('one SSH Online Undo restores the previous staged release across both folders', async ({page}) => {
  const roots = await selectAppendedRemoteFiles(page, ['workspace.release_match', 'workspace.import_history'], undefined, false);
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Online', exact:true}).click();
  await page.locator('#discogs-token').evaluate(node => node.value = 'fixture');
  await page.locator('#discogs-query').fill('La Bush');
  await page.locator('#discogs-search').click();
  const card = page.locator('.release-card').first();
  await card.locator('.release-head').click();
  await card.getByRole('checkbox', {name:'Select all tracks', exact:true}).click();
  const slots = card.locator('tbody [role="checkbox"]');
  await slots.nth(0).click();
  await slots.nth(1).click();
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  const staged = () => page.evaluate(() => window.tagrex.previewPlan?.changes.map(change =>
    [change.path, change.tag_changes.find(tag => tag.field === 'title').new]).sort() ?? []);
  await card.locator('.release-import').click();
  await expect.poll(() => calls('desktop.import_release')).toHaveLength(2);
  await expect.poll(staged).toHaveLength(2);
  const original = await staged();
  await slots.nth(1).click();
  await page.evaluate(() => { window.remoteFixture.importReply = {at:4}; });
  await card.locator('.release-import').click();
  await expect.poll(() => calls('desktop.import_release')).toHaveLength(4);
  await expect(page.locator('#diff-apply')).toBeDisabled();
  expect(await calls('connection.group_apply')).toEqual([]);
  await page.evaluate(() => window.remoteFixture.importReply.resume());
  await expect.poll(staged).toHaveLength(1);
  const requests = (await calls('desktop.import_release')).slice(2);
  expect(requests.map(call => call.args.paths.length)).toEqual([1,0]);
  expect(requests.map(call => call.args.selection_paths[0]).toSorted()).toEqual(
    roots.map(root => root + '/track-0.flac').toSorted());
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Local', exact:true}).click();
  await page.keyboard.press('Control+z');
  expect(await calls('desktop.undo_release_import')).toEqual([]);
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await expect(page.locator('#remote-source-address')).toBeVisible();
  await page.keyboard.press('Control+z');
  await expect.poll(() => calls('desktop.undo_release_import')).toHaveLength(2);
  await expect.poll(staged).toEqual(original);
  expect(await calls('history.undo')).toEqual([]);
  expect(await calls('connection.group_undo')).toEqual([]);
});

test('SSH import Undo keeps a lost receipt on the reconnected server', async ({page}) => {
  await selectAppendedRemoteFiles(page, ['workspace.release_match', 'workspace.import_history'], undefined, false);
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Online', exact:true}).click();
  await page.locator('#discogs-token').evaluate(node => node.value = 'fixture');
  await page.locator('#discogs-query').fill('La Bush');
  await page.locator('#discogs-search').click();
  const card = page.locator('.release-card').first();
  await card.locator('.release-head').click();
  await page.evaluate(() => { window.remoteFixture.importReply = {at:1,lost:true}; });
  await card.locator('.release-import').click();
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  await expect.poll(() => calls('desktop.import_release')).toHaveLength(1);
  const [sent] = await calls('desktop.import_release');
  expect(sent.args.import_id).toMatch(/^[a-f0-9]{32}$/);
  const source = page.getByRole('button', {name:sourceButton});
  await expect(source.locator('.source-online.online')).toHaveCount(0);
  await source.click();
  await page.getByRole('button', {name:'Test server Reconnect'}).click();
  await expect(source.locator('.source-online.online')).toBeVisible();
  await expect.poll(() => calls('desktop.stage').then(requests => requests.some(call => call.connectionId === 11))).toBe(true);
  await page.keyboard.press('Control+z');
  await expect.poll(() => calls('desktop.undo_release_import')).toEqual([
    {connectionId:11, root:sent.root, tool:'desktop.undo_release_import', args:{undo:sent.args.import_id}},
  ]);
  expect(await calls('connection.group_undo')).toEqual([]);
});

test('SSH Optimise artwork groups identical images and stages both approved folders', async ({page}) => {
  const roots = await selectAppendedRemoteFiles(page, [], undefined, false);
  await page.getByRole('button', {name:'Optimise artwork', exact:true}).click();
  const dialog = page.getByRole('dialog', {name:'Optimise artwork'});
  await expect(dialog.getByRole('status')).toContainText('1 cover · 2 tracks');
  const thumbnail = dialog.getByRole('button', {name:/Preview artwork for/});
  await thumbnail.click();
  const lightbox = page.locator('.optimiser-lightbox');
  await expect(lightbox.getByRole('status')).toHaveText('Loading artwork…');
  await expect.poll(() => commands(page, 'ssh_remote_track_artwork')).toHaveLength(1);
  const [artworkRequest] = await commands(page, 'ssh_remote_track_artwork');
  expect(artworkRequest).toMatchObject({connectionId:10, path: roots[0] + '/track-0.flac'});
  await page.evaluate(() => window.remoteFixture.artwork[0]({
    mime:'image/png',
    data_base64:'iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==',
  }));
  await expect(lightbox.locator('img.aw-hero')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(lightbox).toBeHidden();
  await expect(thumbnail).toBeFocused();
  expect(await commands(page, 'read_cover_summary')).toEqual([]);
  await dialog.getByRole('button', {name:'Optimise artwork', exact:true}).click();
  await expect(dialog.getByRole('status')).toContainText('Artwork staged for 2 tracks');
  const staged = await commands(page, 'ssh_remote_workspace_call');
  expect(staged.filter(call => call.tool === 'desktop.artwork_stage').map(call => call.root).sort()).toEqual(roots.toSorted());
  expect(staged.filter(call => call.tool === 'desktop.apply' || call.tool === 'connection.group_apply')).toEqual([]);
});

test('SSH Tag formats intersects conversion targets and keeps both reviewed roots', async ({page}) => {
  const roots = await selectAppendedRemoteFiles(page, [], [{kind:'id3v2', label:'ID3v2', read_from:true}]);
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  await trackRows(page).first().locator('.file').click({button:'right'});
  await page.locator('#file-ctx [data-cmd="formats"]').click();
  const formats = page.getByRole('dialog', {name:'Tag formats…'});
  await formats.getByRole('button', {name:'Convert', exact:true}).click();
  const kind = formats.locator('#fields-blocks-convert select').first();
  await expect(kind.locator('option')).toHaveText(['ID3v2', 'ID3v1']);
  await kind.selectOption('id3v1');
  await formats.getByRole('button', {name:'Preview', exact:true}).click();
  await expect(page.locator('#confirm-message')).toContainText('Convert 2 files?');
  expect(await calls('draft.convert_block')).toEqual([]);
  await page.locator('#confirm-ok').click();
  await expect.poll(async () => (await calls('draft.convert_block')).sort((a,b) => a.root.localeCompare(b.root)))
    .toEqual(roots.toSorted().map(root => ({
      connectionId:10, root, tool:'draft.convert_block',
      args:{paths:[root + '/track-0.flac'], from:'id3v2', to:'id3v1', revision:null, ssh_review:'block-review:' + root},
    })));
  expect(await commands(page, 'preview_convert_tag_block')).toEqual([]);
  expect(await calls('connection.group_apply')).toEqual([]);
});

test('clearing SSH tags through the shortcut or file menu stays on the selected source', async ({page}) => {
  const root = '/remote/Music';
  const path = root + '/track-0.flac';
  await remoteFixture(page, root, ['workspace.call']);
  const source = page.getByRole('button', {name:sourceButton});
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  await source.click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await page.getByRole('tablist', {name:'Tools', exact:true}).getByRole('tab', {name:'Tags', exact:true}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, {offset:0,count:1,sequence:1,done:true});
  const file = trackRows(page).first().locator('.file');
  await file.click();
  await page.keyboard.press('ControlOrMeta+Shift+X');
  await expect.poll(() => calls('draft.clear_tags')).toEqual([
    {connectionId:10, root, tool:'draft.clear_tags', args:{paths:[path]}},
  ]);
  await expect(page.locator('#diff-apply')).toBeEnabled();

  await page.evaluate(() => { window.remoteFixture.holdClearTags = true; });
  await file.click({button:'right'});
  await page.locator('#file-ctx [data-cmd="clear"]').click();
  await expect.poll(() => page.evaluate(() => typeof window.remoteFixture.finishClearTags)).toBe('function');
  const readback = (await calls('desktop.stage')).length;
  await source.click();
  await page.getByRole('button', {name:'Local', exact:true}).click();
  await page.evaluate(() => window.remoteFixture.finishClearTags());
  await expect(page.locator('#remote-source-address')).toBeHidden();
  await expect.poll(() => calls('desktop.stage')).toHaveLength(readback + 1);
  expect(await commands(page, 'preview_clear_tags')).toEqual([]);
  expect(await calls('desktop.apply')).toEqual([]);
  await expect(page.locator('#diff-apply')).toBeDisabled();
});

test('SSH Trash reviews both approved folders and waits for the existing confirmation', async ({page}) => {
  const roots = ['/remote/Music', '/archive/Records'];
  const paths = roots.map(root => root + '/track-0.flac');
  await remoteFixture(page, roots[0], ['workspace.call','workspace.trash_scopes'], roots[1]);
  const requests = async () => (await commands(page, 'ssh_remote_workspace_call'))
    .filter(call => call.tool === 'connection.trash').map(call => call.args);
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, {offset:0,count:1,sequence:1,done:true});
  await page.locator('#ribbon-add-folder').click();
  await page.getByRole('button', {name:'Parent folder'}).click();
  await page.getByRole('button', {name:roots[1], exact:true}).click();
  await page.getByRole('button', {name:'Add this folder'}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(2);
  await emitPage(page, 2, {offset:0,count:1,sequence:1,done:true});
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(3);
  await emitPage(page, 3, {offset:0,count:1,sequence:1,done:true});
  await expect(trackRows(page)).toHaveCount(2);
  await page.locator('#ribbon-select-all').click();

  const confirmation = page.getByRole('alertdialog');
  await page.keyboard.press('Delete');
  await expect(confirmation).toBeVisible();
  await expect(confirmation.getByRole('button', {name:'Cancel'})).toBeFocused();
  const [preflight] = await requests();
  expect(preflight.scopes).toEqual(expect.arrayContaining(
    roots.map((root, index) => ({root,paths:[paths[index]]})),
  ));
  expect(preflight.review).toBeUndefined();
  await confirmation.getByRole('button', {name:'Cancel'}).click();
  await expect(confirmation).toBeHidden();
  expect(await requests()).toEqual([preflight]);
  await expect(trackRows(page)).toHaveCount(2);

  await page.keyboard.press('Delete');
  await expect(confirmation).toBeVisible();
  await confirmation.getByRole('button', {name:'Trash', exact:true}).click();
  await expect.poll(requests).toEqual([preflight, preflight, {
    ...preflight, review:'fixture-trash-review', confirmation:'move to system trash',
  }]);
  await expect(trackRows(page)).toHaveCount(0);
});

test('SSH artwork loads only for a chosen file and ignores an abandoned response', async ({ page }) => {
  await remoteFixture(page);
  await page.getByRole('tab', { name: 'Tags', exact: true }).click();
  const source = page.getByRole('button', { name: sourceButton });
  await source.click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, { offset: 0, count: 2, sequence: 1 });
  const rows = trackRows(page);
  const cover = page.locator('#cover-well');
  const loading = cover.getByRole('progressbar', { name: 'Loading artwork…' });
  await expect(rows).toHaveCount(2);
  const calls = () => commands(page, 'ssh_remote_artwork_selection');
  const reads = async () => (await calls()).filter(call => call.selection);
  expect(await reads()).toEqual([]);

  await rows.first().locator('[data-field="title"]').click();
  await expect(loading).toBeVisible();
  await expect.poll(reads).toHaveLength(1);
  await rows.nth(1).locator('[data-field="title"]').click();
  const image = { mime: 'image/png', data_base64: 'iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==' };
  await expect.poll(async () => (await reads()).map(({connectionId, selection}) => ({connectionId, selection}))).toEqual([
    {connectionId:10, selection:{paths:['/remote/Music/track-0.flac'],total:1}},
    {connectionId:10, selection:{paths:['/remote/Music/track-1.flac'],total:1}},
  ]);
  const [first, second] = await reads();
  expect(second.requestId).toBeGreaterThan(first.requestId);
  expect(await calls()).toContainEqual({connectionId:10, requestId:first.requestId});
  await page.evaluate(image => window.remoteFixture.artworkSelections[0]({
    total:1, with_cover:1, distinct:false, samples:[image],
  }), image);
  await expect(cover.locator('img')).toHaveCount(0);
  await expect(loading).toBeVisible();
  await page.evaluate(image => window.remoteFixture.artworkSelections[1]({
    total:1, with_cover:1, distinct:false, samples:[image],
  }), image);
  await expect(cover.locator('img')).toBeVisible();
  await expect(loading).toHaveCount(0);
  await cover.locator('.cover-main-image').click();
  await expect(page.getByRole('dialog', { name: 'Cover art' })).toBeVisible();
  await page.keyboard.press('Escape');

  await source.click();
  await page.getByRole('button', { name: 'Local', exact: true }).click();
  await expect(page.locator('#remote-source-address')).toBeHidden();
  // A scan can still deliver new rows while the Local view is showing.
  await emitPage(page, 1, { offset: 2, count: 1, sequence: 2, done: true });
  await source.click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(1)).toHaveAttribute('aria-selected', 'true');
  await expect(cover.locator('img')).toBeVisible();
  expect(await commands(page, 'ssh_remote_connect')).toHaveLength(1);
  expect(await commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  expect(await reads()).toHaveLength(2);
});

test('SSH Inspector stages the selected tracks’ folder cover through the existing menu', async ({ page }) => {
  await remoteFixture(page, '/remote/Music', ['workspace.call', 'workspace.folder_artwork']);
  await page.getByRole('tab', { name: 'Tags', exact: true }).click();
  await page.getByRole('button', { name: sourceButton }).click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  const path = '/remote/Music/Album/track.flac';
  await page.evaluate(path => {
    const scan = window.remoteFixture.scans.get(1);
    scan.finish();
    scan.onEvent.onmessage({
      kind:'page', scanId:1, sequence:1, done:true, scanned:1, skipped:0,
      files:[{path, format:'flac', tags:{title:'Fixture track'}, has_cover:false}],
    });
  }, path);
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  await expect(trackRows(page)).toHaveCount(1);
  expect(await calls('desktop.folder_artwork')).toEqual([]);
  await trackRows(page).first().locator('[data-field="title"]').click();
  await expect.poll(() => calls('desktop.folder_artwork')).toEqual([
    {connectionId:10, root:'/remote/Music', tool:'desktop.folder_artwork', args:{paths:[path]}},
  ]);
  expect(await calls('desktop.stage_folder_artwork')).toEqual([]);
  const cover = page.locator('#cover-well');
  await cover.locator('.cover-edit').click();
  await page.getByRole('menuitem', { name:'Use', exact:true }).click();
  await expect(cover.locator('img')).toBeVisible();
  expect(await calls('desktop.stage_folder_artwork')).toEqual([
    {connectionId:10, root:'/remote/Music', tool:'desktop.stage_folder_artwork', args:{paths:[path]}},
  ]);
  expect(await calls('desktop.apply')).toEqual([]);
});

test('SSH Inspector stages one folder cover across approved roots', async ({page}) => {
  const roots = await selectAppendedRemoteFiles(page, ['workspace.folder_artwork', 'workspace.folder_artwork_scopes'], undefined, false);
  const paths = roots.map(root => root + '/track-0.flac');
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(call => call.tool === tool);
  const selected = {paths, scopes:expect.arrayContaining(roots.map(root => ({root, paths:[root + '/track-0.flac']})))};
  await expect.poll(async () => (await calls('connection.folder_artwork')).at(-1)?.args).toEqual(selected);
  const well = page.locator('#cover-well');
  await well.locator('.cover-edit').click();
  await page.getByRole('menuitem', {name:'Use', exact:true}).click();
  await expect.poll(async () => (await calls('connection.stage_folder_artwork')).at(-1)?.args).toEqual(selected);
  await expect(well.locator('img')).toBeVisible();
  await page.getByRole('tab', {name:/^Staged/}).click();
  await expect(trackRows(page)).toHaveCount(2);
  expect(await calls('connection.group_apply')).toEqual([]);
});

test('SSH Inspector reads one artwork summary across roots and refreshes it after Apply', async ({page}) => {
  const roots = await selectAppendedRemoteFiles(page, ['track.artwork_summary'], undefined, true);
  const cover = page.locator('#cover-well');
  const original = {mime:'image/png',data_base64:'iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg=='};
  const updated = {mime:'image/png',data_base64:'iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGNgYPgPRAAFAgH/wSuWnwAAAABJRU5ErkJggg=='};
  const reads = async () => (await commands(page, 'ssh_remote_artwork_selection')).filter(call => call.selection);
  const paths = roots.map(root => root + '/track-0.flac');
  await expect.poll(reads).toHaveLength(1);
  expect((await reads())[0]).toMatchObject({connectionId:10,selection:{paths:expect.arrayContaining(paths),total:2}});
  await page.evaluate(image => window.remoteFixture.artworkSelections[0]({
    total:2, with_cover:2, distinct:false, samples:[image],
  }), original);
  await expect(cover.locator('img')).toHaveAttribute('src', 'data:image/png;base64,' + original.data_base64);
  await expect(cover.locator('.cover-compact-note')).not.toContainText('Multiple');

  const dataTransfer = await page.evaluateHandle(base64 => {
    const transfer = new DataTransfer();
    const bytes = Uint8Array.from(atob(base64), byte => byte.charCodeAt(0));
    transfer.items.add(new File([bytes], 'cover.png', {type:'image/png'}));
    return transfer;
  }, updated.data_base64);
  await cover.dispatchEvent('drop', {dataTransfer});
  await expect(page.locator('#diff-apply')).toBeEnabled();
  expect(await reads()).toHaveLength(1);

  await page.locator('#diff-apply').click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(4);
  await emitPage(page, 4, {offset:0,count:1,sequence:1,done:true,hasCover:true});
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(5);
  await emitPage(page, 5, {offset:0,count:1,sequence:1,done:true,hasCover:true});
  await expect.poll(reads).toHaveLength(2);
  expect((await reads())[1]).toMatchObject({connectionId:10,selection:{paths:expect.arrayContaining(paths),total:2}});
  // The returned rows carry the same metadata. The saved-cover result still
  // needs to be read again after Apply and may now contain different covers.
  await page.evaluate(image => window.remoteFixture.artworkSelections[1]({
    total:2, with_cover:2, distinct:true, samples:[image],
  }), updated);
  await expect(cover.locator('.cover-compact-note')).toContainText('Multiple');
});

test('a closed transport keeps rows readable and offers a same-profile reconnect', async ({ page }) => {
  await remoteFixture(page);
  const source = page.getByRole('button', { name: sourceButton });
  const dot = source.locator('.source-online.online');
  const rows = trackRows(page);
  const refresh = page.locator('#lib-refresh');
  await source.click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await expect(dot).toBeVisible();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await page.locator('#lib-action').click();
  await page.getByRole('button', { name: 'EP', exact: true }).click();
  await page.getByRole('button', { name: 'Open this folder' }).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(2);
  await emitPage(page, 2, { offset: 0, count: 2, sequence: 1 });
  await page.evaluate(() => window.remoteFixture.scans.get(2).onEvent.onmessage({
    kind: 'failed', scanId: 2,
    error: { code: 'remote.timeout', message: 'SSH request timed out.', sessionClosed: true },
  }));
  await expect(page.locator('#toast')).toContainText('SSH request timed out.');
  await expect(refresh).toBeDisabled();
  await expect(rows).toHaveCount(2);
  await expect(dot).toHaveCount(0);

  await source.click();
  await page.getByRole('button', { name: 'Test server Reconnect' }).click();
  await expect(dot).toBeVisible();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toEqual([
    { connectionId: 10, path: '/remote/Music' }, { connectionId: 10, path: '/remote/Music/EP' },
    { connectionId: 11, path: '/remote/Music/EP' },
  ]);
  await expect.poll(() => commands(page, 'ssh_remote_disconnect')).toEqual([{ connectionId: 10 }]);

  await expect(page.getByRole('tab', { name: 'EP' })).toHaveAttribute('aria-selected', 'true');
  await expect(rows).toHaveCount(2);
  await page.evaluate(() => { window.remoteFixture.acceptAck = false; });
  await emitPage(page, 3, { offset: 0, count: 3, sequence: 1, ackRequired: true });
  await expect(page.locator('#toast')).toContainText('Refresh the folder to resume');
  await expect.poll(() => commands(page, 'ssh_remote_scan_stop')).toContainEqual({ connectionId: 11, scanId: 3 });
  await expect(dot).toBeVisible();
  await expect(refresh).toBeEnabled();
});

test('refresh retains the last successful view until fresh rows or an empty result arrive', async ({ page }) => {
  await remoteFixture(page);
  await page.getByRole('button', { name: sourceButton }).click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  const rows = trackRows(page);
  const refresh = page.locator('#lib-refresh');
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, { offset: 0, count: 2, sequence: 1, done: true });
  await expect(rows).toHaveCount(2);

  await refresh.click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(2);
  await expect(page.locator('#files-view')).toHaveAttribute('aria-busy', 'true');
  await expect(rows).toHaveCount(2);
  await emitPage(page, 2, { offset: 0, count: 0, sequence: 1 });
  await expect(rows).toHaveCount(2);
  await page.evaluate(() => window.remoteFixture.scans.get(2).onEvent.onmessage({
    kind: 'failed', scanId: 2,
    error: { code: 'remote.rejected', remoteCode: -32002, message: 'The approved library root is unavailable' },
  }));
  await expect(page.locator('#toast')).toContainText('library root is unavailable');
  await expect(rows).toHaveCount(2);

  await refresh.click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(3);
  await emitPage(page, 3, { offset: 0, count: 0, sequence: 1, done: true });
  await expect(page.locator('#tracks-empty')).toHaveText('No audio files found.');
  await expect(page.locator('#files-view')).toHaveAttribute('aria-busy', 'false');
  await expect(rows).toHaveCount(0);
});


test('server setup previews palettes and keeps passwords outside the saved profile', async ({ page }) => {
  await remoteFixture(page);
  const switcher = page.getByRole('button', { name: sourceButton });
  const add = page.getByRole('button', { name: 'Add SSH server…' });
  const palette = () => page.evaluate(() => document.documentElement.style.getPropertyValue('--panel'));
  const original = await palette();
  await switcher.click();
  await add.click();
  const dialog = page.getByRole('dialog', { name: 'Add SSH server' });
  const host = dialog.getByRole('textbox', { name: 'SSH host or alias' });
  const name = dialog.getByRole('textbox', { name: 'Display name' });
  await expect(host).toBeFocused();
  await expect(host).toHaveCSS('outline-style', 'solid');
  await expect(name).toHaveCSS('border-top-color', 'rgba(0, 0, 0, 0)');
  const panelFill = await dialog.locator('.ssh-dialog').evaluate(node => getComputedStyle(node).backgroundColor);
  await expect(name).toHaveCSS('background-color', panelFill);
  await expect(dialog.getByRole('radio')).toHaveCount(6);
  await dialog.getByText('Moss', { exact: true }).click();
  await expect(dialog.getByRole('radio', { name: 'Moss' })).toBeChecked();
  await expect.poll(palette).not.toBe(original);
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(switcher).toBeFocused();
  await expect.poll(palette).toBe(original);

  await switcher.click();
  await add.click();
  await name.fill('New archive');
  await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { readText: async () => 'archive' },
  }));
  await host.click({ button: 'right' });
  await page.locator('#edit-ctx [data-cmd="paste"]').click({ timeout: 3000 });
  await expect(host).toHaveValue('archive');
  await dialog.getByText('Copper', { exact: true }).click();
  await dialog.getByRole('checkbox', { name: 'Remember SSH password' }).check();
  await dialog.getByLabel('SSH password', { exact: true }).fill('disposable-fixture-password');
  await dialog.getByRole('button', { name: 'Test connection' }).click();
  await expect(dialog.getByRole('status')).toContainText('Connection test passed');
  const target = { host: 'archive' };
  await expect.poll(() => commands(page, 'ssh_remote_connect')).toEqual([{ target, password: 'disposable-fixture-password' }]);
  await expect.poll(() => commands(page, 'ssh_remote_store_password')).toEqual([]);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeHidden();

  const raw = await page.evaluate(() => localStorage.getItem('tagrex.sshProfiles'));
  const profile = JSON.parse(raw).find(profile => profile.name === 'New archive');
  expect(profile).toMatchObject({ palette: 'copper', rememberPassword: true, target });
  expect(raw).not.toContain('disposable-fixture-password');
  await expect.poll(() => commands(page, 'ssh_remote_store_password')).toEqual([
    { profileId: profile.id, target, password: 'disposable-fixture-password' },
  ]);
  await switcher.click();
  await page.getByRole('button', { name: 'New archive', exact: true }).click();
  await expect.poll(() => commands(page, 'ssh_remote_connect')).toEqual([
    { target, password: 'disposable-fixture-password' },
    { target, profileId: profile.id },
  ]);
  await expect(page.locator('.source-options')).toBeHidden();
  await switcher.click();
  await page.getByRole('button', { name: 'Local', exact: true }).click();
  await switcher.click();
  await page.getByRole('button', { name: 'Edit New archive' }).click();
  const edit = page.getByRole('dialog', { name: 'Edit SSH server' });
  await expect(edit.getByLabel('SSH password', { exact: true })).toHaveValue('');
  await expect(edit.getByLabel('SSH password', { exact: true })).toHaveAttribute('placeholder', 'Password saved');
  await edit.getByRole('checkbox', { name: 'Remember SSH password' }).uncheck();
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(edit).toBeHidden();
  await expect.poll(() => commands(page, 'ssh_remote_store_password')).toHaveLength(2);
  expect((await commands(page, 'ssh_remote_store_password'))[1]).toEqual({ profileId: profile.id, target, password: null });
});


test('helper setup reports upload and offers repair of an incompatible old helper', async ({ page }) => {
  await remoteFixture(page);
  await page.evaluate(() => { window.remoteFixture.holdSetup = true; });
  await page.getByRole('button', { name: sourceButton }).click();
  await page.getByRole('button', { name: 'Edit Test server' }).click();
  const dialog = page.getByRole('dialog', { name: 'Edit SSH server' });
  await dialog.getByRole('button', { name: 'Test connection' }).click();
  await expect.poll(() => commands(page, 'ssh_remote_connect')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.setup.reject({
    code: 'remote.version', message: 'The helper uses an incompatible protocol.', helperUpdate: '1.5.4',
  }));
  await expect(dialog.getByRole('alert')).toContainText('incompatible protocol');
  await dialog.getByRole('button', { name: 'Update helper to 1.5.4' }).click();
  await expect.poll(() => commands(page, 'ssh_remote_connect')).toHaveLength(2);
  expect((await commands(page, 'ssh_remote_connect'))[1].updateHelper).toBe(true);
  await page.evaluate(() => window.remoteFixture.setup.channel.onmessage({ phase: 'uploading', sentBytes: 512, totalBytes: 1024 }));
  await expect(dialog.getByRole('progressbar', { name: 'Helper upload progress' })).toHaveAttribute('value', '512');
  await expect(dialog.getByText('50%', { exact: true })).toBeVisible();
  await page.evaluate(() => window.remoteFixture.setup.channel.onmessage({ phase: 'verifying' }));
  await expect(dialog.getByText('Verifying the uploaded helper…')).toBeVisible();
  await page.evaluate(() => window.remoteFixture.setup.resolve({
    connectionId: 10,
    hello: { protocol: 1, version: '1.5.4', roots: ['/remote/Music'], capabilities: ['browse', 'scan'] },
    helper: { managed: true },
  }));
  await expect(dialog.getByText('Helper updated to 1.5.4.')).toBeVisible();
  await dialog.getByRole('button', { name: 'Uninstall helper' }).click();
  await dialog.getByRole('button', { name: 'Keep helper' }).click();
  expect(await commands(page, 'ssh_remote_uninstall_helper')).toHaveLength(0);
  await dialog.getByRole('button', { name: 'Uninstall helper' }).click();
  await dialog.getByRole('button', { name: 'Remove helper' }).click();
  await expect(dialog.getByText('TAGnetic helper removed from this server.')).toBeVisible();
  expect(await commands(page, 'ssh_remote_uninstall_helper')).toHaveLength(1);
});

test('a new Windows helper waits for a chosen folder before scanning', async ({ page }) => {
  await page.setViewportSize({ width: 440, height: 560 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await remoteFixture(page);
  await page.evaluate(() => {
    window.remoteFixture.holdSetup = true;
    window.remoteFixture.windowsFolders = ['Library', ...Array.from({ length: 35 }, (_, i) =>
      `Release ${i + 1} with a long folder name that needs its own second line`)];
  });
  await page.getByRole('button', { name: sourceButton }).click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await expect.poll(() => commands(page, 'ssh_remote_connect')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.setup.resolve({
    connectionId: 10,
    hello: { protocol: 1, version: '1.5.4', roots: ['C:/Users/Music'], capabilities: ['browse', 'scan'], homeFallback: true },
    helper: { managed: true },
  }));
  await expect(page.locator('#remote-source-address')).toBeVisible();
  expect(await commands(page, 'ssh_remote_scan_start')).toHaveLength(0);
  await page.locator('#lib-action').click();
  const picker = page.getByRole('dialog', { name: 'Browse remote folders' });
  const library = picker.getByRole('button', { name: 'Library', exact: true });
  const open = picker.getByRole('button', { name: 'Open this folder' });
  await expect(library).toHaveCSS('border-top-width', '0px');
  const path = await picker.locator('.remote-location-parent').boundingBox();
  const folder = await picker.locator('.remote-location-name').boundingBox();
  expect(Math.abs(path.y - folder.y)).toBeLessThan(4);
  expect(path.x).toBeLessThan(folder.x);
  expect(await library.getAttribute('title')).toBeNull();
  const cancel = picker.getByRole('button', { name: 'Cancel', exact: true });
  await expect(cancel).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  const footer = await open.boundingBox();
  expect(footer).toBeTruthy();
  expect((await cancel.boundingBox()).x).toBeLessThan(footer.x);
  await expect(picker.locator('.remote-chooser-actions')).toHaveCSS('border-top-width', '0px');
  const list = picker.locator('.remote-folder-list');
  await list.evaluate(node => { node.scrollTop = node.scrollHeight; });
  await expect.poll(() => list.evaluate(node => node.scrollTop)).toBeGreaterThan(0);
  expect(await open.boundingBox()).toEqual(footer);
  expect(footer.y + footer.height).toBeLessThanOrEqual(560);
  await library.click();
  await expect(picker.locator('.remote-location-name')).toHaveText('Library');
  await open.click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  expect((await commands(page, 'ssh_remote_scan_start'))[0].path).toBe('C:/Users/Music/Library');
});

async function openRemoteStudio(page, mode) {
  const root = '/remote/Music';
  await remoteFixture(page, root, ['workspace.call', 'studio.browse_files', 'studio.convert_audition']);
  await page.getByRole('button', { name: sourceButton }).click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, { offset:0, count:mode === 'convert' ? 1 : 0, sequence:1, done:true });
  if (mode === 'convert') await trackRows(page).first().click();
  await page.locator('#ribbon-audio-' + mode).click();
  return {studio:page.locator('.audio-split-dialog'), picker:page.getByRole('dialog', {name:'Choose files on the server'}), root};
}

test('Split chooses a server CUE and then opens its server recording', async ({page}) => {
  const {studio, picker, root} = await openRemoteStudio(page, 'split');
  const choose = studio.getByRole('button', {name:'Choose recording or CUE…'});
  await choose.click();
  await picker.getByRole('button', {name:'tracks.CUE', exact:true}).click();
  await picker.getByRole('button', {name:'Choose file', exact:true}).click();
  await expect(picker.getByRole('button', {name:'tracks.CUE', exact:true})).toHaveCount(0);
  await picker.getByRole('button', {name:'master.wav', exact:true}).click();
  await picker.getByRole('button', {name:'Choose file', exact:true}).click();
  await expect.poll(async () => (await commands(page, 'ssh_remote_workspace_call')).find(call => call.tool === 'studio.import_cue')).toMatchObject({
    root, args:{id:'server-recording', path:root + '/tracks.CUE'},
  });
  const requests = await commands(page, 'ssh_remote_browse');
  expect(requests.map(request => [request.path, request.files])).toEqual([
    [root, 'recording_or_cue'], [root, 'recording'],
  ]);
  expect((await commands(page, 'audio_split_open'))[0].path).toBe('/private/recording.wav');

  await expect(studio.getByRole('button', {name:'EQ', exact:true})).toBeEnabled();
  await page.evaluate(() => window.emitNative('tagnetic:audio-tools-command', {
    kind:'eq', action:'reference-start', sourceId:'native-studio',
  }));
  await picker.getByRole('button', {name:'reference.flac', exact:true}).click();
  await picker.getByRole('button', {name:'Choose file', exact:true}).click();
  await expect.poll(async () => (await commands(page, 'ssh_remote_workspace_call')).find(call => call.tool === 'studio.eq_match')).toMatchObject({
    root, args:{id:'server-recording', reference:root + '/reference.flac'},
  });
});

test('Join inspects the selected recordings on the active SSH server in selection order', async ({page}) => {
  const {studio, picker, root} = await openRemoteStudio(page, 'join');
  const choose = studio.getByRole('button', {name:'Choose recordings…'});
  await choose.click();
  await expect(picker.getByRole('button', {name:'reference.flac', exact:true})).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(picker).toHaveCount(0);
  await expect(choose).toBeFocused();
  await choose.click();
  await picker.getByRole('button', {name:'reference.flac', exact:true}).click();
  await picker.getByRole('button', {name:'master.wav', exact:true}).click();
  await picker.getByRole('button', {name:'Choose 2 files', exact:true}).click();
  await expect.poll(async () => (await commands(page, 'ssh_remote_workspace_call')).find(call => call.tool === 'studio.join_inspect')).toMatchObject({
    root, args:{paths:[root + '/reference.flac', root + '/master.wav']},
  });
});

test('Convert auditions the reviewed server output through the native player and releases the preview', async ({page}) => {
  const {studio, root} = await openRemoteStudio(page, 'convert');
  await studio.getByRole('button', {name:'Review & save'}).click();
  await studio.getByRole('button', {name:'Audition converted.wav'}).click();
  await expect.poll(() => commands(page, 'ssh_remote_prepare_studio_file')).toMatchObject([
    {connectionId:10, root, sourceId:'server-review', sourceName:'Preview.flac', outputIndex:0},
  ]);
  await expect.poll(() => commands(page, 'audio_split_open')).toMatchObject([{path:'/private/convert-preview.flac'}]);
  await expect.poll(() => commands(page, 'audio_split_transport')).toMatchObject([{id:'native-studio', action:'play'}]);
  await studio.getByRole('button', {name:'Stop audition of converted.wav'}).click();
  const [{requestId}] = await commands(page, 'ssh_remote_prepare_studio_file');
  await expect.poll(() => commands(page, 'audio_split_close')).toEqual([{id:'native-studio'}]);
  await expect.poll(() => commands(page, 'ssh_remote_release_studio_file')).toEqual([{requestId}]);
  expect((await commands(page, 'ssh_remote_workspace_call')).filter(request => request.tool === 'studio.export')).toEqual([]);
});

test('Save release image prepares raw provider bytes for the selected SSH folder and reuses the handle on overwrite', async ({ page }) => {
  const root = '/remote/Music';
  await remoteFixture(page, root, ['workspace.call', 'workspace.raw_release_images']);
  await page.getByRole('button', { name: sourceButton }).click();
  await page.getByRole('button', { name: 'Test server', exact: true }).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, { offset:0, count:1, sequence:1, done:true });
  await trackRows(page).first().click();

  await page.locator('#discogs-token').evaluate(node => node.value = 'fixture');
  await page.locator('#discogs-query').fill('La Bush');
  await page.locator('#discogs-search').click();
  const card = page.locator('.release-card').first();
  await card.locator('.release-cover').click({ button:'right' });
  await card.locator('[data-act="save-cover"]').click();
  await page.getByRole('button', {name:'Overwrite', exact:true}).click();

  const path = root + '/track-0.flac';
  expect(await commands(page, 'ssh_remote_prepare_release_image')).toMatchObject([
    {connectionId:10, root, path, source:'discogs', url:expect.stringMatching(/^https:\/\//)},
  ]);
  const requests = () => commands(page, 'ssh_remote_workspace_call');
  await expect.poll(async () => (await requests()).filter(call => call.tool === 'files.save_release_images')
    .map(call => call.args)).toEqual([
    {path, images:['provider-image-fixture'], overwrite:false},
    {path, images:['provider-image-fixture'], overwrite:true},
  ]);
  await expect.poll(async () => (await requests()).filter(call => call.tool === 'handles.release')
    .map(call => call.args.handle)).toEqual(['provider-image-fixture']);
  expect((await requests()).filter(call => call.tool === 'artwork.upload')).toEqual([]);
});

test('Split follows an appended track and Convert keeps both workspace inputs', async ({page}) => {
  const root = '/remote/Music';
  const peer = '/remote/Archive';
  await remoteFixture(page, root, ['workspace.call', 'studio.workspace_inputs'], peer);
  await page.evaluate(({root, peer}) => {
    const key = 'tagrex.sshFolders.' + JSON.stringify(['fixture-profile','fixture-host',null,null]);
    localStorage.setItem(key, JSON.stringify({tabs:[{path:root, added:[peer]}], active:0}));
  }, {root, peer});
  await page.getByRole('button', {name:sourceButton}).click();
  await page.getByRole('button', {name:'Test server', exact:true}).click();
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(1);
  await page.evaluate(() => window.remoteFixture.scans.get(1).finish());
  await emitPage(page, 1, {offset:0, count:1, sequence:1, done:true});
  await expect.poll(() => commands(page, 'ssh_remote_scan_start')).toHaveLength(2);
  await emitPage(page, 2, {offset:0, count:1, sequence:1, done:true});

  await trackRows(page).filter({has: page.locator('td', {hasText:'Song 0'})}).first().waitFor();
  await page.locator(`#tracks-body tr[data-path="${peer}/track-0.flac"]`).click();
  await page.locator('#ribbon-audio-split').click();
  const calls = async tool => (await commands(page, 'ssh_remote_workspace_call')).filter(request => request.tool === tool);
  await expect.poll(() => calls('studio.open_start')).toMatchObject([
    {root:peer, args:{path:peer + '/track-0.flac'}},
  ]);
  await expect.poll(() => commands(page, 'ssh_remote_prepare_studio_file')).toMatchObject([{root:peer}]);
  await page.keyboard.press('Escape');
  await expect(page.locator('.audio-split-dialog')).toHaveCount(0);

  await page.locator('#ribbon-select-all').click();
  await page.locator('#ribbon-audio-convert').click();
  await page.locator('.audio-split-dialog').getByRole('button', {name:'Review & save'}).click();
  await expect.poll(() => calls('studio.preview')).toMatchObject([
    {root, args:{roots:expect.arrayContaining([root, peer]),
      sources:expect.arrayContaining([root + '/track-0.flac', peer + '/track-0.flac'])}},
  ]);
});
