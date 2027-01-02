#!/usr/bin/env bun
// Real Layout, Dock, project browser, Settings, palette and MobileNav. Only
// HTTP is mocked; no copied sidebar state or handlers. Vite and Chromium are
// owned by this finite process.
// Run inside `devenv --profile e2e shell`: bun run sidebar. Screenshots:
// $E2E_SCREENSHOT_DIR or the OS temp directory.
// This checks the client's per-session ordering contract, not server isolation.
// Dock pins belong to the account: the mocked layout carries `dock_pins`, and
// PUT /project-groups/dock-pins changes them the way the server does.
//
// Desktop: the dock (aside.desktop-sidebar [data-dock]) holds the workspace,
// the current project's views (Overview plus inline expandable Issues,
// Planning and Library groups of [data-dock-leaf] rows) and pinned project
// shortcuts. Collapsed, those three become [data-dock-menu-trigger] tiles
// opening a grouped [data-dock-menu] flyout. The project tree,
// its folders, menus and drag and drop live in the project browser
// ([data-project-switcher], a dialog), opened from [data-dock-switch] or the
// strip's [data-dock-browse]. Phone: MobileNav and the bottom dock, whose
// Issues, Planning and Library tabs open the same flyout above the tab.
import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { tmpdir } from "node:os";
import { chromium, type BrowserContext, type Locator, type Page } from "playwright";
import { createServer } from "../web/node_modules/vite/dist/node/index.js";
import { SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MIN_WIDTH } from "../web/src/lib/sidebarWidth";
import { accents, appearance, sidebarContrast, checkSidebarContrast, desktopScreenshots, mobileVisualChecks } from "./sidebar-visual";
import { withNativeLinkDiagnostics } from "./native-links";

const root = resolve(import.meta.dir, "../web");
const fixtureId = root + "/src/SidebarFixture.svelte";
const fixture = `<script>
  import Layout from './lib/Layout.svelte';
  import Settings from './routes/Settings.svelte';
  import { init } from './lib/theme';
  import { commandPaletteState } from './lib/commandPaletteState.svelte';
  import { mobileNavState } from './lib/mobileNavState.svelte';
  import Toaster from './lib/toast/Toaster.svelte';
  init();
  let route = $state(location.hash.slice(1) || '/');
  let refresh = $state();
  const navigate = path => { location.hash = path; route = path; };
  window.fixture = { navigate, refresh: () => refresh?.(), palette: () => commandPaletteState.open,
    mobile: () => mobileNavState.open };
</script>
<svelte:window onhashchange={() => route = location.hash.slice(1) || '/'} />
<svelte:boundary>
  <Layout {route} {navigate} bind:onProjectChange={refresh}>
    {#if route === '/settings'}<Settings {navigate} />
    {:else}<div class="p-8"><h1 id="route" class="text-heading">{route}</h1></div>{/if}
  </Layout>
  {#snippet failed(error)}<pre id="boundary-error">{error.message}</pre>{/snippet}
</svelte:boundary>
<Toaster />`;

const server = await createServer({
  // A finite run tests one version of the source: no reloads when files change.
  root, server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false, watch: null },
  plugins: [{
    name: "sidebar-fixture", enforce: "pre",
    resolveId(id) { if (id === "/src/SidebarFixture.svelte") return fixtureId; },
    load(id) { if (id === fixtureId) return fixture; },
    configureServer(server) {
      server.middlewares.use(async (req, res, next) => {
        if (req.url?.split("?")[0] !== "/") return next();
        res.setHeader("Content-Type", "text/html");
        res.end(await server.transformIndexHtml("/", `<div id="app"></div><script type="module">import {mount} from 'svelte'; import Fixture from '/src/SidebarFixture.svelte'; import '/src/app.css'; mount(Fixture,{target:document.getElementById('app')});</script>`));
      });
    },
  }],
});

const stamp = "2026-09-10T12:00:00Z";
const longName = "The extraordinarily long project name that must not hide its actions";
const longTitle = "Investigate the extraordinarily long sidebar regression title with enough detail to wrap across several lines";
const dockViews = ["overview", "issues", "planning", "library"];
type Section = "issues" | "planning" | "library";
const menus: Record<Section, string[]> = {
  issues: ["issues", "board", "graph"],
  planning: ["plans", "modules", "features", "milestones"],
  library: ["pages", "files", "activity"],
};
const labels: Record<Section, string> = { issues: "Issues", planning: "Planning", library: "Library" };
/** The project browser's direct links for one project. Insights lives in
 *  Overview and Conventions in Pages, so neither is listed. Features and
 *  Milestones follow Modules once the project uses them. */
const browserViews = (key: string, optional: string[] = []) =>
  ["overview", "issues", "board", "graph", "plans", "modules", ...optional, "pages", "files", "activity", "settings"].map(v => `#/${key}/${v}`);
type Call = { method: string; path: string; query: string; body: any };
type Gate = { method: string; path: string; status: number; late: boolean; release: () => void; promise: Promise<void> };
type Item = { kind: "folder" | "project"; id: number };
const project = (id: number): Item => ({ kind: "project", id });
const folder = (id: number): Item => ({ kind: "folder", id });
const same = (a: Item | null, b: Item | null) => !!a && !!b && a.kind === b.kind && a.id === b.id;
class API {
  user = { id: 1, username: "sidebar", display_name: "Sidebar Operator", email: "sidebar@example.test", is_admin: false };
  projects = ["One", "Two", longName, "Four"].map((name, i) => ({
    id: i + 1, name, identifier: ["ONE", "TWO", "LONG", "FOUR"][i], emoji: "", description: "",
    sort_order: i, created_at: stamp, updated_at: stamp, is_public: false,
  }));
  // The sidebar as the server stores it: each container's items in order.
  // `null` is the top level. Mirrors src/db/queries/project_groups.rs closely
  // enough that a move the client should have refused fails the test.
  folders = new Map<number, { name: string; items: Item[] }>([
    [11, { name: "Work", items: [project(1), project(2)] }],
    [12, { name: "Personal", items: [project(3)] }],
  ]);
  root: Item[] = [folder(11), folder(12), project(4)];
  nextFolder = 13;
  seenMoves = 0;
  /** The account's saved dock pins, unreadable projects included. `null`
   *  until the first change or import: the dock then shows the first four
   *  projects in sidebar order. `[]` is a dock someone emptied. */
  dockPins: number[] | null = null;
  /** The caller's project role. `lead` may create planning records. */
  role: "viewer" | "maintainer" | "lead" | null = "lead";
  counts = { plans: 1, modules: 1, features: 0, milestones: 0 };
  /** Projects whose feature list is not empty. */
  featureProjects = new Set<number>();
  calls: Call[] = [];
  unexpected: string[] = [];
  expectedConsole = new Set<string>();
  failingGets = new Set<string>();
  gates: Gate[] = [];
  pending = 0;
  /** Hold the next `method path` until released. A late gate answers with
   *  the state from when the request arrived, like a reply that was already
   *  on its way when something else changed. */
  hold(method: string, path: string, status = 200, late = false) {
    let release!: () => void;
    const promise = new Promise<void>(r => release = r);
    const gate = { method, path, status, late, release, promise };
    this.gates.push(gate);
    return gate;
  }
  fail(method: string, path: string) { const gate = this.hold(method, path, 409); gate.release(); }
  /** Replace the tree: `spec` nests as [name, id, children] for a folder, a
   *  number for a project. */
  arrange(spec: (number | [string, number, any[]])[]) {
    this.folders.clear();
    const build = (list: (number | [string, number, any[]])[]): Item[] => list.map(entry => {
      if (typeof entry === "number") return project(entry);
      const [name, id, children] = entry;
      this.folders.set(id, { name, items: build(children) });
      this.nextFolder = Math.max(this.nextFolder, id + 1);
      return folder(id);
    });
    this.root = build(spec);
  }
  /** The tree as `Work[One,Two],Four`, the same shape `domTree` reads. */
  describe(items: Item[] = this.root): string {
    return items.map(i => i.kind === "project" ? this.projects.find(p => p.id === i.id)!.name
      : `${this.folders.get(i.id)!.name}[${this.describe(this.folders.get(i.id)!.items)}]`).join(",");
  }
  list(parent: number | null) { return parent === null ? this.root : this.folders.get(parent)!.items; }
  parentOf(item: Item): number | null | undefined {
    if (this.root.some(i => same(i, item))) return null;
    for (const [id, f] of this.folders) if (f.items.some(i => same(i, item))) return id;
    return undefined;
  }
  depth(parent: number | null): number {
    let n = 0;
    for (let at = parent; at !== null && at !== undefined; at = this.parentOf(folder(at))!) n++;
    return n;
  }
  height(id: number): number {
    return 1 + Math.max(0, ...this.folders.get(id)!.items.filter(i => i.kind === "folder").map(i => this.height(i.id)));
  }
  /** Folder names top-down to `item`, for assertions. */
  path(item: Item): string[] {
    const out: string[] = [];
    for (let at = this.parentOf(item); at !== null && at !== undefined; at = this.parentOf(folder(at))) out.unshift(this.folders.get(at)!.name);
    return out;
  }
  place(item: Item, parent: number | null, before: Item | null) {
    const from = this.parentOf(item);
    if (from !== undefined) { const list = this.list(from); list.splice(list.findIndex(i => same(i, item)), 1); }
    const list = this.list(parent);
    const at = before ? list.findIndex(i => same(i, before)) : -1;
    list.splice(at >= 0 ? at : list.length, 0, item);
  }
  group(id: number, parent: number | null, depth: number) {
    const f = this.folders.get(id)!;
    return { id, user_id: this.user.id, name: f.name, parent_id: parent, depth, sort_order: 0, items: [...f.items],
      project_ids: f.items.filter(i => i.kind === "project").map(i => i.id), created_at: stamp, updated_at: stamp };
  }
  layout() {
    const groups: ReturnType<API["group"]>[] = [];
    const walk = (items: Item[], parent: number | null, depth: number) => {
      for (const i of items) if (i.kind === "folder") { groups.push(this.group(i.id, parent, depth)); walk(this.folders.get(i.id)!.items, i.id, depth + 1); }
    };
    walk(this.root, null, 1);
    return { root: [...this.root], groups, max_depth: 4, dock_pins: this.pins() };
  }
  /** Readable projects in sidebar order, depth-first, then any the tree
   *  doesn't place, as the client's buildTree lists them. */
  order(): number[] {
    const readable = new Set(this.projects.map(p => p.id));
    const out = new Set<number>();
    const walk = (items: Item[]) => {
      for (const i of items) {
        if (i.kind === "folder") walk(this.folders.get(i.id)!.items);
        else if (readable.has(i.id)) out.add(i.id);
      }
    };
    walk(this.root);
    for (const id of readable) out.add(id);
    return [...out];
  }
  /** The saved pins this account can see. A project it can no longer read
   *  stays saved, hidden. */
  pins() { return this.dockPins && this.dockPins.filter(id => this.projects.some(p => p.id === id)); }
  /** PUT /project-groups/dock-pins as src/db/queries/project_groups.rs
   *  applies it. Returns what is wrong with a body the client should never send. */
  changePins(body: any): string | null {
    const readable = (id: unknown) => this.projects.some(p => p.id === id);
    const keys = Object.keys(body ?? {}).sort().join();
    if (keys === "import_ids" && Array.isArray(body.import_ids) && body.import_ids.every(Number.isSafeInteger)) {
      // Only an account that has never saved a dock adopts a browser's old list.
      if (this.dockPins === null) this.dockPins = [...new Set<number>(body.import_ids)].filter(readable);
      return null;
    }
    if (keys === "pinned,project_id" && typeof body.pinned === "boolean" && readable(body.project_id)) {
      // One project's change, not a list, so two tabs never erase each other's
      // edits. The first change starts from the four default shortcuts.
      const saved = this.dockPins ?? this.order().slice(0, 4);
      this.dockPins = !body.pinned ? saved.filter(id => id !== body.project_id)
        : saved.includes(body.project_id) ? saved : [body.project_id, ...saved];
      return null;
    }
    return `Malformed or unreadable dock pin change: ${JSON.stringify(body)}`;
  }
  /** The server's refusals. The client checks first, so reaching one is a bug. */
  refusal(item: Item, parent: number | null): string | null {
    if (parent !== null && !this.folders.has(parent)) return "No such folder.";
    if (item.kind !== "folder") return null;
    for (let at: number | null | undefined = parent; at !== null && at !== undefined; at = this.parentOf(folder(at)))
      if (at === item.id) return "cycle";
    return this.depth(parent) + this.height(item.id) > 4 ? "depth" : null;
  }
  async attach(context: BrowserContext) {
    await context.route("**/api/**", async route => {
      const req = route.request();
      const url = new URL(req.url());
      const path = url.pathname.slice(4);
      const method = req.method();
      const body = req.postData() ? req.postDataJSON() : null;
      this.calls.push({ method, path, query: url.search, body });
      this.pending++;
      try {
        // A bounded fixture fails rather than feeding an asynchronous effect loop forever.
        if (this.calls.length > 250) {
          if (!this.unexpected.includes("Runaway API requests")) this.unexpected.push("Runaway API requests");
          return await route.abort();
        }
        const index = this.gates.findIndex(g => g.method === method && g.path === path);
        const gate = index >= 0 ? this.gates.splice(index, 1)[0] : null;
        if (gate && !gate.late) {
          await gate.promise;
          if (gate.status !== 200) {
            this.expectedConsole.add(req.url());
            return await route.fulfill({ status: gate.status, json: { error: "Fixture rejected this save." } });
          }
        }
        if (method === "GET" && this.failingGets.has(path)) {
          this.expectedConsole.add(req.url());
          return await route.fulfill({ status: 409, json: { error: "Fixture read temporarily unavailable." } });
        }
        let data: unknown;
        if (path === "/auth/me" && ["GET", "PATCH"].includes(method)) {
          if (method === "PATCH") Object.assign(this.user, body);
          data = this.user;
        } else if (path === "/projects" && method === "GET") data = this.projects;
        else if (path === "/projects/issue-counts" && method === "GET") {
          data = [{ project_id: 1, open: 7, active: 2 }];
        }
        else if (path === "/project-groups/layout" && method === "GET") data = this.layout();
        else if (path === "/project-groups" && method === "GET") data = this.layout().groups;
        else if (path === "/project-groups/move" && method === "PUT") {
          const refused = this.refusal(body.item, body.parent_id);
          if (refused) {
            this.unexpected.push(`Client sent a refused move (${refused}): ${JSON.stringify(body)}`);
            return await route.fulfill({ status: 400, json: { error: refused } });
          }
          this.place(body.item, body.parent_id, body.before);
          data = this.layout();
        } else if (path === "/project-groups/dock-pins" && method === "PUT") {
          const refused = req.headers()["x-lific-expected-user"] === String(this.user.id)
            ? this.changePins(body) : "Dock change missing the current account check";
          if (refused) {
            this.unexpected.push(refused);
            return await route.fulfill({ status: 400, json: { error: refused } });
          }
          data = { dock_pins: this.pins() };
        } else if (path === "/project-groups" && method === "POST") {
          const id = this.nextFolder++;
          this.folders.set(id, { name: body.name, items: [] });
          const list = this.list(body.parent_id ?? null);
          const lastFolder = list.findLastIndex(i => i.kind === "folder");
          list.splice(lastFolder + 1, 0, folder(id));
          if (body.contains) this.place(body.contains, id, null);
          data = this.group(id, body.parent_id ?? null, this.depth(body.parent_id ?? null) + 1);
        } else if (path === "/project-groups/assign" && method === "PUT") {
          this.place(project(body.project_id), body.group_id, null);
          data = { ok: true };
        } else if (/^\/project-groups\/\d+$/.test(path) && method === "PATCH") {
          const id = Number(path.split("/").at(-1));
          this.folders.get(id)!.name = body.name;
          data = this.group(id, this.parentOf(folder(id)) ?? null, this.depth(this.parentOf(folder(id)) ?? null) + 1);
        } else if (/^\/project-groups\/\d+$/.test(path) && method === "DELETE") {
          // Contents take the folder's place in its parent; nothing is lost.
          const id = Number(path.split("/").at(-1));
          const list = this.list(this.parentOf(folder(id))!);
          list.splice(list.findIndex(i => same(i, folder(id))), 1, ...this.folders.get(id)!.items);
          this.folders.delete(id);
          data = { deleted: true };
        } else if (/^\/projects\/\d+\/my-role$/.test(path) && method === "GET") {
          data = { role: this.role, is_admin: false };
        } else if (/^\/projects\/\d+\/planning-counts$/.test(path) && method === "GET") {
          data = this.counts;
        } else if (path === "/features" && method === "GET" && this.featureProjects.has(Number(url.searchParams.get("project_id")))) {
          const projectId = Number(url.searchParams.get("project_id"));
          data = [{ id: projectId * 100, project_id: projectId, name: "Fixture feature", status: "active", created_at: stamp, updated_at: stamp }];
        } else if (path === "/features" && method === "POST" && body) {
          const project = this.projects.find(p => p.id === body.project_id);
          data = { id: 101, project_id: body.project_id, identifier: `${project?.identifier ?? "ONE"}-FEAT-1`, title: body.title, description: "", status: "active", created_at: stamp, updated_at: stamp };
        } else if (["/issues", "/modules", "/pages", "/plans"].includes(path) && method === "GET") {
          const projectId = Number(url.searchParams.get("project_id"));
          const project = this.projects.find(p => p.id === projectId);
          data = !project || (path === "/pages" && url.searchParams.get("status") !== "active") ? [] : [{
            id: projectId * 10, project_id: projectId, identifier: `${project.identifier}-1`,
            title: projectId === 1 ? longTitle : "Other project item", name: "Recent module",
            status: "active", updated_at: stamp, created_at: stamp,
          }];
        } else if (path === "/instance" && method === "GET") data = { web_auto_login: false, auth_mode: "passwords" };
        // Ordinary projects: no features or milestones, so no browser rows for them.
        else if (["/auth/bots", "/folders", "/features", "/milestones"].includes(path) && method === "GET") data = [];
        else if (path === "/issues/attention" && method === "GET") {
          const issue = (id: number) => ({ id, project_id: 1, identifier: `ONE-${id}`, title: "Needs you", status: "todo", priority: "medium", updated_at: stamp, created_at: stamp, labels: [] });
          data = { assigned: [issue(1)], human: [issue(2)], waiting: [] };
        } else if (path === "/agents/activity" && method === "GET") {
          data = { window: "1h", active_count: 3, buckets: [], agents: [], recent: [] };
        }
        else {
          this.unexpected.push(`${method} ${path}${url.search}`);
          return await route.fulfill({ status: 501, json: { error: "Unmocked API request" } });
        }
        if (gate?.late) await gate.promise;
        await route.fulfill({ json: data });
      } catch (error) {
        if (!context.pages().every(p => p.isClosed())) this.unexpected.push(String(error));
      } finally { this.pending--; }
    });
  }
}

