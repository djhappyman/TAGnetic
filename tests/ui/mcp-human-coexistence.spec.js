import { openTagSource } from './navigation.js';
import { test, expect } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { resolve, sep } from 'node:path';

const root = resolve('.test-dist');
const errors = new WeakMap();
test.beforeEach(async ({ page }) => {
  const issues = []; errors.set(page, issues);
  page.on('pageerror', error => issues.push(error.message));
  await page.addInitScript(() => {
    localStorage.setItem('tagrex.sshProfiles', JSON.stringify([{
      id: 'fixture', name: 'Fixture SSH', primary: '#347d76', target: { host: 'fixture' },
    }]));
  });
  await page.route('http://tagrex.test/**', async route => {
    const path = resolve(root, '.' + new URL(route.request().url()).pathname);
    if (!path.startsWith(root + sep)) return route.abort();
    try { await route.fulfill({ body: await readFile(path), contentType: path.endsWith('.js') ? 'text/javascript' : path.endsWith('.css') ? 'text/css' : path.endsWith('.woff2') ? 'font/woff2' : 'text/html' }); }
    catch { await route.fulfill({ status: 404, body: 'Missing fixture' }); }
  });
  await page.goto('http://tagrex.test/tests/ui/mcp-native-fixture/index.html');
  await expect.poll(() => page.evaluate(() => typeof window.tagrex?.openLibrary)).toBe('function');
  await page.locator('#root-display').click();
  await page.locator('#root').fill('/music'); await page.locator('#root').press('Enter');
  await expect(page.locator('#tracks-body tr[data-path]')).toHaveCount(3);
  await openTagSource(page, 'editor');
});
test.afterEach(async ({ page }) => expect(errors.get(page)).toEqual([]));

async function staged(page, title) {
  await page.locator('#editor-field-title').fill(title);
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.manual?.changes[0]?.tag_changes.find(field => field.field === 'title')?.new)).toBe(title);
}

async function selectSource(page, name, menuOpen = false) {
  if (!menuOpen) await page.getByRole('button', { name: 'TAGnetic music sources' }).click();
  await page.getByRole('button', { name, exact: true }).click();
}

test('switching is blocked until an in-flight Local Apply or Undo settles', async ({ page }) => {
  await staged(page, 'Pending Local write');
  const serverAddress = page.locator('#remote-source-address');
  const grid = page.getByRole('grid', { name: 'Audio files' });
  for (const [command, button] of [['apply_plan', '#diff-apply'], ['undo', '#undo']]) {
    await page.evaluate(command => {
      window.mcpFixture.state.heldCommand = command;
      window.mcpFixture.state.releaseCommand = null;
    }, command);
    await page.locator(button).click();
    await expect.poll(() => page.evaluate(() => typeof window.mcpFixture.state.releaseCommand)).toBe('function');
    await selectSource(page, 'Fixture SSH');
    await expect(page.getByText('Finish the open task before switching music sources.')).toBeVisible();
    await expect(serverAddress).toBeHidden();
    await expect(grid.locator('tr[data-path]')).toHaveCount(3);
    await page.evaluate(() => window.mcpFixture.state.releaseCommand());
    await expect(page.locator('#mode-col')).not.toHaveAttribute('inert', '');
    await selectSource(page, 'Fixture SSH', true);
    await expect(serverAddress).toBeVisible();
    await expect(serverAddress).toHaveText('Fixture SSH');
    await expect(grid).toBeVisible();
    await selectSource(page, 'Local');
    await expect(serverAddress).toBeHidden();
    await expect(grid.locator('tr[data-path]')).toHaveCount(3);
  }
});

test('Local agent requests cannot present or adopt a draft in the SSH workspace', async ({ page }) => {
  const payload = { draftId: 'fixture-draft', principalId: 'fixture-agent' };
  await page.evaluate(detail => {
    const { state } = window.mcpFixture;
    state.adoptPlan = { changes: [{ path: window.tagrex.tracks[0].path, tag_changes: [] }] };
    state.heldCommand = 'mcp_adopt_draft';
    document.dispatchEvent(new CustomEvent('tagrex:adopt-agent-draft', { detail }));
  }, payload);
  await expect.poll(() => page.evaluate(() => typeof window.mcpFixture.state.releaseCommand)).toBe('function');
  await selectSource(page, 'Fixture SSH');
  const serverAddress = page.locator('#remote-source-address');
  await expect(serverAddress).toBeVisible();
  await expect(serverAddress).toHaveText('Fixture SSH');
  await expect(page.getByRole('grid', { name: 'Audio files' }).locator('tr[data-path]')).toHaveCount(0);
  await page.evaluate(detail => {
    const { state, emit } = window.mcpFixture;
    state.presentationRequests = 0;
    document.addEventListener('tagrex:review-agent-draft', () => state.presentationRequests++);
    emit('ui_present', { module: 'renamer', draft: detail.draftId, principal_id: detail.principalId });
    document.dispatchEvent(new CustomEvent('tagrex:adopt-agent-draft', { detail }));
    state.releaseCommand();
  }, payload);
  await expect(page.getByText('Switch to Local to adopt this agent draft.', { exact: true }).first()).toBeVisible();
  expect(await page.evaluate(() => ({
    requests: window.mcpFixture.state.presentationRequests,
    adoptions: window.mcpFixture.state.calls.filter(command => command === 'mcp_adopt_draft').length,
    remoteStage: window.tagrex.previewPlan?.changes.length || 0,
  }))).toEqual({ requests: 0, adoptions: 1, remoteStage: 0 });
});

async function shared(page) {
  await page.evaluate(() => {
    window.mcpFixture.state.shared = true;
    window.mcpFixture.state.stage = structuredClone(window.mcpFixture.state.manual);
    window.mcpFixture.emit('service_changed', {});
  });
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.calls.includes('mcp_shared_stage'))).toBe(true);
}

async function nativeTransforms(page) {
  await page.evaluate(async()=>{
    window.mcpFixture.state.shared=true;window.mcpFixture.state.liveFields=true;window.mcpFixture.state.liveRecompute=true;
    window.mcpFixture.emit('service_changed',{});
    const settings=await window.__TAURI__.core.invoke('load_settings',{});
    document.dispatchEvent(new CustomEvent('tagrex:settings-saved',{detail:{...settings,action_groups:[{name:'Append once',scope:'title',rules:[{kind:'replace',scope:'title',from:'$',to:'!',regex:true,style:''}]}]}}));
  });
  await expect.poll(()=>page.evaluate(()=>window.mcpFixture.state.calls.includes('mcp_shared_stage_delta'))).toBe(true);
  const preset=page.locator('#groups-menu .preset-row').filter({hasText:'Append once'}).getByRole('checkbox');
  return {async click(){
    const previous=await page.evaluate(()=>document.querySelector('.subtab.active')?.dataset.subtab || 'editor');
    await openTagSource(page,'transformations');await preset.click();
    if(previous!=='transformations')await openTagSource(page,previous);
  }};
}

