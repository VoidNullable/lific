#!/usr/bin/env bun
/**
 * The Pages tab: folder picker, list, on-demand preview, keyboard,
 * filters, bulk actions and the context menu.
 *
 * Spawns the debug binary against a scratch config + DB, seeds one project
 * through the API (nested folders, pages in every status, a pinned page,
 * labels, and an issue that links one page), signs in, and checks at
 * 1440x900 that:
 *
 *   1. All pages lists every live page once, leaves out archived pages and
 *      shows the pinned page in the strip instead of as a row, with a group
 *      header per folder and Conventions beside the pins;
 *   2. scoping to a folder shows its pages and its subfolder's, and an empty
 *      folder shows the empty state;
 *   3. clicking a row opens it, J moves focus, Space previews and Enter opens;
 *   4. P pins the focused row and it moves to the strip;
 *   5. C opens the composer, Enter creates the page in the scoped folder;
 *   6. F opens the filter, Draft narrows the list and shows a chip, and
 *      removing the chip restores the list;
 *   7. X and the checkbox select two rows, and the bulk bar moves them;
 *   8. the context menu archives a row, which moves it to Archived in the
 *      picker;
 *   9. Archived's Restore brings the page back, and Group by Day edited
 *      puts every page under a day header;
 *  10. Most linked shows link counts and preview includes the backlink;
 *
 * and at 390x844 (touch) that the tab does not scroll sideways and the
 * folder menu opens from the topbar and closes when a folder is picked.
 *
 * Run:  cd e2e && bun pages-list.ts
 * Binary: $LIFIC_BIN, else target/debug/lific (debug rust-embed reads
 * web/dist from disk, so build the web UI first).
 * Screenshots: $SHOTS, else /tmp/opencode/pages-list-e2e.
 */
import { strict as assert } from "node:assert";
import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, existsSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const ROOT = resolve(import.meta.dir, "..");
const BIN = process.env.LIFIC_BIN ?? join(ROOT, "target", "debug", "lific");
const SHOTS = process.env.SHOTS ?? "/tmp/opencode/pages-list-e2e";
const PASSWORD = "pages-list-admin-password-123";
const PROJ = "PRJ";

interface ApiPage {
  id: number;
  identifier: string;
  title: string;
  status: string;
  folder_id: number | null;
  pinned: boolean;
  conventions: boolean;
  labels: string[];
}

interface Seed {
  projectId: number;
  folders: { guides: number; advanced: number; notes: number; later: number };
  pages: Record<string, ApiPage>;
}

function cli(config: string, db: string, args: string[]): string {
  return execFileSync(BIN, ["--config", config, "--db", db, ...args], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
}

function freePort(): Promise<number> {
  return new Promise((res, rej) => {
    const srv = createServer();
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      if (addr && typeof addr === "object") {
        const port = addr.port;
        srv.close(() => res(port));
      } else srv.close(() => rej(new Error("could not allocate a port")));
    });
  });
}

async function waitForServer(url: string, timeoutMs: number): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // not up yet
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`server did not answer at ${url} within ${timeoutMs}ms`);
}

