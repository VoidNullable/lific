/** LIF-603: dock pins follow the account across addresses.
 *  Run with `bun run dock-pins` after building web/dist and the
 *  server. One server answers as http://127.0.0.1:PORT and as
 *  http://localhost:PORT, two origins with separate cookies and storage, so
 *  only the server can carry pins from one to the other. The 127.0.0.1 tab
 *  hears of changes over its realtime socket. The localhost tab has no
 *  socket, so it learns of them when it regains focus or reloads. */
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Browser, type Page, type WebSocket } from "playwright";
import { ADMIN, PASSWORD, startFixture, type Fixture } from "./dock-fixture";

interface Project { id: number; identifier: string; name: string }
type Item = { kind: "project" | "folder"; id: number };
interface Layout { root: Item[]; groups: { id: number; items: Item[] }[]; dock_pins: number[] | null }
type Api = <T = unknown>(method: string, path: string, body?: unknown) => Promise<T>;
interface Tab { page: Page; host: string; live(): Promise<void> }

const errors: string[] = [];
const tags = new Map<number, string>();
const show = (ids: number[]) => ids.map((id) => tags.get(id) ?? `#${id}`);
// Where older versions kept an account's pins, separately at each origin.
const legacyKey = (user: number) => `lific:dock:${user}:pins`;

function client(base: string, token: string): Api {
  return async (method, path, body) => {
    const res = await fetch(`${base}/api${path}`, {
      method,
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const text = await res.text();
    assert.ok(res.ok, `${method} ${path}: ${res.status} ${text}`);
    return text ? JSON.parse(text) : null;
  };
}

/** A session of its own, as another device or address would have. */
async function login(base: string, identity: string): Promise<string> {
  const res = await fetch(`${base}/api/auth/login`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ identity, password: PASSWORD }),
  });
  assert.ok(res.ok, `login ${identity}: ${res.status}`);
  const token = res.headers.getSetCookie().map((c) => /^lific_token=([^;]+)/.exec(c)?.[1]).find(Boolean);
  assert.ok(token, `login ${identity}: no session cookie`);
  return token;
}

/** Projects in sidebar order, folders depth-first. Until an account chooses
 *  pins, its dock shows the first four. */
function sidebarOrder(layout: Layout): number[] {
  const folders = new Map(layout.groups.map((g) => [g.id, g.items]));
  const walk = (items: Item[]): number[] =>
    items.flatMap((item) => (item.kind === "project" ? [item.id] : walk(folders.get(item.id) ?? [])));
  return walk(layout.root);
}

async function until(check: () => boolean | Promise<boolean>, what: string) {
  const deadline = Date.now() + 10_000;
  while (!(await check())) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await Bun.sleep(100);
  }
}

async function expectAccount(api: Api, want: number[] | null, what: string) {
  const got = (await api<Layout>("GET", "/project-groups/layout")).dock_pins;
  assert.deepEqual(got && show(got), want && show(want), what);
}

/** A signed-in tab in a browser profile of its own. `legacy` is what an
 *  older version left in this origin's storage for one account. */
async function open(browser: Browser, origin: string, token: string,
  { legacy, realtime = true }: { legacy?: [user: number, pins: number[]]; realtime?: boolean } = {}): Promise<Tab> {
  const context = await browser.newContext({
    viewport: { width: 1400, height: 850 },
    reducedMotion: "reduce",
    storageState: {
      cookies: [],
      origins: legacy ? [{ origin, localStorage: [{ name: legacyKey(legacy[0]), value: JSON.stringify(legacy[1]) }] }] : [],
    },
  });
  await context.addCookies([{ name: "lific_token", value: token, url: origin, httpOnly: true }]);
  await context.route("https://fonts.googleapis.com/**", (route) => route.fulfill({ contentType: "text/css", body: "" }));
  // A socket the server never sees, like a proxy that drops upgrades.
  if (!realtime) await context.routeWebSocket(/\/api\/events\/ws/, () => {});
  const page = await context.newPage();
  const host = new URL(origin).hostname;
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (e) => errors.push(`${host}: ${e.message}`));
  let socket: { ws: WebSocket; heard: boolean } | null = null;
  page.on("websocket", (ws) => {
    if (!ws.url().includes("/api/events/ws")) return;
    const current = { ws, heard: false };
    socket = current;
    ws.on("framereceived", () => { current.heard = true; });
  });
  await page.goto(`${origin}/`);
  return {
    page,
    host,
    // The server answers a new socket's first request after subscribing it.
    live: () => until(() => socket !== null && socket.heard && !socket.ws.isClosed(), `a live socket at ${host}`),
  };
}

const dockIds = (page: Page) => page.locator("[data-dock] [data-dock-project]")
  .evaluateAll((els) => els.map((el) => Number(el.getAttribute("data-dock-project"))));