test('a human edit made during an agent write remains desired while saved bases refresh', async ({ page }) => {
  await staged(page, 'Human before agent');
  await page.evaluate(() => window.mcpFixture.holdAgentWrite(window.tagrex.tracks[0].path, 'Saved by agent'));
  await staged(page, 'Human after agent started');
  await page.evaluate(() => window.mcpFixture.state.complete());
  await expect.poll(() => page.evaluate(() => window.tagrex.previewPlan?.changes[0]?.tag_changes.find(field => field.field === 'title'))).toMatchObject({ old: 'Saved by agent', new: 'Human after agent started' });
  await expect(page.locator('#editor-field-title')).toHaveValue('Human after agent started');
  expect(await page.evaluate(() => window.tagrex.tracks[0].tags.title)).toBe('Saved by agent');
  expect(await page.evaluate(() => window.mcpFixture.state.calls.filter(command => command === 'apply_plan').length)).toBe(0);
  await page.locator('#diff-apply').click();
  await expect.poll(() => page.evaluate(() => window.tagrex.tracks[0].tags.title)).toBe('Human after agent started');
});

test('an unchanged human draft rebases without being applied by an agent event', async ({ page }) => {
  await staged(page, 'Keep this human title');
  await page.evaluate(async () => {
    await window.mcpFixture.holdAgentWrite(window.tagrex.tracks[0].path, 'Agent baseline');
    window.mcpFixture.state.complete();
  });
  await expect.poll(() => page.evaluate(() => window.tagrex.previewPlan?.changes[0]?.tag_changes.find(field => field.field === 'title'))).toMatchObject({ old: 'Agent baseline', new: 'Keep this human title' });
  await expect(page.locator('#editor-field-title')).toHaveValue('Keep this human title');
  expect(await page.evaluate(() => window.tagrex.tracks[0].tags.title)).toBe('Agent baseline');
});

test('trusted recovery displays the server scope and submits its exact proof', async ({ page }) => {
  await page.evaluate(() => {
    window.mcpFixture.state.recovery = { recovery_required: true, operations: [{ operation: 'operation_fixture', phase: 'completed', proof: 'verified-fixture-proof', action: 'accept_completed', guidance: 'These changes finished before the connection was interrupted.', batches: [{ id: 1, description: 'Agent fixture changes', paths: ['/music/example.flac'] }] }] };
    window.mcpFixture.emit('service_changed', {});
  });
  await page.locator('#agent-activity').click();
  await page.getByRole('button', { name: 'Check interrupted work' }).click();
  await expect(page.getByRole('region', { name: 'Interrupted agent work' })).toBeVisible();
  await expect(page.getByText('/music/example.flac', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Keep completed changes', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.recovered)).toBe(true);
  await expect(page.getByRole('region', { name: 'Interrupted agent work' })).toHaveCount(0);
});

test('a stale recovery proof refreshes the scope before a person retries', async ({ page }) => {
  await page.evaluate(() => {
    window.mcpFixture.state.recovery = { recovery_required: true, operations: [{ operation: 'operation_fixture', phase: 'completed', proof: 'stale-proof', action: 'accept_completed', guidance: 'Review the interrupted work.' }] };
    window.mcpFixture.emit('service_changed', {});
  });
  await page.locator('#agent-activity').click();
  await page.getByRole('button', { name: 'Check interrupted work' }).click();
  const restore = page.getByRole('button', { name: 'Keep completed changes', exact: true });
  await restore.click();
  await expect(page.locator('#mcp-error')).toContainText('recovery evidence changed');
  expect(await page.evaluate(() => window.mcpFixture.state.recovered)).toBe(false);
  await restore.click();
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.recovered)).toBe(true);
});

test('pairing offers one generic setup and waits for a live client', async ({ page }) => {
  await page.locator('#settings-open').click();
  await page.getByRole('tab', { name: 'MCP connection', exact: true }).click();
  await page.getByRole('button', {name:'Connect an agent', exact:true}).click();
  const setup = page.locator('#mcp-setup');
  await expect(setup.getByRole('heading', {name:'Connect an agent'})).toBeVisible();
  await expect(setup.getByRole('button', {name:/Pair Codex|Pair OpenCode/})).toHaveCount(0);
  await expect(setup.getByRole('button', {name:'Cancel'})).toHaveCSS('border-top-width','0px');
  await setup.getByRole('button', {name:'Connect agent', exact:true}).click();
  await expect(setup.getByRole('status').filter({hasText:'Waiting for agent to connect'})).toBeVisible();
  await setup.getByText('View setup', {exact:true}).click();
  const config = JSON.parse(await setup.getByRole('textbox', {name:'MCP server configuration'}).inputValue());
  expect(config.command).toBe('/fixture/Tagnetic');
  expect(config.args).toEqual(expect.arrayContaining(['--mcp-stdio', expect.stringMatching(/client_fixture\.token$/)]));
  const grant = await page.evaluate(() => window.mcpFixture.state.clients[0].grant);
  expect(grant).toMatchObject({ roots: [], actions: ['read', 'open_folders', 'providers'], expires_at: null });
  await setup.getByRole('button', {name:'Copy MCP configuration'}).click();
  await expect(page.getByRole('status').filter({hasText:/Copied|Selected. Copy/})).toBeVisible();
  await setup.getByRole('button', {name:'Done'}).click();
  await expect(setup).toHaveCount(0);
  await page.locator('#settings-close').click();
  await page.locator('#agent-activity').click();
  await expect(page.getByRole('dialog', {name:'Agents'})).toContainText('No agent connected');
});

