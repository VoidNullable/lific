#!/usr/bin/env bun
/**
 * The Modules list and Module detail against a real server.
 *
 *   1. Detail groups Active, Todo and Backlog, priority first and then the
 *      most recently updated, with closed issues folded behind a count that
 *      the keyboard opens and closes;
 *   2. counts, headings and rows agree, also for a module past the issue
 *      list's 500-row cap;
 *   3. a status change moves the issue to its new group without a reload;
 *   4. the list's one-line summary follows the selected tab, cards show
 *      active and cancelled issues, and Overview shows the same progress;
 *   5. New issue keeps the module, a new module opens straight away, and an
 *      empty or finished module says so;
 *   6. viewers and signed-out readers see the same groups without controls.
 *
 * Run:  cd e2e && bun modules.ts
 * Binary: $LIFIC_BIN, else target/debug/lific. Screenshots: $SHOTS, if set.
 */
import { strict as assert } from "node:assert";
import { Database } from "bun:sqlite";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { ADMIN, PASSWORD, startFixture, type Fixture } from "./dock-fixture";

const BIN = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const SHOTS = process.env.SHOTS;
const scratch = mkdtempSync(join(tmpdir(), "modules-"));
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const group = (page: Page, key: string) => page.locator(`main [data-group="${key}"]`);
const rows = (page: Page, key: string) =>
  group(page, key).locator("[data-identifier]").evaluateAll((els) => els.map((el) => el.getAttribute("data-identifier")));
const ok = (message: string) => console.log(`ok  ${message}`);
const shot = async (page: Page, name: string) => {
  if (SHOTS) await page.screenshot({ path: join(SHOTS, `${name}.png`), caret: "hide" });
};