async function api(page: Page, method: string, path: string, body?: unknown): Promise<any> {
  return page.evaluate(
    async ([method, path, body]) => {
      const res = await fetch(`/api${path}`, {
        method,
        headers: { "Content-Type": "application/json" },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${await res.text()}`);
      return res.json();
    },
    [method, path, body] as const,
  );
}

async function signIn(context: BrowserContext, base: string) {
  const page = await context.newPage();
  await page.goto(`${base}/login`, { waitUntil: "load" });
  await page.fill("#login-identity", "ada");
  await page.fill("#login-password", PASSWORD);
  await page.click("button[type=submit]");
  await page.waitForURL((url) => !url.href.includes("login"), { timeout: 15_000 });
  return page;
}

async function shot(page: Page, name: string) {
  // Let fades and transitions settle.
  await page.waitForTimeout(350);
  await page.screenshot({ path: join(SHOTS, `${name}.png`) });
}

async function waitFor<T>(page: Page, read: () => Promise<T>, ok: (v: T) => boolean, what: string): Promise<T> {
  const deadline = Date.now() + 10_000;
  let last = await read();
  while (!ok(last) && Date.now() < deadline) {
    await page.waitForTimeout(100);
    last = await read();
  }
  assert.ok(ok(last), `${what} (last: ${JSON.stringify(last)})`);
  return last;
}

const sorted = (ids: number[]) => [...ids].sort((a, b) => a - b);
const sameSet = (a: number[], b: number[]) => JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));

/** Row ids in the list, in DOM order. */
function rowIds(page: Page): Promise<number[]> {
  return page.$$eval('[data-testid="pages-list"] [data-testid="page-row"]', (els) =>
    els.map((e) => Number(e.getAttribute("data-page-id"))),
  );
}

async function waitForRows(page: Page, expected: number[], what: string) {
  await waitFor(page, () => rowIds(page), (ids) => ids.length === expected.length && sameSet(ids, expected), what);
}

const row = (page: Page, id: number) => page.locator(`[data-testid="pages-list"] [data-testid="page-row"][data-page-id="${id}"]`);

/** A plain click on the row, away from its link and buttons. */
/** Every page title starts where its folder's name starts, the boxes and the
 *  changed dot sit under the chevrons, and nothing in the gutter covers the
 *  title. */
async function assertOneTitleColumn(page: Page, what: string) {
  const at = await page.getByTestId("pages-list").evaluate((list) => {
    const textLeft = (el: Element) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      return range.getBoundingClientRect().left;
    };
    const mid = (el: Element) => { const r = el.getBoundingClientRect(); return r.left + r.width / 2; };
    return {
      names: [...list.querySelectorAll("[data-group] button.truncate")].map((el) => [el.textContent!.trim(), textLeft(el)] as const),
      titles: [...list.querySelectorAll('[data-testid="page-row"] a')].map((el) => [el.textContent!.trim(), textLeft(el)] as const),
      chevrons: [...list.querySelectorAll("[data-group] button.fold > svg")].map(mid),
      boxes: [...list.querySelectorAll('[data-testid="page-row"] [role="checkbox"] > span')].filter((el) => el.getClientRects().length).map(mid),
      dots: [...list.querySelectorAll('[data-testid="page-changed"]')].map(mid),
      links: [...list.querySelectorAll(".quick-links a > span:first-of-type")].slice(0, 1).map(textLeft),
    };
  });
  assert.ok(at.titles.length, `${what}: there are titles to compare`);
  const x = at.titles[0][1];
  for (const [name, left] of [...at.names, ...at.titles]) assert.ok(Math.abs(left - x) < 1, `${what}: "${name}" starts at ${left}, not ${x}`);
  for (const left of at.links) assert.ok(Math.abs(left - x) < 1, `${what}: the first link above the list starts at ${left}, not ${x}`);
  const gutter = [...at.chevrons, ...at.boxes, ...at.dots];
  for (const mid of gutter) assert.ok(Math.abs(mid - gutter[0]) < 1.5 && mid < x - 8, `${what}: gutter marks at ${gutter}, titles at ${x}`);
  return x;
}

async function clickRow(page: Page, id: number, button: "left" | "right" = "left") {
  await row(page, id).click({ button, position: { x: 55, y: 5 } });
}

async function projectPages(page: Page, projectId: number): Promise<ApiPage[]> {
  const all: ApiPage[] = await api(page, "GET", `/pages?project_id=${projectId}`);
  return all.filter((p) => !p.conventions);
}

/** What All pages with no filters should list as rows. */
async function expectedBrowse(page: Page, projectId: number): Promise<number[]> {
  return (await projectPages(page, projectId)).filter((p) => p.status !== "archived" && !p.pinned).map((p) => p.id);
}

/** The Pages tab, scoped to All pages. */
async function openBrowse(page: Page, base: string) {
  await page.goto(`${base}/#/${PROJ}/pages`);
  await page.getByTestId("pages-list").waitFor({ state: "visible", timeout: 15_000 });
  await chooseScope(page, "all");
}

function folderButton(page: Page, id: number) {
  return page.getByTestId("folder-tree").locator(`[data-folder-id="${id}"] > button.name`);
}

async function chooseScope(page: Page, scope: "all" | "drafts" | number) {
  await page.getByTestId("pages-scope").click();
  const target = typeof scope === "number" ? folderButton(page, scope) : page.getByTestId(`${scope}-entry`);
  await target.click();
  await page.getByTestId("folder-tree").waitFor({ state: "hidden" });
}

async function seed(page: Page): Promise<Seed> {
  const projects = await api(page, "GET", "/projects");
  const project = projects.find((p: { identifier: string }) => p.identifier === PROJ);
  assert.ok(project, `project ${PROJ} exists`);
  const pid: number = project.id;

  await api(page, "POST", "/labels", { project_id: pid, name: "spec", color: "#3B82F6" });
  await api(page, "POST", "/labels", { project_id: pid, name: "ops", color: "#EF4444" });

  const folder = async (name: string, parent_id?: number) =>
    (await api(page, "POST", "/folders", { project_id: pid, name, ...(parent_id ? { parent_id } : {}) })).id as number;
  const guides = await folder("Guides");
  const advanced = await folder("Advanced", guides);
  const notes = await folder("Notes");
  const later = await folder("Later");

  const make = async (
    key: string,
    title: string,
    folder_id: number | null,
    status: string,
    extra: { labels?: string[]; pinned?: boolean } = {},
  ): Promise<[string, ApiPage]> => {
    const created: ApiPage = await api(page, "POST", "/pages", {
      project_id: pid,
      title,
      content: `${title} body text for the excerpt.`,
      status: status === "archived" ? "active" : status,
      labels: extra.labels ?? [],
      ...(folder_id != null ? { folder_id } : {}),
    });
    const patch: Record<string, unknown> = {};
    if (status === "archived") patch.status = "archived";
    if (extra.pinned) patch.pinned = true;
    const final = Object.keys(patch).length ? await api(page, "PUT", `/pages/${created.id}`, patch) : created;
    return [key, final];
  };

  const pages = Object.fromEntries([
    await make("started", "Getting started", guides, "active", { labels: ["spec"] }),
    await make("internals", "Deep internals", advanced, "active"),
    await make("outline", "Draft outline", guides, "draft"),
    await make("release", "Release notes", notes, "complete", { labels: ["ops"] }),
    await make("meeting", "Meeting log", null, "draft"),
    await make("old", "Old design", notes, "archived"),
    await make("handbook", "Team handbook", null, "active", { pinned: true }),
    await make("linked", "Linked spec", null, "active", { labels: ["spec"] }),
    await make("scratch", "Scratch ideas", notes, "draft"),
  ]) as Record<string, ApiPage>;
  assert.equal(pages.old.status, "archived");
  assert.equal(pages.handbook.pinned, true);

  await api(page, "POST", "/issues", {
    project_id: pid,
    title: "Follow the spec",
    description: `The rules live in ${pages.linked.identifier}.`,
  });

  return { projectId: pid, folders: { guides, advanced, notes, later }, pages };
}

async function desktop(browser: Browser, base: string, errors: string[]): Promise<Seed> {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await signIn(context, base);
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (err) => errors.push(`desktop: ${err}`));
  const s = await seed(page);
  const P = s.pages;
  const F = s.folders;

  // ── 1. All pages ─────────────────────────────────────────────────────
  await openBrowse(page, base);
  const live = await expectedBrowse(page, s.projectId);
  assert.ok(!live.includes(P.old.id) && !live.includes(P.handbook.id), "the expectation leaves out archived and pinned");
  await waitForRows(page, live, "Browse lists every live, unpinned page");
  const ids = await rowIds(page);
  assert.equal(new Set(ids).size, ids.length, "no page is listed twice");
  assert.equal(await row(page, P.old.id).count(), 0, "the archived page is not a row");
  assert.equal(await row(page, P.handbook.id).count(), 0, "the pinned page is not a row");
  await page.getByTestId("pinned-strip").locator(`[data-page-id="${P.handbook.id}"]`).waitFor({ state: "visible" });
  for (const key of ["f:root", `f:${F.guides}`, `f:${F.advanced}`, `f:${F.notes}`]) {
    await page.locator(`[data-testid="pages-list"] [data-group="${key}"]`).waitFor({ state: "visible" });
  }
  assert.equal(await page.locator(`[data-group="f:${F.later}"]`).count(), 0, "an empty folder gets no group outside its scope");
  const list = page.getByTestId("pages-list");
  const view = page.getByRole("button", { name: "View options" });
  const options = page.getByTestId("pages-display");
  const preview = page.getByTestId("page-preview");
  assert.equal(await page.getByTestId("pages-pulse").count(), 0);
  assert.equal(await page.getByTestId("folder-tree").count(), 0);
  assert.equal(await list.getByTestId("page-excerpt").count(), 0);
  for (const width of [1279, 1280, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    const free = await page.locator("main").evaluate((el) => el.clientWidth);
    assert.equal(await list.evaluate((el) => el.clientWidth), free, `the list fills main at ${width}`);
  }
  // Conventions has the project's own tab; pins and the link share a row.
  const conventionsEntry = page.getByTestId("conventions-entry");
  await conventionsEntry.waitFor({ state: "visible" });
  assert.equal(await conventionsEntry.getAttribute("href"), `#/${PROJ}/conventions`, "Conventions links to its tab");
  assert.equal(await conventionsEntry.getAttribute("aria-current"), null, "Conventions is not a scope of the list");
  const pinBox = await page.getByTestId("pinned-strip").boundingBox();
  assert.ok(pinBox && Math.abs((await conventionsEntry.boundingBox())!.y - pinBox.y) < 2);
  assert.equal(await page.getByRole("tab").count(), 0, "there are no sub-tabs");
  await shot(page, "01-browse");
  console.log("ok   All pages lists each live page once, pins in the strip, a header per folder");

  // Nesting reads the right way round, and no state moves the titles.
  const titleX = await assertOneTitleColumn(page, "folder groups");
  await row(page, P.internals.id).hover();
  assert.equal(await assertOneTitleColumn(page, "hover"), titleX);
  await shot(page, "01-hover");
  await page.keyboard.press("Escape");
  await row(page, P.internals.id).getByRole("checkbox").click();
  assert.equal(await assertOneTitleColumn(page, "selecting"), titleX);
  await shot(page, "01-selecting");
  await page.getByRole("button", { name: "Exit selection" }).click();
  for (const group of ["No grouping", "Label", "Status", "Folder"]) {
    await view.click();
    // "Status" is also a sort; Group by comes first.
    await options.getByRole("button", { name: group, exact: true }).first().click();
    await page.keyboard.press("Escape");
    assert.equal(await assertOneTitleColumn(page, group), titleX, `${group} keeps the title column`);
    await shot(page, `01-group-${group.split(" ")[0].toLowerCase()}`);
  }
  await waitForRows(page, live, "folder groups again");
  // Someone else's edit marks the row without moving its title.
  const seenKey = `lific:seen:pages:${PROJ}`;
  await page.route("**/api/projects/*/pages/meta", async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const m of body.pages) m.updated_by = null;
    await route.fulfill({ response, json: body });
  });
  const setSeen = (at: string) => page.evaluate(([key, id, at]) => {
    const seen = JSON.parse(localStorage.getItem(key) ?? "{}");
    localStorage.setItem(key, JSON.stringify({ ...seen, [id]: at }));
  }, [seenKey, String(P.internals.id), at] as const);
  await setSeen("2020-01-01T00:00:00Z");
  await page.reload();
  await row(page, P.internals.id).getByTestId("page-changed").waitFor();
  assert.equal(await assertOneTitleColumn(page, "changed"), titleX);
  const drift = await row(page, P.internals.id).evaluate((el) => {
    const mid = (r: DOMRect) => r.top + r.height / 2;
    return mid(el.querySelector('[data-testid="page-changed"]')!.getBoundingClientRect()) - mid(el.querySelector("a")!.getBoundingClientRect());
  });
  assert.ok(Math.abs(drift) < 1.5, `the changed dot is level with the title (off by ${drift}px)`);
  await shot(page, "01-changed");
  await page.unroute("**/api/projects/*/pages/meta");
  await setSeen("2999-01-01T00:00:00Z");
  await page.reload();
  await waitForRows(page, live, "folder groups after the reload");
  console.log("ok   titles line up with folder names in every grouping, on hover and while selecting");

  // Dragging over the picker must expose even empty folders without
  // opening a permanent column. Put the page back before the other cases.
  const scope = page.getByTestId("pages-scope");
  const tree = page.getByTestId("folder-tree");
  await scope.click();
  await tree.getByRole("button", { name: "New folder", exact: true }).click();
  await tree.getByLabel("New folder name").fill("Rehearsal");
  await tree.getByLabel("New folder name").press("Enter");
  await tree.getByRole("button", { name: "Rehearsal actions" }).click();
  await tree.getByRole("button", { name: "New subfolder" }).click();
  await tree.getByLabel("New folder name").fill("First run");
  await tree.getByLabel("New folder name").press("Enter");
  await tree.getByRole("button", { name: "First run actions" }).click();
  await tree.getByRole("button", { name: "Rename", exact: true }).click();
  await tree.getByLabel("Rename folder").fill("Second run");
  await tree.getByLabel("Rename folder").press("Enter");
  const nested = tree.getByRole("button", { name: "Second run", exact: true });
  await nested.waitFor();
  await tree.getByRole("button", { name: "Collapse Rehearsal" }).click();
  await nested.waitFor({ state: "hidden" });
  await tree.getByRole("button", { name: "Expand Rehearsal" }).click();
  await nested.waitFor();
  await page.keyboard.press("Escape");
  await tree.waitFor({ state: "hidden" });
  const source = (await row(page, P.scratch.id).boundingBox())!;
  await page.mouse.move(source.x + 65, source.y + 5);
  await page.mouse.down();
  await page.mouse.move(source.x + 80, source.y + 5);
  await scope.hover();
  await nested.hover();
  await page.mouse.up();
  await tree.waitFor({ state: "hidden" });
  await waitFor(page, async () => (await api(page, "GET", `/pages/${P.scratch.id}`)).folder_id,
    (id) => id != null && id !== F.notes, "the nested folder received the dragged page");
  await row(page, P.scratch.id).dragTo(list.locator(`[data-group="f:${F.notes}"]`));
  await waitFor(page, async () => (await api(page, "GET", `/pages/${P.scratch.id}`)).folder_id,
    (id) => id === F.notes, "a folder header accepts the drop back");
  await scope.click();
  await tree.getByRole("button", { name: "Rehearsal actions" }).click();
  await tree.getByRole("button", { name: "Delete folder…" }).click();
  await tree.getByRole("button", { name: "Delete folder", exact: true }).click();
  await nested.waitFor({ state: "hidden" });
  await scope.click();
  console.log("ok   folder creation, nesting, rename, folding, drag to picker, drag to group and delete");

  // ── 10. Link count (checked here, while every page is in place) ──────
  await view.click();
  assert.equal(await options.getByRole("switch", { name: /Reading pane/ }).count(), 0);
  await options.getByRole("button", { name: "No grouping" }).click();
  await options.getByRole("button", { name: "Most linked" }).click();
  await options.getByRole("switch", { name: "Show excerpts" }).click();
  await page.keyboard.press("Escape");
  const links = row(page, P.linked.id).getByTestId("page-links");
  await links.waitFor({ state: "visible" });
  assert.equal((await links.innerText()).trim(), "1", "the linked page shows one incoming link");
  assert.equal(await row(page, P.meeting.id).getByTestId("page-links").count(), 0, "an unlinked page shows no count");
  assert.equal((await rowIds(page))[0], P.linked.id);
  await page.reload();
  await row(page, P.linked.id).getByTestId("page-excerpt").waitFor();
  await row(page, P.linked.id).hover();
  await row(page, P.linked.id).getByRole("button", { name: "Preview Linked spec" }).click();
  await preview.getByText("Linked from 1 issue", { exact: true }).waitFor();
  await preview.getByRole("link", { name: /^PRJ-\d+$/ }).waitFor();
  await page.keyboard.press("Escape");
  await preview.waitFor({ state: "hidden" });
  await view.click();
  await options.getByRole("button", { name: "Folder", exact: true }).click();
  await options.getByRole("button", { name: "Last edited" }).click();
  await page.keyboard.press("Escape");
  await waitForRows(page, live, "back to folder groups");
  console.log("ok   saved excerpts, link ranking, counts and preview backlinks");

  // ── 2. Folder scope ──────────────────────────────────────────────────
  await list.getByRole("button", { name: "Collapse Guides", exact: true }).click();
  await waitForRows(page, live.filter((id) => ![P.started.id, P.outline.id].includes(id)), "fold only the named group");
  await list.getByRole("button", { name: "Expand Guides", exact: true }).click();
  await list.getByRole("button", { name: "Guides", exact: true }).click();
  await waitForRows(page, [P.started.id, P.outline.id, P.internals.id], "Guides shows its pages and Advanced's");
  assert.equal(await page.getByTestId("pinned-strip").count(), 0, "the pinned strip is only on All pages");
  await shot(page, "02-scope-guides");
  await chooseScope(page, F.later);
  const empty = page.getByTestId("pages-empty");
  await empty.waitFor({ state: "visible" });
  assert.ok((await empty.innerText()).includes("No pages in Later yet"), "the empty folder says so");
  assert.equal((await rowIds(page)).length, 0, "the empty folder lists nothing");
  await shot(page, "03-scope-empty");
  await chooseScope(page, "drafts");
  await waitForRows(page, [P.outline.id, P.meeting.id, P.scratch.id], "Drafts lists all project drafts");
  await chooseScope(page, "all");
  await waitForRows(page, live, "All pages restores the list");
  console.log("ok   a folder scope shows its pages and its subfolder's; an empty folder shows the empty state");

  // ── 3. Click, J, Space, Enter ───────────────────────────────────────
  const titleOf = new Map(Object.values(P).map((p) => [p.id, p.title]));
  const order = await rowIds(page);
  await clickRow(page, order[0]);
  await page.waitForURL(`${base}/#/${PROJ}/pages/${order[0]}`);
  await openBrowse(page, base);
  await waitForRows(page, live, "the same set returns after opening");
  await row(page, order[0]).locator("a[data-page-title]").focus();
  await page.keyboard.press("j");
  await row(page, order[1]).locator("a:focus").waitFor();
  assert.equal(await preview.count(), 0, "moving through the list does not open a page");
  await page.keyboard.press("Space");
  await preview.getByRole("heading", { name: titleOf.get(order[1])!, exact: true }).waitFor();
  assert.ok(page.url().endsWith(`#/${PROJ}/pages`));
  await shot(page, "04-preview");
  await page.keyboard.press("k");
  await preview.getByRole("heading", { name: titleOf.get(order[0])!, exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await row(page, order[0]).locator("a:focus").waitFor();
  await page.keyboard.press("j");
  await row(page, order[1]).locator("a:focus").waitFor();
  await page.keyboard.press("Enter");
  await page.waitForURL(new RegExp(`#/${PROJ}/pages/${order[1]}$`), { timeout: 15_000 });
  console.log("ok   click opens, J moves, Space previews, Escape restores focus, Enter opens");

  // ── 4. P pins ────────────────────────────────────────────────────────
  await openBrowse(page, base);
  await waitForRows(page, live, "back on Browse");
  await row(page, P.meeting.id).locator("a[data-page-title]").focus();
  await page.keyboard.press("p");
  await waitFor(
    page,
    async () => (await api(page, "GET", `/pages/${P.meeting.id}`)).pinned,
    (v) => v === true,
    "P stored pinned=true",
  );
  await page.getByTestId("pinned-strip").locator(`[data-page-id="${P.meeting.id}"]`).waitFor({ state: "visible" });
  await waitFor(page, () => row(page, P.meeting.id).count(), (n) => n === 0, "the pinned page leaves the rows");
  await shot(page, "05-pinned");
  console.log("ok   P pins the focused row and it moves to the strip");

  // ── 5. Composer in a folder scope ────────────────────────────────────
  await page.keyboard.press("Escape");
  await chooseScope(page, F.notes);
  await waitForRows(page, [P.release.id, P.scratch.id], "Notes lists its live pages");
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("c");
  const composer = page.getByTestId("page-composer");
  await composer.waitFor({ state: "visible" });
  const input = composer.getByLabel("New page title");
  await waitFor(page, () => input.evaluate((el) => el === document.activeElement), (v) => v, "the composer title has focus");
  await input.pressSequentially("Composer page");
  await shot(page, "06-composer");
  await input.press("Enter");
  await page.waitForURL(new RegExp(`#/${PROJ}/pages/\\d+$`), { timeout: 15_000 });
  const newId = Number(page.url().match(/\/pages\/(\d+)$/)![1]);
  const made = await api(page, "GET", `/pages/${newId}`);
  assert.equal(made.title, "Composer page", "the page has the typed title");
  assert.equal(made.folder_id, F.notes, "the page lands in the scoped folder");
  assert.equal(made.status, "draft", "the composer starts a draft");
  console.log("ok   C opens the composer and Enter creates the page in the scoped folder");

  // ── 6. Filter ────────────────────────────────────────────────────────
  await openBrowse(page, base);
  const unfiltered = await expectedBrowse(page, s.projectId);
  await waitForRows(page, unfiltered, "Browse before filtering");
  await page.keyboard.press("f");
  const filter = page.getByTestId("pages-filter");
  await filter.waitFor({ state: "visible" });
  await filter.getByRole("button", { name: "Draft", exact: true }).click();
  const drafts = (await projectPages(page, s.projectId)).filter((p) => p.status === "draft").map((p) => p.id);
  assert.ok(drafts.includes(P.meeting.id), "the pinned draft counts as a draft");
  await waitForRows(page, drafts, "Draft lists only drafts, pinned ones included");
  const chips = page.getByTestId("pages-filter-chips");
  await chips.waitFor({ state: "visible" });
  assert.ok((await chips.innerText()).includes("Draft"), "a chip names the filter");
  await page.keyboard.press("Escape");
  await filter.waitFor({ state: "hidden" });
  await shot(page, "07-filter-draft");
  await chips.getByRole("button", { name: "Remove filter: Draft" }).click();
  await chips.waitFor({ state: "hidden" });
  await waitForRows(page, unfiltered, "removing the chip restores the list");
  console.log("ok   F opens the filter, Draft narrows the list with a chip, removing it restores the list");

  // ── 7. Bulk move ─────────────────────────────────────────────────────
  await row(page, P.started.id).locator("a[data-page-title]").focus();
  await page.keyboard.press("x");
  const bulkBar = page.getByTestId("pages-bulk-bar");
  await bulkBar.waitFor({ state: "visible" });
  const box = row(page, P.internals.id).getByRole("checkbox");
  await box.click();
  await waitFor(page, async () => (await bulkBar.innerText()).includes("2 selected"), (v) => v, "two pages are selected");
  for (const name of ["Move", "Status", "Label", "Pin", "Unpin", "Export"]) {
    await bulkBar.getByRole("button", { name, exact: true }).waitFor({ state: "visible" });
  }
  await bulkBar.getByRole("button", { name: "Move", exact: true }).click();
  await bulkBar.getByRole("button", { name: "Later", exact: true }).click();
  for (const id of [P.started.id, P.internals.id]) {
    await waitFor(
      page,
      async () => (await api(page, "GET", `/pages/${id}`)).folder_id,
      (v) => v === F.later,
      `page ${id} moved to Later`,
    );
  }
  await bulkBar.waitFor({ state: "hidden" });
  await page.locator(`[data-testid="pages-list"] [data-group="f:${F.later}"]`).waitFor({ state: "visible" });
  await shot(page, "08-bulk-moved");
  console.log("ok   X and the checkbox select two rows, and the bulk bar moves them");

  // ── 8. Context menu archive ──────────────────────────────────────────
  await page.keyboard.press("Escape");
  await clickRow(page, P.release.id, "right");
  const menu = page.locator("[data-context-menu]");
  await menu.waitFor({ state: "visible" });
  await menu.getByRole("menuitem", { name: "Pin", exact: true }).waitFor({ state: "visible" });
  await menu.getByRole("menuitem", { name: /^Move to folder/ }).waitFor({ state: "visible" });
  await shot(page, "09-context-menu");
  await menu.getByRole("menuitem", { name: "Archive", exact: true }).click();
  await waitFor(page, () => row(page, P.release.id).count(), (n) => n === 0, "the archived page leaves All pages");
  assert.equal((await api(page, "GET", `/pages/${P.release.id}`)).status, "archived", "the API has it archived");
  await page.getByTestId("pages-scope").click();
  const archived = page.getByTestId("archived-entry");
  await waitFor(page, async () => (await archived.innerText()).replace(/\s+/g, " ").trim(), (t) => t === "Archived 2", "the picker counts two archived pages");
  await archived.click();
  await waitForRows(page, [P.release.id, P.old.id], "Archived lists the archived pages only");
  await shot(page, "10-archived");
  console.log("ok   the context menu archives a row and it shows under Archived");

  // ── 9. Restore, and Group by Day edited ──────────────────────────────
  await row(page, P.release.id).getByRole("button", { name: "Restore", exact: true }).click();
  await waitFor(
    page,
    async () => (await api(page, "GET", `/pages/${P.release.id}`)).status,
    (v) => v === "active",
    "Restore stored status=active",
  );
  await waitForRows(page, [P.old.id], "the restored page leaves Archived");
  await chooseScope(page, "all");
  await row(page, P.release.id).waitFor({ state: "visible" });
  await view.click();
  await page.getByTestId("pages-display").getByRole("button", { name: "Day edited", exact: true }).click();
  await page.locator('[data-testid="pages-list"] [data-group="d:Today"]').waitFor({ state: "visible" });
  assert.equal(await page.locator('[data-testid="pages-list"] [data-group^="f:"]').count(), 0, "no folder headers remain");
  await waitForRows(page, await expectedBrowse(page, s.projectId), "day groups list the same pages");
  await page.getByTestId("pages-display").getByRole("button", { name: "Folder", exact: true }).click();
  console.log("ok   Restore brings the page back; Group by Day edited puts pages under day headers");

  await context.close();
  return s;
}

/** The list is the only thing that scrolls, however long it gets: hidden text
 *  in it must not leave the pane around it an empty screen to scroll into. */
async function longList(browser: Browser, base: string, errors: string[]) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await signIn(context, base);
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (err) => errors.push(`long list: ${err}`));
  const project = await api(page, "POST", "/projects", { name: "Long list", identifier: "LONG" });
  const conventions = (await api(page, "GET", `/pages?project_id=${project.id}`)).find((p: ApiPage) => p.conventions);
  await api(page, "PUT", `/pages/${conventions.id}`, { content: "Keep it short." });
  for (let i = 1; i <= 60; i++) await api(page, "POST", "/pages", { project_id: project.id, title: `Page ${i}`, status: "active" });
  await page.route("**/api/projects/*/pages/meta", async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const m of body.pages) m.updated_by = null;
    await route.fulfill({ response, json: body });
  });
  await page.evaluate(() => localStorage.setItem("lific:seen:pages:LONG", "{}"));
  for (const [width, height] of [[1440, 900], [390, 844]]) {
    await page.setViewportSize({ width, height });
    await page.goto(`${base}/#/LONG/pages`);
    await page.reload();
    await waitFor(page, () => rowIds(page), (ids) => ids.length === 60, "the long list is loaded");
    await page.getByTestId("page-changed").last().waitFor({ state: "attached" });
    await page.locator('[data-testid="conventions-entry"][data-state="on"]').waitFor();
    const at = await page.getByTestId("pages-list").evaluate((el) => {
      const main = el.closest("main")!;
      // An absolute label low in the list reaches past a pane that isn't its
      // containing block. A bare one, since Chromium ignores a clipped 1px box.
      const note = document.createElement("span");
      note.style.position = "absolute";
      note.textContent = "note";
      el.append(note);
      const pane = main.scrollHeight - main.clientHeight;
      el.scrollTop = el.scrollHeight;
      const out = {
        list: el.scrollTop, pane,
        loose: [...el.querySelectorAll<HTMLElement>(".sr-only")].filter((s) => !el.contains(s.offsetParent)).map((s) => s.textContent || "note"),
      };
      note.remove();
      return out;
    });
    assert.ok(at.list > 500, `the list scrolls at ${width}`);
    assert.equal(at.pane, 0, `nothing scrolls behind the list at ${width}: ${JSON.stringify(at)}`);
    assert.deepEqual(at.loose, [], `hidden text is laid out inside the list at ${width}`);
  }
  await shot(page, "15-long-list");
  await context.close();
  console.log("ok   a long list scrolls on its own, with nothing to scroll behind it");
}