test('unavailable recovery evidence stays in activity, away from connection setup', async ({ page }) => {
  await page.evaluate(() => {
    window.mcpFixture.state.recovery = { recovery_required: true, operations: [], guidance: 'Open the original folder to inspect this interrupted operation.' };
    window.mcpFixture.emit('service_changed', {});
  });
  await page.locator('#agent-activity').click();
  await page.getByRole('button', { name: 'Check interrupted work' }).click();
  await expect(page.getByText('Open the original folder to inspect this interrupted operation.', { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Keep completed changes', exact: true })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.locator('#settings-open').click();
  await page.getByRole('tab', { name: 'MCP connection', exact: true }).click();
  await expect(page.getByRole('button', {name:'Connect an agent', exact:true})).toBeEnabled();
  await expect(page.locator('.agent-connections')).not.toContainText('Interrupted work');
});

test('a mask save conflict preserves the typed draft and shows success only after a real retry', async ({ page }) => {
  await page.locator('.mode-tab[data-mode="renamer"]').click();
  await page.locator('#mask').fill('%artist% - %title%');
  await page.locator('.preset-btn[data-preset-target="mask"]').click();
  await page.locator('#preset-new').click();
  await page.locator('#preset-name').fill('Human mask');
  await page.evaluate(() => { window.mcpFixture.state.failNextSettingsSave = true; });
  await page.locator('#preset-save').click();
  await expect(page.locator('#toast')).toContainText('Settings changed elsewhere');
  await expect(page.locator('#preset-name')).toHaveValue('Human mask');
  await expect.poll(() => page.locator('#mask').evaluate(node => node.value)).toBe('%artist% - %title%');
  await expect(page.locator('#preset-list')).toContainText('Agent mask');
  await expect(page.locator('#preset-list')).not.toContainText('Human mask');
  await page.locator('#preset-save').click();
  await expect(page.locator('#preset-list')).toContainText('Human mask');
  await expect(page.locator('#preset-list')).toContainText('Agent mask');
  await expect(page.locator('#preset-save-form')).toBeHidden();
  await expect.poll(() => page.evaluate(async () => (await window.__TAURI__.core.invoke('load_settings', {})).mask_presets.find(item => item.name === 'Human mask'))).toEqual({ name: 'Human mask', mask: '%artist% - %title%' });
});

test('agent fields appear live in Files, Staged and Inspector without changing focus or selection', async ({ page }) => {
  await shared(page);
  await page.locator('#editor-field-title').focus();
  await page.evaluate(() => { window.mcpFixture.titleNode = document.getElementById('editor-field-title'); });
  const selected = await page.evaluate(() => window.tagrex.selectedPaths());
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[0].path, { artist: 'Agent artist', title: 'Agent title' }));
  await expect(page.locator('#staged-tab-count')).toHaveText('1');
  await expect(page.locator('#editor-field-artist')).toHaveValue('Agent artist');
  await expect(page.locator('#editor-field-title')).toHaveValue('Agent title');
  await expect(page.locator('#editor-field-title')).toBeFocused();
  expect(await page.evaluate(() => document.getElementById('editor-field-title') === window.mcpFixture.titleNode)).toBe(true);
  expect(await page.evaluate(() => window.tagrex.selectedPaths())).toEqual(selected);
  await expect(page.locator('#files-tab')).toHaveAttribute('aria-selected', 'true');
  expect(await page.evaluate(() => window.mcpFixture.state.mediaWrites)).toBe(0);
  await page.locator('#staged-tab').click();
  await expect(page.locator('#tracks-body tr[data-path]')).toHaveCount(1);
  await expect(page.locator('#tracks-body')).toContainText('Agent artist');
  await expect(page.locator('#tracks-body')).toContainText('Agent title');
});

test('human title wins in the same stage while later agent album and artwork edits coexist', async ({ page }) => {
  await shared(page);
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[0].path, { artist: 'Agent artist', title: 'Initial agent title' }));
  await expect(page.locator('#editor-field-title')).toHaveValue('Initial agent title');
  await staged(page, 'Human title');
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[0].path, { album: 'Agent album' }, { old: [], new: [] }));
  await expect(page.locator('#editor-field-title')).toHaveValue('Human title');
  await expect(page.locator('#editor-field-artist')).toHaveValue('Agent artist');
  await expect(page.locator('#editor-field-album')).toHaveValue('Agent album');
  await expect.poll(() => page.evaluate(() => {
    const change = window.tagrex.previewPlan?.changes[0];
    return { title: change?.tag_changes.find(tag => tag.field === 'title')?.new, artist: change?.tag_changes.find(tag => tag.field === 'artist')?.new, artwork: Boolean(change?.cover_change) };
  })).toEqual({ title: 'Human title', artist: 'Agent artist', artwork: true });
  await page.locator('#diff-apply').click();
  await expect.poll(() => page.evaluate(() => window.tagrex.tracks[0].tags)).toMatchObject({ title: 'Human title', artist: 'Agent artist', album: 'Agent album' });
  expect(await page.evaluate(() => window.mcpFixture.state.mediaWrites)).toBe(1);
});

test('human-first title and agent artist remain editable and Apply uses current shared values', async ({ page }) => {
  await shared(page);
  await staged(page, 'Human first');
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[0].path, { artist: 'Agent later' }));
  await expect(page.locator('#editor-field-title')).toHaveValue('Human first');
  await expect(page.locator('#editor-field-artist')).toHaveValue('Agent later');
  await page.locator('#staged-tab').click();
  await page.locator('#diff-apply').click();
  await expect.poll(() => page.evaluate(() => window.tagrex.tracks[0].tags)).toMatchObject({ title: 'Human first', artist: 'Agent later' });
  await expect(page.locator('#staged-tab-count')).toHaveText('');
});

test('returning an agent title to its saved value removes only that field', async ({ page }) => {
  await shared(page);
  const saved = await page.evaluate(() => window.tagrex.tracks[0].tags.title);
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[0].path, { artist: 'Retain agent artist', title: 'Agent title' }));
  await expect(page.locator('#editor-field-title')).toHaveValue('Agent title');
  await page.locator('#editor-field-title').fill(saved);
  await expect.poll(() => page.evaluate(() => window.tagrex.previewPlan?.changes[0]?.tag_changes.map(tag => [tag.field, tag.new]))).toEqual([['artist', 'Retain agent artist']]);
  await expect(page.locator('#editor-field-title')).toHaveValue(saved);
  await expect(page.locator('#editor-field-artist')).toHaveValue('Retain agent artist');
  expect(await page.evaluate(() => window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('late shared hydration cannot replace a raw title or detach its input', async ({ page }) => {
  await shared(page);
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[0].path, { artist: 'Agent artist', title: 'Older title' }));
  await expect(page.locator('#editor-field-title')).toHaveValue('Older title');
  await page.evaluate(() => {
    window.mcpFixture.titleNode = document.getElementById('editor-field-title');
    window.mcpFixture.state.holdNextStageRead = true;
    window.mcpFixture.emit('shared_stage_changed', {});
  });
  await expect.poll(() => page.evaluate(() => typeof window.mcpFixture.state.releaseStageRead)).toBe('function');
  await page.locator('#editor-field-title').fill('Typing while hydration waits');
  await expect(page.locator('#editor-field-title')).toHaveValue('Typing while hydration waits');
  await page.evaluate(() => window.mcpFixture.state.releaseStageRead());
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.stage?.changes[0]?.tag_changes.find(tag => tag.field === 'title')?.new)).toBe('Typing while hydration waits');
  await expect(page.locator('#editor-field-title')).toHaveValue('Typing while hydration waits');
  expect(await page.evaluate(() => document.getElementById('editor-field-title') === window.mcpFixture.titleNode)).toBe(true);
  await expect(page.locator('#editor-field-artist')).toHaveValue('Agent artist');
});

