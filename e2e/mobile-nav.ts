#!/usr/bin/env bun
// Real MobileNav and ContextMenu in Chromium, with a hash-router fixture.
// Vite runs in-process and closes in finally. No database or background jobs.
// Run inside `devenv --profile e2e shell`: bun run mobile-nav.
import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { chromium } from "playwright";
import { createServer } from "../web/node_modules/vite/dist/node/index.js";

const root = resolve(import.meta.dir, "../web");
const fixtureId = root + "/src/MobileNavFixture.svelte";
const fixture = `<script>
  import MobileNav from './lib/MobileNav.svelte';
  import ContextMenu from './lib/ContextMenu.svelte';
  import { openContextMenu } from './lib/contextMenuState.svelte';
  import { mobileNavState } from './lib/mobileNavState.svelte';
  import { buildTree } from './lib/sidebarTree';
  let nav = $state();
  let open = $state(false);
  let route = $state(location.hash.slice(1) || '/');
  let editingGroupId = $state(null);
  let draftGroupName = $state('');
  let groupEditError = $state('');
  let orderError = $state('');
  let ready = $state(!sessionStorage.getItem('hold-mobile-mount'));
  let fail = true;
  let projects = $state([{ id: 1, identifier: 'ONE', name: 'One', emoji: '' }, { id: 2, identifier: 'TWO', name: 'Two', emoji: '' }].filter(p => p.id !== 1 || !sessionStorage.getItem('missing-one')));
  const folder = (id, name, items) => ({ id, name, parent_id: null, depth: 1, items, project_ids: items.map(i => i.id) });
  let layout = $state({ root: [{ kind: 'folder', id: 1 }, { kind: 'folder', id: 2 }], max_depth: 4,
    groups: [folder(1, 'Work', [{ kind: 'project', id: 1 }, { kind: 'project', id: 2 }]), folder(2, 'Other', [])] });
  let tree = $derived(buildTree(projects, layout));
  let shortcuts = $derived(projects);
  let activeProject = $derived(projects.find(p => route.startsWith('/' + p.identifier + '/')) ?? null);
  const projectHref = (p) => p.identifier === 'ONE' ? '/ONE/issues/ONE-7' : '/' + p.identifier + '/overview';
  const navigate = (path) => { window.navCalls.push(path); location.hash = path; route = path; };
  window.navCalls = [];
  window.moves = [];
  window.externalRoute = navigate;
  window.cancelQueued = () => { nav.navigateTo('/cancelled'); route = '/changed-elsewhere'; };
  window.sharedOpen = () => mobileNavState.open;
  window.finishLoading = () => { sessionStorage.removeItem('hold-mobile-mount'); ready = true; };
  window.removeOne = () => { projects = projects.filter(p => p.id !== 1); sessionStorage.setItem('missing-one', '1'); };
  window.failMove = () => { orderError = "Project order wasn't saved: Connection lost."; };
  function menu(e, items) {
    e.preventDefault(); e.stopPropagation();
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu(r.left, r.bottom, items);
  }
  async function save() {
    await Promise.resolve();
    if (fail) { fail = false; groupEditError = 'Name already exists.'; return false; }
    layout = { ...layout, groups: layout.groups.map(g => g.id === editingGroupId ? {...g, name: draftGroupName} : g) };
    editingGroupId = null; groupEditError = ''; return true;
  }
</script>
<svelte:window onhashchange={() => route = location.hash.slice(1) || '/'} />
<main id="background"><button id="trigger" data-open-navigation aria-label="Open navigation" onclick={() => nav.openAt(null)}>Open navigation</button><button id="direct" onclick={() => nav.openAt(projects[0])}>Open One directly</button><a href="#/outside">Outside</a><p>{route}</p></main>
{#if ready}
<MobileNav bind:this={nav} bind:open {route} {navigate} user={{username:'test',display_name:'Test'}}
 {projects} {tree} {shortcuts} {projectHref} {activeProject}
 collapsedGroups={new Set()} onToggleGroup={() => {}} onOpenPalette={() => window.paletteOpened = true}
 onOpenCreateMenu={(e) => menu(e, [{label:'New project', action:() => nav.navigateTo('/projects/new')}])}
 onProjectMenu={(e, p) => menu(e, [{label:'Inspect', action:() => {}},
   {label:'Move up', disabled: p.id === 1, action:() => window.moves.push(['project',p.id,'up'])},
   {label:'Move down', action:() => window.moves.push(['project',p.id,'down'])}])}
 onGroupMenu={(e,g) => menu(e, [{label:'Rename', action:() => {editingGroupId=g.id; draftGroupName=g.name; groupEditError='';}},
   {label:'Move down', action:() => window.moves.push(['group',g.id,'down'])}])}
 bind:editingGroupId bind:draftGroupName {groupEditError} {orderError} onCommitGroupName={save}
 onCancelGroupEdit={() => {editingGroupId=null; groupEditError='';}}
 themePref="system" themeResolved="light" onCycleTheme={(e) => menu(e, [{label:'System',action:() => {}}])} />
{/if}
<ContextMenu />`;