async function phone(browser: Browser, base: string, s: Seed, errors: string[]) {
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    deviceScaleFactor: 2,
  });
  const page = await signIn(context, base);
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (err) => errors.push(`phone: ${err}`));

  await openBrowse(page, base);
  await waitForRows(page, await expectedBrowse(page, s.projectId), "the phone lists the live pages");
  const overflow = () =>
    page.evaluate(() => document.scrollingElement!.scrollWidth - window.innerWidth);
  assert.ok((await overflow()) <= 0, `the phone does not scroll sideways (by ${await overflow()}px)`);
  const titleX = await assertOneTitleColumn(page, "phone");
  await shot(page, "11-phone-browse");

  // The header's magnifier searches the workspace. As on the issue list,
  // Filter opens on a field for this list, and a chip keeps the query.
  await page.getByRole("button", { name: "Filter", exact: true }).tap();
  const panel = page.getByTestId("pages-filter");
  const field = panel.getByRole("searchbox", { name: "Search pages" });
  await field.waitFor();
  assert.ok((await panel.locator("button, input").first().getAttribute("aria-label")) === "Search pages", "search comes first in Filter");
  assert.ok(await field.evaluate((el) => el.parentElement!.offsetHeight >= 44), "the field is a full touch target");
  await field.fill("Deep internals");
  await waitForRows(page, [s.pages.internals.id], "typing in Filter narrows the list");
  await shot(page, "11-phone-search");
  await field.press("Enter");
  await panel.waitFor({ state: "hidden" });
  const chips = page.getByTestId("pages-filter-chips");
  await chips.getByRole("button", { name: "Matches “Deep internals”", exact: true }).waitFor();
  assert.ok((await overflow()) <= 0, "the search chip fits");
  assert.equal(await assertOneTitleColumn(page, "phone search"), titleX);
  await shot(page, "11-phone-searched");
  await chips.getByRole("button", { name: "Remove filter: Matches “Deep internals”" }).tap();
  await chips.waitFor({ state: "hidden" });
  await waitForRows(page, await expectedBrowse(page, s.projectId), "removing the chip restores the list");
  // Beside a sidebar the toolbar is as narrow, but has room for its own icon.
  await page.setViewportSize({ width: 820, height: 844 });
  await page.getByRole("button", { name: "Search pages", exact: true }).tap();
  await page.locator('input[aria-label="Search pages"]:focus').waitFor();
  await page.keyboard.type("Deep internals");
  await waitForRows(page, [s.pages.internals.id], "the tablet field narrows the list");
  await page.keyboard.press("Escape");
  await waitForRows(page, await expectedBrowse(page, s.projectId), "Escape clears the tablet search");
  await assertOneTitleColumn(page, "tablet");
  await page.setViewportSize({ width: 390, height: 844 });
  console.log("ok   phone: search leads the Filter panel and stays as a chip; a tablet gets its own icon");

  const tree = page.getByTestId("folder-tree");
  assert.ok(await tree.isHidden(), "the folder picker starts closed");
  const opener = page.getByRole("button", { name: /^Folders:/ });
  assert.equal(await opener.getAttribute("aria-label"), "Folders: All pages");
  await opener.tap();
  await tree.waitFor();
  const bounds = (await tree.boundingBox())!;
  assert.ok(bounds.x >= 0 && bounds.x + bounds.width <= 390, "the menu fits on the phone");
  assert.ok((await overflow()) <= 0, "the open picker does not make the page scroll sideways");
  await shot(page, "12-phone-folders");

  await folderButton(page, s.folders.notes).tap();
  await tree.waitFor({ state: "hidden" });
  await waitFor(page, () => opener.getAttribute("aria-label"), (v) => v === "Folders: Notes", "the button names the folder");
  const inNotes = (await projectPages(page, s.projectId))
    .filter((p) => p.folder_id === s.folders.notes && p.status !== "archived")
    .map((p) => p.id);
  await waitForRows(page, inNotes, "the phone list is scoped to Notes");
  assert.ok((await overflow()) <= 0, "the scoped list does not scroll sideways");
  await shot(page, "13-phone-scoped");
  console.log("ok   phone: no sideways scroll, the folder picker closes on a pick");

  await chooseScope(page, "all");
  const item = row(page, s.pages.linked.id);
  await item.getByRole("button", { name: "Actions for Linked spec" }).tap();
  await page.getByRole("menuitem", { name: "Preview" }).tap();
  const preview = page.getByRole("dialog", { name: "Linked spec preview" });
  await preview.getByText("Linked spec body text for the excerpt.").waitFor();
  await preview.getByRole("button", { name: "Close preview" }).tap();
  await preview.waitFor({ state: "hidden" });
  await page.getByRole("button", { name: "View options" }).tap();
  await page.getByRole("button", { name: "Select pages" }).tap();
  assert.equal(await assertOneTitleColumn(page, "phone selecting"), titleX, "selecting leaves the titles in place");
  await shot(page, "14-phone-selecting");
  await item.locator("a[data-page-title]").tap();
  const bulk = page.getByTestId("pages-bulk-bar");
  await bulk.getByText("1 selected").waitFor();
  const box = (await bulk.boundingBox())!;
  assert.ok(box.y + box.height <= (await page.locator("[data-mobile-dock]").boundingBox())!.y);
  await page.getByRole("button", { name: "Exit selection" }).tap();
  await item.locator("a[data-page-title]").tap();
  await page.waitForURL(`${base}/#/${PROJ}/pages/${s.pages.linked.id}`);
  console.log("ok   touch actions, preview, selection above the dock and single-tap navigation");

  await context.close();
}