/** Wait for the strip's project shortcuts to read `want`, in order. */
async function expectDock(page: Page, want: number[], what: string) {
  assert.ok(want.length, "use expectEmptyDock for an empty dock");
  const shown = await page.waitForFunction((expected) =>
    [...document.querySelectorAll("[data-dock] [data-dock-project]")]
      .map((el) => el.getAttribute("data-dock-project")).join() === expected,
  want.join(), { timeout: 10_000 }).then(() => true, () => false);
  if (!shown) assert.deepEqual(show(await dockIds(page)), show(want), what);
}

const projectBrowser = (page: Page) => page.locator('[data-project-switcher][role="dialog"]');
async function browse(page: Page) {
  await page.locator("[data-dock] [data-dock-browse]").click();
  await projectBrowser(page).waitFor();
  return projectBrowser(page);
}
async function closeBrowser(page: Page) {
  await projectBrowser(page).getByRole("button", { name: "Close projects", exact: true }).click();
  await projectBrowser(page).waitFor({ state: "detached" });
}

/** No shortcuts, and no project marked pinned once the browser lists every
 *  project. An empty strip alone would also pass before anything loads. */
async function expectEmptyDock(page: Page, projects: number, what: string) {
  const panel = await browse(page);
  await page.waitForFunction((n) =>
    document.querySelectorAll("[data-project-switcher] a[data-sidebar-project]").length === n, projects);
  assert.equal(await panel.getByRole("button", { name: /^Unpin .+ from dock$/ }).count(), 0, what);
  assert.deepEqual(show(await dockIds(page)), [], what);
  await closeBrowser(page);
}

const pinWrite = (page: Page) => page.waitForResponse((r) =>
  r.url().endsWith("/api/project-groups/dock-pins") && r.request().method() === "PUT");
async function saved(write: ReturnType<typeof pinWrite>, what: string) {
  const res = await write;
  assert.ok(res.request().headers()["x-lific-expected-user"], `${what}: missing account check`);
  if (res.status() !== 200) assert.fail(`${what}: ${res.status()} ${await res.text()}`);
}

/** The project browser's pin buttons, one saved change at a time. */
async function toggle(page: Page, changes: [Project, boolean][]) {
  const label = (p: Project, pinned: boolean) => pinned ? `Unpin ${p.name} from dock` : `Pin ${p.name} to dock`;
  const panel = await browse(page);
  for (const [project, pin] of changes) {
    const write = pinWrite(page);
    await panel.getByRole("button", { name: label(project, !pin), exact: true }).click();
    await saved(write, `${pin ? "pin" : "unpin"} ${project.identifier}`);
    await panel.getByRole("button", { name: label(project, pin), exact: true }).waitFor();
  }
  await closeBrowser(page);
}

/** The shortcut's own menu. */
async function unpinShortcut(page: Page, project: Project) {
  const write = pinWrite(page);
  await page.locator(`[data-dock] [data-dock-project="${project.id}"]`).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Unpin from dock", exact: true }).click();
  await saved(write, `unpin ${project.identifier} from its shortcut`);
}

/** What a tab does when its window comes back to the front. */
async function refocus(page: Page) {
  const read = page.waitForResponse((r) =>
    r.url().endsWith("/api/project-groups/layout") && r.request().method() === "GET");
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await read;
}

/** Simulate another tab changing the shared cookie and announcing it. The
 * session probe succeeds, but a focus event reaches the new Layout before
 * its own identity check returns. The old profile is still in memory. */
async function switchAccount(page: Page, origin: string, token: string) {
  let requests = 0;
  let release!: () => void;
  const gate = new Promise<void>((done) => { release = done; });
  await page.route("**/api/auth/me", async (route) => {
    if (++requests === 2) await gate;
    await route.continue();
  });
  await page.context().addCookies([{ name: "lific_token", value: token, url: origin, httpOnly: true }]);
  const checking = page.waitForRequest((r) => r.url().endsWith("/api/auth/me") && requests === 1);
  await page.evaluate(() => {
    const channel = new BroadcastChannel("lific:session");
    channel.postMessage("changed");
    channel.close();
  });
  await checking;
  const focus = page.waitForResponse((r) => r.url().includes("/api/issues/attention"));
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await focus;
  release();
}