const deadline = setTimeout(() => { console.error("Sidebar suite deadline exceeded"); process.exit(1); }, 240_000);
const failures: string[] = [];
let browser: Awaited<ReturnType<typeof chromium.launch>>;
let base: string;
let passed = 0;
const shotDir = process.env.E2E_SCREENSHOT_DIR ?? tmpdir();
const allGates: Gate[] = [];
/** `aside` is the desktop dock's container; `panel` the project browser in it. */
type Session = { page: Page; api: API; aside: Locator; dock: Locator; panel: Locator; context: BrowserContext };

/** `localPins`: the pins an older Lific kept in this browser, by account id. */
async function session(options: { route?: string; mobile?: boolean; collapsed?: number[]; api?: API; height?: number; width?: number; localPins?: Record<number, number[]> } = {}): Promise<Session> {
  const api = options.api ?? new API();
  const viewport = options.mobile ? { width: options.width ?? 390, height: options.height ?? 844 } : { width: options.width ?? 1280, height: options.height ?? 1000 };
  const context = await browser.newContext({ viewport, reducedMotion: "reduce", colorScheme: "light" });
  await api.attach(context);
  if (options.collapsed) await context.addInitScript(ids => {
    if (location.protocol !== "http:") return;
    if (localStorage.getItem("lific:sidebar:collapsed-groups") === null)
      localStorage.setItem("lific:sidebar:collapsed-groups", JSON.stringify(ids));
  }, options.collapsed);
  // Seeded once per tab, before the app's first load: a reload then sees
  // whatever the app left behind.
  if (options.localPins) await context.addInitScript(pins => {
    if (location.protocol !== "http:" || sessionStorage.getItem("e2e:local-pins")) return;
    sessionStorage.setItem("e2e:local-pins", "1");
    for (const [account, ids] of Object.entries(pins)) localStorage.setItem(`lific:dock:${account}:pins`, JSON.stringify(ids));
  }, options.localPins);
  const errors: string[] = [];
  context.on("page", page => {
    page.setDefaultTimeout(5_000);
    page.on("pageerror", error => errors.push(error.message));
    page.on("console", message => {
      if (message.type() !== "error") return;
      // Chromium emits a console resource error for the deliberately failed HTTP
      // responses. Never suppress application errors or unrelated failed resources.
      if (api.expectedConsole.has(message.location().url) && /^Failed to load resource: the server responded with a status of 409\b/.test(message.text())) return;
      errors.push(message.text());
    });
  });
  const page = await context.newPage();
  const s = shell(page, api, context);
  sessions.push({ ...s, errors });
  // The first visit may wait for Vite's cold transform.
  await page.goto(base + "#" + (options.route ?? "/"), { timeout: 30_000 });
  await ready(page);
  await healthy(page, api);
  return s;
}
function shell(page: Page, api: API, context: BrowserContext): Session {
  const aside = page.locator("aside.desktop-sidebar");
  return { page, api, context, aside, dock: aside.locator("[data-dock]"), panel: page.locator("[data-project-switcher]") };
}
/** The signed-in shell has rendered its account control. */
const ready = (page: Page) => page.locator("aside.desktop-sidebar [data-dock-account]").waitFor({ state: "attached" });
const sessions: (Session & { errors: string[] })[] = [];
async function healthy(page: Page, api: API) {
  assert.equal(await page.locator("#boundary-error").count(), 0, "Svelte boundary rendered");
  assert.deepEqual(api.unexpected, [], "Unexpected or runaway HTTP requests");
}
async function settle(s: Pick<Session, "page" | "api">) {
  await s.page.waitForFunction(() => !!(window as any).fixture);
  // An idle observation window detects async effect loops that evade the boundary.
  await s.page.waitForTimeout(150);
  const calls = s.api.calls.length;
  await s.page.waitForTimeout(150);
  assert.equal(s.api.calls.length, calls, "HTTP requests continued after the UI settled");
  assert.equal(s.api.pending, 0, "Requests never completed");
  await healthy(s.page, s.api);
}
async function routeTo(page: Page, path: string) {
  await page.evaluate(path => (window as any).fixture.navigate(path), path);
  await page.waitForFunction(path => location.hash === "#" + path, path);
}
async function attr(el: Locator, name: string, value: string | null) {
  await el.evaluate((el, args) => new Promise<void>((resolve, reject) => {
    const end = performance.now() + 4000;
    function check() {
      if (el.getAttribute(args.name) === args.value) resolve();
      else if (performance.now() > end) reject(new Error(`${args.name}: expected ${args.value}, got ${el.getAttribute(args.name)}`));
      else requestAnimationFrame(check);
    }
    check();
  }), { name, value });
}
const menuItem = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });
const storedCollapsed = (page: Page) => page.evaluate(() => JSON.parse(localStorage.getItem("lific:sidebar:collapsed-groups")!) as number[]);

const pinPath = "/project-groups/dock-pins";
/** Every dock pin change the client sent, in order. */
const pinWrites = (api: API) => api.calls.filter(c => c.method === "PUT" && c.path === pinPath).map(c => c.body);
const layoutReads = (api: API) => api.calls.filter(c => c.method === "GET" && c.path === "/project-groups/layout").length;
/** The desktop dock's project shortcuts, in order. */
const dockIds = (s: Pick<Session, "aside">) =>
  s.aside.locator("[data-dock-project]").evaluateAll(els => els.map(el => Number(el.getAttribute("data-dock-project"))));
/** Waits for the dock to show exactly `ids`. Whether a change paints before
 *  or after the server answers is the client's choice; where it ends is not. */
async function docked(s: Pick<Session, "page" | "aside">, ids: number[], message?: string) {
  await s.page.waitForFunction(ids => JSON.stringify([...document.querySelectorAll("aside.desktop-sidebar [data-dock-project]")]
    .map(el => Number(el.getAttribute("data-dock-project")))) === JSON.stringify(ids), ids).catch(() => {});
  assert.deepEqual(await dockIds(s), ids, message);
}
/** What the server's event stream does for this tab: App hands each event to
 *  the window as `lific:realtime` (REALTIME_INVALIDATE_EVENT). */
const realtime = (page: Page, type: string) =>
  page.evaluate(type => { window.dispatchEvent(new CustomEvent("lific:realtime", { detail: { type } })); }, type);

/** A dock menu: the flyout Layout mounts once, beside the shell. */
const flyout = (page: Page, section?: Section) => page.locator(section ? `[data-dock-menu="${section}"]` : "[data-dock-menu]");
const slugs = (items: Locator, name: string) => items.evaluateAll((els, name) => els.map(el => el.getAttribute(name)), name);
/** The leaves marked current, by slug. */
const currentLeaves = (menu: Locator) => slugs(menu.locator('[data-dock-leaf][aria-current="page"]'), "data-dock-leaf");
const tag = (el: Locator) => el.evaluate(el => el.tagName);
const focusedInside = (el: Locator) => el.evaluate(el => el.contains(document.activeElement));
const isFocused = (el: Locator) => el.evaluate(el => document.activeElement === el);
/** Open `section`'s menu from `trigger` with a click; no hover needed. */
async function openMenu(page: Page, trigger: Locator, section: Section) {
  await trigger.click();
  const menu = flyout(page, section);
  await menu.waitFor({ state: "visible" });
  await attr(trigger, "aria-expanded", "true");
  return menu;
}
/** The menu is gone and its trigger says so. */
async function menuClosed(page: Page, trigger: Locator) {
  await flyout(page).waitFor({ state: "hidden" });
  await attr(trigger, "aria-expanded", "false");
}

/** Open the project browser from the current-project switch or the strip. */
async function browse(s: Session, via: "switch" | "strip" = "switch") {
  const trigger = s.aside.locator(via === "switch" ? "[data-dock-switch]" : "[data-dock-browse]");
  await trigger.click();
  await s.page.locator('[data-project-switcher][role="dialog"]').waitFor({ state: "visible" });
  await s.panel.locator("[data-tree-root]").waitFor();
  return trigger;
}
/** Escape closes it, and focus returns to what opened it. */
async function dismiss(s: Session) {
  await s.page.keyboard.press("Escape");
  await s.panel.waitFor({ state: "hidden" });
}
/** `el` is fully inside the scrolling tree's visible box. */
async function inView(s: Session, el: Locator) {
  const box = (await s.panel.locator(".sidebar-scroll").boundingBox())!;
  const b = (await el.boundingBox())!;
  return b.y >= box.y - 1 && b.y + b.height <= box.y + box.height + 1;
}

// The rendered browser tree as `Work[One,Two],Four`, read from the DOM.
function domTree(page: Page): Promise<string> {
  return page.evaluate(() => {
    const walk = (el: Element | null): string[] => el ? [...el.children].flatMap(c => {
      if (c.matches("[data-drop-entry]")) return [c.querySelector("a[data-sidebar-project]")!.getAttribute("title")!];
      if (c.matches(".sidebar-group-heading")) {
        const id = (c as HTMLElement).dataset.dropId;
        return [`${c.querySelector("button[title]")!.getAttribute("title")}[${walk(document.getElementById(`group-${id}`)).join(",")}]`];
      }
      return [];
    }) : [];
    return walk(document.querySelector("[data-project-switcher] [data-tree-root]")).join(",");
  });
}
const row = (s: Session, kind: "project" | "folder", id: number) =>
  s.panel.locator(`[data-drop-row][data-drop-kind="${kind}"][data-drop-id="${id}"]`);
type Where = "before" | "after" | "inside" | "below";
async function pointAt(target: Locator, where: Where) {
  const b = (await target.boundingBox())!;
  const y = where === "before" ? b.y + 2 : where === "after" ? b.y + b.height - 2 : where === "below" ? b.y + b.height + 24 : b.y + b.height / 2;
  return { x: b.x + Math.min(b.width / 2, 80), y };
}
/** Press on `source` and move past the drag threshold, with a real mouse. */
async function grab(page: Page, source: Locator) {
  await source.scrollIntoViewIfNeeded();
  const { x, y } = await pointAt(source, "inside");
  await page.mouse.move(x, y); await page.mouse.down();
  await page.mouse.move(x + 3, y + 7, { steps: 3 });
  await page.locator("[data-sidebar-drag-ghost]").waitFor();
}
async function hoverAt(page: Page, target: Locator, where: Where) {
  const { x, y } = await pointAt(target, where);
  await page.mouse.move(x, y, { steps: 6 });
}
async function dragTo(page: Page, source: Locator, target: Locator, where: Where) {
  await grab(page, source); await hoverAt(page, target, where); await page.mouse.up();
  await page.locator("[data-sidebar-drag-ghost]").waitFor({ state: "detached" });
}
const moves = (api: API) => api.calls.filter(c => c.method === "PUT" && c.path === "/project-groups/move").map(c => c.body);
/** The next move the client sends, once it arrives. */
async function moved(api: API) {
  return (await called(api, ++api.seenMoves, "PUT", "/project-groups/move")).body;
}
async function action(s: Session, name: string, choice: string) {
  const trigger = s.panel.getByRole("button", { name, exact: true });
  await trigger.focus(); await trigger.click();
  await menuItem(s.page, choice).click();
}
function held(api: API, method: string, path: string, status = 200, late = false) {
  const gate = api.hold(method, path, status, late); allGates.push(gate); return gate;
}
async function called(api: API, count: number, method: string, path: string) {
  for (let i = 0; i < 100; i++) {
    const calls = api.calls.filter(c => c.method === method && c.path === path);
    if (calls.length >= count) return calls.at(-1)!;
    await Bun.sleep(20);
  }
  throw new Error(`Missing request ${method} ${path} (#${count})`);
}
/** Resize through the real separator with the keyboard, ten pixels a step. */
async function resizeTo(s: Session, width: number) {
  const separator = s.aside.getByRole("separator", { name: "Resize sidebar" });
  await separator.focus();
  while (Number(await separator.getAttribute("aria-valuenow")) > width) await s.page.keyboard.press("ArrowLeft");
  while (Number(await separator.getAttribute("aria-valuenow")) < width) await s.page.keyboard.press("ArrowRight");
}
async function test(name: string, run: () => Promise<void>) {
  const start = sessions.length;
  try {
    await run();
    for (const s of sessions.slice(start)) {
      await settle(s);
      assert.deepEqual(s.errors, [], "Browser runtime/console errors");
    }
    passed++; console.log(`PASS ${name}`);
  } catch (error) {
    failures.push(`${name}: ${error}`);
    console.error(`FAIL ${name}:`, error);
    for (const s of sessions.slice(start)) {
      console.error("Diagnostics:", { errors: s.errors, unexpected: s.api.unexpected, requests: s.api.calls.length,
        boundary: await s.page.locator("#boundary-error").textContent({ timeout: 200 }).catch(() => null) });
      await s.page.screenshot({ path: resolve(shotDir, `sidebar-failed-${name.replace(/[^a-z0-9]+/gi, "-")}.png`) }).catch(() => {});
    }
  } finally {
    for (const gate of allGates.splice(0)) gate.release();
    for (const s of sessions.slice(start)) await s.context.close();
  }
}