async function main(): Promise<number> {
  if (!existsSync(BIN)) {
    console.error(`no binary at ${BIN}: run \`mkdir -p web/dist && cargo build\` (or set LIFIC_BIN)`);
    return 1;
  }
  if (!existsSync(join(ROOT, "web", "dist", "index.html"))) {
    console.error("web/dist/index.html missing: run `cd web && bun run build` first");
    return 1;
  }
  mkdirSync(SHOTS, { recursive: true });

  const scratch = mkdtempSync(join(tmpdir(), "lific-pages-list-"));
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "pages.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  let serverLog = "";
  const deadline = setTimeout(() => {
    console.error("pages-list test deadline exceeded");
    server?.kill("SIGKILL");
    process.exit(1);
  }, 300_000);

  try {
    cli(config, db, [
      "init", "--no-service", "--json",
      "--name", "Pages Admin",
      "--auth-mode", "passwords",
      "--password", PASSWORD,
    ]);
    cli(config, db, [
      "user", "create", "--username", "ada",
      "--email", "ada@example.test", "--password", PASSWORD, "--admin",
    ]);
    cli(config, db, ["project", "create", "--name", "Pages Project", "--identifier", PROJ, "--json"]);

    const port = await freePort();
    const base = `http://127.0.0.1:${port}`;
    server = spawn(BIN, ["--config", config, "--db", db, "start", "--port", String(port), "--host", "127.0.0.1"], {
      stdio: ["ignore", "pipe", "pipe"],
    });
    server.stdout?.on("data", (d: Buffer) => (serverLog += d.toString()));
    server.stderr?.on("data", (d: Buffer) => (serverLog += d.toString()));
    await waitForServer(`${base}/`, 30_000);

    browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
    const errors: string[] = [];

    const s = await desktop(browser, base, errors);
    await phone(browser, base, s, errors);
    await longList(browser, base, errors);

    assert.deepEqual(errors, [], "no page errors");
    console.log(`pages-list: all checks passed (screenshots in ${SHOTS})`);
    return 0;
  } catch (err) {
    console.error(err);
    if (serverLog) console.error("--- server log ---\n" + serverLog.slice(-4000));
    return 1;
  } finally {
    clearTimeout(deadline);
    await browser?.close().catch(() => {});
    server?.kill("SIGTERM");
    rmSync(scratch, { recursive: true, force: true });
  }
}

process.exit(await main());
