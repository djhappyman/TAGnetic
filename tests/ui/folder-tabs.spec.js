import { test, expect } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { resolve, sep } from 'node:path';

const fixture = resolve('.test-dist');

test('recursive folder tabs share the original stage and restore their selections', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.addInitScript(() => localStorage.setItem('tagrex.groupBy', 'folder'));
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
  await page.evaluate(async () => {
    await window.tagrex.invoke('open_drop', { paths: ['Pack'] });
    document.getElementById('root').value = '/dropped/Pack';
    await window.tagrex.openLibrary();
  });

  const rows = page.locator('#tracks-body tr[data-path]');
  const pack = page.getByRole('tab', { name: 'Pack', exact: true });
  const nested = page.getByRole('tab', { name: 'CD1', exact: true });
  const staged = page.locator('#staged-tab');
  const stageTitle = async (path, value) => {
    const cell = page.locator(`#tracks-body tr[data-path="${path}"] [data-field="title"]`);
    await cell.dblclick();
    await cell.fill(value);
    await cell.press('Enter');
  };
  const stagedPaths = () => page.evaluate(() => window.tagrex.previewPlan?.changes.map(change => change.path).sort());
  await expect(rows).toHaveCount(4);
  await expect(pack).toHaveAttribute('aria-selected', 'true');

  const stagedPath = '/dropped/Pack/CD2/01 c.mp3';
  await stageTitle(stagedPath, 'Pending from CD2');
  await expect.poll(stagedPaths).toEqual([stagedPath]);

  const plus = page.getByRole('button', { name: 'Open a folder tab' });
  const blank = page.getByRole('tab', { name: 'New Tab', exact: true });
  await page.evaluate(() => {
    window.realTabTransition = document.startViewTransition;
    window.realTabFocus = document.hasFocus;
    document.hasFocus = () => true;
    document.startViewTransition = update => {
      // Desktop webviews can go a frame without painting. Simulate a request
      // whose update callback unblocks only after the animation is skipped.
      let finish;
      const finished = new Promise(resolve => { finish = resolve; });
      return {
        ready: Promise.resolve(),
        finished,
        skipTransition() {
          window.tabSnapshotSkipped = true;
          setTimeout(() => { update(); finish(); }, 300);
        },
      };
    };
  });
  await plus.click();
  await expect(blank).toHaveAttribute('aria-selected', 'true');
  expect(await page.evaluate(() => window.tabSnapshotSkipped)).toBe(true);
  await page.evaluate(() => {
    document.startViewTransition = window.realTabTransition;
    document.hasFocus = window.realTabFocus;
  });
  await expect(blank).toBeFocused();
  await expect(rows).toHaveCount(0);
  await expect(page.locator('#ribbon-select-all')).toBeDisabled();
  await expect(page.locator('#ribbon-audio-convert')).toBeDisabled();
  await expect(page.locator('#root')).toBeHidden();
  expect(await stagedPaths()).toEqual([stagedPath]);

  // A chooser that returns after navigating away must leave both tabs alone.
  await page.evaluate(() => {
    window.__TAURI__ = { dialog: { open: () => new Promise(resolve => { window.finishFolderPicker = resolve; }) } };
  });
  await page.locator('#ribbon-add-folder').click();
  await pack.click();
  await page.evaluate(() => { window.finishFolderPicker('/dropped/Pack/CD2'); delete window.__TAURI__; });
  await expect(rows).toHaveCount(4);
  await expect(blank).toBeVisible();
  await blank.click();
  await page.locator('#ribbon-add-folder').click();
  await page.locator('#root').fill('/dropped/Pack/CD1');
  await page.locator('#root').press('Enter');
  await expect(nested).toHaveAttribute('aria-selected', 'true');
  await expect(rows).toHaveCount(2);
  await expect(page.locator('#tracks-body .group-label')).toHaveText('Pack/CD1');
  const scopedPaths = await rows.evaluateAll(nodes => nodes.map(node => node.dataset.path));
  expect(scopedPaths.every(path => path.startsWith('/dropped/Pack/CD1/'))).toBe(true);
  await page.locator('#ribbon-select-all').click();
  expect((await page.evaluate(() => window.tagrex.selectedPaths())).sort()).toEqual(scopedPaths.sort());
  await page.locator('#ribbon-clear-selection').click();
  expect(await page.evaluate(() => window.tagrex.selectedPaths())).toEqual([]);

  await rows.last().locator('.file').click();
  const nestedSelection = await page.evaluate(() => window.tagrex.selectedPaths());
  await staged.click();
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toHaveAttribute('data-path', stagedPath);
  await page.locator('#group-btn').click();
  await page.locator('#group-menu [data-group="album"]').click();
  await expect(page.locator('#tracks-body .group-label')).toHaveText('Dropped');
  // Exercise restoration even if a review action changes the shared working
  // selection while Files is inactive.
  await page.evaluate(path => {
    window.tagrex.selection.clear();
    window.tagrex.selection.add(path);
  }, stagedPath);
  await nested.click();
  await expect(page.locator('#tracks-body .group-label')).toHaveText('Pack/CD1');
  await expect.poll(() => page.evaluate(() => window.tagrex.selectedPaths())).toEqual(nestedSelection);
  await pack.click();
  await expect(rows).toHaveCount(4);
  await nested.click();
  await expect.poll(() => page.evaluate(() => window.tagrex.selectedPaths())).toEqual(nestedSelection);
  const nestedPath = scopedPaths[0];
  const bothPaths = [nestedPath, stagedPath].sort();
  await stageTitle(nestedPath, 'Pending from CD1');
  await expect.poll(stagedPaths).toEqual(bothPaths);
  await pack.click();
  await stageTitle(nestedPath, 'Updated from Pack');
  await expect.poll(stagedPaths).toEqual(bothPaths);
  await page.getByRole('button', { name: 'Close CD1' }).click();
  await expect(nested).toHaveCount(0);
  await staged.click();
  await expect(rows).toHaveCount(2);
  expect(await rows.evaluateAll(nodes => nodes.map(node => node.dataset.path).sort())).toEqual(bothPaths);
  await expect(page.locator(`#tracks-body tr[data-path="${nestedPath}"] [data-field="title"]`)).toContainText('Updated from Pack');

  await page.emulateMedia({ reducedMotion: 'reduce' });
  await plus.click();
  await expect(blank).toHaveAttribute('aria-selected', 'true');
  expect(await blank.evaluate(tab => tab.parentElement.getAnimations().length)).toBe(0);
  await page.locator('#ribbon-open-folder').click();
  const longName = 'A really long folder name with every word visible on the tab';
  await page.locator('#root').fill('/dropped/Pack/' + longName);
  await page.locator('#root').press('Enter');
  const longTab = page.getByRole('tab', { name: longName, exact: true });
  await expect(longTab).toHaveAttribute('aria-selected', 'true');
  expect(await longTab.locator('.folder-tab-label').evaluate(label => label.scrollWidth - label.clientWidth)).toBe(0);
  await page.locator('#ribbon-add-folder').click();
  await page.locator('#root').fill('/dropped/Pack/CD2');
  await page.locator('#root').press('Enter');
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toHaveAttribute('data-path', stagedPath);
  await page.locator('#ribbon-add-folder').click();
  await page.locator('#root').fill('/dropped/Pack/CD1');
  await page.locator('#root').press('Enter');
  await expect(rows).toHaveCount(3);
  expect((await rows.evaluateAll(nodes => nodes.map(node => node.dataset.path))).sort())
    .toEqual([...scopedPaths, stagedPath].sort());
  await pack.click();
  await expect(rows).toHaveCount(4);
  expect(await stagedPaths()).toEqual(bothPaths);

  await page.setViewportSize({ width: 375, height: 720 });
  await expect(plus).toBeInViewport();
  await expect(staged).toBeInViewport();
  expect(await page.locator('#folder-tab-strip').evaluate(strip => strip.scrollWidth))
    .toBeGreaterThan(await page.locator('#folder-tab-strip').evaluate(strip => strip.clientWidth));
  await staged.click();
  await expect(staged).toHaveAttribute('aria-selected', 'true');
  await expect(rows).toHaveCount(2);
  expect(errors).toEqual([]);
});
