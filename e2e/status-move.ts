#!/usr/bin/env bun
/**
 * GitHub #98: an issue whose status changes from the list or the board must
 * end up, and stay, under its new status.
 *
 * Spawns the debug binary against a scratch config + DB, signs in, and for
 * each of "realtime connected" and "realtime blocked" (a proxy that drops
 * WebSocket upgrades) checks that:
 *
 *   - the list's row status picker moves a row into the target status group;
 *   - dragging a board card to another column leaves it in that column;
 *   - neither snaps back once the write has been acknowledged.
 *
 * Then, on a phone with real touch input, that the board's column strip jumps
 * to a column instead of hiding it, follows a swipe, and that swiping,
 * scrolling, previewing and dragging a card all still work (LIF-631).
 *
 * Run:  cd e2e && bun status-move.ts
 * Binary: $LIFIC_BIN, else target/debug/lific (debug rust-embed reads
 * web/dist from disk, so build the web UI first).
 */
import { strict as assert } from "node:assert";
import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import { mkdtempSync, rmSync, existsSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const ROOT = resolve(import.meta.dir, "..");
const BIN = process.env.LIFIC_BIN ?? join(ROOT, "target", "debug", "lific");
const ADMIN_PASSWORD = "status-move-admin-password-123";
const PASSWORD = "status-move-user-password-123";
/** Long enough for a stale re-seed or a debounced realtime pull to land. */
const SETTLE_MS = 2_500;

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
        headers: {
          "Content-Type": "application/json",
        },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${await res.text()}`);
      return res.json();
    },
    [method, path, body] as const,
  );
}

async function signIn(context: BrowserContext, base: string, identity: string, password: string) {
  const page = await context.newPage();
  await page.goto(`${base}/login`, { waitUntil: "load" });
  await page.fill("#login-identity", identity);
  await page.fill("#login-password", password);
  await page.click("button[type=submit]");
  await page.waitForURL((url) => !url.href.includes("login"), { timeout: 15_000 });
  return page;
}

async function expectStoredStatus(page: Page, id: number, status: string, what: string) {
  const deadline = Date.now() + 8_000;
  let last = "";
  while (Date.now() < deadline) {
    last = (await api(page, "GET", `/issues/${id}`)).status;
    if (last === status) return;
    await page.waitForTimeout(100);
  }
  assert.equal(last, status, what);
}

/** The status group a list row renders under, or null when it is not shown. */
function rowGroup(page: Page, identifier: string): Promise<string | null> {
  return page.evaluate((identifier) => {
    const row = [...document.querySelectorAll('[role="group"][aria-label]')].find(
      (el) => el.getAttribute("aria-label") === identifier,
    );
    return row?.closest("[data-group-key]")?.getAttribute("data-group-key") ?? null;
  }, identifier);
}

/** The board column a card renders in, or null when it is not shown. */
function cardColumn(page: Page, identifier: string): Promise<string | null> {
  return page.evaluate((identifier) => {
    const card = [...document.querySelectorAll("[data-board-cell] article")].find((el) =>
      el.textContent?.includes(identifier),
    );
    const cell = card?.closest("[data-board-cell]")?.getAttribute("data-board-cell") ?? null;
    return cell ? cell.split("::")[1] : null;
  }, identifier);
}

/** Waits for `read` to report `expected`, then requires it to hold for
 *  SETTLE_MS, so a row that lands and then snaps back still fails. */
async function expectPlacement(
  page: Page,
  read: () => Promise<string | null>,
  expected: string,
  what: string,
) {
  const deadline = Date.now() + 8_000;
  let last: string | null = null;
  while (Date.now() < deadline) {
    last = await read();
    if (last === expected) break;
    await page.waitForTimeout(100);
  }
  assert.equal(last, expected, `${what}: never shown under ${expected}`);
  const holdUntil = Date.now() + SETTLE_MS;
  while (Date.now() < holdUntil) {
    last = await read();
    assert.equal(last, expected, `${what}: snapped back to ${last}`);
    await page.waitForTimeout(100);
  }
}

async function dragCard(page: Page, identifier: string, toStatus: string) {
  const card = page.locator("[data-board-cell] article", { hasText: identifier }).first();
  const target = page.locator(`[data-board-cell$="::${toStatus}"], [data-scope-rail="${toStatus}"]`).first();
  const from = await card.boundingBox();
  const to = await target.boundingBox();
  assert.ok(from && to, "card and target column are on screen");
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(from.x + from.width / 2 + 10, from.y + from.height / 2 + 10, { steps: 5 });
  await page.mouse.move(to.x + to.width / 2, to.y + 30, { steps: 20 });
  await page.waitForTimeout(150);
  await assertDropIndicators(page, toStatus);
  await page.mouse.up();
}

/** During a drag every board column gets the dashed, outline-only drop-target
 *  highlight, and neither the zones nor the dragged clone draw an outline. */
async function assertDropIndicators(page: Page, expectedStatus: string) {
  const state = await page.evaluate(() => {
    const columns = [...document.querySelectorAll("[data-board-column]")].map(
      (el) => el.getAttribute("data-board-column") ?? "",
    );
    const indicators = [...document.querySelectorAll("[data-board-drop-indicator]")].map((el) => {
      const cs = getComputedStyle(el);
      return {
        column: el.closest("[data-board-column]")?.getAttribute("data-board-column") ?? "",
        borderStyle: cs.borderTopStyle,
        background: cs.backgroundColor,
      };
    });
    const zoneOutlines = [...document.querySelectorAll("[data-board-cell]")]
      .map((el) => (el as HTMLElement).style.outline)
      .filter(Boolean);
    const dragged = document.getElementById("dnd-action-dragged-el");
    return {
      columns,
      indicators,
      zoneOutlines,
      draggedOutline: dragged ? getComputedStyle(dragged).outlineStyle : null,
    };
  });
  assert.ok(state.columns.length > 1, "the board renders several drop zones");
  assert.ok(state.columns.includes(`__all__::${expectedStatus}`), "target column is on the board");
  assert.deepEqual(
    state.indicators.map((i) => i.column),
    state.columns,
    "every drop zone is highlighted while dragging",
  );
  for (const indicator of state.indicators) {
    assert.equal(indicator.borderStyle, "dashed", "the drop-zone highlight is dashed");
    assert.equal(indicator.background, "rgba(0, 0, 0, 0)", "the drop-zone highlight has no fill");
  }
  assert.deepEqual(state.zoneOutlines, [], "the library does not outline zones directly");
  assert.equal(state.draggedOutline, "none", "the dragged card clone has no focus ring outline");
}

async function scenario(browser: Browser, base: string, projectId: number, realtime: boolean, errors: string[]) {
  const label = realtime ? "realtime connected" : "realtime blocked";
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  if (!realtime) {
    // A reverse proxy that does not forward WebSocket upgrades.
    await context.routeWebSocket(/\/api\/events\/ws/, (ws) => ws.close());
  }
  const page = await signIn(context, base, "mia", PASSWORD);
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (err) => errors.push(`${label}: ${err}`));

  const create = (title: string) =>
    api(page, "POST", "/issues", { project_id: projectId, title, status: "todo" });
  const listed = await create(`List move (${label})`);
  const carded = await create(`Board move (${label})`);

  // List: the row picker.
  await page.goto(`${base}/MOVE/issues`);
  const row = page.getByRole("group", { name: listed.identifier, exact: true });
  await row.waitFor({ state: "visible", timeout: 15_000 });
  assert.equal(await rowGroup(page, listed.identifier), "todo", "row starts under todo");
  await row.hover();
  await row.getByRole("button", { name: "Status: todo" }).click();
  await row.getByRole("menuitemradio", { name: /^active$/i }).click();
  await expectStoredStatus(page, listed.id, "active", "row picker stored the status");
  await expectPlacement(page, () => rowGroup(page, listed.identifier), "active", `${label}: list row`);
  console.log(`ok   ${label}: the list row picker moves a row and it stays`);

  // Board: drag a card to another column.
  await page.goto(`${base}/MOVE/board`);
  await page.locator("[data-board-cell] article", { hasText: carded.identifier }).first().waitFor();
  assert.equal(await cardColumn(page, carded.identifier), "todo", "card starts in todo");
  await dragCard(page, carded.identifier, "done");
  await expectStoredStatus(page, carded.id, "done", "board drop stored the status");
  await expectPlacement(page, () => cardColumn(page, carded.identifier), "done", `${label}: board card`);
  console.log(`ok   ${label}: a dragged board card lands and stays`);

  // Done is out of scope on the Open board. The narrow rail is still a
  // drop target, and widening back to All reveals the moved card.
  await page.locator("[data-issue-scope]").click();
  await page.getByRole("menuitemradio", { name: /^Open/ }).click();
  await page.locator('[data-scope-rail="done"]').waitFor();
  await dragCard(page, listed.identifier, "done");
  await expectStoredStatus(page, listed.id, "done", "drop on a rail stored the status");
  await page.locator("[data-board-cell] article", { hasText: listed.identifier }).waitFor({ state: "hidden" });
  await page.getByRole("button", { name: "Show all issues to open the done column" }).click();
  await page.locator('[data-issue-scope="all"]').waitFor();
  await expectPlacement(page, () => cardColumn(page, listed.identifier), "done", `${label}: scoped board card`);
  console.log(`ok   ${label}: dropping on the Done rail closes the issue and All reveals it`);

  await context.close();
}

/** Highlights of a keyboard drag last until the card is put down, not just
 *  until its first step. */
async function keyboardDrag(browser: Browser, base: string, projectId: number, errors: string[]) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await signIn(context, base, "mia", PASSWORD);
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (err) => errors.push(`keyboard: ${err}`));
  for (const n of [1, 2]) await api(page, "POST", "/issues", { project_id: projectId, title: `Keyboard ${n}`, status: "todo" });
  await page.goto(`${base}/MOVE/board`);
  const card = page.locator('[data-board-cell$="::todo"] > div').first();
  await card.waitFor();
  const highlights = page.locator("[data-board-drop-indicator]");
  await card.focus();
  await page.keyboard.press("Enter");
  assert.equal(await highlights.count(), 5, "picking a card up highlights every column");
  await page.keyboard.press("ArrowDown");
  await page.waitForTimeout(100);
  assert.equal(await highlights.count(), 5, "moving it one step keeps the highlights");
  await page.keyboard.press("Enter");
  await highlights.first().waitFor({ state: "detached" });
  // A finished keyboard drag must let server changes through again.
  const late = await api(page, "POST", "/issues", { project_id: projectId, title: "After the keyboard drag", status: "backlog" });
  await page.locator("[data-board-cell] article", { hasText: late.identifier }).waitFor();
  console.log("ok   a keyboard drag keeps its highlights until the card is put down");
  await context.close();
}

type Point = { x: number; y: number };

/** Real touch input: Chromium turns it into scrolls, flings and taps. */
async function touch(page: Page) {
  const cdp = await page.context().newCDPSession(page);
  const send = (type: "touchStart" | "touchMove" | "touchEnd", points: Point[]) =>
    cdp.send("Input.dispatchTouchEvent", { type, touchPoints: points });
  const move = async (from: Point, to: Point) => {
    for (let i = 1; i <= 12; i++) {
      await send("touchMove", [{ x: from.x + ((to.x - from.x) * i) / 12, y: from.y + ((to.y - from.y) * i) / 12 }]);
      await page.waitForTimeout(16);
    }
  };
  return {
    down: (at: Point) => send("touchStart", [at]),
    up: () => send("touchEnd", []),
    move,
    swipe: async (from: Point, to: Point) => {
      await send("touchStart", [from]);
      await move(from, to);
      await send("touchEnd", []);
    },
  };
}

const middle = (box: { x: number; y: number; width: number; height: number }): Point => ({
  x: box.x + box.width / 2,
  y: box.y + box.height / 2,
});

/** Waits until `status` is marked, and is the column at its snap position in
 *  every row (one row, or one per swimlane). */
async function expectColumn(page: Page, status: string, what: string) {
  const read = () =>
    page.evaluate((status) => {
      const marked = [...document.querySelectorAll('[data-column-tab][aria-current="true"]')].map((el) =>
        el.getAttribute("data-column-tab"),
      );
      const rows = new Set([...document.querySelectorAll("[data-board-column]")].map((el) => el.parentElement!));
      const settled = [...rows].map((row) => {
        const column = row.querySelector(`[data-board-column$="::${status}"]`);
        if (!column) return `no ${status} column`;
        const off = Math.abs(column.getBoundingClientRect().left - row.getBoundingClientRect().left);
        const end = row.scrollLeft + row.clientWidth >= row.scrollWidth - 1;
        const box = column.getBoundingClientRect();
        return off <= 1.5 || (end && box.right <= innerWidth + 1.5) ? "ok" : `${Math.round(off)}px away`;
      });
      return JSON.stringify({ marked, settled: [...new Set(settled)] });
    }, status);
  const want = JSON.stringify({ marked: [status], settled: ["ok"] });
  const deadline = Date.now() + 5_000;
  let last = "";
  while (Date.now() < deadline) {
    last = await read();
    if (last === want) {
      await page.waitForTimeout(250);
      last = await read();
      if (last === want) return;
    }
    await page.waitForTimeout(50);
  }
  assert.equal(last, want, what);
}

async function phoneScenario(browser: Browser, base: string, projectId: number, errors: string[]) {
  const context = await browser.newContext({
    viewport: { width: 390, height: 720 },
    isMobile: true,
    hasTouch: true,
    serviceWorkers: "block",
  });
  const page = await signIn(context, base, "mia", PASSWORD);
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (err) => errors.push(`phone: ${err}`));
  const create = (title: string, status: string, priority = "medium") =>
    api(page, "POST", "/issues", { project_id: projectId, title, status, priority });
  const held = await create("Hold and drag me", "backlog", "urgent");
  for (let i = 0; i < 8; i++) await create(`Tall column ${i}`, "active");
  const finger = await touch(page);
  const tab = (status: string) => page.locator(`[data-column-tab="${status}"]`);
  const cardIn = (status: string, n = 0) => page.locator(`[data-board-cell$="::${status}"] article`).nth(n);

  await page.goto(`${base}/MOVE/board`);
  await cardIn("backlog").waitFor();
  await expectColumn(page, "backlog", "the first column is marked on arrival");
  assert.equal(await page.getByRole("group", { name: "Visible columns" }).count(), 0, "a phone has no hide pills");

  // Taps, there and back, in an order that needs long jumps.
  for (const status of ["active", "cancelled", "todo", "done", "backlog"]) {
    await tab(status).tap();
    assert.equal(await tab(status).getAttribute("aria-current"), "true", `${status} is marked at once`);
    await expectColumn(page, status, `tapping ${status} shows its column`);
    const box = (await tab(status).boundingBox())!;
    assert.ok(box.height >= 44 && box.width >= 44, `${status} is a 44px target: ${JSON.stringify(box)}`);
    assert.ok(box.x >= 0 && box.x + box.width <= 390, `${status} is panned fully into view`);
  }
  console.log("ok   phone: tapping a status shows its column and hides nothing");

  // Swipes that start on a card.
  let from = middle((await cardIn("backlog").boundingBox())!);
  await finger.swipe({ ...from, x: 300 }, { ...from, x: 80 });
  await expectColumn(page, "todo", "a swipe moves the marker");
  from = middle((await cardIn("todo").boundingBox())!);
  await finger.swipe({ ...from, x: 300 }, { ...from, x: 80 });
  await expectColumn(page, "active", "a second swipe moves it again");
  from = middle((await cardIn("active", 3).boundingBox())!);
  await finger.swipe(from, { ...from, y: from.y - 200 });
  await page.waitForTimeout(300);
  const scrolled = await page.locator('[data-board-cell$="::active"]').evaluate((el) => el.parentElement!.scrollTop);
  assert.ok(scrolled > 100, `a vertical swipe on a card scrolls its column: ${scrolled}`);
  await expectColumn(page, "active", "scrolling a column leaves the board where it was");
  assert.equal(await page.locator("#dnd-action-dragged-el").count(), 0);
  console.log("ok   phone: swiping across or along cards scrolls, and the marker follows");

  // Hold still: preview, without a drag. Hold, then move: drag.
  await tab("backlog").tap();
  await expectColumn(page, "backlog", "back to the start");
  const card = page.locator("[data-board-cell] article", { hasText: held.identifier });
  from = middle((await card.boundingBox())!);
  await finger.down(from);
  const preview = page.getByRole("dialog").filter({ hasText: held.title });
  await preview.waitFor();
  await finger.move(from, { ...from, x: from.x + 60 });
  assert.equal(await page.locator("#dnd-action-dragged-el").count(), 0, "a preview doesn't also lift the card");
  await finger.up();
  await page.waitForTimeout(800);
  assert.ok(await preview.isVisible(), "the preview outlives the touch");
  await page.keyboard.press("Escape");
  await preview.waitFor({ state: "hidden" });
  assert.match(page.url(), /\/MOVE\/board$/, "holding a card doesn't open the issue");

  from = middle((await card.boundingBox())!);
  await finger.down(from);
  await page.waitForTimeout(220);
  await finger.move(from, { x: from.x + 215, y: from.y + 20 });
  await page.waitForTimeout(250);
  await assertDropIndicators(page, "todo");
  await finger.up();
  await expectStoredStatus(page, held.id, "todo", "a touch drag stored the status");
  await expectPlacement(page, () => cardColumn(page, held.identifier), "todo", "touch drag");
  await page.goto(`${base}/MOVE/board`);
  const tapped = cardIn("backlog");
  const tappedId = (await tapped.locator("span.font-mono").innerText()).trim();
  await tapped.tap();
  await page.waitForURL(new RegExp(`/issues/${tappedId}$`));
  await page.goBack();
  console.log("ok   phone: holding previews, holding and moving drags, tapping opens");

  // View hides and restores a column. The strip only offers what is there.
  const viewButton = page.getByRole("button", { name: "View options" });
  const shown = (name: string) => page.getByRole("group", { name: "Show columns" }).getByRole("checkbox", { name });
  await cardIn("backlog").waitFor();
  await viewButton.tap();
  await shown("Active").tap();
  assert.equal(await shown("Active").getAttribute("aria-checked"), "false");
  await page.keyboard.press("Escape");
  await tab("active").waitFor({ state: "detached" });
  assert.equal(await page.locator('[data-board-column$="::active"]').count(), 0);
  await tab("done").tap();
  await expectColumn(page, "done", "jumping past a hidden column");
  await page.reload();
  await cardIn("backlog").waitFor();
  assert.equal(await tab("active").count(), 0, "a hidden column stays hidden");
  // A saved view with its own hidden columns replaces that set.
  await api(page, "POST", `/projects/${projectId}/views`, {
    name: "No todo",
    config: JSON.stringify({ version: 1, layout: "board", hiddenStatuses: ["todo"] }),
  });
  await page.reload();
  await cardIn("backlog").waitFor();
  await viewButton.tap();
  const options = page.getByRole("region", { name: "View options" });
  await options.getByRole("button", { name: /Default view/ }).tap();
  await page.getByText("No todo", { exact: true }).tap();
  await tab("active").waitFor();
  assert.equal(await tab("todo").count(), 0, "the saved view hides its column");
  if (!(await shown("Todo").isVisible())) await viewButton.tap();
  assert.equal(await shown("Todo").getAttribute("aria-checked"), "false");
  await shown("Todo").tap();
  await shown("Active").tap();
  await shown("Active").tap();
  await page.keyboard.press("Escape");
  await tab("active").tap();
  await expectColumn(page, "active", "a restored column can be reached");
  await viewButton.tap();
  for (const name of ["Backlog", "Todo", "Active", "Done", "Cancelled"]) await shown(name).tap();
  await page.keyboard.press("Escape");
  await page.getByText("All columns are hidden").waitFor();
  await page.getByRole("button", { name: "Show hidden columns" }).tap();
  await expectColumn(page, "backlog", "every column is back");
  console.log("ok   phone: View hides a column and brings it back");

  // A collapsed column opens when its label is tapped.
  await page.getByRole("button", { name: "Collapse backlog column" }).tap();
  // The rail keeps its place at the edge, so todo sits beside it.
  await page.locator('[data-column-tab="todo"][aria-current="true"]').waitFor();
  await tab("backlog").tap();
  await expectColumn(page, "backlog", "tapping a collapsed column opens it");

  // Out-of-scope columns stay drop rails and leave the strip.
  await page.locator("[data-issue-scope]").tap();
  await page.getByRole("menuitemradio", { name: /^Closed/ }).tap();
  assert.deepEqual(await page.locator("[data-column-tab]").evaluateAll((els) => els.map((el) => el.getAttribute("data-column-tab"))), ["done", "cancelled"]);
  await tab("cancelled").tap();
  await expectColumn(page, "cancelled", "jumping within the Closed scope");
  await page.locator("[data-issue-scope]").tap();
  await page.getByRole("menuitemradio", { name: /^All/ }).tap();
  await expectColumn(page, "cancelled", "widening the scope stays on the column");

  // Swimlanes: every lane shows the marked column.
  await viewButton.tap();
  await page.getByRole("button", { name: "Priority", exact: true }).first().tap();
  await page.keyboard.press("Escape");
  await page.locator('[data-board-column="urgent::cancelled"]').waitFor();
  await expectColumn(page, "cancelled", "lanes open on the column that was showing");
  await tab("active").tap();
  await expectColumn(page, "active", "a tap moves every lane");
  const lane = (await page.locator('[data-board-column="urgent::active"]').boundingBox())!;
  await finger.swipe({ x: 80, y: lane.y + 200 }, { x: 320, y: lane.y + 200 });
  await expectColumn(page, "todo", "swiping one lane brings the others along");
  await page.locator("button[aria-expanded]", { hasText: "urgent" }).tap();
  await tab("done").tap();
  await expectColumn(page, "done", "a tap with a lane closed");
  await page.locator("button[aria-expanded]", { hasText: "urgent" }).tap();
  await expectColumn(page, "done", "a reopened lane joins at the same column");
  await viewButton.tap();
  await page.getByRole("button", { name: "None", exact: true }).tap();
  await page.keyboard.press("Escape");
  console.log("ok   phone: collapsed columns, scopes and swimlanes keep to the marker");

  // A search that empties every column but one still jumps.
  await page.getByRole("button", { name: "Filter", exact: true }).tap();
  const search = page.getByRole("searchbox", { name: "Search issues" });
  await search.fill("Tall column 3");
  await search.press("Enter");
  await tab("backlog").tap();
  await expectColumn(page, "backlog", "an emptied column can be reached");
  assert.match(await tab("backlog").innerText(), /Backlog\s+0/);
  await tab("active").tap();
  await expectColumn(page, "active", "the only match can be reached");
  await context.close();

  // Signed out, smallest phone, large text, empty and published project.
  const reader = await browser.newContext({ viewport: { width: 320, height: 640 }, isMobile: true, hasTouch: true, serviceWorkers: "block" });
  await reader.addInitScript(() => localStorage.setItem("lific_font_scale", "lg"));
  const publicPage = await reader.newPage();
  publicPage.setDefaultTimeout(10_000);
  publicPage.on("pageerror", (err) => errors.push(`reader: ${err}`));
  for (const project of ["MOVE", "BARE"]) {
    await publicPage.goto(`${base}/${project}/board`);
    for (const status of ["cancelled", "active", "backlog"]) {
      const label = publicPage.locator(`[data-column-tab="${status}"]`);
      await label.tap();
      await expectColumn(publicPage, status, `${project}: a signed-out reader reaches ${status}`);
      await publicPage.waitForTimeout(400);
      const box = (await label.boundingBox())!;
      assert.ok(box.x >= 0 && box.x + box.width <= 320, `${status} fits at 320 with large text: ${JSON.stringify(box)}`);
    }
    assert.equal(await publicPage.evaluate(() => document.documentElement.scrollWidth), 320);
    const signIn = publicPage.locator("[data-issue-toolbar] [data-sign-in]");
    assert.ok(await signIn.evaluate((el) => el.scrollHeight <= el.clientHeight), "Sign in stays on one line");
  }
  await publicPage.goto(`${base}/BARE/issues`);
  await publicPage.getByText("All quiet here").waitFor();
  assert.doesNotMatch(await publicPage.locator("main").innerText(), /on the board/, "the empty list talks about the list");
  await reader.close();
  console.log("ok   phone: signed-out readers and empty projects");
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

  const scratch = mkdtempSync(join(tmpdir(), "lific-status-move-"));
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "move.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  let serverLog = "";
  const deadline = setTimeout(() => {
    console.error("status move test deadline exceeded");
    server?.kill("SIGKILL");
    process.exit(1);
  }, 240_000);

  try {
    cli(config, db, [
      "init", "--no-service", "--json",
      "--name", "Move Admin",
      "--auth-mode", "passwords",
      "--password", ADMIN_PASSWORD,
    ]);
    cli(config, db, ["project", "create", "--name", "Move", "--identifier", "MOVE", "--json"]);
    cli(config, db, ["project", "create", "--name", "Bare", "--identifier", "BARE", "--json"]);
    cli(config, db, [
      "user", "create", "--username", "mia",
      "--email", "mia@example.test", "--password", PASSWORD,
    ]);
    for (const project of ["MOVE", "BARE"])
      cli(config, db, ["member", "add", "--project", project, "--user", "mia", "--role", "lead"]);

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

    const probe = await browser.newContext();
    const probePage = await signIn(probe, base, "mia", PASSWORD);
    const projects = await api(probePage, "GET", "/projects");
    const project = projects.find((p: { identifier: string }) => p.identifier === "MOVE");
    for (const p of projects) await api(probePage, "PUT", `/projects/${p.id}`, { is_public: true });
    await probe.close();

    await scenario(browser, base, project.id, true, errors);
    await scenario(browser, base, project.id, false, errors);
    await keyboardDrag(browser, base, project.id, errors);
    await phoneScenario(browser, base, project.id, errors);

    assert.deepEqual(errors, [], "no page errors");
    console.log("status move: all checks passed");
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