test('scoped agent Apply removes its file while unrelated human staging remains visible', async ({ page }) => {
  await shared(page);
  await staged(page, 'Keep human pending');
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[1].path, { album: 'Agent second file' }));
  await expect(page.locator('#staged-tab-count')).toHaveText('2');
  await page.evaluate(() => window.mcpFixture.commitAgent([window.tagrex.tracks[1].path]));
  await expect(page.locator('#staged-tab-count')).toHaveText('1');
  await expect(page.locator('#editor-field-title')).toHaveValue('Keep human pending');
  await expect.poll(() => page.evaluate(() => window.tagrex.tracks[1].tags.album)).toBe('Agent second file');
  expect(await page.evaluate(() => window.tagrex.tracks[0].tags.title)).not.toBe('Keep human pending');
  expect(await page.evaluate(() => window.mcpFixture.state.mediaWrites)).toBe(1);
});

test('Discard clears the one shared staging area without writing files', async ({ page }) => {
  await shared(page);
  await staged(page, 'Discard human');
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[1].path, { title: 'Discard agent' }));
  await expect(page.locator('#staged-tab-count')).toHaveText('2');
  await page.locator('#diff-discard').click();
  await expect(page.locator('#staged-tab-count')).toHaveText('');
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.stage)).toBe(null);
  expect(await page.evaluate(() => window.tagrex.previewPlan)).toBe(null);
  expect(await page.evaluate(() => window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('selecting files keeps staged rename rows mounted and Inspector values live', async ({ page }) => {
  await shared(page);
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[0].path, { title: 'First staged title' }));
  await expect(page.locator('#staged-tab-count')).toHaveText('1');
  await page.evaluate(() => {
    const [first] = window.tagrex.tracks;
    window.mcpFixture.state.stage.changes[0].rename_to = first.path.replace(/\.[^.]+$/, '-clean.mp3');
    window.mcpFixture.state.revision++;
    window.mcpFixture.emit('shared_stage_changed', { revision: window.mcpFixture.state.revision });
  });
  await expect(page.locator('#staged-tab-count')).toHaveText('1');
  await page.evaluate(() => { window.mcpFixture.selectionRows = [...document.querySelectorAll('#tracks-body tr[data-path]')]; });
  await page.locator('#tracks-body tr[data-path]').nth(1).locator('td').nth(1).click();
  await page.locator('#tracks-body tr[data-path]').first().locator('td').nth(1).click();
  await expect(page.locator('#editor-field-title')).toHaveValue('First staged title');
  // Include the deferred automatic-preview/native-publication turn that used
  // to replace every row twice even though no staged value had changed.
  await page.waitForTimeout(140);
  expect(await page.evaluate(() => window.mcpFixture.selectionRows.every(row => row.isConnected))).toBe(true);
  expect(await page.evaluate(() => window.tagrex.previewPlan.changes.length)).toBe(1);
  await expect(page.locator('#staged-tab-count')).toHaveText('1');
});

test('identical shared acknowledgements cause zero table value mutations',async({page})=>{
  await shared(page);
  await page.evaluate(()=>window.mcpFixture.stageAgent(window.tagrex.tracks[0].path,{title:'Agent title'}));
  await expect(page.locator('#tracks-body')).toContainText('Agent title');
  await page.waitForTimeout(150);
  const result=await page.evaluate(async()=>{
    const body=document.getElementById('tracks-body');
    const nodes=[...body.querySelectorAll('td')].map(cell=>[cell,cell.firstChild]);
    let mutations=0; const detail=[];
    const observer=new MutationObserver(records=>{mutations+=records.length;detail.push(...records.map(record=>({tag:record.target.tagName,field:record.target.dataset?.field,name:record.attributeName,old:record.oldValue,value:record.target.getAttribute?.(record.attributeName)})));});
    observer.observe(body,{subtree:true,childList:true,characterData:true,attributes:true,attributeOldValue:true});
    window.mcpFixture.state.revision++;
    window.mcpFixture.emit('shared_stage_changed',{revision:window.mcpFixture.state.revision});
    await new Promise(resolve=>setTimeout(resolve,150));observer.disconnect();
    return {mutations,detail,retained:nodes.every(([cell,text])=>cell.isConnected&&cell.firstChild===text)};
  });
  if (result.mutations) console.log(JSON.stringify(result));
  expect({mutations:result.mutations,retained:result.retained}).toEqual({mutations:0,retained:true});
});

