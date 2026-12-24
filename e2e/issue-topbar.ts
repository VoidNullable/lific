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
  for (const width of [320, 360, 640, 700, 767, 768, 820, 1200]) {
    await page.setViewportSize({ width, height: 900 });
    await page.goto(server.resolvedUrls!.local[0]);
    await page.getByRole('button', { name: 'Filter', exact: true }).waitFor();
    await page.evaluate(() => document.fonts.ready);
    // The list keeps one toolbar. Each action must actually fit inside it,
    // including at the last phone width and the first tablet width.
    const scope = page.getByRole('button', { name: /All issues/i });
    assert.equal((await scope.innerText()).trim(), width < 368 ? 'All' : 'All issues');
    const filter = page.getByRole('button', { name: 'Filter', exact: true });
    const more = page.getByRole('button', { name: 'View options', exact: true });
    const create = page.getByRole('button', { name: 'New issue', exact: true });
    const controls = [scope, filter, more, create];
    if (width >= 1200) controls.push(page.getByRole('link', { name: 'List', exact: true }));
    const centers = await Promise.all(controls.map(async (control) => {
      const box = await control.boundingBox();
      assert.ok(box && box.width > 0 && box.x >= 0 && box.x + box.width <= width,
        `${control} clipped at ${width}px: ${JSON.stringify(box)}`);
      return box.y + box.height / 2;
    }));
    const spread = Math.max(...centers) - Math.min(...centers);
    measurements.push({ width, centerSpread: spread });
    assert.ok(spread <= 1, `List toolbar wrapped at ${width}px: ${JSON.stringify(measurements)}`);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
    assert.equal(await page.getByLabel('More create options').count(), 0);
    await more.click();
    assert.equal(await more.getAttribute('aria-expanded'), 'true');
    const panel = page.getByRole('region', { name: 'View options' });
    const bounds = await panel.boundingBox();
    assert.ok(bounds && bounds.x >= 0 && bounds.x + bounds.width <= width, `View menu clipped at ${width}px`);
    await panel.getByRole('button', { name: 'Comfortable', exact: true }).waitFor();
    await panel.getByRole('button', { name: 'Status', exact: true, pressed: true }).waitFor();
    await page.waitForFunction(() => document.querySelector('#issue-view-options')?.contains(document.activeElement));
    await page.getByText('Open full editor', { exact: true }).click();
    assert.equal(await page.evaluate(() => (window as any).navigated.at(-1)), '/TST/issues/new');
    await create.click();
    assert.equal(await page.evaluate(() => (window as any).createCount), 1);
    // On the phone, issue search is part of Filter. The shell has its own
    // workspace search button.
    const search = page.getByRole(width < 768 ? 'searchbox' : 'textbox', { name: 'Search issues' });
    if (width < 768) {
      assert.equal(await search.isVisible(), false);
      await filter.click();
    }
    await search.fill('example');
    const box = (await search.boundingBox())!;
    assert.ok(box.x >= 0 && box.x + box.width <= width);
    if (width < 768) {
      await search.press('Enter');
      await search.waitFor({ state: 'hidden' });
      const chips = page.locator('[data-filter-chips]');
      await chips.getByText(/example/).waitFor();
      await chips.getByRole('button', { name: 'Remove matches filter' }).click();
      await chips.waitFor({ state: 'hidden' });
    } else {
      await search.press('Escape');
      assert.equal(await search.inputValue(), '');
    }
    if (width === 640 && process.env.E2E_SCREENSHOT) await page.screenshot({ path: process.env.E2E_SCREENSHOT });
  }

  // All layouts share the scope picker. Phones switch views in the dock.
  for (const [layout, title] of [['list', 'Issues'], ['board', 'Board'], ['graph', 'Graph']] as const) {
    for (const width of [360, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.resolvedUrls!.local[0]}?layout=${layout}`);
      const views = page.getByRole('navigation', { name: 'Issue views' });
      await page.getByRole('button', { name: 'All issues', exact: true }).click();
      assert.equal(await page.locator('h1').innerText(), title);
      const options = page.getByRole('menu', { name: 'Show issues' }).getByRole('menuitemradio');
      assert.deepEqual(
        (await options.allInnerTexts()).map((t) => t.replace(/\s+/g, ' ').trim()),
        ['All issues 100', 'Recent issues', 'Open issues 60', 'Closed issues 40'],
      );
      await page.keyboard.press('End');
      await page.keyboard.press('Enter');
      const closed = page.getByRole('button', { name: 'Closed issues', exact: true });
      await closed.waitFor();
      await closed.click();
      await page.getByRole('menuitemradio', { name: /^Closed/, checked: true }).waitFor();
      await page.keyboard.press('Escape');
      assert.equal(await closed.getAttribute('aria-expanded'), 'false');
      const view = page.getByRole('button', { name: 'View options', exact: true });
      assert.equal(await view.isVisible(), layout !== 'graph');
      if (layout === 'board') {
        await view.click();
        await page.getByText('Swimlanes', { exact: true }).waitFor();
        // The phone's strip jumps, so View hides columns there. Wider
        // boards keep the pills and don't repeat them.
        const columns = page.getByRole('group', { name: 'Show columns' });
        assert.equal(await columns.isVisible(), width < 768);
        if (width < 768) {
          await columns.getByRole('checkbox', { name: 'Active', checked: true }).click();
          await columns.getByRole('checkbox', { name: 'Active', checked: false }).click();
          await columns.getByRole('checkbox', { name: 'Active', checked: true }).waitFor();
        }
        await page.keyboard.press('Escape');
      }
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
      if (width < 768) {
        assert.equal(await views.isVisible(), false);
        continue;
      }
      await views.waitFor();
      assert.deepEqual(
        await views.getByRole('link').evaluateAll((links) => links.map((a) => [a.textContent?.trim(), a.getAttribute('href'), a.getAttribute('aria-current')])),
        [['List', '#/TST/issues', layout === 'list' ? 'page' : null],
         ['Board', '#/TST/board', layout === 'board' ? 'page' : null],
         ['Graph', '#/TST/graph', layout === 'graph' ? 'page' : null]],
      );
      const other = layout === 'graph' ? 'List' : 'Graph';
      await views.getByRole('link', { name: other, exact: true }).click();
      assert.equal(await page.evaluate(() => (window as any).navigated.at(-1)), other === 'List' ? '/TST/issues' : '/TST/graph');
    }
  }
  // A strip wider than the phone pans, with a fade at either end.
  const touch = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, reducedMotion: 'reduce' });
  const phone = await touch.newPage();
  phone.setDefaultTimeout(8_000);
  phone.on('pageerror', error => errors.push(error.message));
  await phone.route('**/api/**', route => route.fulfill({ json: [] }));
  await phone.goto(`${server.resolvedUrls!.local[0]}?layout=board`);
  const strip = phone.locator('[data-board-columns]');
  await strip.waitFor();
  const stripWidths = await strip.evaluate((el) => [el.clientWidth, el.scrollWidth]);
  assert.ok(stripWidths[1] > stripWidths[0], `pills must overflow the test strip: ${stripWidths}`);
  await phone.locator('[data-board-columns][data-fade-end]').waitFor();
  assert.equal(await strip.getAttribute('data-fade-start'), null);
  const last = phone.locator('[data-pill="cancelled"]');
  assert.ok((await last.boundingBox())!.height >= 36, 'touch pills are at least 36px tall');
  // Pan to the edge, including the trailing padding. Making the last
  // button visible alone can leave a few pixels of scroll range.
  await strip.evaluate((el) => el.scrollTo({ left: el.scrollWidth, behavior: 'instant' }));
  await phone.locator('[data-board-columns][data-fade-start]:not([data-fade-end])').waitFor();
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