async function checkNames(page: Page, origin: string, project: Project) {
  await page.goto(`${origin}/#/${project.identifier}/issues`);
  await page.locator("[data-dock-switch]").getByText(project.name).waitFor();
  const panel = await browse(page);
  for (const p of (await panel.locator("a[data-sidebar-project]").evaluateAll((els) => els.map((el) => {
    const [name, identifier] = [el.querySelector(".truncate")!, el.querySelector(".project-identifier")!];
    return {
      id: Number(el.getAttribute("data-sidebar-project")),
      identifier: identifier?.textContent,
      below: name.getBoundingClientRect().bottom <= identifier?.getBoundingClientRect().top + 1,
    };
  })))) assert.deepEqual(p, { id: p.id, identifier: tags.get(p.id), below: true });
  await closeBrowser(page);

  const dock = page.locator("[data-dock]");
  const title = page.locator("[data-dock-menu-title]");
  const sections = { issues: "Issues", planning: "Planning", library: "Library" };
  await page.locator('#dock-group-issues [data-dock-leaf="issues"][aria-current="page"]').waitFor();
  const groupLabels = await dock.locator("[data-dock-group]").allInnerTexts();
  assert.deepEqual(groupLabels.map((x) => x.trim()), Object.values(sections));
  assert.equal(await page.locator("[data-dock-menu]").count(), 0, "Expanded groups are inline, not flyouts");
  await dock.locator('[data-dock-group="library"]').click();
  assert.equal(await dock.locator('[data-dock-group="library"]').getAttribute("aria-expanded"), "false");
  assert.equal(await dock.locator("#dock-group-library [data-dock-leaf]").count(), 0);
  await dock.locator('[data-dock-group="library"]').click();
  assert.equal(await dock.locator('[data-dock-group="library"]').getAttribute("aria-expanded"), "true");
  await dock.getByRole("button", { name: "Collapse sidebar", exact: true }).click();
  for (const [section, label] of Object.entries(sections)) {
    const trigger = dock.locator(`[data-dock-menu-trigger="${section}"]`);
    await trigger.click();
    const menu = page.locator(`[data-dock-menu="${section}"].is-placed`);
    await menu.waitFor();
    assert.deepEqual(await title.allInnerTexts(), [label], `${section} rail menu title`);
    const [t, row] = [(await trigger.boundingBox())!, (await menu.locator("[data-dock-leaf]").first().boundingBox())!];
    assert.ok(Math.abs(t.y + t.height / 2 - row.y - row.height / 2) <= 0.5, `the first ${section} choice lines up with its trigger`);
    await page.keyboard.press("Escape");
    await page.locator(".dock-flyout").waitFor({ state: "detached" });
  }
  await dock.getByRole("button", { name: "Expand sidebar", exact: true }).click();
  console.log("ok   the browser shows each identifier under its name; labels are inline and only rail menus carry a title");
}