let fixture: Fixture | undefined;
let browser: Browser | undefined;
let sql: Database | undefined;
try {
  const f = (fixture = await startFixture(BIN, scratch));
  sql = new Database(join(scratch, "dock-quality.db"));
  sql.exec("PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON");
  const db = sql;
  const pay = (db.query("SELECT id FROM projects WHERE identifier='PAY'").get() as { id: number }).id;
  const addModule = (name: string, status: string) =>
    Number(db.run("INSERT INTO modules(project_id,name,status) VALUES(?,?,?)", [pay, name, status]).lastInsertRowid);

  // Eight issues whose creation order, priority and recency all disagree.
  const order = addModule("Order", "active");
  const add = (seq: number, status: string, priority: string, updated: string) =>
    db.run(
      "INSERT INTO issues(project_id,module_id,sequence,title,status,priority,created_at,updated_at) VALUES(?,?,?,?,?,?,'2026-01-01 00:00:00',?)",
      [pay, order, seq, `Order ${seq}`, status, priority, updated],
    );
  add(101, "todo", "high", "2026-02-01 00:00:00");
  add(102, "todo", "high", "2026-03-01 00:00:00");
  add(103, "todo", "low", "2026-04-01 00:00:00");
  add(104, "backlog", "urgent", "2026-04-01 00:00:00");
  add(105, "active", "none", "2026-04-01 00:00:00");
  add(106, "active", "urgent", "2026-01-02 00:00:00");
  add(107, "done", "urgent", "2026-02-01 00:00:00");
  add(108, "cancelled", "low", "2026-03-01 00:00:00");

  // 1,200 issues, more than twice the issue list's cap, in a parked module.
  const large = addModule("Large", "backlog");
  db.run(
    `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<1200)
     INSERT INTO issues(project_id,module_id,sequence,title,status)
     SELECT ?,?,1000+i,'Large '||i,CASE WHEN i<=700 THEN 'done' WHEN i<=710 THEN 'active' ELSE 'todo' END FROM n`,
    [pay, large],
  );
  const finished = addModule("Finished", "done");
  db.run("INSERT INTO issues(project_id,module_id,sequence,title,status) VALUES(?,?,3000,'Shipped','done')", [pay, finished]);
  const empty = addModule("Empty", "active");

  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  const errors: string[] = [];
  const context = async (token: string | null, width = 1440, height = 900) => {
    const ctx: BrowserContext = await browser!.newContext({
      viewport: { width, height }, hasTouch: width < 768, isMobile: width < 768, reducedMotion: "reduce", serviceWorkers: "block",
    });
    await ctx.route(/fonts\.(googleapis|gstatic)\.com/, (r) => r.abort());
    if (token) await ctx.addCookies([{ name: "lific_token", value: token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
    const page = await ctx.newPage();
    page.setDefaultTimeout(12_000);
    page.on("pageerror", (e) => errors.push(e.message));
    return page;
  };
  // By way of another address, so a change after the # loads afresh. Loading
  // and then reloading at once can land in the moment the app puts a module's
  // list under it in the history, and reload the list instead.
  const open = async (page: Page, path: string) => {
    await page.goto(`${f.base}/api/health`);
    await page.goto(`${f.base}/#${path}`);
  };

  const page = await context(f.token);

  // 1. Order and folding.
  await open(page, `/PAY/modules/${order}`);
  await group(page, "active").waitFor();
  assert.deepEqual(
    await page.locator("main [data-group]").evaluateAll((els) => els.map((el) => el.getAttribute("data-group"))),
    ["active", "todo", "backlog", "closed"],
  );
  assert.deepEqual(await rows(page, "active"), ["PAY-106", "PAY-105"]);
  assert.deepEqual(await rows(page, "todo"), ["PAY-102", "PAY-101", "PAY-103"]);
  assert.deepEqual(await rows(page, "backlog"), ["PAY-104"]);
  assert.deepEqual(await rows(page, "closed"), []);
  const fold = page.getByRole("button", { name: /^Closed/ });
  assert.match(await fold.innerText(), /^Closed\s+2$/);
  assert.equal(await fold.getAttribute("aria-expanded"), "false");
  await shot(page, "order-folded");
  await fold.focus();
  await page.keyboard.press("Enter");
  assert.deepEqual(await rows(page, "closed"), ["PAY-108", "PAY-107"]);
  assert.equal(await fold.getAttribute("aria-expanded"), "true");
  await shot(page, "order-open");
  await page.keyboard.press("Space");
  assert.deepEqual(await rows(page, "closed"), []);
  assert.ok(await fold.evaluate((el) => el === document.activeElement), "the fold keeps focus");
  assert.match(await page.locator("main").innerText(), /1\/7 done\s+1 cancelled/);
  ok("detail: Active, Todo, Backlog by priority then recency, closed folded");

  // A wait shows on its row.
  await open(page, `/PAY/modules/${f.ids.modules.Billing}`);
  await page.locator(`main [data-identifier="${f.ids.issues.pilot.identifier}"] [data-wait-state]`).waitFor();
  ok("detail: a waiting issue says so");

  // 2. Past the 500-row cap.
  const started = performance.now();
  await open(page, `/PAY/modules/${large}`);
  await group(page, "active").waitFor();
  const ms = Math.round(performance.now() - started);
  assert.equal((await rows(page, "active")).length, 10);
  assert.equal((await rows(page, "todo")).length, 490);
  assert.match(await group(page, "todo").locator("h3").innerText(), /^Todo\s+490$/);
  await fold.click();
  assert.equal((await rows(page, "closed")).length, 700);
  assert.match(await page.locator("main").innerText(), /700\/1200 done/);
  ok(`detail: 1,200 issues, none missing, open rows after ${ms} ms`);

  // 3. A status change regroups the open page.
  await open(page, `/PAY/modules/${order}`);
  await group(page, "todo").waitFor();
  const id = (db.query("SELECT id FROM issues WHERE project_id=? AND sequence=101").get(pay) as { id: number }).id;
  const res = await fetch(`${f.base}/api/issues/${id}`, {
    method: "PUT",
    headers: { Authorization: `Bearer ${f.token}`, "Content-Type": "application/json" },
    body: JSON.stringify({ status: "active" }),
  });
  assert.ok(res.ok, `update: ${res.status}`);
  await group(page, "active").locator('[data-identifier="PAY-101"]').waitFor();
  assert.deepEqual(await rows(page, "active"), ["PAY-106", "PAY-101", "PAY-105"]);
  await page.getByRole("button", { name: "Status: Active" }).click();
  await page.getByRole("option", { name: "Paused" }).click();
  await page.getByRole("button", { name: "Status: Paused" }).waitFor();
  assert.equal((await rows(page, "active")).length, 3, "the module's own status leaves its issues alone");
  ok("detail: a status change moves the issue to its new group");

  // 4. The summary follows the tab. Cancelled issues left out, the fixture's
  //    four modules hold 10, 1 done; Order adds 7 with 1 done, Empty adds none.
  const summary = page.getByTestId("modules-summary");
  const tab = (name: string) => page.getByRole("tab", { name: new RegExp(`^${name}`) });
  await open(page, "/PAY/modules");
  await summary.waitFor();
  for (const [name, expected] of [
    ["Active", "2 of 17 issues done in 6 modules"],
    ["Backlog", "700 of 1200 issues done in 1 module"],
    ["Archive", "1 of 1 issue done in 1 module"],
    ["All", "703 of 1218 issues done in 8 modules"],
  ]) {
    await tab(name).click();
    assert.equal((await summary.innerText()).trim(), expected);
  }
  const card = page.locator("main button", { hasText: "Order" });
  assert.match(await card.innerText(), /1\/7 done · 3 active · 1 cancelled/);
  assert.match(await page.locator("main button", { hasText: "Checkout" }).innerText(), /0\/2 done(?! ·)/);
  await shot(page, "list-all");
  const small = await context(f.token, 320, 640);
  await small.addInitScript(() => localStorage.setItem("lific_font_scale", "lg"));
  await open(small, "/PAY/modules");
  await small.getByTestId("modules-summary").waitFor();
  assert.ok(
    await small.getByTestId("modules-summary").evaluate((el) => el.clientHeight < 1.5 * parseFloat(getComputedStyle(el).lineHeight)),
    "the summary stays on one line at 320px with large text",
  );
  await open(small, `/PAY/modules/${order}`);
  const target = small.getByRole("button", { name: /^Closed/ });
  await target.waitFor();
  assert.ok((await target.boundingBox())!.height >= 44, "the fold is a 44px touch target");
  await small.context().close();
  ok("list: one-line summary follows the tab, cards show active and cancelled");

  // 1 of 7: with the cancelled issue in the total it would read 13%.
  await open(page, "/PAY/overview");
  const overviewRow = page.getByTestId("overview-modules").getByRole("link", { name: /Order/ });
  assert.match(await overviewRow.innerText(), /14%/);
  await shot(page, "overview");
  ok("overview: a cancelled issue stays out of a module's progress");

  // 5. Creation, empty and finished modules.
  await open(page, `/PAY/modules/${order}`);
  await page.getByRole("button", { name: "New issue in this module" }).click();
  await page.waitForURL(new RegExp(`issues/new\\?module=${order}$`));
  await open(page, `/PAY/modules/${empty}`);
  await page.getByText("Nothing assigned here yet").waitFor();
  await page.getByRole("button", { name: "Add the first issue" }).waitFor();
  await open(page, `/PAY/modules/${finished}`);
  await page.getByText("Every issue here is closed.").waitFor();
  assert.match(await fold.innerText(), /^Closed\s+1$/);
  await shot(page, "finished");
  await open(page, "/PAY/modules");
  await page.getByRole("button", { name: "New module" }).click();
  await page.getByRole("textbox", { name: "Module name" }).fill("Fast");
  await page.keyboard.press("Enter");
  await page.getByText("Nothing assigned here yet").waitFor();
  assert.match(page.url(), /PAY\/modules\/\d+$/);
  ok("creation, empty and finished modules");

  // 6. Read-only readers.
  db.run("UPDATE project_members SET role='viewer' WHERE project_id=? AND user_id=(SELECT id FROM users WHERE username='max')", [pay]);
  const login = await fetch(`${f.base}/api/auth/login`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ identity: "max", password: PASSWORD }),
  });
  const viewer = login.headers.getSetCookie().map((c) => c.match(/^lific_token=([^;]+)/)?.[1]).find(Boolean);
  assert.ok(viewer, `no session for max beside ${ADMIN}`);
  for (const [who, token] of [["viewer", viewer], ["signed out", null]] as const) {
    const reader = await context(token);
    await open(reader, `/PAY/modules/${order}`);
    await group(reader, "active").waitFor();
    assert.deepEqual(await rows(reader, "active"), ["PAY-106", "PAY-101", "PAY-105"], who);
    await reader.getByRole("button", { name: /^Closed/ }).click();
    assert.deepEqual(await rows(reader, "closed"), ["PAY-108", "PAY-107"], who);
    assert.equal(await reader.getByRole("button", { name: "New issue in this module" }).count(), 0, who);
    await open(reader, "/PAY/modules");
    await reader.getByTestId("modules-summary").waitFor();
    assert.equal(await reader.getByRole("button", { name: "New module" }).count(), 0, who);
    await reader.context().close();
  }
  ok("viewers and signed-out readers see the groups without controls");

  assert.deepEqual(errors, []);
} finally {
  await browser?.close();
  sql?.close();
  await fixture?.stop();
  rmSync(scratch, { recursive: true, force: true });
}