test('advertised live fields use small intents while preserving concurrent agent fields',async({page})=>{
  await page.evaluate(()=>{window.mcpFixture.state.shared=true;window.mcpFixture.state.liveFields=true;window.mcpFixture.emit('service_changed',{});});
  await expect.poll(()=>page.evaluate(()=>window.mcpFixture.state.calls.includes('mcp_shared_stage_delta'))).toBe(true);
  await page.evaluate(()=>window.mcpFixture.stageAgent(window.tagrex.tracks[0].path,{artist:'Agent artist'}));
  await expect(page.locator('#editor-field-artist')).toHaveValue('Agent artist');
  await page.locator('#editor-field-title').fill('Intent title');
  await expect.poll(()=>page.evaluate(()=>window.mcpFixture.state.calls.includes('mcp_publish_shared_intents'))).toBe(true);
  await expect(page.locator('#tracks-body')).toContainText('Intent title');
  await expect(page.locator('#editor-field-artist')).toHaveValue('Agent artist');
  expect(await page.evaluate(()=>window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('native preset composition retains earlier raw fields and the final toggle-off recomputes without new edits',async({page})=>{
  const preset=await nativeTransforms(page);
  await preset.click();
  await page.locator('#editor-field-title').fill('Raw human title');
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toContainText('Raw human title!');
  await page.locator('#editor-field-artist').fill('Another human field');
  await expect(page.locator('#tracks-body td[data-field="artist"]').first()).toContainText('Another human field');
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toHaveText('Raw human title!');
  await expect(page.locator('#staged-transformations')).toHaveText('1 transformation');
  await expect(page.locator('#staged-tags')).toHaveText('1 tag change');
  await preset.click();
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toHaveText('Raw human title');
  await expect(page.locator('#staged-transformations')).toBeHidden();
  await expect(page.locator('#staged-tags')).toHaveText('2 tag changes');
  const requests=await page.evaluate(()=>window.mcpFixture.state.intentRequests);
  expect(requests.some(request=>request.recompute && request.groups.length===0)).toBe(true);
  expect(requests.every(request=>request.session==='fixture')).toBe(true);
  expect(await page.evaluate(()=>window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('queued native edits reconcile deferred rows in Files and hidden fields in Staged', async ({ page }) => {
  await nativeTransforms(page);
  await page.evaluate(() => {
    const [first, second] = window.tagrex.tracks;
    const invoke = window.__TAURI__.core.invoke;
    let hold = true;
    window.__TAURI__.core.invoke = (command, args) => {
      if (command === 'mcp_publish_shared_intents' && args.recompute && hold) {
        hold = false;
        return new Promise((resolve, reject) => {
          window.finishFirstTransform = () => invoke(command, args).then(resolve, reject);
        });
      }
      return invoke(command, args);
    };
    const queue = (path, changes) => {
      const entries = changes.map(([field, value]) => ({path,field,value}));
      const options = {recompute:true,paths:[path],groups:[]};
      document.dispatchEvent(new CustomEvent('tagrex:native-recompute', {detail:{entries, options}}));
    };
    queue(first.path, [['catalognumber','Fixture catalogue number'], ['artist','The X Factor!']]);
    window.runSecondTransform = () => queue(second.path, [['title','Second title']]);
  });
  await expect.poll(() => page.evaluate(() => typeof window.finishFirstTransform)).toBe('function');
  await page.evaluate(() => {
    window.runSecondTransform();
    window.finishFirstTransform();
  });
  await expect.poll(() => page.evaluate(() => window.tagrex.previewPlan?.changes.length)).toBe(2);
  expect(await page.evaluate(() => window.tagrex.previewPlan.changes.flatMap(c => c.tag_changes))).toEqual(expect.arrayContaining([expect.objectContaining({field:'artist', new:'The X Factor!'})]));
  await expect(page.locator('#tracks th[data-sort="catalognumber"]')).toHaveCount(0);
  const rows = page.locator('#tracks-body tr[data-path]');
  await expect(rows.nth(0).locator('td[data-field="artist"]')).toHaveText('The X Factor!');
  await expect(rows.nth(1).locator('td[data-field="title"]')).toHaveText('Second title');
  await page.locator('#staged-tab').click();
  await expect(rows).toHaveCount(2);
  await expect(page.locator('#tracks th[data-sort="catalognumber"]')).toHaveCount(1);
  await expect(rows.nth(0).locator('td[data-field="artist"].dirty')).toContainText('The X Factor!');
  await expect(rows.nth(0).locator('td[data-field="catalognumber"].dirty')).toHaveText('Fixture catalogue number');
  await expect(rows.nth(1).locator('td[data-field="catalognumber"]')).toHaveText('');
  expect(await page.evaluate(() => window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('settled native recompute releases Apply after a selection change', async ({ page }) => {
  const preset = await nativeTransforms(page);
  await staged(page, 'Ready to apply');
  await preset.click();
  await expect.poll(() => page.evaluate(() => window.tagrex.previewPlan?.changes[0]?.tag_changes.find(field => field.field === 'title')?.new)).toBe('Ready to apply!');
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = (command, args) => {
      if (command === 'mcp_publish_shared_intents' && args.recompute) {
        return new Promise((resolve, reject) => {
          window.releaseNativeRecompute = () => Promise.resolve(invoke(command, args)).then(resolve, reject);
        });
      }
      return invoke(command, args);
    };
  });
  await page.locator('#tracks-body tr[data-path]').nth(1).click();
  await expect.poll(() => page.evaluate(() => typeof window.releaseNativeRecompute)).toBe('function');
  await expect(page.locator('#diff-apply')).toBeDisabled();
  await page.evaluate(() => { window.releaseNativeRecompute(); });
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.intentRequests?.some(request => request.recompute && request.paths?.includes(window.tagrex.tracks[1].path)))).toBe(true);
  await expect(page.locator('#diff-apply')).toBeEnabled();
});

test('native preset toggle-off retires derived changes from earlier selected scopes',async({page})=>{
  const preset=await nativeTransforms(page);
  await preset.click();
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toHaveText('Desert Rain!');
  await page.locator('#tracks-body td[data-field="title"]').nth(1).click();
  await expect(page.locator('#tracks-body td[data-field="title"]').nth(1)).toHaveText('Radio!');
  await preset.click();
  await expect(page.locator('#staged-tab-count')).toHaveText('');
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toHaveText('Desert Rain');
  await expect(page.locator('#tracks-body td[data-field="title"]').nth(1)).toHaveText('Radio');
});

test('native preset recomputation preserves artwork edits without compounding title output',async({page})=>{
  const preset=await nativeTransforms(page);await preset.click();
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toHaveText('Desert Rain!');
  await page.locator('#cover-well .cover-edit').click();
  await page.getByRole('menuitem',{name:'Remove',exact:true}).click();
  await expect.poll(()=>page.evaluate(()=>window.mcpFixture.state.stage?.changes[0]?.cover_change?.new)).toEqual([]);
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toHaveText('Desert Rain!');
  await preset.click();
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toHaveText('Desert Rain');
  expect(await page.evaluate(()=>window.mcpFixture.state.stage?.changes[0]?.cover_change?.new)).toEqual([]);
  expect(await page.evaluate(()=>window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('switching a native tag preset to filename rules still retires earlier derived scopes on toggle-off',async({page})=>{
  const preset=await nativeTransforms(page);
  await preset.click();
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toHaveText('Desert Rain!');
  await page.locator('#tracks-body td[data-field="title"]').nth(1).click();
  await expect(page.locator('#tracks-body td[data-field="title"]').nth(1)).toHaveText('Radio!');
  await page.evaluate(async()=>{
    const settings=await window.__TAURI__.core.invoke('load_settings',{});
    document.dispatchEvent(new CustomEvent('tagrex:settings-saved',{detail:{...settings,action_groups:[{name:'Append once',scope:'title',rules:[{kind:'replace',scope:'title',from:'$',to:'!',regex:true,style:''},{kind:'replace',scope:'filename',from:'$',to:'-copy',regex:true,style:''}]}]}}));
  });
  await expect.poll(()=>page.evaluate(()=>window.tagrex.previewPlan?.changes.some(row=>row.rename_to))).toBe(true);
  await preset.click();
  await expect(page.locator('#staged-tab-count')).toHaveText('');
  await expect(page.locator('#tracks-body td[data-field="title"]').first()).toHaveText('Desert Rain');
  await expect(page.locator('#tracks-body td[data-field="title"]').nth(1)).toHaveText('Radio');
  expect(await page.evaluate(()=>window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('native scalar staging also retains a later artwork removal and the human title', async ({page}) => {
  await page.evaluate(() => { window.mcpFixture.state.shared=true; window.mcpFixture.state.liveFields=true; window.mcpFixture.emit('service_changed',{}); });
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.calls.includes('mcp_shared_stage_delta'))).toBe(true);
  await staged(page, 'Keep this human title');
  await page.locator('#cover-well .cover-edit').click();
  await page.getByRole('menuitem', {name:'Remove',exact:true}).click();
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.stage?.changes[0]?.cover_change?.new)).toEqual([]);
  await expect(page.locator('#editor-field-title')).toHaveValue('Keep this human title');
  expect(await page.evaluate(() => window.mcpFixture.state.stage.changes[0].tag_changes.find(tag => tag.field==='title')?.new)).toBe('Keep this human title');
  expect(await page.evaluate(() => window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('native scalar staging also accepts online imports without losing an existing human field', async ({page}) => {
  await page.evaluate(() => { window.mcpFixture.state.shared=true; window.mcpFixture.state.liveFields=true; window.mcpFixture.emit('service_changed',{}); });
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.calls.includes('mcp_shared_stage_delta'))).toBe(true);
  await page.locator('#editor-field-comment').fill('Keep this human comment');
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.stage?.changes[0]?.tag_changes.find(tag => tag.field==='comment')?.new)).toBe('Keep this human comment');
  await openTagSource(page, 'online');
  await page.evaluate(() => { document.getElementById('discogs-token').value='fixture'; });
  await page.locator('#discogs-query').fill('La Bush');
  await page.locator('#discogs-search').click();
  const card=page.locator('.release-card').first();
  await expect(card).toBeVisible();
  if(await card.getAttribute('aria-expanded')!=='true')await card.locator('.release-head').click();
  await expect(card).toHaveClass(/tracklist-loaded/);
  await card.locator('.release-import').click();
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.stage?.changes.some(change => change.tag_changes.some(tag => tag.field==='album')))).toBe(true);
  expect(await page.evaluate(() => window.mcpFixture.state.stage.changes[0].tag_changes.find(tag => tag.field==='comment')?.new)).toBe('Keep this human comment');
  expect(await page.evaluate(() => window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('agent compilation changes mirror into the existing Inspector checkbox', async ({page}) => {
  await shared(page);
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[0].path, {[window.tagrex.tracks[0].compilation_field]:'1'}));
  await expect(page.locator('#editor-compilation-control')).toBeChecked();
  await page.evaluate(() => window.mcpFixture.stageAgent(window.tagrex.tracks[0].path, {[window.tagrex.tracks[0].compilation_field]:'0'}));
  await expect(page.locator('#editor-compilation-control')).not.toBeChecked();
  expect(await page.evaluate(() => window.mcpFixture.state.mediaWrites)).toBe(0);
});

test('first scalar staging leaves unrelated Files rows entirely untouched',async({page})=>{
  await shared(page);
  await page.evaluate(()=>{
    window.unrelatedRowMutations=[];
    const rows=[...document.querySelectorAll('#tracks-body tr[data-path]')];
    window.unrelatedRows=rows.slice(1);
    window.unrelatedObserver=new MutationObserver(records=>{
      for(const record of records){
        const target=record.target.nodeType===1?record.target:record.target.parentElement;
        if(window.unrelatedRows.includes(target?.closest('tr[data-path]')))window.unrelatedRowMutations.push({type:record.type,attribute:record.attributeName});
      }
    });
    window.unrelatedObserver.observe(document.getElementById('tracks-body'),{subtree:true,childList:true,attributes:true,characterData:true});
  });
  await staged(page,'Only this title changes');
  await page.waitForTimeout(150);
  const mutations=await page.evaluate(()=>{window.unrelatedObserver.disconnect();return window.unrelatedRowMutations;});
  expect(mutations).toEqual([]);
});

test('fresh Files and Reset use the TagScanner column defaults while a saved layout stays custom', async ({ page }) => {
  const headers = () => page.locator('#tracks thead th[data-sort]').evaluateAll(nodes => nodes.map(node => node.dataset.sort));
  const defaults = [
    'artwork','file','artist','title','album','track','albumartist','year','genre','composer','disc',
    'custom:TPE4','bpm','key','path','length','size','bitrate','channels','sample_rate','format','tagtypes','modified',
  ];
  expect(await headers()).toEqual(defaults);
  const technical = await page.evaluate(() => {
    const [first] = window.tagrex.tracks;
    Object.assign(first, {size_bytes:1048576, bitrate_kbps:320, channels:2, sample_rate_hz:44100, modified:'2026-11-22'});
    window.tagrex.renderTracks();
    const rows = [...document.querySelectorAll('#tracks-body tr[data-path]')];
    const cell = (row, key) => row.cells[document.querySelector(`#tracks th[data-sort="${key}"]`).cellIndex];
    return ['path','size','bitrate','channels','sample_rate','format','modified'].map(key => {
      const node = cell(rows[0], key);
      return {key, value:node.textContent, editable:node.matches('.editable')};
    }).concat({key:'missing size', value:cell(rows[1], 'size').textContent, editable:false});
  });
  expect(technical.map(cell => cell.value)).toEqual([
    '/music/01 - the x factor - desert rain.mp3','1.00 MiB','320','2','44100','Mp3','2026-11-22','',
  ]);
  expect(technical.every(cell => !cell.editable)).toBe(true);

  await page.evaluate(() => localStorage.setItem('tagrex.columns', JSON.stringify(['file'])));
  await page.reload();
  await expect.poll(headers).toEqual(['artwork','file']);

  await page.evaluate(() => localStorage.setItem('tagrex.columns', JSON.stringify(['file','year','title'])));
  await page.reload();
  await expect.poll(headers).toEqual(['artwork','file','year','title']);
  await page.locator('#tracks th[data-sort="file"]').click({button:'right'});
  await page.locator('#columns-menu').getByRole('button',{name:'Reset',exact:true}).click();
  await expect.poll(headers).toEqual(defaults);
});

test('the header shows live names, model and native save progress after an agent disconnects', async ({ page }) => {
  await page.setViewportSize({ width: 480, height: 720 });
  const trigger = page.locator('#agent-activity');
  const popup = page.getByRole('dialog', { name: 'Agents' });
  await expect(trigger).toHaveAttribute('data-agent-state', 'disconnected');
  await trigger.click();
  await expect(popup.getByRole('button', { name: 'Connect an agent' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(trigger).toBeFocused();

  await page.evaluate(() => {
    const fixture = window.mcpFixture;
    fixture.state.activity.connections = [
      { principal: 'codex', name: 'Codex CLI' },
      { principal: 'opencode', name: 'opencode', model: 'Claude Sonnet' },
    ];
    fixture.emit('agent_activity_changed', {});
  });
  await expect(trigger).toHaveAttribute('data-agent-state', 'connected');
  await trigger.click();
  await expect(popup.getByText('Codex', { exact: true })).toBeVisible();
  await expect(popup.getByText('OpenCode', { exact: true })).toBeVisible();
  await expect(popup.getByText('Claude Sonnet', { exact: true })).toBeVisible();
  await expect(popup).toHaveClass(/controller-popover-content/);
  const bounds = await popup.boundingBox();
  expect(bounds.x).toBeGreaterThanOrEqual(0);
  expect(bounds.x + bounds.width).toBeLessThanOrEqual(480);
  await expect(popup).not.toContainText('Work history');

  await page.evaluate(() => {
    const fixture = window.mcpFixture;
    fixture.state.activity.work = [{ principal: 'opencode', kind: 'staging' }];
    fixture.emit('agent_activity_changed', {});
  });
  await expect(trigger).toHaveAttribute('data-agent-state', 'working');
  await expect(popup).toContainText('Staging changes');
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect.poll(() => trigger.locator('.agent-status-dot').evaluate(node => getComputedStyle(node).animationName)).toBe('none');

  await page.evaluate(() => {
    const fixture = window.mcpFixture;
    fixture.state.activity.work = [];
    fixture.state.activity.staged = { id: 'stage_one', files: 38 };
    fixture.emit('agent_activity_changed', {});
  });
  await expect(popup).toContainText('38 files staged');

  await page.evaluate(() => {
    const fixture = window.mcpFixture;
    fixture.state.activity.connections = [];
    fixture.state.activity.writes = [{ id: 'save_one', principal: 'opencode', status: 'writing', processed: 14, total: 38 }];
    fixture.emit('operation_changed', {});
  });
  await expect(popup).toContainText('No agent connected');
  await expect(popup).toContainText('Saving 14 of 38 files');
  await expect(popup.getByRole('progressbar', { name: 'Save progress' })).toHaveAttribute('value', '14');

  await page.evaluate(() => {
    const fixture = window.mcpFixture;
    fixture.state.activity.writes = [];
    fixture.emit('operation_changed', { operation: 'save_one', status: 'succeeded', completed: true, processed: 38 });
  });
  await expect(trigger).toHaveAttribute('data-agent-state', 'finished');
  await expect(popup).toContainText('38 files saved');
  await expect(trigger).toHaveAttribute('data-agent-state', 'disconnected');
});

test('the centered connect action opens setup and the popup re-enables an existing pairing', async ({ page }) => {
  const trigger = page.locator('#agent-activity');
  const popup = page.getByRole('dialog', { name: 'Agents' });
  await trigger.click();
  const connect = popup.getByRole('button', { name: 'Connect an agent' });
  await expect(connect).toBeVisible();
  const bounds = await popup.boundingBox();
  const action = await connect.boundingBox();
  expect(Math.abs(action.x + action.width / 2 - (bounds.x + bounds.width / 2))).toBeLessThan(2);
  await connect.click();
  await expect(page.getByRole('tab', { name: 'MCP connection', exact: true })).toHaveAttribute('aria-selected', 'true');
  await page.locator('#settings-close').click();
  await page.evaluate(() => {
    const f = window.mcpFixture;
    f.state.enabled = false;
    f.state.clients = [{ id: 'agent', label: 'Codex', revoked: false }];
    f.emit('service_changed', {});
  });
  await trigger.click();
  const reconnect = popup.getByRole('button', { name: 'Reconnect agents' });
  await expect(reconnect).toBeVisible();
  const reconnectBounds = await reconnect.boundingBox();
  const popupBounds = await popup.boundingBox();
  expect(Math.abs(reconnectBounds.x + reconnectBounds.width / 2 - (popupBounds.x + popupBounds.width / 2))).toBeLessThan(2);
  await reconnect.click();
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.enabled)).toBe(true);
  await expect(reconnect).toHaveCount(0);
  await expect(page.getByRole('tab', { name: 'MCP connection', exact: true })).toHaveCount(0);
});

test('agent row controls hover, pause, stop, reconnect, and restore from Settings independently', async ({ page }) => {
  const trigger = page.locator('#agent-activity');
  const popup = page.getByRole('dialog', { name: 'Agents' });
  await page.evaluate(() => {
    const f = window.mcpFixture;
    f.state.activity.connections = [
      { id: 'codex-session', principal: 'shared-pairing', name: 'Codex' },
      { id: 'opencode-session', principal: 'shared-pairing', name: 'OpenCode', model: 'Claude Sonnet' },
    ];
    f.state.activity.writes = [{ id: 'save-one', session: 'codex-session', status: 'writing', processed: 2, total: 7 }];
    f.state.activity.work = [{session:'opencode-session', kind:'searching', folder:'New releases'}];
    f.emit('agent_activity_changed', {});
  });
  await expect(trigger).toHaveAttribute('data-agent-state', 'working');
  await trigger.click();
  await expect(popup.locator('.agent-status-header').getByRole('button', { name: 'Connect another agent' })).toBeVisible();
  const codex = popup.locator('.agent-status-row').filter({ has: page.getByText('Codex', { exact: true }) });
  const opencode = popup.locator('.agent-status-row').filter({ has: page.getByText('OpenCode', { exact: true }) });
  await expect(codex.locator('.agent-row-status')).toContainText('Saving 2 of 7 files');
  await expect(codex.locator('[data-agent-mark="codex"] .agent-mark-mask')).toHaveCSS('mask-image', /data:image\/png|\.png/);
  await expect(opencode.locator('.agent-row-status')).toContainText('Searching… · New releases');
  await expect(opencode.locator('[data-agent-mark="opencode"]')).toBeVisible();
  await expect(opencode.locator('[data-agent-mark="claude"]')).toHaveCount(0);
  await page.evaluate(() => {
    window.mcpFixture.state.activity.work = [];
    window.mcpFixture.emit('agent_activity_changed', {});
  });
  await expect(opencode.locator('.agent-row-status')).toHaveText('Idle');
  const controls = codex.locator('.agent-row-controls');
  await expect(controls).toHaveCSS('opacity', '0');
  await codex.hover();
  await expect(controls).toHaveCSS('opacity', '1');
  await expect(opencode.locator('.agent-row-controls')).toHaveCSS('opacity', '0');
  await codex.getByRole('button', { name: 'Stop job for Codex' }).click();
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.lastStoppedOperation)).toBe('save-one');
  await opencode.hover();
  await opencode.getByRole('button', { name: 'Pause edits for OpenCode' }).click();
  await expect(opencode).toContainText('Edits paused');
  await expect(codex.getByRole('button', { name: 'Pause edits for Codex' })).toHaveCount(1);
  await opencode.getByRole('button', { name: 'Resume edits for OpenCode' }).click();
  await opencode.getByRole('button', { name: 'Disconnect OpenCode' }).click();
  await expect(opencode).toContainText('Disconnected');
  await opencode.getByRole('button', { name: 'Reconnect OpenCode' }).click();
  await expect(opencode).not.toContainText('Disconnected');
  await opencode.getByRole('button', { name: 'Hide OpenCode from Agents' }).click();
  await expect(opencode).toHaveCount(0);
  expect(await page.evaluate(() => window.mcpFixture.state.activity.connections.length)).toBe(2);
  await popup.locator('.agent-status-header').getByRole('button', { name: 'Connect another agent' }).click();
  const settings = page.locator('.agent-connections');
  await expect(settings).toContainText('OpenCode · Claude Sonnet');
  await expect(settings.locator('.mcp-agent-task')).toHaveText('Saving 2 of 7 files');
  await settings.getByRole('button', { name: 'Show in Agents' }).click();
  await page.locator('#settings-close').click();
  await trigger.click();
  await expect(popup).toContainText('OpenCode');
  expect(await page.evaluate(() => window.mcpFixture.state.agentControls)).toEqual([
    { sessionId: 'opencode-session', action: 'pause' },
    { sessionId: 'opencode-session', action: 'resume' },
    { sessionId: 'opencode-session', action: 'disconnect' },
    { sessionId: 'opencode-session', action: 'reconnect' },
  ]);
});


test('closing a folder checks its working agents and revokes that opening only after confirmation', async ({page}) => {
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.openFolders?.length)).toBe(1);
  const first = await page.evaluate(() => window.mcpFixture.state.openFolders[0]);
  await page.locator('#folder-tab-add').click();
  await page.locator('#root-display').click();
  await page.locator('#root').fill('/other');
  await page.locator('#root').press('Enter');
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.openFolders?.map(folder => folder.path))).toEqual(['/music','/other']);
  const second = await page.evaluate(() => window.mcpFixture.state.openFolders[1]);
  await page.evaluate(() => {
    window.mcpFixture.state.closeSummary = {
      files:1, authors:['You','Agent A'], working:['Agent B'], revisions:[{connectionId:null,root:'',revision:3}],
    };
  });
  const close = page.getByRole('button', {name:'Close other'});
  await close.click();
  await expect(page.locator('#confirm-detail')).toContainText('Agent B is working');
  await expect(page.locator('#confirm-detail')).toContainText('You, Agent A');
  await page.getByRole('button',{name:'Keep folder open'}).click();
  expect(await page.evaluate(() => window.mcpFixture.state.closedFolders)).toBeUndefined();
  await close.click();
  await page.getByRole('button',{name:'Discard changes and close'}).click();
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.openFolders)).toEqual([first]);
  expect(await page.evaluate(() => window.mcpFixture.state.closedFolders)).toEqual([second.id]);
});

test('the live roster stays visible during setup and a returning agent reuses its pairing', async ({page}) => {
  await page.evaluate(() => {
    const fixture = window.mcpFixture;
    fixture.state.clients = [
      {id:'legacy-pairing', label:'Old Codex', revoked:false, grant:{actions:['read']}},
      {id:'earlier-pairing', label:'Codex', revoked:false, grant:{actions:['read','open_folders']}},
    ];
    localStorage.setItem('tagrex.agentConnections.seen', JSON.stringify({'legacy-pairing':'Old Codex'}));
    fixture.state.activity.connections = [{principal:'earlier-pairing',id:'codex-session',name:'Codex'}];
    fixture.emit('agent_activity_changed', {});
  });
  await page.locator('#settings-open').click();
  await page.getByRole('tab', {name:'MCP connection'}).click();
  const connected = page.getByRole('region', {name:'Connected agents'});
  await expect(connected.getByText('Codex', {exact:true})).toBeVisible();
  await expect(page.getByText('Old Codex', {exact:true})).toHaveCount(0);
  const add = page.getByRole('button', {name:'Add agent', exact:true});
  await expect(add).toHaveCSS('border-top-width','0px');
  await add.click();
  await expect(page.locator('#mcp-setup')).toHaveAccessibleName('Connect another agent');
  await page.getByLabel('Agent name').fill('Library assistant');
  await page.getByRole('button', {name:'Connect agent', exact:true}).click();
  await expect(connected.getByText('Codex', {exact:true})).toBeVisible();
  const config = page.getByRole('textbox', {name:'MCP server configuration'});
  await expect(config).toBeHidden();
  await page.getByText('View setup', {exact:true}).click();
  await expect(config).toHaveValue(/--mcp-stdio/);
  const original = JSON.parse(await config.inputValue());
  await expect(page.getByText('Waiting for agent to connect', {exact:true})).toBeVisible();

  const setLive = (id) => page.evaluate(sessionId => {
    const fixture = window.mcpFixture;
    fixture.state.activity.connections = [
      {principal:'earlier-pairing', id:'codex-session', name:'Codex'},
      ...(sessionId ? [{principal:'client_fixture_3', id:sessionId, name:'Claude Code', state:'active'}] : []),
    ];
    fixture.emit('agent_activity_changed', {});
  }, id);
  await setLive('assistant-first-session');
  await expect(page.locator('#mcp-setup')).toHaveCount(0);
  await expect(connected.getByRole('listitem')).toHaveCount(2);
  await connected.getByRole('button', {name:'Edit Library assistant'}).click();
  await page.getByLabel('Display name').fill('Library desk');
  await connected.getByRole('button', {name:'Save', exact:true}).click();
  const named = connected.getByRole('listitem').filter({hasText:'Library desk'});
  await expect(named.locator('[data-agent-mark="claude"]')).toBeVisible();

  await setLive(null);
  const previous = page.getByRole('region', {name:'Disconnected agents'});
  await expect(previous.getByText('Library desk', {exact:true})).toBeVisible();
  await previous.getByRole('button', {name:'Edit Library desk'}).click();
  await page.getByLabel('Display name').fill('Archive desk');
  await previous.getByRole('button', {name:'Save', exact:true}).click();
  await expect(previous.getByText('Archive desk', {exact:true})).toBeVisible();
  const returningAgent = previous.getByRole('listitem').filter({hasText:'Archive desk'});
  const copied = [];
  await page.exposeFunction('recordAgentSetupCopy', text => copied.push(JSON.parse(text)));
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: text => window.recordAgentSetupCopy(text) },
    });
  });
  await returningAgent.getByRole('button', {name:'Copy setup'}).click();
  await expect(returningAgent.getByRole('status')).toHaveText('Setup copied for this agent.');
  await expect(page.locator('#mcp-setup')).toHaveCount(0);
  expect(copied).toEqual([original]);
  await setLive('assistant-returning-session');
  await expect(connected.getByRole('listitem')).toHaveCount(2);
  await expect(previous).toHaveCount(0);
  await expect(page.locator('#mcp-setup')).toHaveCount(0);
  expect(await page.evaluate(() => window.mcpFixture.state.clients.length)).toBe(3);
  await page.locator('#settings-close').click();
  await page.locator('#agent-activity').click();
  const liveRow = page.getByRole('dialog', {name:'Agents'}).locator('.agent-status-row').filter({hasText:'Archive desk'});
  await expect(liveRow.locator('[data-agent-mark="claude"]')).toBeVisible();
});

test('Local and background SSH folders stay in the same MCP workspace when switching', async ({page}) => {
  await selectSource(page, 'Fixture SSH');
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.openFolders.map(({path, source}) => [path, source]))).toEqual([
    ['/remote/music','Fixture SSH'], ['/music','Local'],
  ]);
  const original = await page.evaluate(() => window.mcpFixture.state.openFolders);
  await selectSource(page, 'Local');
  await expect.poll(() => page.evaluate(() => window.mcpFixture.state.openFolders)).toEqual(original.toReversed());
});