async function exercise(browser: Browser, f: Fixture) {
  const ada = client(f.base, f.token);
  for (const [name, identifier] of [["Atlas", "ATL"], ["Beacon", "BEA"], ["Cobalt", "COB"], ["Dune", "DUN"]])
    await ada("POST", "/projects", { name, identifier });
  const projects = await ada<Project[]>("GET", "/projects");
  for (const p of projects) tags.set(p.id, p.identifier);
  const P = Object.fromEntries(projects.map((p) => [p.identifier, p]));
  const { PAY, ATL, COB, DUN } = P;
  const ids = (...list: Project[]) => list.map((p) => p.id);
  const adaId = (await ada<{ id: number }>("GET", "/auth/me")).id;
  // max is a maintainer of PAY, which is published. MAP stays out of his reach.
  const maxToken = await login(f.base, "max");
  const max = client(f.base, maxToken);
  const maxId = (await max<{ id: number }>("GET", "/auth/me")).id;
  for (const p of [ATL, P.BEA, COB, DUN]) await ada("POST", `/projects/${p.id}/members`, { user_id: maxId, role: "viewer" });

  const one = f.base;
  const two = one.replace("127.0.0.1", "localhost");
  assert.notEqual(one, two);

  // Older versions kept pins per origin. The first origin to load after the
  // upgrade saves its copy to the account, and only once.
  await expectAccount(ada, null, "ada has never chosen pins");
  const a = await open(browser, one, f.token, { legacy: [adaId, [COB.id, PAY.id, 9_999, COB.id]] });
  await expectDock(a.page, ids(COB, PAY), "127.0.0.1 keeps its old pins that still exist, once each");
  await until(async () => {
    const pins = (await ada<Layout>("GET", "/project-groups/layout")).dock_pins;
    return pins?.join() === ids(COB, PAY).join();
  }, "127.0.0.1's old pins to reach the account");
  const b = await open(browser, two, await login(f.base, ADMIN), { legacy: [adaId, ids(DUN, ATL)], realtime: false });
  await expectDock(b.page, ids(COB, PAY), "localhost shows the account's pins, not its own old copy");
  await expectAccount(ada, ids(COB, PAY), "localhost's old copy is never imported");
  console.log("ok   the first origin's old pins seed the account once, and the other origin's copy is ignored");

  await toggle(a.page, [[DUN, true]]);
  await expectDock(a.page, ids(DUN, COB, PAY), "a new pin goes first");
  await expectAccount(ada, ids(DUN, COB, PAY), "127.0.0.1's pin is saved to the account");
  assert.deepEqual(show(await dockIds(b.page)), show(ids(COB, PAY)), "without a socket, localhost waits for focus");
  await refocus(b.page);
  await expectDock(b.page, ids(DUN, COB, PAY), "localhost catches up when it regains focus");
  console.log("ok   a pin made at 127.0.0.1 reaches localhost when that window regains focus");

  // localhost misses the next pin, then unpins from its stale dock. Only the
  // project it named changes, so 127.0.0.1's newer pin stays.
  await toggle(a.page, [[ATL, true]]);
  await expectDock(a.page, ids(ATL, DUN, COB, PAY), "a second pin goes first");
  await a.live();
  await unpinShortcut(b.page, COB);
  await expectAccount(ada, ids(ATL, DUN, PAY), "an unpin from a stale dock keeps the pin it never saw");
  await expectDock(a.page, ids(ATL, DUN, PAY), "127.0.0.1 shows localhost's unpin without a reload");
  for (const tab of [a, b]) {
    await tab.page.reload();
    await expectDock(tab.page, ids(ATL, DUN, PAY), `${tab.host} after a reload`);
  }
  console.log("ok   an unpin from a stale localhost dock keeps 127.0.0.1's newer pin, shows there live and survives reloads");

  // An intentionally empty dock wins over both origins' old copies.
  await toggle(a.page, [[ATL, false], [DUN, false], [PAY, false]]);
  await expectAccount(ada, [], "the emptied dock is saved");
  for (const [tab, stale] of [[b, ids(DUN, ATL)], [a, ids(COB, PAY)]] as const) {
    await tab.page.evaluate(({ key, value }) => localStorage.setItem(key, value),
      { key: legacyKey(adaId), value: JSON.stringify(stale) });
    await tab.page.reload();
    await expectEmptyDock(tab.page, projects.length, `${tab.host} keeps the emptied dock`);
  }
  await expectAccount(ada, [], "an old local copy never refills an emptied dock");
  console.log("ok   an emptied dock stays empty after reloads at both origins, whatever they still store");

  // Another account has a dock of its own. max has never chosen pins, so he
  // gets the first four projects he can read, in his sidebar order.
  const layout = await max<Layout>("GET", "/project-groups/layout");
  assert.equal(layout.dock_pins, null);
  assert.ok(sidebarOrder(layout).length > 4, "max can read more projects than the dock's first four");
  const four = sidebarOrder(layout).slice(0, 4);
  const m = await open(browser, one, f.token, { legacy: [adaId, ids(COB, PAY)] });
  await expectEmptyDock(m.page, projects.length, "ada's saved empty dock");
  const imports: string[] = [];
  m.page.on("request", (r) => {
    if (r.url().endsWith("/dock-pins") && "import_ids" in r.postDataJSON()) imports.push(r.postData()!);
  });
  await switchAccount(m.page, one, maxToken);
  await expectDock(m.page, four, "max's first visit shows his first four projects");
  await expectAccount(max, null, "showing the first four saves nothing");
  const [first, ...rest] = four;
  await toggle(m.page, [[projects.find((p) => p.id === first)!, false]]);
  await expectDock(m.page, rest, "max's unpin");
  assert.deepEqual(imports, [], "an early refresh cannot import ada's old pins into max's account");
  await expectAccount(max, rest, "max's first edit keeps the rest of his first four");
  await expectAccount(ada, [], "max's edit leaves ada's dock alone");
  await refocus(a.page);
  await expectEmptyDock(a.page, projects.length, "ada's dock is unchanged by max's edit");
  await checkNames(a.page, one, PAY);
  console.log("ok   another account starts from its own first four projects and edits only its own dock");

  const gone = rest.find((id) => id !== PAY.id)!;
  await ada("DELETE", `/projects/${gone}/members/${maxId}`);
  await m.page.reload();
  const kept = rest.filter((id) => id !== gone);
  await expectDock(m.page, kept, "a project max can no longer read leaves his dock");
  await expectAccount(max, kept, "the account's pins leave out a project max can no longer read");
  assert.deepEqual(errors, []);
  console.log("ok   a pinned project leaves the dock when its reader loses access");
}

const scratch = mkdtempSync(join(tmpdir(), "lific-dock-pins-"));
try {
  const fixture = await startFixture(process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific"), scratch);
  try {
    const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
    try {
      await exercise(browser, fixture);
    } finally {
      await browser.close();
    }
  } catch (error) {
    console.error("--- server log ---\n" + fixture.log().slice(-3000));
    throw error;
  } finally {
    await fixture.stop();
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