try {
  await server.listen(); base = server.resolvedUrls!.local[0];
  const executablePath = process.env.PLAYWRIGHT_EXECUTABLE_PATH;
  browser = await chromium.launch(
    executablePath
      ? { headless: true, executablePath }
      : { headless: true, channel: "chromium" },
  );

  await test("the project browser opens from the dock, holds only the tree, and closes on Escape and navigation", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, aside, panel } = s;
    assert.equal(await panel.isVisible(), false, "Closed on load");
    const current = await browse(s, "switch");
    assert.match((await current.getAttribute("aria-label"))!, /One/, "The switch names the current project");
    assert.equal(await panel.evaluate(el => el.contains(document.activeElement)), true, "Opening moves focus into the browser");
    assert.equal(await domTree(page), s.api.describe(), "The whole tree, folders included");
    // Workspace views, the account, the footer and the width handle stay in the dock.
    assert.equal(await panel.locator('[data-dock-workspace], [data-dock-account], a[href="#/settings"], a[href="#/inbox"]').count(), 0);
    assert.equal(await panel.getByRole("separator").count(), 0, "No resize handle in the browser");
    assert.ok(await aside.evaluate((el, p) => el.contains(p), await panel.elementHandle()), "The browser belongs to the desktop sidebar");
    // The current project is marked, and every project's views start folded.
    await attr(panel.locator('a[title="One"]'), "aria-current", "true");
    const chip = panel.locator('[data-sidebar-project="1"] [data-open-count="7"]');
    await chip.waitFor();
    assert.equal(await chip.getAttribute("title"), "7 open, 2 active");
    assert.equal(await panel.locator('[data-sidebar-project="2"] [data-open-count]').count(), 0);
    for (const id of [1, 2, 3, 4]) await attr(panel.locator(`#project-nav-${id}`), "hidden", "");

    // Search narrows the list; the first Escape clears it, Enter goes to the first match.
    const find = panel.getByRole("textbox", { name: "Find a project", exact: true });
    assert.equal(await find.evaluate(el => document.activeElement === el), true, "Search has focus on open");
    await find.fill("lo");
    await page.waitForFunction(() => document.querySelectorAll("[data-project-switcher] a[data-sidebar-project]").length === 1);
    assert.equal(await panel.locator("a[data-sidebar-project]").getAttribute("title"), longName);
    await page.keyboard.press("Escape");
    assert.equal(await find.inputValue(), "");
    assert.ok(await panel.isVisible(), "Escape clears a search before it closes");
    assert.equal(await domTree(page), s.api.describe());
    await find.fill("nomatch");
    await panel.getByText("No matching projects.", { exact: true }).waitFor();
    await find.fill("");

    // Escape closes it and gives focus back to what opened it.
    await dismiss(s);
    assert.equal(await current.evaluate(el => document.activeElement === el), true, "Focus returns to the switch");
    const strip = await browse(s, "strip");
    // A menu's Escape closes only the menu.
    await panel.getByRole("button", { name: "Actions for One", exact: true }).click();
    await menuItem(page, "Move down").waitFor();
    await page.keyboard.press("Escape");
    await menuItem(page, "Move down").waitFor({ state: "detached" });
    assert.ok(await panel.isVisible(), "Closing a menu keeps the browser open");
    await dismiss(s);
    assert.equal(await strip.evaluate(el => document.activeElement === el), true, "Focus returns to the strip button");
    assert.equal(new URL(page.url()).hash, "#/ONE/issues", "Opening and closing never navigates");

    // Choosing a project goes there and closes the browser.
    await browse(s, "strip");
    await panel.locator('a[title="Two"]').click();
    await page.waitForURL("**/#/TWO/overview");
    await panel.waitFor({ state: "hidden" });
    // So does any other navigation, such as Back.
    await browse(s, "switch");
    await page.goBack();
    await page.waitForURL("**/#/ONE/issues");
    await panel.waitFor({ state: "hidden" });
    // Enter in the search goes to the first match.
    await browse(s, "switch");
    await panel.getByRole("textbox", { name: "Find a project", exact: true }).fill("four");
    await page.keyboard.press("Enter");
    await page.waitForURL("**/#/FOUR/overview");
    await panel.waitFor({ state: "hidden" });
    // A click outside dismisses it without navigating.
    await browse(s, "strip");
    await page.mouse.click(900, 500);
    await panel.waitFor({ state: "hidden" });
    assert.equal(new URL(page.url()).hash, "#/FOUR/overview");
  });

  await test("separate disclosure and Overview links", async () => {
    const s = await session(); const { page, panel } = s;
    await browse(s, "switch");
    await panel.getByRole("button", { name: "Expand One", exact: true }).click();
    assert.equal(new URL(page.url()).hash, "#/");
    assert.ok(await panel.isVisible(), "Expanding is not navigation");
    await panel.getByRole("button", { name: "Expand Two", exact: true }).click();
    await panel.locator('a[title="One"]').click();
    await page.waitForURL("**/#/ONE/overview");
    await panel.waitFor({ state: "hidden" });
    await browse(s, "switch");
    await attr(panel.locator('a[title="One"]'), "aria-current", "true");
    await attr(panel.locator("#project-nav-1"), "hidden", null);
    await attr(panel.locator("#project-nav-2"), "hidden", null);
    await panel.getByRole("button", { name: "Collapse One", exact: true }).click();
    assert.equal(new URL(page.url()).hash, "#/ONE/overview");
    await attr(panel.locator("#project-nav-1"), "hidden", "");
    await attr(panel.locator("#project-nav-2"), "hidden", null);
    // The browser keeps every view as a direct link, in menu order, without
    // the Insights and Conventions duplicates.
    assert.deepEqual(await slugs(panel.locator("#project-nav-2 a"), "href"), browserViews("TWO"));
    assert.equal(await panel.locator("#project-nav-2 [data-dock-menu-trigger], #project-nav-2 [aria-haspopup]").count(), 0, "No menus inside the browser");
    // A project's own views in the browser go straight there.
    await panel.locator('#project-nav-2 a[href="#/TWO/board"]').click();
    await page.waitForURL("**/#/TWO/board");
    await panel.waitFor({ state: "hidden" });
  });

  await test("the browser lists Features after Modules once a project uses them", async () => {
    const api = new API(); api.featureProjects.add(1);
    const s = await session({ api, route: "/ONE/overview" }); const { page, panel } = s;
    await browse(s, "switch");
    await panel.getByRole("button", { name: "Expand One", exact: true }).click();
    await called(api, 1, "GET", "/features");
    await settle(s);
    await page.waitForFunction(() => !!document.querySelector('#project-nav-1 a[href="#/ONE/features"]'));
    assert.deepEqual(await slugs(panel.locator("#project-nav-1 a"), "href"), browserViews("ONE", ["features"]));
  });

  await test("dock shortcuts return to each project's last safe place and follow pins", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, aside, panel, api } = s;
    const shortcut = (id: number) => aside.locator(`[data-dock-project="${id}"]`);
    // Before any pin is edited: the first four projects in the user's own order.
    assert.deepEqual(await dockIds(s), [1, 2, 3, 4]);
    await attr(shortcut(1), "aria-current", "true");
    assert.equal(await shortcut(2).getAttribute("aria-current"), null);
    assert.equal(await shortcut(2).getAttribute("href"), "#/TWO/overview", "An unvisited project opens on Overview");

    for (const [visit, remembered] of [
      ["/TWO/issues/TWO-1", "#/TWO/issues/TWO-1"], // a record
      ["/TWO/issues/new", "#/TWO/issues"], // never an editor's "new" route
      ["/TWO/pages/10", "#/TWO/pages/10"],
    ]) {
      await routeTo(page, visit);
      await routeTo(page, "/ONE/board");
      await attr(shortcut(2), "href", remembered);
    }
    assert.equal(await shortcut(1).getAttribute("href"), "#/ONE/board");
    // The browser's project links resume the same place.
    await browse(s, "strip");
    assert.equal(await panel.locator('a[title="Two"]').getAttribute("href"), "#/TWO/pages/10");
    assert.equal(await panel.locator('a[title="Four"]').getAttribute("href"), "#/FOUR/overview");
    await dismiss(s);
    await shortcut(2).click();
    await page.waitForURL("**/#/TWO/pages/10");
    await attr(shortcut(2), "aria-current", "true");
    // A project's name stays available without the column.
    await shortcut(3).hover();
    await page.getByRole("tooltip").filter({ hasText: longName }).waitFor();
    await page.mouse.move(900, 600);

    // Showing the default shortcuts saves nothing.
    await settle(s);
    assert.deepEqual(pinWrites(api), []);
    assert.equal(api.dockPins, null);

    // The browser's pin button, its project menu and a shortcut's own menu all
    // pin and unpin, one project at a time. The first change starts from the
    // four shown, and a new pin goes first.
    await browse(s, "strip");
    await panel.getByRole("button", { name: "Unpin Four from dock", exact: true }).click();
    await docked(s, [1, 2, 3]);
    await page.locator('[role="status"]').filter({ hasText: /^Unpinned Four\b/ }).waitFor({ state: "attached" });
    assert.ok(await panel.isVisible(), "Pinning is not navigation");
    await panel.getByRole("button", { name: "Pin Four to dock", exact: true }).waitFor();
    await panel.getByRole("button", { name: "Actions for Four", exact: true }).click();
    await menuItem(page, "Pin to dock").click();
    await docked(s, [4, 1, 2, 3]);
    await dismiss(s);
    await shortcut(2).click({ button: "right" });
    await menuItem(page, "Unpin from dock").click();
    await docked(s, [4, 1, 3]);
    await settle(s);
    assert.deepEqual(pinWrites(api), [{ project_id: 4, pinned: false }, { project_id: 4, pinned: true }, { project_id: 2, pinned: false }]);
    assert.deepEqual(api.dockPins, [4, 1, 3]);
    assert.equal(await page.evaluate(() => localStorage.getItem("lific:dock:1:pins")), null, "Pins are saved to the account, not this browser");

    // What the account saved wins after a reload, over an old copy in this
    // browser too. A pinned project the account can no longer read stays hidden.
    api.dockPins = [3, 99, 2];
    await page.evaluate(() => localStorage.setItem("lific:dock:1:pins", JSON.stringify([1, 2, 3, 4])));
    await page.reload(); await ready(page); await settle(s);
    await docked(s, [3, 2]);
    assert.equal(pinWrites(api).length, 3, "Nothing imported over a saved dock");
    assert.deepEqual(api.dockPins, [3, 99, 2]);
  });

  await test("this browser's old pins seed an account that has none saved, once", async () => {
    // In their own order, without repeats or projects the account can't read.
    const api = new API();
    const s = await session({ api, route: "/ONE/issues", localPins: { 1: [3, 99, 2, 3], 2: [4] } });
    await docked(s, [3, 2]);
    await settle(s);
    const [seed, ...more] = pinWrites(api);
    assert.ok(seed, "The old pins were imported");
    assert.deepEqual(Object.keys(seed), ["import_ids"]);
    assert.deepEqual([...new Set<number>(seed.import_ids)].filter(id => api.projects.some(p => p.id === id)), [3, 2], "The old order survives");
    assert.deepEqual(more, [], "One import, and nothing else");
    assert.deepEqual(api.dockPins, [3, 2]);
    assert.equal(await s.page.evaluate(() => localStorage.getItem("lific:dock:2:pins")), "[4]", "Another account's old pins on this device are left alone");
    // Once saved, the old copy is ignored: later changes and reloads never import again.
    await browse(s, "strip");
    await s.panel.getByRole("button", { name: "Pin Four to dock", exact: true }).click();
    await docked(s, [4, 3, 2]);
    await dismiss(s);
    await s.page.reload(); await ready(s.page); await settle(s);
    await docked(s, [4, 3, 2]);
    assert.deepEqual(pinWrites(api).slice(1), [{ project_id: 4, pinned: true }]);

    // An old list someone emptied on purpose stays empty.
    const emptiedAPI = new API();
    const emptied = await session({ api: emptiedAPI, localPins: { 1: [] } });
    await docked(emptied, []);
    await settle(emptied);
    await emptied.aside.getByText("No projects pinned.", { exact: true }).waitFor();
    assert.deepEqual(pinWrites(emptiedAPI), [{ import_ids: [] }]);
    assert.deepEqual(emptiedAPI.dockPins, []);

    // Another account signing in on this device keeps its own first-use dock.
    const otherAPI = new API(); otherAPI.user.id = 2;
    const other = await session({ api: otherAPI, localPins: { 1: [3, 2] } });
    await settle(other);
    await docked(other, [1, 2, 3, 4]);
    assert.deepEqual(pinWrites(otherAPI), []);
    assert.equal(otherAPI.dockPins, null);
  });

  await test("a saved empty dock stays empty until something is pinned", async () => {
    const api = new API(); api.dockPins = [];
    const s = await session({ api, route: "/ONE/issues", localPins: { 1: [1, 2] } }); const { page, panel } = s;
    await settle(s);
    await docked(s, [], "Saved empty is not first use, and this browser's old copy doesn't refill it");
    assert.deepEqual(pinWrites(api), []);
    await browse(s, "strip");
    assert.equal(await domTree(page), api.describe(), "Every project is still in the browser");
    await panel.getByRole("button", { name: "Pin Two to dock", exact: true }).click();
    await docked(s, [2]);
    // Unpinning the last one empties it again, rather than restoring the default four.
    await panel.getByRole("button", { name: "Unpin Two from dock", exact: true }).click();
    await docked(s, []);
    await dismiss(s);
    await settle(s);
    assert.deepEqual(api.dockPins, []);
    await page.reload(); await ready(page); await settle(s);
    await docked(s, []);
    assert.deepEqual(pinWrites(api), [{ project_id: 2, pinned: true }, { project_id: 2, pinned: false }]);
  });

  await test("a refused pin change leaves the dock as saved and says so", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, panel, api } = s;
    const unpin = panel.getByRole("button", { name: "Unpin Four from dock", exact: true });
    await browse(s, "strip");
    const gate = held(api, "PUT", pinPath, 409);
    await unpin.click();
    await called(api, 1, "PUT", pinPath);
    gate.release();
    await page.getByRole("alert").first().waitFor();
    await settle(s);
    await docked(s, [1, 2, 3, 4], "The refused change doesn't stick");
    await unpin.waitFor();
    assert.equal(api.dockPins, null);
    assert.equal(await page.locator('[role="status"]').filter({ hasText: /^Unpinned Four\b/ }).count(), 0, "An unsaved change is never announced as done");
    // Trying again works.
    await unpin.click();
    await docked(s, [1, 2, 3]);
    await settle(s);
    assert.deepEqual(api.dockPins, [1, 2, 3]);
  });

  await test("a slow pin change outlasts refreshes that read the dock before it landed", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, panel, api } = s;
    const button = (name: string) => panel.getByRole("button", { name, exact: true });
    await browse(s, "strip");
    // A refresh while the change is still on its way reads the old dock.
    const write = held(api, "PUT", pinPath);
    await button("Unpin Four from dock").click();
    await called(api, 1, "PUT", pinPath);
    await page.evaluate(() => (window as any).fixture.refresh());
    await docked(s, [1, 2, 3], "The refresh preserves the pending unpin");
    write.release();
    await settle(s);
    await docked(s, [1, 2, 3]);
    assert.deepEqual(api.dockPins, [1, 2, 3]);

    // A refresh already under way answers, with the dock from before the next
    // change, only after that change has landed.
    const read = held(api, "GET", "/project-groups/layout", 200, true);
    const reads = layoutReads(api);
    const refreshing = page.evaluate(() => (window as any).fixture.refresh());
    await called(api, reads + 1, "GET", "/project-groups/layout");
    await button("Unpin Two from dock").click();
    await page.locator('[role="status"]').filter({ hasText: /^Unpinned Two\b/ }).waitFor({ state: "attached" });
    read.release();
    await refreshing;
    await settle(s);
    await docked(s, [1, 3], "The old read doesn't bring Two back");
    assert.deepEqual(api.dockPins, [1, 3]);
    assert.ok(await panel.isVisible(), "Refreshes and pins are not navigation");
  });

  await test("quick pin changes show at once and save in order", async () => {
    const s = await session({ route: "/ONE/issues" }); const { panel, api } = s;
    const button = (name: string) => panel.getByRole("button", { name, exact: true });
    await browse(s, "strip");
    // The server saves the first change but its answer is delayed.
    const first = held(api, "PUT", pinPath, 200, true);
    await button("Unpin Two from dock").click();
    await called(api, 1, "PUT", pinPath);
    await button("Unpin Four from dock").click();
    await docked(s, [1, 3]);
    assert.deepEqual(pinWrites(api), [{ project_id: 2, pinned: false }]);
    first.release();
    await called(api, 2, "PUT", pinPath);
    await settle(s);
    await docked(s, [1, 3], "The late answer doesn't bring Four back");
    assert.deepEqual(api.dockPins, [1, 3]);
    // The next change starts from what was saved.
    await button("Pin Two to dock").click();
    await docked(s, [2, 1, 3]);
    await settle(s);
    assert.deepEqual(api.dockPins, [2, 1, 3]);
  });

  await test("pins saved on another device arrive with project_groups.changed", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, api } = s;
    await settle(s);
    // Including an emptied dock, which is not first use.
    for (const saved of [[3, 1], []]) {
      api.dockPins = saved;
      const reads = layoutReads(api);
      await realtime(page, "project_groups.changed");
      await called(api, reads + 1, "GET", "/project-groups/layout");
      await settle(s);
      await docked(s, saved);
    }
    assert.deepEqual(pinWrites(api), [], "Following another device writes nothing");
  });

  await test("the phone shows the saved pins and pins from a project's menu", async () => {
    const api = new API(); api.dockPins = [3, 2];
    const s = await session({ api, mobile: true }); const { page } = s;
    const rootPane = page.locator("[data-mobile-root]");
    const pins = rootPane.getByRole("navigation", { name: "Pinned projects", exact: true });
    const pinned = () => pins.getByRole("link").evaluateAll(els => els.map(el => el.getAttribute("title")));
    await page.getByRole("button", { name: "Open navigation: Home", exact: true }).click();
    await pins.getByRole("link").first().waitFor();
    assert.deepEqual(await pinned(), [longName, "Two"]);
    await rootPane.getByRole("button", { name: "Actions for One", exact: true }).click();
    await menuItem(page, "Pin to dock").click();
    await pins.getByRole("link", { name: "One (ONE)", exact: true }).waitFor();
    assert.deepEqual(await pinned(), ["One", longName, "Two"]);
    await settle(s);
    assert.deepEqual(pinWrites(api), [{ project_id: 1, pinned: true }]);
    assert.deepEqual(api.dockPins, [1, 3, 2]);
  });

  await test("dock selection and readable accents in both themes", async () => {
    const s = await session({ route: "/ONE/issues/ONE-1" });
    await s.dock.getByRole("button", { name: "Recent issues", exact: true }).click();
    await attr(s.dock.locator('[data-dock-leaf="issues"][aria-current="page"]'), "aria-current", "page");
    await checkSidebarContrast(s.page, shotDir);
  });

  await test("selected account metadata remains readable across accents", async () => {
    const s = await session({ route: "/settings" });
    await attr(s.dock.locator("[data-dock-account]"), "aria-current", "page");
    const measurements = [];
    for (const theme of ["light", "dark"]) for (const accent of accents) {
      await appearance(s.page, theme, accent);
      const result = { theme, accent, ...await sidebarContrast(s.page, "aside.desktop-sidebar") };
      measurements.push(result);
      assert.ok(result.minimumText >= 4.5, JSON.stringify(result));
    }
    await Bun.write(resolve(shotDir, "sidebar-account-contrast.json"), JSON.stringify(measurements, null, 2));
  });

  if (process.env.E2E_VISUAL === "1") await test("desktop visual matrix", async () => {
    const api = new API();
    api.projects[0].emoji = "🦎";
    api.projects[1].emoji = "lucide:Terminal";
    const s = await session({ api, route: "/ONE/issues" });
    await s.dock.getByRole("button", { name: "Recent issues", exact: true }).click();
    await desktopScreenshots(s.page, shotDir, [SIDEBAR_MIN_WIDTH, SIDEBAR_DEFAULT_WIDTH, 360]);
  });

  await test("mobile visual grammar contrast and touch targets", async () => {
    const api = new API();
    api.projects[0].emoji = "🦎";
    api.projects[1].emoji = "lucide:Terminal";
    const s = await session({ api, mobile: true, route: "/ONE/issues" });
    await mobileVisualChecks(s.page, shotDir, process.env.E2E_VISUAL === "1");
  });

  await test("direct link reveal and deliberate collapse survives revalidation", async () => {
    const s = await session({ route: "/ONE/issues/ONE-1", collapsed: [11, 12] });
    const { page, panel } = s;
    await browse(s);
    await attr(panel.locator("#group-11"), "hidden", null);
    await attr(panel.locator("#group-12"), "hidden", "");
    // Revealing opens the way to the project, not its list of views.
    await attr(panel.locator("#project-nav-1"), "hidden", "");
    assert.ok(await inView(s, panel.locator('[data-sidebar-project="1"]')), "The current project shows when the browser opens");
    await panel.getByRole("button", { name: "Work", exact: true }).click();
    await dismiss(s);
    await routeTo(page, "/ONE/pages");
    await page.evaluate(() => (window as any).fixture.refresh());
    await settle(s);
    await browse(s);
    await attr(panel.locator("#group-11"), "hidden", "");
    const current = panel.getByRole("button", { name: "Current: One", exact: true });
    assert.ok(await current.isVisible());
    assert.ok((await storedCollapsed(page)).includes(11));
    // "Current" opens the way again.
    await current.click();
    await attr(panel.locator("#group-11"), "hidden", null);
    assert.ok(await inView(s, panel.locator('[data-sidebar-project="1"]')));
    await panel.getByRole("button", { name: "Work", exact: true }).click();
    await dismiss(s);
    // A document reload is a new direct entry, unlike data revalidation.
    await page.reload(); await ready(page);
    await browse(s);
    await attr(panel.locator("#group-11"), "hidden", null);
  });

  await test("failed initial groups recover and reveal the active project exactly once", async () => {
    const api = new API();
    // Every startup read fails until explicitly recovered. Layout currently has
    // multiple initial refresh callers; do not depend on their count or order.
    api.failingGets.add("/project-groups/layout");
    const s = await session({ api, route: "/ONE/issues/ONE-1", collapsed: [11, 12] });
    const { page, panel } = s;
    await settle(s);
    await browse(s);
    assert.ok(await panel.locator('a[title="One"]').isVisible(), "Projects loaded despite failed groups");
    assert.equal(await panel.locator("#group-11").count(), 0);
    await attr(panel.locator("#project-nav-1"), "hidden", "");
    assert.deepEqual(await storedCollapsed(page), [11, 12], "Failed membership read must not consume route reveal");
    await dismiss(s);

    api.failingGets.delete("/project-groups/layout");
    const gate = held(api, "GET", "/project-groups/layout");
    const count = api.calls.filter(c => c.path === "/project-groups/layout").length;
    const recovering = page.evaluate(() => (window as any).fixture.refresh());
    await called(api, count + 1, "GET", "/project-groups/layout");
    assert.deepEqual(await storedCollapsed(page), [11, 12], "Wait for recovered membership, not just project success");
    gate.release(); await recovering;
    await settle(s);
    await browse(s);
    await attr(panel.locator("#group-11"), "hidden", null);
    await attr(panel.locator("#project-nav-1"), "hidden", "");
    await attr(panel.locator("#group-12"), "hidden", "");
    assert.ok(await inView(s, panel.locator('[data-sidebar-project="1"]')));
    assert.deepEqual(await storedCollapsed(page), [12]);

    await panel.getByRole("button", { name: "Work", exact: true }).click();
    await dismiss(s);
    for (const path of ["/ONE/pages", "/ONE/board"]) {
      await routeTo(page, path);
      await page.evaluate(() => (window as any).fixture.refresh());
      await settle(s);
      await browse(s);
      await attr(panel.locator("#group-11"), "hidden", "");
      await attr(panel.locator("#project-nav-1"), "hidden", "");
      assert.ok(await panel.getByRole("button", { name: "Current: One", exact: true }).isVisible(), "Revalidation must not reveal twice");
      await dismiss(s);
    }
    assert.ok((await storedCollapsed(page)).includes(11));
  });

  await test("later failed group snapshot defers newly visible project reveal until recovery", async () => {
    const s = await session();
    const { page, panel, api } = s;
    const group = panel.locator("#group-11");
    const projectNav = panel.locator("#project-nav-5");
    await settle(s);
    // Establish an earlier successful membership snapshot, then collapse through
    // the real UI. This is deliberately not the initial-load failure case above.
    await browse(s, "switch");
    await attr(group, "hidden", null);
    await panel.getByRole("button", { name: "Work", exact: true }).click();
    await attr(group, "hidden", "");
    assert.ok((await storedCollapsed(page)).includes(11));
    await dismiss(s);

    api.projects.push({ ...api.projects[0], id: 5, identifier: "FIVE", name: "Five", sort_order: 4 });
    api.folders.get(11)!.items.push(project(5));
    api.failingGets.add("/project-groups/layout");
    await routeTo(page, "/FIVE/issues");
    await settle(s);
    await browse(s);
    assert.ok(await panel.locator('a[title="Five"]').isVisible(), "New project arrived in the successful project response");
    assert.equal(await group.locator('a[title="Five"]').count(), 0, "Failed group response leaves the older membership snapshot in place");
    await attr(group, "hidden", "");
    await attr(projectNav, "hidden", "");
    await dismiss(s);

    api.failingGets.delete("/project-groups/layout");
    const gate = held(api, "GET", "/project-groups/layout");
    const count = api.calls.filter(c => c.path === "/project-groups/layout").length;
    const recovering = page.evaluate(() => (window as any).fixture.refresh());
    await called(api, count + 1, "GET", "/project-groups/layout");
    assert.ok((await storedCollapsed(page)).includes(11), "Recovery must wait for the current membership response");
    gate.release(); await recovering;
    await settle(s);
    await browse(s);
    await attr(group, "hidden", null);
    await attr(projectNav, "hidden", "");
    assert.ok(await group.locator('a[title="Five"]').isVisible());
    assert.ok(await inView(s, panel.locator('[data-sidebar-project="5"]')));
    // Expanding the project's views is the person's choice, and it lasts.
    await panel.getByRole("button", { name: "Expand Five", exact: true }).click();
    await dismiss(s);

    // Both disclosure states must remain stable across fresh successful snapshots.
    // First keep the automatic reveal open, then respect a deliberate collapse.
    for (const collapsed of [false, true, false]) {
      await browse(s);
      if (collapsed || await group.getAttribute("hidden") !== null) await panel.getByRole("button", { name: "Work", exact: true }).click();
      await dismiss(s);
      await routeTo(page, collapsed ? "/FIVE/pages" : "/FIVE/board");
      await page.evaluate(() => (window as any).fixture.refresh());
      await settle(s);
      await browse(s);
      await attr(group, "hidden", collapsed ? "" : null);
      await attr(projectNav, "hidden", null);
      assert.equal((await storedCollapsed(page)).includes(11), collapsed, "Later snapshots neither re-reveal nor override deliberate disclosure choices");
      await dismiss(s);
    }
  });

  await test("a long project list opens on the current project and respects user scrolling", async () => {
    const api = new API();
    const template = api.projects[0];
    api.arrange([]);
    api.projects = Array.from({ length: 45 }, (_, i) => ({
      ...template, id: i + 1, identifier: `P${i + 1}`, name: `Project ${i + 1}`, sort_order: i,
    }));
    const s = await session({ api });
    const { page, panel } = s;
    const tree = panel.locator(".sidebar-scroll");
    const target = panel.locator('[data-sidebar-project="45"]');
    await settle(s);
    await browse(s, "strip");
    assert.equal(await inView(s, target), false, "Target begins below the visible list");
    assert.equal(await tree.evaluate(el => el.scrollTop), 0);
    await dismiss(s);

    await routeTo(page, "/P45/issues");
    await settle(s);
    await browse(s, "switch");
    const box = (await tree.boundingBox())!;
    const targetBox = (await target.boundingBox())!;
    assert.ok(await inView(s, target), "Opening on a project route shows that project");
    assert.ok(Math.abs(targetBox.y + targetBox.height - box.y - box.height) <= 2, "Nearest scroll aligns the offscreen row to the lower edge");

    // Actual wheel input, not a state setter. Revalidating data while the
    // browser is open must not fight the user's scrolling.
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, -10_000);
    await page.waitForFunction(() => document.querySelector("[data-project-switcher] .sidebar-scroll")!.scrollTop === 0);
    await page.evaluate(() => (window as any).fixture.refresh());
    await settle(s);
    assert.equal(await tree.evaluate(el => el.scrollTop), 0, "Revalidation must not scroll the open browser");
    assert.ok(await panel.isVisible(), "Revalidation is not navigation");
    await dismiss(s);

    await routeTo(page, "/P44/issues");
    await settle(s);
    await browse(s, "switch");
    assert.ok(await tree.evaluate(el => el.scrollTop > 0), "Entering another project reveals it");
    assert.ok(await inView(s, panel.locator('[data-sidebar-project="44"]')));
  });

  await test("a short window keeps the browser and the dock inside the viewport", async () => {
    for (const height of [1000, 640]) {
      const api = new API();
      const template = api.projects[0];
      api.arrange([]);
      api.projects = Array.from({ length: 30 }, (_, i) => ({
        ...template, id: i + 1, identifier: `P${i + 1}`, name: `Project ${i + 1}`, sort_order: i,
      }));
      const s = await session({ api, height });
      const { page, aside, panel } = s;
      await settle(s);
      // Every dock control is on screen without scrolling the page.
      const outside = await aside.locator("[data-dock]").evaluate((dock, height) => [...dock.querySelectorAll<HTMLElement>("a, button")]
        .filter(el => el.getClientRects().length && !el.closest("[data-project-switcher]"))
        .filter(el => {
          // A control inside a scrolling strip only needs to be reachable.
          for (let at = el.parentElement; at && at !== dock; at = at.parentElement)
            if (/auto|scroll/.test(getComputedStyle(at).overflowY) && at.scrollHeight > at.clientHeight) return false;
          const b = el.getBoundingClientRect();
          return b.top < 0 || b.bottom > height;
        }).map(el => el.getAttribute("aria-label") ?? el.textContent?.trim()), height);
      assert.deepEqual(outside, [], `Dock controls off screen at ${height}px`);
      assert.equal(await page.evaluate(() => document.scrollingElement!.scrollTop), 0);

      await browse(s, "strip");
      const box = (await panel.boundingBox())!;
      assert.ok(box.y >= 0 && box.y + box.height <= height + 0.5, `Browser fits a ${height}px window`);
      const tree = panel.locator(".sidebar-scroll");
      assert.ok(await tree.evaluate(el => el.scrollHeight > el.clientHeight), "Only the tree scrolls");
      const last = panel.locator('[data-sidebar-project="30"]');
      const treeBox = (await tree.boundingBox())!;
      await page.mouse.move(treeBox.x + treeBox.width / 2, treeBox.y + treeBox.height / 2);
      await page.mouse.wheel(0, 5_000);
      await page.waitForFunction(() => { const el = document.querySelector("[data-project-switcher] .sidebar-scroll")!; return el.scrollTop + el.clientHeight >= el.scrollHeight - 1; });
      assert.ok(await inView(s, last), "The last project can be reached");
      assert.ok((await last.boundingBox())!.y + (await last.boundingBox())!.height <= height, "and is on screen");
      // Whatever leads the browser (search, actions) stays put while the tree scrolls.
      const lead = panel.locator("input, button").first();
      assert.ok(await lead.isVisible());
      assert.ok((await lead.boundingBox())!.y >= box.y, "Header controls stay in the browser");
      await dismiss(s);
      await healthy(page, api);
    }
  });

  await test("stable destinations and cached recents across slow failed refreshes", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, dock, api } = s;
    assert.equal(await tag(dock.locator('.dock-row[data-dock-view="overview"]')), "A");
    assert.deepEqual(await slugs(dock.locator(".dock-views > [data-dock-group]"), "data-dock-group"), ["issues", "planning", "library"]);
    for (const section of ["issues", "planning", "library"] as const) {
      const group = dock.locator(`.dock-row[data-dock-group="${section}"]`);
      assert.equal(await tag(group), "BUTTON", section);
      assert.equal(await group.getAttribute("data-dock-menu-trigger"), null);
      assert.equal(await group.getAttribute("aria-haspopup"), null);
      assert.equal(await group.getAttribute("aria-expanded"), "true");
      assert.equal(await group.getAttribute("aria-controls"), `dock-group-${section}`);
      assert.match((await group.innerText()).trim(), new RegExp(`^${labels[section]}`));
    }
    // Insights and Conventions are not permanent destinations.
    assert.equal(await dock.locator('[data-dock-view="insights"], [data-dock-view="conventions"], a[href="#/ONE/insights"], a[href="#/ONE/conventions"]').count(), 0);
    // Each view's records count toward the destination that owns it.
    const planningGroup = dock.locator('[data-dock-group="planning"]');
    const planningY = (await planningGroup.boundingBox())!.y;
    for (const section of ["issues", "modules", "pages", "plans"]) {
      await routeTo(page, `/ONE/${section}`);
      const toggle = dock.getByRole("button", { name: `Recent ${section}`, exact: true });
      if (await toggle.getAttribute("aria-expanded") !== "true") await toggle.click();
      const recent = page.locator(`#${await toggle.getAttribute("aria-controls")}`);
      await attr(recent, "aria-busy", "false");
      assert.equal(await recent.locator("a").count(), 1);
      const before = await recent.locator("a").allTextContents();
      assert.ok((await toggle.boundingBox())!.y > (await dock.locator('#dock-group-library [data-dock-leaf="activity"]').boundingBox())!.y, "Recents follow the views");
      await attr(dock.locator(`[data-dock-leaf="${section}"][aria-current="page"]`), "aria-current", "page");
      assert.equal(await dock.locator('.dock-views [aria-current="page"]').count(), 1, "One current destination");
      assert.equal((await planningGroup.boundingBox())!.y, planningY);
      const gate = held(api, "GET", `/${section}`, 409);
      await routeTo(page, `/ONE/${section}/${section === "issues" ? "ONE-1" : "10"}`);
      await attr(dock.locator(`[data-dock-leaf="${section}"][aria-current="page"]`), "aria-current", "page");
      await attr(recent, "aria-busy", "true");
      assert.deepEqual(await recent.locator("a").allTextContents(), before);
      gate.release();
      await attr(recent, "aria-busy", "false");
      assert.deepEqual(await recent.locator("a").allTextContents(), before);
      await attr(recent.locator("a").first(), "aria-current", "page");
      assert.equal((await planningGroup.boundingBox())!.y, planningY);
    }
    // Another project never shows the previous project's recents, even while loading.
    const gate = held(api, "GET", "/issues");
    const issueReads = api.calls.filter(c => c.method === "GET" && c.path === "/issues").length;
    await routeTo(page, "/TWO/issues");
    await called(api, issueReads + 1, "GET", "/issues");
    assert.equal(await dock.locator(".recent-link").count(), 0, "No previous-project cache leakage");
    assert.equal(await dock.getByText(longTitle).count(), 0);
    gate.release();
    const toggle = dock.getByRole("button", { name: "Recent issues", exact: true });
    await toggle.waitFor();
    const recent = page.locator(`#${await toggle.getAttribute("aria-controls")}`);
    if (await toggle.getAttribute("aria-expanded") !== "true") await toggle.click();
    await attr(recent, "aria-busy", "false");
    assert.match(await recent.innerText(), /Other project item/);
    assert.match((await dock.locator("[data-dock-switch]").innerText()), /Two/, "The column names the new project");
  });

  await test("long names and titles stay readable inside the dock and browser", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, aside, dock, panel } = s;
    await dock.getByRole("button", { name: "Recent issues", exact: true }).click();
    const recent = dock.locator('.recent-link[href="#/ONE/issues/ONE-1"]');
    await recent.waitFor();
    for (const width of [SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MIN_WIDTH]) {
      await resizeTo(s, width);
      assert.equal((await aside.boundingBox())!.width, width);
      await recent.hover();
      assert.equal(await recent.getAttribute("title"), `ONE-1: ${longTitle}`);
      // Keyboard focus discloses the whole title in place, wrapped, inside the dock.
      await page.keyboard.press("Tab"); await recent.focus();
      assert.equal(await recent.evaluate(el => el.matches(":focus-visible")), true);
      const text = recent.getByText(longTitle, { exact: true });
      const box = (await text.boundingBox())!;
      assert.ok(box.x >= 0 && box.x + box.width <= width, "The focused title stays inside the dock");
      assert.ok(await text.evaluate(el => el.scrollWidth <= el.clientWidth + 1 && getComputedStyle(el).whiteSpace !== "nowrap"), "The focused title wraps without clipping");
      assert.ok(box.height > 24, "and takes more than one line");
      await page.screenshot({ path: resolve(shotDir, width === SIDEBAR_DEFAULT_WIDTH ? "sidebar-desktop-default.png" : "sidebar-desktop-narrow.png") });

      await browse(s, "strip");
      const project = panel.locator("a[title]").filter({ hasText: longName });
      await project.hover();
      assert.equal(await project.getAttribute("title"), longName);
      const actions = panel.getByRole("button", { name: `Actions for ${longName}`, exact: true });
      await actions.focus();
      assert.equal(await actions.evaluate(el => getComputedStyle(el).opacity), "1");
      const panelBox = (await panel.boundingBox())!;
      const actionBox = (await actions.boundingBox())!;
      assert.ok(actionBox.x + actionBox.width <= panelBox.x + panelBox.width, "Long project preserves visible actions");
      assert.equal(await panel.locator(".sidebar-scroll").evaluate(el => el.scrollWidth <= el.clientWidth), true, "No horizontal browser scroll");
      await dismiss(s);
    }
    assert.equal(await page.evaluate(() => localStorage.getItem("lific:sidebar:width")), String(SIDEBAR_MIN_WIDTH));
    await page.reload(); await ready(page);
    await attr(aside.getByRole("separator", { name: "Resize sidebar" }), "aria-valuenow", String(SIDEBAR_MIN_WIDTH));
  });

  await test("a focused recent does not steal another dock click", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, dock } = s;
    await dock.getByRole("button", { name: "Recent issues", exact: true }).click();
    const recent = dock.locator(".recent-link").first();
    await page.keyboard.press("Tab"); await recent.focus();
    assert.equal(await recent.evaluate(el => el.matches(":focus-visible")), true);
    // Do not blur or force-click: that would conceal the pointer interception.
    const library = dock.locator('.dock-row[data-dock-group="library"]');
    await attr(library, "aria-expanded", "true");
    await library.click(); await attr(library, "aria-expanded", "false");
    await library.click(); await attr(library, "aria-expanded", "true");
    await dock.locator('#dock-group-library [data-dock-leaf="pages"]').click();
    await page.waitForURL("**/#/ONE/pages");
    await dock.locator('a.dock-row[data-dock-view="overview"]').click();
    await page.waitForURL("**/#/ONE/overview");
    await s.aside.locator('[data-dock-project="3"]').click();
    await page.waitForURL("**/#/LONG/overview");
  });

  await test("inline dock groups open by default, mark the current leaf and toggle in place", async () => {
    const s = await session({ route: "/ONE/board" }); const { page, dock } = s;
    const group = (section: Section) => dock.locator(`.dock-row[data-dock-group="${section}"]`);
    const leaves = (section: Section) => dock.locator(`#dock-group-${section} [data-dock-leaf]`);
    await attr(group("issues"), "data-current", "true");
    assert.equal(await group("issues").getAttribute("aria-current"), null, "Expanded parent is not aria-current");
    await attr(dock.locator('#dock-group-issues [data-dock-leaf="board"]'), "aria-current", "page");
    assert.equal(await flyout(page).count(), 0, "Expanded groups never open a flyout");

    for (const section of ["issues", "planning", "library"] as const) {
      await attr(group(section), "aria-expanded", "true");
      await attr(dock.locator(`#dock-group-${section}`), "hidden", null);
      assert.deepEqual(await slugs(leaves(section), "data-dock-leaf"), menus[section]);
      const heights = await leaves(section).evaluateAll(els => els.map(el => el.getBoundingClientRect().height));
      assert.ok(heights.every(h => h >= 34 && h <= 40), `Rows are about 36px: ${heights}`);
    }
    for (const section of ["issues", "library"] as const) {
      assert.deepEqual(await slugs(leaves(section), "href"), menus[section].map(v => `#/ONE/${v}`));
    }
    assert.match((await leaves("issues").first().innerText()).trim(), /^List/);
    const parentBox = (await group("issues").boundingBox())!, childBox = (await dock.locator('#dock-group-issues [data-dock-leaf="issues"]').boundingBox())!;
    assert.ok(childBox.x > parentBox.x + 8, "Children are indented under their group");
    assert.notEqual(await dock.locator("#dock-group-issues").evaluate(el => getComputedStyle(el).borderLeftWidth), "0px", "Children hang off a guide line");
    assert.equal(await dock.locator("#dock-group-issues h1, #dock-group-issues h2, #dock-group-issues h3, #dock-group-issues h4, #dock-group-issues [role=heading]").count(), 0);

    const graph = dock.locator('#dock-group-issues [data-dock-leaf="graph"]');
    await graph.focus();
    assert.equal(await isFocused(graph), true);
    await page.keyboard.press("Enter");
    await page.waitForURL("**/#/ONE/graph");
    await attr(graph, "aria-current", "page");
    await attr(group("issues"), "data-current", "true");
    assert.equal(await group("issues").getAttribute("aria-current"), null);

    // The current leaf follows deep links, Insights belongs to Overview and
    // Conventions to Pages.
    for (const [route, view, section, leaf] of [
      ["/ONE/issues/ONE-1", "issues", "issues", "issues"],
      ["/ONE/issues/new", "issues", "issues", "issues"],
      ["/ONE/issues?status=closed", "issues", "issues", "issues"],
      ["/ONE/plans/10", "planning", "planning", "plans"],
      ["/ONE/modules/10", "planning", "planning", "modules"],
      ["/ONE/conventions", "library", "library", "pages"],
      ["/ONE/pages/10", "library", "library", "pages"],
      ["/ONE/activity", "library", "library", "activity"],
      ["/ONE/insights", "overview", null, null],
      ["/ONE/overview", "overview", null, null],
    ] as const) {
      await routeTo(page, route);
      assert.equal(await dock.locator('.dock-views [aria-current="page"]').count(), 1, route);
      if (section === null) {
        await attr(dock.locator('.dock-row[data-dock-view="overview"]'), "aria-current", "page");
        assert.equal(await dock.locator('.dock-views [data-current]').count(), 0, route);
      } else {
        await attr(group(section), "data-current", "true");
        assert.equal(await group(section).getAttribute("aria-current"), null, route);
        await attr(dock.locator(`[data-dock-leaf="${leaf}"]`), "aria-current", "page");
      }
    }

    await routeTo(page, "/ONE/board");
    await group("issues").click();
    await attr(group("issues"), "aria-expanded", "false");
    await attr(group("issues"), "aria-current", "page");
    await attr(group("issues"), "data-current", "true");
    assert.equal(await dock.locator("#dock-group-issues").getAttribute("hidden"), "");
    assert.equal(await leaves("issues").count(), 0, "Collapsed children leave the tab order");
    assert.equal(JSON.parse((await page.evaluate(() => localStorage.getItem("lific:sidebar:groups")!))).includes("issues"), false);
    await page.waitForTimeout(50);
    await attr(group("issues"), "aria-expanded", "false");
    await routeTo(page, "/ONE/graph");
    await attr(group("issues"), "aria-expanded", "true");
    assert.equal(await group("issues").getAttribute("aria-current"), null);
    await attr(group("issues"), "data-current", "true");
    await attr(dock.locator('#dock-group-issues [data-dock-leaf="graph"]'), "aria-current", "page");

    await group("library").click();
    await attr(group("library"), "aria-expanded", "false");
    assert.equal(await dock.locator("#dock-group-library").getAttribute("hidden"), "");
    await page.reload(); await ready(page);
    await attr(group("library"), "aria-expanded", "false");
    await attr(group("issues"), "aria-expanded", "true");
    await attr(group("planning"), "aria-expanded", "true");
    assert.deepEqual(JSON.parse((await page.evaluate(() => localStorage.getItem("lific:sidebar:groups")!))), ["issues", "planning"]);
    await group("library").click();
    await attr(group("library"), "aria-expanded", "true");
    assert.deepEqual(JSON.parse((await page.evaluate(() => localStorage.getItem("lific:sidebar:groups")!))), ["issues", "planning", "library"]);
  });

  await test("inline planning group shows counts, first-create rows only for editors, and recovers a failed read", async () => {
    const api = new API(); api.counts = { plans: 3, modules: 12, features: 0, milestones: 0 };
    const s = await session({ api, route: "/ONE/overview" }); const { page, dock } = s;
    const planning = dock.locator("#dock-group-planning");
    const leaf = (slug: string) => planning.locator(`[data-dock-leaf="${slug}"]`);
    await called(api, 1, "GET", "/projects/1/planning-counts");
    assert.deepEqual(await slugs(planning.locator("[data-dock-leaf]"), "data-dock-leaf"), menus.planning);
    await page.waitForFunction(() => document.querySelector('#dock-group-planning [data-dock-leaf="features"]')?.tagName === "BUTTON");
    for (const [slug, count] of [["plans", "3"], ["modules", "12"]]) {
      assert.equal(await tag(leaf(slug)), "A", slug);
      assert.equal(await leaf(slug).getAttribute("href"), `#/ONE/${slug}`);
      assert.match((await leaf(slug).innerText()).replace(/\s+/g, " "), new RegExp(` ${count}$`), `${slug} shows its total`);
    }
    for (const slug of ["features", "milestones"]) {
      assert.equal(await tag(leaf(slug)), "BUTTON", slug);
      assert.equal(await leaf(slug).getAttribute("aria-expanded"), "false");
      assert.equal(await leaf(slug).getAttribute("aria-controls"), `dock-create-${slug}`);
    }
    await leaf("modules").click();
    await page.waitForURL("**/#/ONE/modules");
    await attr(dock.locator('[data-dock-group="planning"]'), "data-current", "true");
    await attr(dock.locator('#dock-group-planning [data-dock-leaf="modules"]'), "aria-current", "page");
    await routeTo(page, "/ONE/overview");
    assert.equal(await leaf("modules").getAttribute("aria-current"), null);

    // The first-create form opens in place and writes nothing until submitted.
    const writes = () => api.calls.filter(c => c.method !== "GET").length;
    const before = writes();
    await leaf("features").click();
    await attr(leaf("features"), "aria-expanded", "true");
    const form = planning.locator('[data-dock-create="features"]');
    await form.waitFor();
    const input = form.getByRole("textbox");
    await page.waitForFunction(() => !!document.activeElement?.closest('#dock-group-planning [data-dock-create="features"]'));
    await input.fill("Draft feature");
    assert.equal(writes(), before, "Opening and typing never write");
    await form.getByRole("button", { name: "Cancel", exact: true }).click();
    await form.waitFor({ state: "detached" });
    await attr(leaf("features"), "aria-expanded", "false");
    assert.equal(await isFocused(leaf("features")), true, "Cancel returns focus to the create button");
    assert.equal(writes(), before, "Cancelling a draft never writes");
    assert.equal(new URL(page.url()).hash, "#/ONE/overview");

    await leaf("features").click();
    await form.waitFor();
    await form.getByRole("button", { name: "Create", exact: true }).click();
    const error = form.getByRole("alert");
    await error.waitFor();
    assert.match(await error.innerText(), /Name the feature first/);
    assert.equal(writes(), before, "Empty name sends nothing");
    await input.fill("Draft feature");
    api.fail("POST", "/features");
    await form.getByRole("button", { name: "Create", exact: true }).click();
    await error.waitFor();
    assert.match(await error.innerText(), /Fixture rejected this save/);
    assert.equal(writes(), before + 1, "One write for the rejected create");
    assert.equal(new URL(page.url()).hash, "#/ONE/overview");
    await form.getByRole("button", { name: "Create", exact: true }).click();
    await page.waitForURL("**/#/ONE/features/ONE-FEAT-1");
    await called(api, 2, "POST", "/features");
    assert.equal(writes(), before + 2, "The retry makes one successful write");
    assert.equal(await planning.locator('[data-dock-create]').count(), 0, "The form closes after creating");

    // A viewer gets plain links to the read-only lists, no create rows.
    const viewerAPI = new API(); viewerAPI.role = "viewer"; viewerAPI.counts = { plans: 0, modules: 2, features: 0, milestones: 0 };
    const viewer = await session({ api: viewerAPI, route: "/ONE/overview" });
    await called(viewerAPI, 1, "GET", "/projects/1/planning-counts");
    await settle(viewer);
    const viewerPlanning = viewer.dock.locator("#dock-group-planning");
    for (const slug of menus.planning) {
      const item = viewerPlanning.locator(`[data-dock-leaf="${slug}"]`);
      assert.equal(await tag(item), "A", `${slug} is a link for a viewer`);
      assert.equal(await item.getAttribute("href"), `#/ONE/${slug}`);
    }
    await viewerPlanning.locator('[data-dock-leaf="features"]').click();
    await viewer.page.waitForURL("**/#/ONE/features");
    assert.equal(viewerAPI.calls.filter(c => c.method !== "GET").length, 0);

    // A failed count read never pretends the project is empty: every row is
    // still a link, and a retry fetches again.
    const failingAPI = new API(); failingAPI.failingGets.add("/projects/1/planning-counts");
    const failing = await session({ api: failingAPI, route: "/ONE/overview" });
    await called(failingAPI, 1, "GET", "/projects/1/planning-counts");
    const failingPlanning = failing.dock.locator("#dock-group-planning");
    const retry = failingPlanning.getByRole("button", { name: /retry/i });
    await retry.waitFor();
    for (const slug of menus.planning) assert.equal(await tag(failingPlanning.locator(`[data-dock-leaf="${slug}"]`)), "A", `${slug} stays a link`);
    failingAPI.failingGets.delete("/projects/1/planning-counts");
    const reads = failingAPI.calls.filter(c => c.path === "/projects/1/planning-counts").length;
    await retry.click();
    await called(failingAPI, reads + 1, "GET", "/projects/1/planning-counts");
    await failing.page.waitForFunction(() => document.querySelector('#dock-group-planning [data-dock-leaf="features"]')?.tagName === "BUTTON");
    await retry.waitFor({ state: "detached" });
  });

  await test("text-scaled default preserves pixel preference and resize semantics", async () => {
    const { page, aside } = await session({ route: "/settings" });
    const D = SIDEBAR_DEFAULT_WIDTH, M = SIDEBAR_MIN_WIDTH;
    const handle = aside.getByRole("separator", { name: "Resize sidebar" });
    const stored = () => page.evaluate(() => localStorage.getItem("lific:sidebar:width"));
    const width = async (expected: number) => {
      await attr(handle, "aria-valuenow", String(expected));
      assert.ok(Math.abs((await aside.boundingBox())!.width - expected) < 0.02, "ARIA reports the rendered CSS-pixel width");
    };
    const scale = async (name: string) => { await page.getByRole("button", { name, exact: true }).click(); };
    await width(D);
    await scale("L"); await width(D * 1.125);
    await attr(handle, "aria-valuemin", String(M * 1.125));
    await scale("S"); await width(D * 0.9375);
    await scale("M"); await width(D);
    assert.equal(await stored(), null, "Text changes do not create a manual preference");
    await handle.click();
    assert.equal(await stored(), null, "Clicking the resize handle is not a resize");

    // Simulate a pre-upgrade preference, including a load already using Large.
    await scale("L");
    await page.evaluate(() => localStorage.setItem("lific:sidebar:width", "330"));
    await page.reload(); await width(330);
    await scale("S"); await width(330);
    await scale("M"); await width(330);
    assert.equal(await stored(), "330");

    const narrow = M + 10;
    await page.evaluate(n => localStorage.setItem("lific:sidebar:width", String(n)), narrow);
    await page.reload(); await width(narrow);
    await scale("L"); await width(M * 1.125);
    assert.equal(await stored(), String(narrow), "Temporary minimum does not overwrite the saved width");
    await page.reload(); await width(M * 1.125);
    await scale("M"); await width(narrow);
    await scale("L"); await width(M * 1.125);
    await handle.focus(); await page.keyboard.press("ArrowRight"); await width(M * 1.125 + 10);
    assert.equal(await stored(), String(M * 1.125 + 10), "Keyboard resize is still ten physical pixels");

    const box = (await handle.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + 100);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2 + 37, box.y + 100);
    await width(M * 1.125 + 47);
    assert.equal(await stored(), String(M * 1.125 + 10), "Dragging does not persist until release");
    await page.mouse.up();
    assert.equal(await stored(), String(M * 1.125 + 47));
    await page.reload(); await width(M * 1.125 + 47);
    await handle.dblclick(); await width(D * 1.125);
    assert.equal(await stored(), null, "Reset resumes the proportional default");

    await aside.getByRole("button", { name: "Collapse sidebar", exact: true }).click();
    await scale("M");
    await aside.getByRole("button", { name: "Expand sidebar", exact: true }).click();
    await width(D);
    assert.equal(await stored(), null);
  });

  await test("workspace counts and the collapsed icon strip", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, aside, dock } = s;
    const inbox = dock.locator('a[data-dock-workspace="inbox"]');
    await attr(inbox, "aria-label", "Inbox, 2");
    await attr(dock.locator('a[data-dock-workspace="assigned"]'), "aria-label", "Assigned to me, 1");
    await attr(dock.locator('a[data-dock-workspace="agents"]'), "aria-label", "Agent activity, 3");
    await inbox.click(); await page.waitForURL("**/#/inbox");
    await attr(inbox, "aria-current", "page");
    // Outside a project the column lists the workspace with its counts.
    const rows = dock.getByRole("navigation", { name: "Workspace", exact: true });
    await attr(rows.getByRole("link", { name: /^Inbox/ }), "aria-current", "page");
    assert.equal((await rows.getByRole("link", { name: /^Inbox/ }).locator(".sidebar-count").innerText()).trim(), "2");

    await aside.getByRole("button", { name: "Collapse sidebar", exact: true }).click();
    assert.ok(Math.abs((await aside.boundingBox())!.width - 56) < 1, "Strip is 3.5rem wide");
    assert.equal(await aside.getByRole("separator", { name: "Resize sidebar" }).count(), 0, "No resize handle on the strip");
    await attr(dock.getByRole("link", { name: "Inbox, 2", exact: true }), "aria-current", "page");
    const assigned = dock.getByRole("link", { name: "Assigned to me, 1", exact: true });
    await assigned.hover();
    await page.getByRole("tooltip").filter({ hasText: "Assigned to me" }).waitFor();
    await assigned.click(); await page.waitForURL("**/#/assigned");
    await page.getByRole("tooltip").waitFor({ state: "detached" });

    // Collapsed in a project, the same four destinations fold into the strip,
    // and the menus open beside the tile.
    await aside.locator('[data-dock-project="1"]').click();
    await page.waitForURL("**/#/ONE/issues");
    assert.deepEqual(await slugs(dock.locator(".dock-tile[data-dock-view]"), "data-dock-view"), [...dockViews, "settings"]);
    await attr(dock.locator('.dock-tile[data-dock-view="issues"]'), "aria-current", "page");
    const planning = dock.locator('.dock-tile[data-dock-menu-trigger="planning"]');
    const menu = await openMenu(page, planning, "planning");
    const tile = (await planning.boundingBox())!, box = (await menu.boundingBox())!;
    assert.ok(box.x >= tile.x + tile.width - 2, "The menu opens beside the strip, not over it");
    assert.ok(box.y < tile.y + tile.height && box.y + box.height > tile.y, "and level with its tile");
    await menu.locator('[data-dock-leaf="modules"]').click();
    await page.waitForURL("**/#/ONE/modules");
    await menuClosed(page, planning);
    await attr(planning, "aria-current", "page");
    await attr(aside.locator('[data-dock-project="1"]'), "aria-current", "true");
    // The browser still opens from the strip.
    await browse(s, "strip");
    assert.equal(await domTree(page), s.api.describe());
    await dismiss(s);

    await page.reload(); await ready(page);
    await aside.getByRole("button", { name: "Expand sidebar", exact: true }).waitFor();
    await page.keyboard.press("Control+\\");
    await aside.getByRole("button", { name: "Collapse sidebar", exact: true }).waitFor();
    assert.equal(await page.evaluate(() => localStorage.getItem("lific:sidebar:collapsed")), "0");
  });

  await test("a long pin list scrolls the strip instead of squashing it", async () => {
    const api = new API();
    for (let i = 5; i <= 30; i++) api.projects.push({ ...api.projects[3], id: i, name: `Project ${i}`, identifier: `P${i}`, sort_order: i });
    api.dockPins = Array.from({ length: 30 }, (_, i) => i + 1);
    const { page, aside } = await session({ api, route: "/inbox" });
    await page.evaluate(() => localStorage.setItem("lific:sidebar:collapsed", "1"));
    await page.reload(); await ready(page);
    const tiles = aside.locator("[data-dock-project]");
    await aside.locator('[data-dock-project="30"]').waitFor({ state: "attached" });
    const heights = await tiles.evaluateAll(els => els.map(el => el.getBoundingClientRect().height));
    assert.ok(heights.length === 30 && heights.every(h => Math.abs(h - heights[0]) < 0.5 && h >= 32), JSON.stringify(heights));
    assert.ok(await tiles.last().evaluate(el => {
      for (let at = el.parentElement; at; at = at.parentElement)
        if (/auto|scroll/.test(getComputedStyle(at).overflowY) && at.scrollHeight > at.clientHeight) return true;
      return false;
    }), "The strip scrolls");
    await tiles.last().scrollIntoViewIfNeeded();
    await tiles.last().click();
    await page.waitForURL("**/#/P30/overview");
  });

  await test("native modified dock and browser links", async () => {
    const s = await session({ route: "/ONE/issues" }); const { page, dock, panel } = s;
    await dock.getByRole("button", { name: "Recent issues", exact: true }).click();
    const links = [s.aside.locator('[data-dock-project="2"]'), dock.locator('a.dock-row[data-dock-view="overview"]'),
      dock.locator(".recent-link").first(), dock.locator("[data-dock-account]")];
    await withNativeLinkDiagnostics(page, async openPopup => {
      const check = async (link: Locator) => {
        const href = await link.getAttribute("href");
        for (const gesture of ["ctrl", "middle"] as const) {
          await openPopup(link, gesture, async popup => {
            // Chromium can announce the new tab while it is still about:blank.
            await ready(popup);
            assert.equal(new URL(popup.url()).hash, href);
            assert.equal(new URL(page.url()).hash, "#/ONE/issues");
            await settle({ page: popup, api: s.api });
          });
        }
      };
      for (const link of links) await check(link);
      const leaf = dock.locator('#dock-group-issues [data-dock-leaf="board"]');
      for (const gesture of ["ctrl", "middle"] as const) {
        await openPopup(leaf, gesture, async popup => {
          await ready(popup);
          assert.equal(new URL(popup.url()).hash, "#/ONE/board");
          assert.equal(new URL(page.url()).hash, "#/ONE/issues");
          await settle({ page: popup, api: s.api });
        });
      }
      await browse(s, "strip");
      await panel.getByRole("button", { name: "Expand One", exact: true }).click();
      await check(panel.locator('a[title="Two"]'));
      await check(panel.locator('#project-nav-1 a[href="#/ONE/board"]'));
      assert.ok(await panel.isVisible(), "A new-tab gesture is not navigation here");
    });
  });

  await test("folder create rename failure retry Cancel Escape", async () => {
    const s = await session(); const { page, panel, api } = s;
    await browse(s, "strip");
    const input = panel.getByRole("textbox", { name: "Folder name", exact: true });
    for (const mode of ["create", "rename"]) {
      const start = async () => {
        if (mode === "create") { const b = panel.getByRole("button", { name: "New folder", exact: true }); await b.focus(); await b.click(); }
        else await action(s, "Actions for folder Work", "Rename");
        await input.waitFor();
      };
      for (const cancel of ["Cancel", "Escape"]) {
        await start(); await input.fill("Discard this draft");
        const before = api.calls.filter(c => c.method !== "GET").length;
        if (cancel === "Escape") await input.press("Escape");
        else await panel.getByRole("button", { name: "Cancel", exact: true }).click();
        await input.waitFor({ state: "hidden" });
        assert.ok(await panel.isVisible(), "Cancelling the name keeps the browser open");
        assert.equal(api.calls.filter(c => c.method !== "GET").length, before);
        const trigger = panel.getByRole("button", { name: mode === "create" ? "New folder" : "Actions for folder Work", exact: true });
        await page.waitForFunction(el => document.activeElement === el, await trigger.elementHandle());
      }
      await start();
      const name = mode === "create" ? "Research" : "Renamed work";
      const path = mode === "create" ? "/project-groups" : "/project-groups/11";
      const method = mode === "create" ? "POST" : "PATCH";
      await input.fill(name); await input.press("Tab");
      assert.equal(await input.inputValue(), name, "Blur must not save or discard");
      const gate = held(api, method, path, 409);
      await panel.getByRole("button", { name: "Save", exact: true }).click();
      await attr(input, "disabled", "");
      assert.equal(await panel.getByRole("button", { name: "Saving…", exact: true }).isDisabled(), true);
      // Escape cannot close the browser under a save in flight.
      await page.keyboard.press("Escape");
      assert.ok(await panel.isVisible());
      gate.release();
      await panel.getByRole("alert").waitFor();
      assert.match(await panel.getByRole("alert").innerText(), /Fixture rejected/);
      assert.equal(await input.inputValue(), name);
      await attr(input, "aria-invalid", "true");
      assert.equal(await input.evaluate(el => document.activeElement === el), true);
      await input.press("Enter"); await input.waitFor({ state: "hidden" });
      await panel.getByRole("button", { name: `Actions for folder ${name}`, exact: true }).waitFor();
      const writes = api.calls.filter(c => c.method === method && c.path === path);
      const body = mode === "create" ? { name, parent_id: null, contains: null } : { name };
      assert.deepEqual(writes.map(c => c.body), [body, body]);
    }
    assert.equal(await domTree(page), api.describe());

    // The dock's create menu starts a folder in the browser too.
    await dismiss(s);
    await s.dock.locator("[data-dock-create]").click();
    await menuItem(page, "New folder").click();
    await panel.waitFor({ state: "visible" });
    await input.waitFor();
    await input.fill("From the dock"); await input.press("Enter"); await input.waitFor({ state: "hidden" });
    await settle(s);
    assert.match(await domTree(page), /From the dock\[\]/);
  });

  await test("menu move up and down payloads, rollback, reload and per-user order", async () => {
    const s = await session(); const { panel, api } = s;
    await browse(s);
    const path = "/project-groups/move";
    let n = 0;
    const cases = [
      { trigger: "Actions for folder Work", name: "Work", down: { item: folder(11), parent_id: null, before: project(4) }, up: { item: folder(11), parent_id: null, before: folder(12) },
        original: `Work[One,Two],Personal[${longName}],Four`, moved: `Personal[${longName}],Work[One,Two],Four` },
      { trigger: "Actions for One", name: "One", down: { item: project(1), parent_id: 11, before: null }, up: { item: project(1), parent_id: 11, before: project(2) },
        original: `Work[One,Two],Personal[${longName}],Four`, moved: `Work[Two,One],Personal[${longName}],Four` },
    ];
    for (const c of cases) {
      await panel.getByRole("button", { name: c.trigger, exact: true }).click();
      assert.equal(await menuItem(s.page, "Move up").isDisabled(), true);
      await s.page.keyboard.press("Escape");
      await action(s, c.trigger, "Move down");
      assert.deepEqual((await called(api, ++n, "PUT", path)).body, c.down);
      await settle(s); assert.equal(await domTree(s.page), c.moved);
      await action(s, c.trigger, "Move up");
      assert.deepEqual((await called(api, ++n, "PUT", path)).body, c.up);
      await settle(s); assert.equal(await domTree(s.page), c.original);
      const gate = held(api, "PUT", path, 409);
      await action(s, c.trigger, "Move down");
      await called(api, ++n, "PUT", path);
      assert.equal(await domTree(s.page), c.moved, "Optimistic order is visible");
      gate.release(); await panel.getByRole("alert").waitFor();
      assert.match(await panel.getByRole("alert").innerText(), new RegExp(`${c.name} wasn't moved: Fixture rejected`));
      assert.equal(await domTree(s.page), c.original, "Failed write rolls visible order back");
    }
    assert.ok(await panel.isVisible(), "Menus and moves keep the browser open");
    await action(s, "Actions for One", "Move down"); await settle(s);
    await s.page.reload(); await ready(s.page); await settle(s);
    await browse(s);
    assert.equal(await domTree(s.page), `Work[Two,One],Personal[${longName}],Four`, "Canonical order reloads from API");
    // The dock's first-use shortcuts follow the person's own order.
    assert.deepEqual(await s.aside.locator("[data-dock-project]").evaluateAll(els => els.map(el => el.getAttribute("data-dock-project"))), ["2", "1", "3", "4"]);
    const otherAPI = new API(); otherAPI.user.id = 2; otherAPI.user.display_name = "Other Operator";
    const other = await session({ api: otherAPI });
    await browse(other);
    assert.equal(await domTree(other.page), `Work[One,Two],Personal[${longName}],Four`);
    assert.equal(otherAPI.calls.filter(c => c.method !== "GET").length, 0);
    // The shared order other users read is never written by the sidebar.
    assert.equal(api.calls.some(c => c.method === "PUT" && (/^\/projects\/\d+$/.test(c.path) || c.path === "/projects/reorder")), false,
      "Sidebar order must not touch project records or the global order");
  });

  const folderAPI = () => { const api = new API(); api.projects[2].name = "Long"; return api; };
  const folderShots = process.env.E2E_FOLDER_SHOTS ?? shotDir;

  await test("drag projects and folders in, out, nested, reordered, and reloaded", async () => {
    const api = folderAPI();
    const s = await session({ api }); const { page, panel } = s;
    await settle(s);
    await browse(s);
    assert.equal(await domTree(page), "Work[One,Two],Personal[Long],Four");
    const ghost = page.locator("[data-sidebar-drag-ghost]");
    const indicator = panel.locator(".sidebar-drop-indicator");

    // Into a folder: the heading's middle, shown as a box around it.
    await grab(page, row(s, "project", 4));
    await hoverAt(page, row(s, "folder", 12), "inside");
    await indicator.and(panel.locator("[data-box]")).waitFor();
    assert.equal(await indicator.getAttribute("data-refused"), null);
    assert.match(await ghost.innerText(), /Four/);
    await page.screenshot({ path: resolve(folderShots, "folders-drag-desktop.png") });
    await page.mouse.up();
    assert.deepEqual(await moved(api), { item: project(4), parent_id: 12, before: null });
    await settle(s);
    assert.equal(await domTree(page), "Work[One,Two],Personal[Long,Four]");
    assert.equal(new URL(page.url()).hash, "#/", "A drop is not a click");
    assert.ok(await panel.isVisible(), "A drop keeps the browser open");

    // Reorder inside a folder: before a sibling, a line above it.
    await grab(page, row(s, "project", 2));
    await hoverAt(page, row(s, "project", 1), "before");
    await indicator.waitFor();
    assert.equal(await indicator.getAttribute("data-box"), null);
    await page.mouse.up();
    assert.deepEqual(await moved(api), { item: project(2), parent_id: 11, before: project(1) });
    await settle(s);
    assert.equal(await domTree(page), "Work[Two,One],Personal[Long,Four]");

    // Out to the top level: the empty space under the tree is its end.
    await dragTo(page, row(s, "project", 1), panel.locator("[data-tree-root]"), "below");
    assert.deepEqual(await moved(api), { item: project(1), parent_id: null, before: null });
    await settle(s);
    assert.equal(await domTree(page), "Work[Two],Personal[Long,Four],One");

    // A folder into a folder, carrying its contents.
    await dragTo(page, row(s, "folder", 12), row(s, "folder", 11), "inside");
    assert.deepEqual(await moved(api), { item: folder(12), parent_id: 11, before: null });
    await settle(s);
    assert.equal(await domTree(page), "Work[Two,Personal[Long,Four]],One");
    assert.equal(await domTree(page), api.describe());
    await page.screenshot({ path: resolve(folderShots, "folders-tree-desktop.png") });

    // "After" an open folder's heading is its first slot.
    await dragTo(page, row(s, "project", 1), row(s, "folder", 12), "after");
    assert.deepEqual(await moved(api), { item: project(1), parent_id: 12, before: project(3) });
    await settle(s);
    assert.equal(await domTree(page), "Work[Two,Personal[One,Long,Four]]");

    // Releasing where it started sends nothing.
    const before = moves(api).length;
    await dragTo(page, row(s, "project", 4), row(s, "project", 4), "inside");
    assert.equal(moves(api).length, before);

    await page.reload(); await ready(page); await settle(s);
    await browse(s);
    assert.equal(await domTree(page), "Work[Two,Personal[One,Long,Four]]", "The arrangement reloads from the server");
  });

  await test("dragging folds only the dragged item, cancels on Escape, and springs folders open", async () => {
    const api = folderAPI();
    const s = await session({ api, route: "/ONE/issues", collapsed: [12] }); const { page, panel } = s;
    await settle(s);
    await browse(s);
    const ghost = page.locator("[data-sidebar-drag-ghost]");
    await panel.getByRole("button", { name: "Expand One", exact: true }).click();
    await attr(panel.locator("#project-nav-1"), "hidden", null);
    await attr(panel.locator("#group-12"), "hidden", "");

    // A dragged project leaves its sub-tabs behind; the ghost is one row.
    await grab(page, row(s, "project", 1));
    await attr(panel.locator("#project-nav-1"), "hidden", "");
    assert.ok((await ghost.boundingBox())!.height < 40, "Ghost is one compact row");
    await attr(panel.locator("#group-11"), "hidden", null);
    await page.keyboard.press("Escape");
    await ghost.waitFor({ state: "detached" });
    await page.mouse.up();
    await attr(panel.locator("#project-nav-1"), "hidden", null);
    assert.equal(moves(api).length, 0, "Escape cancels without saving");
    assert.equal(new URL(page.url()).hash, "#/ONE/issues", "The release after a drag is not a click");
    assert.ok(await panel.isVisible(), "Escape during a drag cancels only the drag");

    // A dragged folder folds its own contents away, then restores them.
    await grab(page, row(s, "folder", 11));
    await attr(panel.locator("#group-11"), "hidden", "");
    await page.keyboard.press("Escape"); await page.mouse.up();
    await attr(panel.locator("#group-11"), "hidden", null);

    // Hovering a closed folder opens it; dropping elsewhere closes it again.
    // (Sub-tabs folded first so no row sits in the auto-scroll edge.)
    await panel.getByRole("button", { name: "Collapse One", exact: true }).click();
    await grab(page, row(s, "project", 4));
    await hoverAt(page, row(s, "folder", 12), "inside");
    await attr(panel.locator("#group-12"), "hidden", null);
    await hoverAt(page, panel.locator("[data-tree-root]"), "below");
    await page.mouse.up();
    await attr(panel.locator("#group-12"), "hidden", "");
    assert.equal(moves(api).length, 0, "Four was already last at the top level");

    // Dropping inside a spring-opened folder keeps the way to it open.
    await grab(page, row(s, "project", 4));
    await hoverAt(page, row(s, "folder", 12), "inside");
    await attr(panel.locator("#group-12"), "hidden", null);
    await hoverAt(page, row(s, "project", 3), "after");
    await page.mouse.up();
    assert.deepEqual(await moved(api), { item: project(4), parent_id: 12, before: null });
    await settle(s);
    await attr(panel.locator("#group-12"), "hidden", null);
    assert.equal(await domTree(page), "Work[One,Two],Personal[Long,Four]");
    assert.deepEqual(await storedCollapsed(page), []);

    // A failed save puts the tree back and says so.
    const gate = held(api, "PUT", "/project-groups/move", 409);
    await dragTo(page, row(s, "project", 4), row(s, "folder", 11), "inside");
    await called(api, 2, "PUT", "/project-groups/move");
    assert.equal(await domTree(page), "Work[One,Two,Four],Personal[Long]", "Optimistic move is visible");
    gate.release();
    await panel.getByRole("alert").filter({ hasText: "Four wasn't moved: Fixture rejected" }).waitFor();
    assert.equal(await domTree(page), "Work[One,Two],Personal[Long,Four]");
  });

  await test("refused drops explain themselves and send nothing", async () => {
    const api = folderAPI();
    api.arrange([["A", 21, [["B", 22, [["C", 23, [["D", 24, [1]]]]]]]], ["E", 25, [["F", 26, [2]]]], 3, 4]);
    const s = await session({ api }); const { page, panel } = s;
    await settle(s);
    await browse(s);
    assert.equal(await domTree(page), "A[B[C[D[One]]]],E[F[Two]],Long,Four");
    const ghost = page.locator("[data-sidebar-drag-ghost]");
    const indicator = panel.locator(".sidebar-drop-indicator");

    // Too deep: E holds a subfolder, so inside C would make 5 levels.
    await grab(page, row(s, "folder", 25));
    await hoverAt(page, row(s, "folder", 23), "inside");
    await indicator.and(panel.locator("[data-refused]")).waitFor();
    assert.match(await ghost.innerText(), /Folders can nest 4 levels deep\. Moving 'E' there would make 5 levels\./);
    await page.screenshot({ path: resolve(folderShots, "folders-refused-desktop.png") });
    await page.mouse.up();
    await page.getByRole("alert").filter({ hasText: "Can't move E there. Folders can nest 4 levels deep." }).waitFor();
    assert.equal(moves(api).length, 0);

    // A folder over its own heading, after leaving it, is "inside itself".
    await grab(page, row(s, "folder", 26));
    await hoverAt(page, row(s, "project", 3), "before");
    await hoverAt(page, row(s, "folder", 26), "inside");
    await indicator.and(panel.locator("[data-refused]")).waitFor();
    assert.match(await ghost.innerText(), /A folder can't go inside itself/);
    await page.mouse.up();
    assert.equal(moves(api).length, 0);

    // F alone fits inside C, at 4 levels.
    await dragTo(page, row(s, "folder", 26), row(s, "folder", 23), "inside");
    assert.deepEqual(await moved(api), { item: folder(26), parent_id: 23, before: null });
    await settle(s);
    assert.equal(await domTree(page), "A[B[C[D[One],F[Two]]]],E[],Long,Four");

    // The menus say the same: no subfolder at the cap, and the picker marks
    // each refused destination with its reason.
    await action(s, "Actions for folder D", "Move to folder…");
    for (const [name, hint] of [["Top level", null], ["C", "Here now"], ["D", "Inside itself"], ["E", null]] as const) {
      const item = menuItem(page, hint ? `${name} ${hint}` : name);
      assert.equal(await item.isDisabled(), !!hint, name);
    }
    await page.screenshot({ path: resolve(folderShots, "folders-picker-desktop.png") });
    await page.keyboard.press("Escape");
    await panel.getByRole("button", { name: "Actions for folder D", exact: true }).click();
    assert.equal(await menuItem(page, "New subfolder 4 levels max").isDisabled(), true);
    await page.keyboard.press("Escape");

    // Four levels still fit the browser beside the narrowest dock without
    // sideways scrolling.
    await page.evaluate(w => localStorage.setItem("lific:sidebar:width", String(w)), SIDEBAR_MIN_WIDTH);
    await page.reload(); await ready(page); await settle(s);
    await browse(s);
    const one = panel.locator('a[title="One"]');
    await page.mouse.move(900, 500);
    assert.ok((await one.locator("span.truncate").boundingBox())!.width >= 24, "A name four levels deep stays readable");
    await one.hover();
    const actions = panel.getByRole("button", { name: "Actions for One", exact: true });
    const box = (await actions.boundingBox())!;
    const panelBox = (await panel.boundingBox())!;
    assert.ok(box.x + box.width <= panelBox.x + panelBox.width, "Deepest project keeps its actions in view");
    assert.equal(await panel.locator(".sidebar-scroll").evaluate(el => el.scrollWidth <= el.clientWidth), true, "No horizontal browser scroll");
    await page.screenshot({ path: resolve(folderShots, "folders-tree-narrow.png") });
  });

  await test("folder buttons and menus create, file, move out and delete", async () => {
    const api = folderAPI();
    const s = await session({ api }); const { page, panel } = s;
    await settle(s);
    await browse(s);
    const input = panel.getByRole("textbox", { name: "Folder name", exact: true });
    const posts = () => api.calls.filter(c => c.method === "POST" && c.path === "/project-groups").map(c => c.body);

    await panel.getByRole("button", { name: "New folder", exact: true }).click();
    await input.fill("Clients"); await input.press("Enter"); await input.waitFor({ state: "hidden" });
    assert.deepEqual(posts().at(-1), { name: "Clients", parent_id: null, contains: null });
    await settle(s);
    assert.equal(await domTree(page), "Work[One,Two],Personal[Long],Clients[],Four");
    assert.ok(await panel.locator("#group-13").getByText("Empty", { exact: true }).isVisible());

    await action(s, "Actions for folder Work", "New subfolder");
    await input.waitFor();
    assert.equal(await panel.locator("#group-11").getByRole("textbox", { name: "Folder name" }).count(), 1, "The name field shows where the folder goes");
    await input.fill("Acme"); await input.press("Enter"); await input.waitFor({ state: "hidden" });
    assert.deepEqual(posts().at(-1), { name: "Acme", parent_id: 11, contains: null });
    await settle(s);
    assert.equal(await domTree(page), "Work[Acme[],One,Two],Personal[Long],Clients[],Four");

    await action(s, "Actions for Four", "Move to folder…");
    assert.equal(await menuItem(page, "Top level Here now").isDisabled(), true);
    await menuItem(page, "Acme").click();
    assert.deepEqual(await moved(api), { item: project(4), parent_id: 14, before: null });
    await settle(s);
    assert.equal(await domTree(page), "Work[Acme[Four],One,Two],Personal[Long],Clients[]");

    await panel.getByRole("button", { name: "Actions for folder Work", exact: true }).click();
    await menuItem(page, "Rename").waitFor();
    await page.screenshot({ path: resolve(folderShots, "folders-menu-desktop.png") });
    await page.keyboard.press("Escape");

    await action(s, "Actions for Four", "Move out of Acme");
    assert.deepEqual(await moved(api), { item: project(4), parent_id: 11, before: project(1) });
    await settle(s);
    assert.equal(await domTree(page), "Work[Acme[],Four,One,Two],Personal[Long],Clients[]");

    // "New folder…" in the picker wraps the item in a new folder where it is.
    await action(s, "Actions for Long", "Move to folder…");
    await menuItem(page, "New folder…").click();
    await panel.locator("#group-12").getByRole("textbox", { name: "Folder name" }).waitFor();
    await input.fill("Archive"); await input.press("Enter"); await input.waitFor({ state: "hidden" });
    assert.deepEqual(posts().at(-1), { name: "Archive", parent_id: 12, contains: project(3) });
    await settle(s);
    assert.equal(await domTree(page), "Work[Acme[],Four,One,Two],Personal[Archive[Long]],Clients[]");

    // Deleting a folder hands its contents to its parent, in its place.
    await action(s, "Actions for folder Personal", "Delete folder");
    await called(api, 1, "DELETE", "/project-groups/12");
    await settle(s);
    assert.equal(await domTree(page), "Work[Acme[],Four,One,Two],Archive[Long],Clients[]");
    assert.ok(await panel.locator('a[title="Long"]').isVisible(), "Deleting never hides a project");
    assert.equal(await domTree(page), api.describe());
    // A project's settings from its menu is navigation, so the browser closes.
    await action(s, "Actions for Long", "Project settings");
    await page.waitForURL("**/#/LONG/settings");
    await panel.waitFor({ state: "hidden" });
  });

  await test("mobile folders nest with counts and move through menus", async () => {
    const api = folderAPI();
    api.arrange([["Work", 11, [1, ["Clients", 13, [2, ["Acme", 14, []]]]]], ["Personal", 12, [3]], 4]);
    const s = await session({ api, mobile: true }); const { page } = s;
    const rootPane = page.locator("[data-mobile-root]");
    await page.getByRole("button", { name: "Open navigation: Home", exact: true }).click();
    await page.waitForFunction(() => new DOMMatrix(getComputedStyle(document.querySelector('[data-mobile-nav]')!).transform).m41 === 0);
    assert.equal(await s.panel.isVisible(), false, "The desktop browser never opens on a phone");
    const work = rootPane.getByRole("button", { name: /^Work/ });
    assert.match((await work.innerText()).replace(/\s+/g, " "), /Work 2/, "Folder counts every project inside it");
    await rootPane.getByText("Empty", { exact: true }).waitFor();
    await page.screenshot({ path: resolve(folderShots, "folders-tree-mobile.png") });
    await rootPane.getByRole("button", { name: "Actions for folder Clients", exact: true }).click();
    await menuItem(page, "New subfolder").waitFor();
    await page.screenshot({ path: resolve(folderShots, "folders-menu-mobile.png") });
    await menuItem(page, "Move to folder…").click();
    for (const name of ["Clients Inside itself", "Acme Inside itself", "Work Here now"]) assert.equal(await menuItem(page, name).isDisabled(), true, name);
    await page.screenshot({ path: resolve(folderShots, "folders-refused-mobile.png") });
    await menuItem(page, "Personal").click();
    assert.deepEqual((await called(api, 1, "PUT", "/project-groups/move")).body, { item: folder(13), parent_id: 12, before: null });
    await settle(s);
    assert.equal(api.describe(), "Work[One],Personal[Long,Clients[Two,Acme[]]],Four");
    await rootPane.getByRole("button", { name: "Actions for folder Clients", exact: true }).waitFor();
  });

  await test("Settings identity and theme share live shell state", async () => {
    const s = await session(); const { page, dock } = s;
    const identity = dock.locator("[data-dock-account]");
    assert.equal((await identity.innerText()).trim(), "SO");
    await identity.click(); await page.waitForURL("**/#/settings");
    await page.getByLabel("Display name", { exact: true }).fill("Updated Operator");
    await page.getByRole("button", { name: "Save changes", exact: true }).click();
    await identity.filter({ hasText: "UO" }).waitFor();
    await identity.hover();
    await page.getByRole("tooltip").filter({ hasText: "Updated Operator" }).waitFor();
    await page.mouse.move(900, 600);
    await page.getByRole("button", { name: "Dark", exact: true }).click();
    await dock.getByRole("button", { name: "Choose theme, current: dark", exact: true }).waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.classList.contains("dark")), true);
    const theme = dock.getByRole("button", { name: "Choose theme, current: dark", exact: true });
    await theme.click();
    await menuItem(page, "Light").click();
    assert.equal(await page.evaluate(() => localStorage.getItem("lific_theme")), "light");
    assert.ok((await page.getByRole("button", { name: "Light", exact: true }).getAttribute("class"))?.includes("bg-[var(--surface)]"));
    await page.reload(); await ready(page);
    await identity.filter({ hasText: "UO" }).waitFor();
    await dock.getByRole("button", { name: "Choose theme, current: light", exact: true }).waitFor();
  });

  await test("real Layout mobile menus, dock tabs, history and palette suppression", async () => {
    const s = await session({ mobile: true }); const { page } = s;
    const depth = (n: number) => page.waitForFunction(n => history.state?.lificMobileNav?.depth === n, n);
    const rootPane = page.locator("[data-mobile-root]");
    const projectPane = page.locator("[data-mobile-project]");
    const tabs = page.locator("[data-mobile-dock]");
    const open = async () => { await page.getByRole("button", { name: /^Open navigation: .+/ }).click(); await depth(1); };
    const closed = () => page.waitForFunction(() => !(window as any).fixture.mobile());
    assert.ok(await tabs.isVisible(), "The thumb dock shows on a phone");
    assert.equal(await page.locator("aside.desktop-sidebar").isVisible(), false, "The desktop dock does not");
    await open();
    assert.equal(await page.locator("main").evaluate(el => !!el.closest("[inert]")), true);
    for (const key of ["Control+k", "Control+p", "Meta+k", "Meta+p"]) await page.keyboard.press(key);
    assert.equal(await page.evaluate(() => (window as any).fixture.palette()), false);
    await rootPane.getByRole("button", { name: "Open One navigation", exact: true }).click(); await depth(2);
    // A project's drilldown: Overview first and direct, then each menu's
    // leaves under its own heading. No Insights or Conventions duplicates.
    const projectLinks = projectPane.locator("nav a");
    assert.deepEqual(await slugs(projectLinks, "href"), ["overview", ...menus.issues, "plans", "modules", ...menus.library].map(v => `#/ONE/${v}`));
    assert.equal(await projectLinks.first().evaluate(el => !el.closest("section, [role=group]")), true, "Overview stands alone");
    for (const section of ["issues", "planning", "library"] as const) {
      const group = projectPane.getByRole("region", { name: labels[section], exact: true });
      const expected = section === "planning" ? ["plans", "modules"] : menus[section];
      assert.deepEqual(await slugs(group.locator("a"), "href"), expected.map(v => `#/ONE/${v}`), section);
    }
    assert.equal(await projectPane.getByRole("link", { name: "List", exact: true }).getAttribute("href"), "#/ONE/issues");
    await page.goBack(); await depth(1);
    await page.goForward(); await depth(2);
    await projectPane.getByRole("link", { name: "Board", exact: true }).click();
    await page.waitForURL("**/#/ONE/board"); await closed();
    await page.goBack(); await depth(0);
    assert.equal(new URL(page.url()).hash, "#/");
    await open();
    await rootPane.getByRole("button", { name: "Actions for One", exact: true }).click();
    await menuItem(page, "Move down").click();
    assert.deepEqual((await called(s.api, 1, "PUT", "/project-groups/move")).body, { item: project(1), parent_id: 11, before: null });
    await rootPane.getByRole("button", { name: "Actions for folder Work", exact: true }).click();
    await menuItem(page, "Rename").waitFor();
    await page.keyboard.press("Escape"); await depth(1);
    await rootPane.getByRole("button", { name: "New project or folder", exact: true }).click();
    await menuItem(page, "New project").click();
    await page.waitForURL("**/#/projects/new"); await closed();
    await page.goBack(); await depth(0);
    await open();
    await page.waitForFunction(() => new DOMMatrix(getComputedStyle(document.querySelector('[data-mobile-nav]')!).transform).m41 === 0);
    await page.screenshot({ path: resolve(shotDir, "sidebar-mobile.png") });
    await page.keyboard.press("Escape"); await depth(0); await closed();
    await page.keyboard.press("Control+k");
    await page.waitForFunction(() => (window as any).fixture.palette());
    await page.keyboard.press("Escape");

    // The thumb dock: Projects opens the navigator; in a project, Overview
    // goes there and the other three open their menu above the tab.
    await tabs.locator('[data-dock-tab="projects"]').click(); await depth(1);
    await attr(tabs.locator('[data-dock-tab="projects"]'), "aria-expanded", "true");
    await rootPane.getByRole("button", { name: "Open Two navigation", exact: true }).waitFor();
    await page.keyboard.press("Escape"); await depth(0); await closed();
    await routeTo(page, "/ONE/board");
    const tab = (id: string) => tabs.locator(`[data-dock-tab="${id}"]`);
    assert.deepEqual(await slugs(tabs.locator("[data-dock-tab]"), "data-dock-tab"), ["projects", ...dockViews]);
    assert.equal(await tabs.locator('[data-dock-tab="more"]').count(), 0, "More is gone");
    await attr(tab("issues"), "aria-current", "page");
    assert.notEqual(await tab("issues").getAttribute("data-selected"), null, "Board selects the Issues tab");
    for (const section of ["issues", "planning", "library"]) {
      assert.equal(await tab(section).getAttribute("data-dock-menu-trigger"), section);
      assert.equal(await tab(section).getAttribute("aria-haspopup"), "menu");
    }
    // Project settings stay one tap away, in the header.
    assert.ok(await page.locator('[data-mobile-header] a[href="#/ONE/settings"]').isVisible(), "Project settings from the phone header");
    await tab("overview").click();
    await page.waitForURL("**/#/ONE/overview");
    await attr(tab("overview"), "aria-current", "page");
    assert.equal(await tab("issues").getAttribute("aria-current"), null);

    // A menu sits just above its tab, inside the screen, with touch-size rows.
    const issues = await openMenu(page, tab("issues"), "issues");
    const t = (await tab("issues").boundingBox())!, m = (await issues.boundingBox())!;
    assert.ok(m.y + m.height <= t.y + 1 && m.y + m.height >= t.y - 24, `Just above the tab: ${JSON.stringify({ t, m })}`);
    assert.ok(m.x >= 0 && m.x + m.width <= 390, "Clamped to the screen");
    const rows = await issues.locator("[data-dock-leaf]").evaluateAll(els => els.map(el => el.getBoundingClientRect().height));
    assert.ok(rows.every(h => h >= 44 && h <= 50), `Touch rows are 46 to 48px: ${rows}`);
    assert.deepEqual(await currentLeaves(issues), []);
    // Back closes the flyout and cancels the traversal. Wait for the
    // dismissal, not a page load: this action must not navigate.
    await page.evaluate(() => history.back());
    await menuClosed(page, tab("issues"));
    assert.equal(new URL(page.url()).hash, "#/ONE/overview");
    // Choosing a leaf goes there; Back then returns to the page before it.
    await (await openMenu(page, tab("issues"), "issues")).locator('[data-dock-leaf="board"]').click();
    await page.waitForURL("**/#/ONE/board"); await menuClosed(page, tab("issues"));
    await attr(tab("issues"), "aria-current", "page");
    await page.goBack(); await page.waitForURL("**/#/ONE/overview");
    assert.equal(await flyout(page).count() === 0 || !await flyout(page).isVisible(), true, "Back does not reopen a menu");
    // Another tab switches menus; Projects and a tap elsewhere close it.
    await openMenu(page, tab("planning"), "planning");
    await openMenu(page, tab("library"), "library");
    await flyout(page, "planning").waitFor({ state: "hidden" });
    await tab("projects").click(); await depth(1);
    await menuClosed(page, tab("library"));
    await page.keyboard.press("Escape"); await depth(0); await closed();
    await openMenu(page, tab("library"), "library");
    await page.mouse.click(200, 300); await menuClosed(page, tab("library"));
    assert.equal(new URL(page.url()).hash, "#/ONE/overview");
    await (await openMenu(page, tab("library"), "library")).locator('[data-dock-leaf="pages"]').click();
    await page.waitForURL("**/#/ONE/pages"); await menuClosed(page, tab("library"));
    await attr(tab("library"), "aria-current", "page");
  });

  await test("a 320px phone keeps every dock menu on screen", async () => {
    const s = await session({ mobile: true, width: 320, height: 640, route: "/ONE/issues" }); const { page } = s;
    for (const section of ["issues", "planning", "library"] as const) {
      const trigger = page.locator(`[data-mobile-dock] [data-dock-tab="${section}"]`);
      const menu = await openMenu(page, trigger, section);
      const box = (await menu.boundingBox())!;
      assert.ok(box.x >= 0 && box.x + box.width <= 320 && box.y >= 0, `${section} menu on screen: ${JSON.stringify(box)}`);
      assert.ok(await menu.evaluate(el => el.scrollWidth <= el.clientWidth + 1), "No sideways scroll");
      await page.keyboard.press("Escape"); await menuClosed(page, trigger);
    }
  });

  console.log(`Sidebar: ${passed} passed, ${failures.length} failed. Screenshots: ${shotDir}`);
  if (failures.length) process.exitCode = 1;
} finally {
  for (const gate of allGates) gate.release();
  await browser!?.close();
  await server.close();
  clearTimeout(deadline);
}
