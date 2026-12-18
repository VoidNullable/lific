#!/usr/bin/env bun
// Real issue toolbar and state, measured at the problematic small-tablet widths.
import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { chromium } from "playwright";
import { createServer } from "../web/node_modules/vite/dist/node/index.js";

const root = resolve(import.meta.dir, "../web");
const fixtureId = root + "/src/IssueTopbarFixture.svelte";
const fixture = `<script>
  import Topbar from './lib/issues/Topbar.svelte';
  import { IssueListState } from './lib/issues/state.svelte';
  const view = new IssueListState();
  const layout = new URLSearchParams(location.search).get('layout') ?? 'list';
  let searchInputEl = $state(null);
  window.createCount = 0;
  window.navigated = [];
</script>
{#snippet pills()}
  <div class="flex items-center gap-0.5" role="group" aria-label="Visible columns">
    {#each ['backlog','todo','active','done','cancelled'] as s}
      <button class="h-7 px-2 pointer-coarse:h-9 pointer-coarse:min-w-11" data-pill={s}
        onclick={() => window.pill = s}>{s} 12</button>
    {/each}
  </div>
{/snippet}
<main data-topbar>
<Topbar {view} projectIdentifier="TST" {layout} navigate={(path) => window.navigated.push(path)}
  boardLeading={layout === 'board' ? pills : undefined}
  statusCounts={[{status:'todo',count:25},{status:'active',count:35},{status:'done',count:40}]}
  countLabel="100 issues" changedCount={123} labels={[]} modules={[]} priorityCssColor={() => ''}
  bind:searchInputEl onOpenSearch={() => view.searchExpanded = true}
  onMaybeCollapseSearch={() => view.searchExpanded = false}
  onQuickCreate={() => window.createCount++} />
</main>`;
const originalHtml = await Bun.file(root + "/index.html").text();
const html = originalHtml.replace('<script type="module" src="/src/main.ts"></script>', `<script type="module">import {mount} from 'svelte'; import Fixture from '/src/IssueTopbarFixture.svelte'; import '/src/app.css'; mount(Fixture,{target:document.getElementById('app')});</script>`);
const server = await createServer({ root, logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false }, plugins: [{
  name: "issue-topbar-fixture", enforce: "pre",
  resolveId(id) { if (id === "/src/IssueTopbarFixture.svelte") return fixtureId; },
  load(id) { if (id === fixtureId) return fixture; },
  configureServer(vite) { vite.middlewares.use(async (req, res, next) => {
    if (req.url?.split('?')[0] !== '/') return next();
    res.setHeader('Content-Type', 'text/html'); res.end(await vite.transformIndexHtml('/', html));
  }); },
}] });
const deadline = setTimeout(() => { console.error("Topbar test deadline exceeded"); process.exit(1); }, 90_000);
let browser;
try {
  await server.listen();
  const executablePath = process.env.PLAYWRIGHT_EXECUTABLE_PATH;
  browser = await chromium.launch(
    executablePath
      ? { headless: true, executablePath }
      : { headless: true, channel: "chromium" },
  );
  const page = await browser.newPage({ reducedMotion: "reduce" });
  page.setDefaultTimeout(8_000);
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.route('**/api/**', route => {
    const path = new URL(route.request().url()).pathname;
    return route.fulfill({ json: path === '/api/auth/me' ? { id: 1, username: 'fixture' } : path === '/api/projects' ? [{id:1,identifier:'TST',name:'Test'}] : [] });
  });
  const measurements = [];
  for (const width of [360, 640, 700, 767, 1200]) {
    await page.setViewportSize({ width, height: 900 });
    await page.goto(server.resolvedUrls!.local[0]);
    await page.getByRole('button', { name: 'Filter', exact: true }).waitFor();
    await page.evaluate(() => document.fonts.ready);
    // Two tiers by design: identity + primary action on top, the toolbar
    // below. Neither tier may wrap internally.
    const list = await page.getByRole('link', { name: 'List', exact: true }).boundingBox();
    const filter = await page.getByRole('button', { name: 'Filter', exact: true }).boundingBox();
    const create = await page.getByRole('button', { name: 'More create options', exact: true }).boundingBox();
    const more = width < 768
      ? await page.getByRole('button', { name: 'View options', exact: true }).boundingBox()
      : await page.getByRole('button', { name: 'Display', exact: true }).boundingBox();
    const center = (box: { y: number; height: number }) => box.y + box.height / 2;
    const spread = Math.abs(center(list!) - center(create!));
    const toolbarSpread = Math.abs(center(filter!) - center(more!));
    measurements.push({ width, centerSpread: spread, toolbarSpread, documentWidth: await page.evaluate(() => document.documentElement.scrollWidth) });
    assert.ok(spread <= 1, `Top tier wrapped at ${width}px: ${JSON.stringify(measurements)}`);
    assert.ok(toolbarSpread <= 1, `Toolbar tier wrapped at ${width}px: ${JSON.stringify(measurements)}`);
    assert.ok(filter!.y >= list!.y + list!.height, `Toolbar must sit below the top tier at ${width}px`);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
    if (width < 768) {
      await page.getByRole('button', { name: 'View options', exact: true }).click();
      assert.equal(await page.getByRole('button', { name: 'View options', exact: true }).getAttribute('aria-expanded'), 'true');
      await page.locator('#issue-view-options').getByRole('button', { name: 'Display', exact: true }).waitFor();
      await page.waitForFunction(() => document.querySelector('#issue-view-options')?.contains(document.activeElement));
      await page.getByRole('button', { name: 'View options', exact: true }).click();
    }
    await page.getByRole('button', { name: 'More create options', exact: true }).click();
    await page.getByRole('menuitem', { name: /^Quick create/ }).click();
    assert.equal(await page.evaluate(() => (window as any).createCount), 1);
    await page.getByRole('button', { name: 'New issue', exact: true }).click();
    assert.equal(await page.evaluate(() => (window as any).createCount), 2);
    // Below md search is an icon that opens a field over the top tier; from
    // md up the field is always there.
    if (width < 768) await page.getByRole('button', { name: 'Search issues', exact: true }).click();
    else assert.equal(await page.getByRole('button', { name: 'Search issues', exact: true }).count(), 0);
    const search = page.getByPlaceholder('Search issues...');
    await search.fill('example');
    const box = (await search.boundingBox())!;
    assert.ok(box.x >= 0 && box.x + box.width <= width);
    await search.press('Escape');
    if (width < 768) await search.waitFor({ state: 'hidden' });
    else assert.equal(await search.inputValue(), '');
    if (width === 640 && process.env.E2E_SCREENSHOT) await page.screenshot({ path: process.env.E2E_SCREENSHOT });
  }

  // One view switcher and one scope strip in all three views. The graph has
  // no sort, display or saved views, so nothing folds behind View options.
  for (const [layout, title] of [['list', 'Issues'], ['board', 'Board'], ['graph', 'Graph']] as const) {
    for (const width of [360, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.resolvedUrls!.local[0]}?layout=${layout}`);
      const views = page.getByRole('navigation', { name: 'Issue views' });
      await views.waitFor();
      assert.deepEqual(
        await views.getByRole('link').evaluateAll((links) => links.map((a) => [a.textContent?.trim(), a.getAttribute('href'), a.getAttribute('aria-current')])),
        [['List', '#/TST/issues', layout === 'list' ? 'page' : null],
         ['Board', '#/TST/board', layout === 'board' ? 'page' : null],
         ['Graph', '#/TST/graph', layout === 'graph' ? 'page' : null]],
      );
      if (width === 1440) assert.equal(await page.locator('h1').innerText(), title);
      assert.deepEqual(
        (await page.getByRole('tab').allInnerTexts()).map((t) => t.replace(/\s+/g, ' ').trim()),
        ['All 100', 'Recent', 'Open 60', 'Closed 40'],
      );
      assert.equal(await page.getByRole('button', { name: 'View options', exact: true }).isVisible(), layout !== 'graph' && width < 768);
      // Counted in the DOM: below md, Display sits in the closed overflow panel.
      assert.equal(await page.locator('button', { hasText: /^\s*Display\s*$/ }).count() > 0, layout === 'list');
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
      await page.getByRole('tab', { name: /^Closed/ }).click();
      assert.equal(await page.getByRole('tab', { name: /^Closed/ }).getAttribute('aria-selected'), 'true');
      const other = layout === 'graph' ? 'List' : 'Graph';
      await views.getByRole('link', { name: other, exact: true }).click();
      assert.equal(await page.evaluate(() => (window as any).navigated.at(-1)), other === 'List' ? '/TST/issues' : '/TST/graph');
    }
  }
  // Board strip on a touch phone: scope tabs then column pills pan as one
  // strip, fade the edge with more past it, and every pill can be reached.
  const touch = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, reducedMotion: 'reduce' });
  const phone = await touch.newPage();
  phone.on('pageerror', error => errors.push(error.message));
  await phone.route('**/api/**', route => route.fulfill({ json: [] }));
  await phone.goto(`${server.resolvedUrls!.local[0]}?layout=board`);
  const strip = phone.locator('[data-issue-scope-strip]');
  await strip.waitFor();
  await phone.waitForFunction(() => document.querySelector('[data-issue-scope-strip]')?.hasAttribute('data-fade-end'));
  assert.equal(await strip.getAttribute('data-fade-start'), null);
  const last = phone.locator('[data-pill="cancelled"]');
  assert.ok((await last.boundingBox())!.height >= 36, 'touch pills are at least 36px tall');
  await last.scrollIntoViewIfNeeded();
  await phone.waitForFunction(() => document.querySelector('[data-issue-scope-strip]')?.hasAttribute('data-fade-start'));
  await phone.waitForFunction(() => !document.querySelector('[data-issue-scope-strip]')?.hasAttribute('data-fade-end'));
  const lastBox = (await last.boundingBox())!;
  const stripBox = (await strip.boundingBox())!;
  assert.ok(lastBox.x + lastBox.width <= stripBox.x + stripBox.width + 0.5, 'last pill fully inside the strip');
  await last.tap();
  assert.equal(await phone.evaluate(() => (window as any).pill), 'cancelled');
  assert.equal(await phone.evaluate(() => document.documentElement.scrollWidth), 390);
  await touch.close();

  assert.deepEqual(errors, []);
  console.log(JSON.stringify(measurements));
} finally { await browser?.close(); await server.close(); clearTimeout(deadline); }