const server = await createServer({
  root,
  // No HMR: an edit elsewhere in web/src would reload the page mid-test.
  server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "mobile-nav-fixture", enforce: "pre",
    resolveId(id) { if (id === "/src/MobileNavFixture.svelte") return fixtureId; },
    load(id) { if (id === fixtureId) return fixture; },
    configureServer(server) {
      server.middlewares.use(async (req, res, next) => {
        if (req.url?.split("?")[0] !== "/") return next();
        res.setHeader("Content-Type", "text/html");
        res.end(await server.transformIndexHtml("/", `<div id="app"></div><script type="module">import {mount} from 'svelte'; import Fixture from '/src/MobileNavFixture.svelte'; import '/src/app.css'; mount(Fixture,{target:document.getElementById('app')});</script>`));
      });
    },
  }],
});
const deadline = setTimeout(() => { console.error("Mobile navigation test deadline exceeded"); process.exit(1); }, 90_000);
let browser;
try {
  await server.listen();
  const executablePath = process.env.PLAYWRIGHT_EXECUTABLE_PATH;
  browser = await chromium.launch(
    executablePath
      ? { headless: true, executablePath }
      : { headless: true, channel: "chromium" },
  );
  const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
  page.setDefaultTimeout(8_000);
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(server.resolvedUrls!.local[0] + "#/");
  const panel = page.locator("[data-mobile-nav]");
  const rootPane = page.locator("[data-mobile-root]");
  const projectPane = page.locator("[data-mobile-project]");
  const depth = (n: number) => page.waitForFunction(n => history.state?.lificMobileNav?.depth === n, n);
  const active = () => page.evaluate(() => document.activeElement?.getAttribute("aria-label") || document.activeElement?.id || document.activeElement?.textContent?.trim());
  const closed = () => page.waitForFunction(() => document.querySelector("[data-mobile-nav]")?.hasAttribute("inert"));
  const openRoot = async () => { await page.locator("#trigger").click(); await depth(1); };

  await openRoot();
  assert.equal(await page.evaluate(() => (document.querySelector("#background") as HTMLElement).inert), true);
  assert.equal(await active(), "Close navigation");
  await page.locator("#trigger").evaluate((el: HTMLElement) => el.focus());
  assert.equal(await active(), "Close navigation");
  if (process.env.E2E_SCREENSHOT) {
    await page.waitForFunction(() => new DOMMatrix(getComputedStyle(document.querySelector('[data-mobile-nav]')!).transform).m41 === 0);
    await page.screenshot({ path: process.env.E2E_SCREENSHOT });
  }
  await page.keyboard.press("Shift+Tab");
  assert.equal(await active(), "Lific on GitHub");
  await page.keyboard.press("Shift+Tab");
  assert.equal(await active(), "Lific home");
  await page.keyboard.press("Shift+Tab");
  assert.equal(await active(), "Two (TWO)");
  await page.keyboard.press("Shift+Tab");
  assert.equal(await active(), "One (ONE)");
  await page.keyboard.press("Shift+Tab");
  assert.equal(await active(), "Back");
  await page.keyboard.press("Shift+Tab");
  assert.match((await active())!, /Choose theme/);
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  assert.equal(await active(), "Lific home");
  await page.keyboard.press("Tab");
  assert.equal(await active(), "Lific on GitHub");
  await page.keyboard.press("Tab");
  assert.equal(await active(), "Close navigation");
  await rootPane.getByRole("button", { name: "Open One navigation", exact: true }).click();
  await depth(2);
  assert.equal(await rootPane.getAttribute("inert"), "");
  assert.equal(await active(), "Projects");
  await rootPane.getByRole("link", { name: "Home", exact: true, includeHidden: true }).evaluate((el: HTMLElement) => el.focus());
  assert.equal(await active(), "Projects");
  await page.goBack(); await depth(1);
  assert.equal(await active(), "Open One navigation");
  await page.goBack(); await depth(0); await closed();
  assert.equal(await active(), "Open navigation");
  await rootPane.locator('a.sidebar-destination[href="#/"]').evaluate((el: HTMLElement) => el.focus());
  assert.equal(await active(), "Open navigation");
  await page.goForward(); await depth(1);
  await page.goForward(); await depth(2);
  assert.equal(await projectPane.getAttribute("inert"), null);
  const popupReady = page.context().waitForEvent("page");
  const modifier = process.platform === "darwin" ? "Meta" : "Control";
  await projectPane.getByRole("link", { name: "List", exact: true }).click({ modifiers: [modifier] });
  const popup = await popupReady;
  await popup.waitForLoadState();
  assert.equal(new URL(popup.url()).hash, "#/ONE/issues");
  await popup.close();
  await depth(2);
  assert.equal(await panel.getAttribute("inert"), null);
  await projectPane.getByRole("link", { name: "List", exact: true }).click();
  await page.waitForFunction(() => location.hash === "#/ONE/issues");
  await closed();
  await page.goBack(); await depth(0);
  assert.equal(new URL(page.url()).hash, "#/");
  assert.equal(await panel.getAttribute("inert"), "");
  await openRoot();
  await rootPane.getByRole("link", { name: "Home", exact: true }).click();
  await depth(0); await closed();
  assert.deepEqual(await page.evaluate(() => (window as any).navCalls), ["/ONE/issues"]);

  // The pane stays put while the panel slides out.
  const paneX = () => page.evaluate(() => new DOMMatrix(getComputedStyle(document.querySelector("[data-mobile-project]")!).transform).m41);
  const settled = () => page.waitForFunction(() => document.querySelector("[data-mobile-nav]")!.getAnimations({ subtree: true }).length === 0);
  await page.locator("#direct").click(); await depth(2);
  await settled();
  await projectPane.getByRole("button", { name: "Close navigation", exact: true }).click();
  await depth(0); await closed();
  assert.equal(await paneX(), 0);
  await settled();
  assert.equal(await paneX(), 0);

  await page.locator("#direct").click(); await depth(2);
  await page.keyboard.press("Escape"); await depth(1);
  await page.keyboard.press("Escape"); await depth(0); await closed();
  assert.equal(await active(), "direct");
  await openRoot();
  await rootPane.getByRole("button", { name: "Actions for One", exact: true }).click();
  await page.getByRole("menu").waitFor();
  await page.waitForFunction(() => !!document.activeElement?.closest('[role="menu"]'));
  assert.equal(await page.getByRole("menuitem", { name: "Move up", exact: true }).isDisabled(), true);
  await page.keyboard.press("Escape");
  await page.getByRole("menu").waitFor({ state: "hidden" });
  await depth(1);
  await rootPane.getByRole("button", { name: "Actions for One", exact: true }).click();
  await page.getByRole("menuitem", { name: "Move down", exact: true }).click();
  assert.deepEqual(await page.evaluate(() => (window as any).moves), [["project", 1, "down"]]);

  await rootPane.getByRole("button", { name: "Actions for folder Work", exact: true }).click();
  await page.getByRole("menuitem", { name: "Rename", exact: true }).click();
  const input = rootPane.getByRole("textbox", { name: "Folder name", exact: true });
  await input.fill("Personal");
  await input.press("Tab");
  assert.equal(await input.inputValue(), "Personal");
  await rootPane.getByRole("button", { name: "Save", exact: true }).click();
  await rootPane.getByRole("alert").waitFor();
  assert.equal(await input.inputValue(), "Personal");
  assert.match(await rootPane.getByRole("alert").innerText(), /Name already exists/);
  await input.press("Escape");
  await input.waitFor({ state: "hidden" });
  await depth(1);
  assert.equal(await active(), "Actions for folder Work");
  await rootPane.getByRole("button", { name: "Actions for folder Work", exact: true }).click();
  await page.getByRole("menuitem", { name: "Rename", exact: true }).click();
  await input.fill("Personal"); await input.press("Enter");
  await input.waitFor({ state: "hidden" });
  await rootPane.getByRole("button", { name: "Actions for folder Personal", exact: true }).waitFor();
  assert.equal(await active(), "Actions for folder Personal");
  await rootPane.getByRole("button", { name: "Actions for folder Personal", exact: true }).click();
  await page.getByRole("menuitem", { name: "Move down", exact: true }).click();
  assert.deepEqual(await page.evaluate(() => (window as any).moves), [["project", 1, "down"], ["group", 1, "down"]]);

  await page.evaluate(() => (window as any).externalRoute('/outside'));
  await closed();
  await page.goBack(); await depth(1);
  assert.equal(await panel.getAttribute("inert"), null);
  await page.goForward(); await closed();
  await openRoot();
  await page.evaluate(() => (window as any).cancelQueued());
  await depth(0); await closed();
  assert.equal(await page.evaluate(() => (window as any).navCalls.includes('/cancelled')), false);
  await openRoot();
  await rootPane.getByRole("button", { name: "New project or folder", exact: true }).click();
  await page.getByRole("menuitem", { name: "New project", exact: true }).click();
  await page.waitForFunction(() => location.hash === '#/projects/new');
  await closed();
  await page.goBack(); await depth(0);

  // Projects root: the pinned thumb row marks the current project, sits in
  // the dock's place, and switches to a project's last record in one tap.
  await page.evaluate(() => (window as any).externalRoute('/TWO/board'));
  await openRoot();
  const pins = rootPane.getByRole('navigation', { name: 'Pinned projects', exact: true });
  const pinTwo = pins.getByRole('link', { name: 'Two (TWO)', exact: true });
  const pinOne = pins.getByRole('link', { name: 'One (ONE)', exact: true });
  assert.equal(await pinTwo.getAttribute('aria-current'), 'true');
  assert.equal(await pinOne.getAttribute('aria-current'), null);
  assert.equal(await rootPane.locator('[data-current-project] [data-mobile-project-trigger]').getAttribute('data-mobile-project-trigger'), 'TWO');
  const pinBox = (await pins.boundingBox())!;
  assert.ok(pinBox.height >= 66 && Math.abs(pinBox.y + pinBox.height - 844) < 1, JSON.stringify(pinBox));
  await pinOne.click();
  await page.waitForFunction(() => location.hash === '#/ONE/issues/ONE-7');
  await closed();
  await openRoot();
  assert.equal(await pinOne.getAttribute('aria-current'), 'true');
  await pins.getByRole('button', { name: 'Back', exact: true }).click();
  await depth(0); await closed();
  assert.equal(await active(), 'Open navigation');
  assert.equal(new URL(page.url()).hash, '#/ONE/issues/ONE-7');

  // Find a project: matches drop folders and workspace rows, Escape clears
  // before it closes, an empty result teaches the way out, Enter goes.
  await openRoot();
  const find = rootPane.getByRole('searchbox', { name: 'Find a project', exact: true });
  const triggers = rootPane.locator('[data-mobile-project-trigger]');
  await find.fill('two');
  assert.deepEqual(await triggers.evaluateAll(els => els.map(el => (el as HTMLElement).dataset.mobileProjectTrigger)), ['TWO']);
  assert.equal(await rootPane.getByRole('button', { name: 'Actions for folder Work', exact: true }).count(), 0);
  assert.equal(await rootPane.getByRole('link', { name: 'Home', exact: true }).count(), 0);
  await find.press('Escape');
  assert.equal(await find.inputValue(), '');
  await depth(1);
  assert.equal(await panel.getAttribute('inert'), null);
  assert.equal(await triggers.count(), 2);
  await find.fill('zzz');
  await rootPane.getByText('No project matches “zzz”.').waitFor();
  await rootPane.getByRole('button', { name: 'Clear search', exact: true }).click();
  assert.equal(await active(), 'Find a project');
  assert.equal(await triggers.count(), 2);
  await find.fill('tw');
  await find.press('Enter');
  await page.waitForFunction(() => location.hash === '#/TWO/overview');
  await closed();
  await openRoot();
  assert.equal(await find.inputValue(), '');

  // A project's name goes to the project; its chevron opens its views.
  await rootPane.getByRole('link', { name: 'One ONE', exact: true }).click();
  await page.waitForFunction(() => location.hash === '#/ONE/issues/ONE-7');
  await closed();

  // The switcher offers the same groups as the main dock. Features and
  // Milestones have not yet been used in this fixture.
  await page.locator('#direct').click(); await depth(2);
  for (const name of ['Issues', 'Planning', 'Library']) {
    await projectPane.getByRole('heading', { name, exact: true }).waitFor();
  }
  assert.equal(await projectPane.getByRole('link', { name: 'Overview', exact: true }).getAttribute('href'), '#/ONE/overview');
  assert.deepEqual(await projectPane.getByRole('region', { name: 'Issues', exact: true }).getByRole('link').allInnerTexts(), ['List', 'Board', 'Graph']);
  assert.deepEqual(await projectPane.getByRole('region', { name: 'Planning', exact: true }).getByRole('link').allInnerTexts(), ['Plans', 'Modules']);
  assert.deepEqual(await projectPane.getByRole('region', { name: 'Library', exact: true }).getByRole('link').allInnerTexts(), ['Pages', 'Files', 'Activity']);
  assert.equal(await projectPane.locator('a[href]').count(), 9);
  await projectPane.getByRole('button', { name: 'Projects', exact: true }).click(); await depth(1);
  assert.equal(await active(), 'Open One navigation');
  await pins.getByRole('button', { name: 'Back', exact: true }).click();
  await depth(0); await closed();
  assert.equal(await active(), 'direct');
  await openRoot();
  await page.setViewportSize({ width: 1024, height: 768 });
  await depth(0); await closed();
  assert.equal(await page.evaluate(() => (window as any).sharedOpen()), false);

  // Reload adopts the entry rather than pushing a fresh root over it.
  await page.setViewportSize({ width: 390, height: 844 });
  await openRoot();
  const rootHistory = await page.evaluate(() => ({state: history.state, length: history.length}));
  await page.reload();
  await rootPane.getByRole('button', {name: 'Open One navigation', exact: true}).waitFor();
  assert.equal(await panel.getAttribute('inert'), null);
  assert.equal(await active(), 'Close navigation');
  assert.deepEqual(await page.evaluate(() => ({state: history.state, length: history.length})), rootHistory);
  await page.goBack(); await depth(0); await closed();
  assert.equal(await active(), 'Open navigation');
  await page.goForward(); await depth(1);
  await rootPane.getByRole('button', {name: 'Open One navigation', exact: true}).click();
  const projectHistory = await page.evaluate(() => ({state: history.state, length: history.length}));

  // Match Layout's asynchronous user/project bootstrap: restore on mount,
  // not before the project catalog has arrived.
  await page.evaluate(() => sessionStorage.setItem('hold-mobile-mount', '1'));
  await page.reload();
  await page.waitForFunction(() => typeof (window as any).finishLoading === 'function');
  assert.equal(await panel.count(), 0);
  await page.evaluate(() => (window as any).finishLoading());
  await projectPane.getByRole('heading', {name: 'One', exact: true}).waitFor();
  assert.equal(await projectPane.getAttribute('inert'), null);
  assert.equal(await active(), 'Projects');
  assert.deepEqual(await page.evaluate(() => ({state: history.state, length: history.length})), projectHistory);

  const ownedHash = new URL(page.url()).hash;
  await page.evaluate(() => (window as any).externalRoute('/another-route'));
  await closed();
  await page.goBack(); await depth(2);
  assert.equal(new URL(page.url()).hash, ownedHash);
  assert.equal(await projectPane.getAttribute('inert'), null);
  await page.goForward(); await closed();
  assert.equal(new URL(page.url()).hash, '#/another-route');
  await page.goBack(); await depth(2);
  await page.evaluate(() => { history.back(); history.back(); });
  await depth(0); await closed();
  await page.evaluate(() => { history.forward(); history.forward(); });
  await depth(2);
  await page.waitForFunction(() => !!document.activeElement?.closest('[data-mobile-project]:not([inert])'));
  assert.equal(await projectPane.getAttribute('inert'), null);
  assert.deepEqual(await page.evaluate(() => (window as any).navCalls), ['/another-route']);
  await page.evaluate(() => new Promise<void>((resolve) => {
    let events = 0;
    const onPop = () => {
      if (++events === 1) history.back();
      else { window.removeEventListener('popstate', onPop); resolve(); }
    };
    window.addEventListener('popstate', onPop);
    history.forward();
  }));
  await depth(2);
  assert.equal(new URL(page.url()).hash, ownedHash);
  assert.equal(await projectPane.getAttribute('inert'), null);

  // A removed project never leaves stale destinations behind. The owned
  // entry remains an honest, navigable unavailable-project pane on Forward.
  await page.evaluate(() => (window as any).removeOne());
  await projectPane.getByRole('heading', {name: 'Project unavailable', exact: true}).waitFor();
  assert.equal(await projectPane.locator('a[href]').count(), 0);
  await page.reload();
  await projectPane.getByRole('heading', {name: 'Project unavailable', exact: true}).waitFor();
  await page.goBack(); await depth(1);
  await page.goForward(); await depth(2);
  await projectPane.getByRole('button', {name: 'Projects', exact: true}).click(); await depth(1);
  const theme = rootPane.getByRole('button', {name: 'Choose theme, current: system', exact: true});
  assert.equal(await theme.getAttribute('aria-haspopup'), 'menu');
  assert.equal(await theme.getAttribute('title'), 'Choose theme, current: system');
  await theme.click();
  await page.getByRole('menuitem', {name: 'System', exact: true}).waitFor();
  await page.keyboard.press('Escape'); await depth(1);
  await page.evaluate(() => (window as any).failMove());
  assert.equal(await rootPane.getByRole('alert').innerText(), "Project order wasn't saved: Connection lost.");

  // Reject malformed and foreign namespaced data without trusting its depth.
  for (const invalid of [
    {version: 2}, {session: 'not-a-session'}, {depth: 99}, {depth: '1'},
    {project: 'ONE'}, {depth: 2, project: '../outside'}, {href: 'https://elsewhere.invalid/'},
  ]) {
    await page.evaluate((invalid) => {
      history.replaceState({lificMobileNav: {...history.state.lificMobileNav, ...invalid}}, '');
    }, invalid);
    await page.reload();
    await page.waitForFunction(() => typeof (window as any).sharedOpen === 'function');
    assert.equal(await page.evaluate(() => (window as any).sharedOpen()), false);
    await page.locator('#trigger').click(); await depth(1);
    await rootPane.getByRole('button', {name: 'Close navigation', exact: true}).click(); await depth(0); await closed();
    await page.goForward(); await depth(1);
  }

  // LAN HTTP lacks randomUUID. Disable it before any app code runs, on
  // every reload, and verify the getRandomValues fallback owns real entries.
  const lan = await browser.newContext({ viewport: { width: 390, height: 844 } });
  try {
    await lan.addInitScript(() => {
      Object.defineProperty(crypto, 'randomUUID', { value: undefined, configurable: true });
      const getRandomValues = crypto.getRandomValues.bind(crypto);
      (window as any).randomValueCalls = 0;
      Object.defineProperty(crypto, 'getRandomValues', {
        value: (array: ArrayBufferView) => {
          (window as any).randomValueCalls++;
          return getRandomValues(array);
        },
        configurable: true,
      });
    });
    const fallback = await lan.newPage();
    fallback.setDefaultTimeout(8_000);
    fallback.on('pageerror', (error) => errors.push(error.message));
    await fallback.goto(server.resolvedUrls!.local[0] + '#/');
    assert.equal(await fallback.evaluate(() => typeof crypto.randomUUID), 'undefined');
    const callsBefore = await fallback.evaluate(() => (window as any).randomValueCalls);
    const fallbackDepth = (depth: number) => fallback.waitForFunction((depth) => {
      if (history.state?.lificMobileNav?.depth !== depth) return false;
      const panel = document.querySelector('[data-mobile-nav]');
      if (!panel || (window as any).sharedOpen() !== (depth > 0)) return false;
      if (depth === 0) return panel.hasAttribute('inert');
      const pane = panel.querySelector(depth === 1 ? '[data-mobile-root]' : '[data-mobile-project]');
      return !panel.hasAttribute('inert') && pane && !pane.hasAttribute('inert');
    }, depth);
    await fallback.locator('#trigger').click(); await fallbackDepth(1);
    assert.ok(await fallback.evaluate(() => (window as any).randomValueCalls) > callsBefore);
    const session = await fallback.evaluate(() => history.state.lificMobileNav.session);
    assert.match(session, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
    await fallback.getByRole('button', {name: 'Open One navigation', exact: true}).click();
    await fallbackDepth(2);
    await fallback.getByRole('button', {name: 'Close navigation', exact: true}).click();
    await fallbackDepth(0);
    await fallback.goForward(); await fallbackDepth(1);
    const beforeReload = await fallback.evaluate(() => ({state: history.state, length: history.length}));
    await fallback.reload(); await fallbackDepth(1);
    assert.equal(await fallback.evaluate(() => typeof crypto.randomUUID), 'undefined');
    assert.deepEqual(await fallback.evaluate(() => ({state: history.state, length: history.length})), beforeReload);
    await fallback.goForward(); await fallbackDepth(2);
    await fallback.reload(); await fallbackDepth(2);
    await fallback.getByRole('heading', {name: 'One', exact: true}).waitFor();
    assert.equal(await fallback.evaluate(() => typeof crypto.randomUUID), 'undefined');
    assert.equal(await fallback.evaluate(() => history.state.lificMobileNav.session), session);
    await fallback.goBack(); await fallbackDepth(1);
    await fallback.goBack(); await fallbackDepth(0);
    await fallback.goForward(); await fallbackDepth(1);
    await fallback.goForward(); await fallbackDepth(2);
    assert.equal(await fallback.evaluate(() => history.state.lificMobileNav.session), session);
    await fallback.getByRole('button', {name: 'Close navigation', exact: true}).click();
    await fallbackDepth(0);
  } finally {
    await lan.close();
  }
  assert.deepEqual(errors, []);
  console.log("Mobile navigation passed: modal/focus, pinned projects, project search, grouped project views, Back/Forward and rapid traversals, reload/async mount, LAN HTTP UUID fallback, missing projects, malformed history, route unwind/cancellation, links, menus/theme, move errors, group edit, breakpoint.");
} finally {
  await browser?.close();
  await server.close();
  clearTimeout(deadline);
}
