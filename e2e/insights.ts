#!/usr/bin/env bun
// Exercise Insights with a full issue history, a project with only pages,
// an empty project and a milestone with a failed required check.
import { strict as assert } from "node:assert";
import { mkdtempSync, rmSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { Database } from "bun:sqlite";
import { chromium, type Browser, type Page } from "playwright";
import { startFixture, type Fixture } from "./dock-fixture";

export async function seedReports(f: Fixture, scratch: string) {
  const api = async (path: string, body?: object, method = body ? "POST" : "GET") => {
    const r = await fetch(f.base + "/api" + path, {
      method, headers: { Authorization: `Bearer ${f.token}`, "Content-Type": "application/json" },
      body: body && JSON.stringify(body),
    });
    assert.ok(r.ok, `${method} ${path}: ${r.status}`);
    return r.json();
  };
  const shop = await api("/projects", { name: "Storefront", identifier: "SHOP" });
  const guides = await api("/projects", { name: "Store guides", identifier: "GUIDE" });
  const modules: number[] = [];
  for (const name of ["Checkout", "Receipts", "Accounts", "Billing", "Search", "Tax", "Orders", "Shipping"]) {
    modules.push((await api("/modules", { name, project_id: shop.id, status: "active" })).id);
  }
  const monday = new Date();
  monday.setUTCHours(0, 0, 0, 0);
  monday.setUTCDate(monday.getUTCDate() - (monday.getUTCDay() + 6) % 7);
  const day = (offset: number) => new Date(monday.getTime() + offset * 86400000).toISOString().slice(0, 10);
  const stamp = (offset: number) => `${day(offset)} 00:00:00`;
  const db = new Database(join(scratch, "dock-quality.db"));
  const opened = [5, 9, 14, 8, 16, 7, 10, 17, 12, 14, 18, 6];
  const closed = [3, 6, 8, 12, 11, 9, 12, 8, 14, 10, 13, 4];
  const names = ["Keep the original request ID when retrying a payment", "Send customers a single receipt after a retry",
    "Show the delivery date on invoices", "Update expired cards without losing the cart", "Reconcile a partial refund"];
  const ids: number[] = [];
  try {
    db.run("PRAGMA busy_timeout=5000");
    // Set dates on this disposable database so the test always spans
    // multiple Mondays, including the unfinished current week.
    db.transaction(() => {
      const actor = (db.query("SELECT id FROM users WHERE username='ada'").get() as {id: number}).id;
      const issue = db.prepare(`INSERT INTO issues(project_id,sequence,title,status,module_id,priority,created_at,updated_at)
        VALUES(?,?,?,?,?,?,?,?)`);
      const audit = db.prepare(`INSERT INTO audit_log(project_id,actor_user_id,transport,entity_type,entity_id,issue_id,action,field,new_value,ts)
        VALUES(?,?,'web','issue',?,?,'update','status',?,?)`);
      let seq = 0;
      for (let i = 1; i <= 510; i++) issue.run(shop.id, ++seq, `Legacy order ${i}`, "done", modules[i % 8], "none", stamp(-400), stamp(-398));
      const closingDays = closed.flatMap((n, i) => Array<number>(n).fill((i - 11) * 7));
      let n = 0;
      for (const [week, amount] of opened.entries()) {
        for (let i = 0; i < amount; i++, n++) {
          const created = (week - 11) * 7;
          const close = closingDays[n];
          const terminal = close !== undefined;
          const status = terminal ? (n % 11 === 0 ? "cancelled" : "done") : ["todo", "active", "todo", "backlog"][n % 4];
          const title = terminal ? `Reconcile order ${n + 1}` : names[ids.length] ?? `Verify the receipt for store ${ids.length + 1}`;
          const module = modules[n % 3 === 0 ? 0 : n % 8];
          const id = Number(issue.run(shop.id, ++seq, title, status, module, ["high", "medium", "low"][n % 3],
            stamp(created), stamp(close ?? created)).lastInsertRowid);
          if (!terminal) { ids.push(id); continue; }
          const elapsed = close > created ? 2 + (n % 6) * 3 : 0;
          const started = new Date(monday.getTime() + close * 86400000 - elapsed * 3600000).toISOString().slice(0, 19).replace("T", " ");
          if (elapsed) audit.run(shop.id, actor, id, id, "active", started);
          audit.run(shop.id, actor, id, id, status, stamp(close));
        }
      }
      db.run(`UPDATE audit_log SET ts=(SELECT created_at FROM issues WHERE id=entity_id),actor_user_id=?
        WHERE project_id=? AND entity_type='issue' AND action='create'`, [actor, shop.id]);
      for (const target of ids.slice(1, 5)) db.run("INSERT INTO issue_relations VALUES(?,?,'blocks')", [ids[0], target]);
      db.run("INSERT INTO issue_assignees(issue_id) VALUES(?)", [ids[5]]);
    })();
  } finally {
    db.close();
  }
  for (const title of ["Returns without a receipt", "Closing the register", "Opening a new store", "Preparing for inventory"]) {
    await api("/pages", { project_id: guides.id, title, status: "draft", content: "Read the receipt and verify the register." });
  }
  return { shop, guides, api, opened: opened.reduce((n, v) => n + v, 0), closed: closed.reduce((n, v) => n + v, 0) };
}

async function run(browser: Browser, f: Fixture, scratch: string) {
  const { shop, api, opened, closed } = await seedReports(f, scratch);
  const errors: string[] = [];
  async function visit(width: number, signedIn = true) {
    const page = await browser.newPage({
      viewport: { width, height: width > 768 ? 900 : 752 },
      hasTouch: width < 768, isMobile: width < 768, reducedMotion: "reduce",
    });
    if (signedIn) await page.context().addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true }]);
    await page.route("https://fonts.googleapis.com/**", route => route.fulfill({ contentType: "text/css", body: "" }));
    page.on("pageerror", e => errors.push(e.message));
    page.setDefaultTimeout(7500);
    return page;
  }
  const overflow = (p: Page) => p.evaluate(() => {
    const bad = document.querySelectorAll<HTMLElement>(".insights,.ir-report,.group-row,.ir-head,.readout,.results,.record");
    return [...bad].filter(e => e.scrollWidth > e.clientWidth + 1).map(e => e.className);
  });
  const p = await visit(1440);
  const url = `${f.base}/SHOP/insights`;
  let requests = 0;
  p.on("request", r => { if (r.url().includes("/insights?weeks=")) requests++; });
  await p.goto(url);
  const report = await api(`/projects/${shop.id}/insights?details=true`);
  assert.ok(report.status_counts.total > 500);
  const work = p.getByTestId("insights-work");
  await work.waitFor();
  assert.equal(requests, 1, "resolving a project must not restart the report load");
  const exact = (name: string) => p.getByRole("button", { name, exact: true });
  await exact(`Show ${opened} opened issues`).click();
  const records = p.getByTestId("insight-records");
  await records.getByRole("searchbox").fill("Keep the original");
  assert.equal(await records.getByRole("link").count(), 1);
  await p.keyboard.press("Escape");
  await records.waitFor({ state: "hidden" });
  const totals = report.details.weeks.reduce((a: number, w: {done: number}) => a + w.done, 0);
  await exact(`Show ${totals} done issues`).waitFor();
  await exact(`Show ${closed - totals} cancelled issues`).waitFor();
  const slider = p.getByRole("slider", { name: "Week" });
  await slider.press("Home");
  assert.match(await slider.getAttribute("aria-valuetext") ?? "", /5 opened, 2 done, 1 cancelled/);
  await slider.press("ArrowRight");
  assert.equal(await slider.getAttribute("aria-valuenow"), "2");
  await slider.press("End");
  assert.equal(await slider.getAttribute("aria-valuenow"), "12");
  await exact("Previous week").click();
  await p.getByTestId("insight-week").getByRole("button", { name: /Show 18 opened/ }).click();
  assert.equal(await records.getByRole("link").count(), 18);
  await p.keyboard.press("Escape");
  await exact("Show all 8 modules").click();
  assert.equal(await work.locator(".group-row").count(), 8);
  await work.getByLabel("Group issues by").selectOption("status");
  await exact("Done, All: " + report.status_counts.done).click();
  await records.getByRole("searchbox").fill("Legacy order 510");
  await records.getByText("Legacy order 510", { exact: true }).waitFor();
  await p.keyboard.press("Escape");
  await exact("Blocks 4 issues").click();
  assert.equal(await records.getByRole("link").count(), 4);
  await p.keyboard.press("Escape");
  const timing = p.getByTestId("insight-timing");
  await timing.locator("summary").click();
  await timing.getByLabel("Compare delivery times").selectOption("label");
  await timing.getByRole("button", { name: /No label/ }).click();
  await records.getByText(/Longest first/).waitFor();
  await p.keyboard.press("Escape");
  console.log("ok   weekly records, keyboard chart, samples, uncapped project groups and dependency drill-down");

  const delayed = Promise.withResolvers<void>();
  const started = Promise.withResolvers<void>();
  await p.route("**/insights?weeks=52&details=true", async route => {
    started.resolve();
    await delayed.promise;
    await route.continue();
  });
  await exact("52 weeks").click();
  await started.promise;
  await exact("4 weeks").click();
  await p.locator('[role=slider][aria-valuemax="4"]').waitFor();
  delayed.resolve();
  await p.route("**/insights?weeks=26&details=true", route => route.fulfill({ status: 503, json: { error: "Report unavailable" } }), { times: 1 });
  await exact("26 weeks").click();
  await p.getByRole("alert").getByText(/Report unavailable/).waitFor();
  assert.equal(await exact("4 weeks").getAttribute("aria-pressed"), "true");
  await exact("Try again").click();
  await p.locator('[role=slider][aria-valuemax="26"]').waitFor();
  assert.deepEqual(await overflow(p), []);
  console.log("ok   a slow response cannot replace a new window, failed switches keep the old report and retry");

  await p.goto(`${f.base}/MAP/insights`);
  await p.getByRole("heading", { name: "No project work yet" }).waitFor();
  await p.goto(`${f.base}/GUIDE/insights`);
  await p.getByTestId("insight-pages").getByText("4 pages", { exact: true }).click();
  assert.equal(await records.getByRole("link").count(), 4);
  await records.getByText("Opening a new store", { exact: true }).click();
  await p.waitForURL(/GUIDE\/pages\/\d+/);
  console.log("ok   empty and document-only projects");

  const phone = await visit(384);
  await phone.goto(url);
  await phone.getByRole("combobox", { name: "Weeks to chart" }).selectOption("52");
  await phone.locator('[role=slider][aria-valuemax="52"]').waitFor();
  await phone.getByRole("slider").tap();
  await phone.getByRole("button", { name: /Show \d+ done issues/ }).tap();
  await phone.getByTestId("insight-records").waitFor();
  assert.deepEqual(await overflow(phone), []);
  await phone.getByRole("button", { name: "Close list" }).tap();
  await phone.getByRole("button", { name: "Activity", exact: true }).tap();
  await phone.getByTestId("insight-actors").waitFor();
  await phone.getByLabel("Type of change").selectOption("issue_changes");
  assert.deepEqual(await overflow(phone), []);
  console.log("ok   touch, long windows and activity");

  const db = new Database(join(scratch, "dock-quality.db"));
  try {
    db.run("UPDATE issues SET created_at=datetime('now','-150 days') WHERE project_id=?", [shop.id]);
    db.run("UPDATE audit_log SET ts=datetime('now','-150 days') WHERE project_id=?", [shop.id]);
  } finally { db.close(); }
  await p.goto(url);
  await p.getByRole("heading", { name: "No issues opened or closed" }).waitFor();
  assert.equal(await p.getByTestId("insights-trend").count(), 0);
  await work.getByText("26 open", { exact: true }).waitFor();
  await exact("52 weeks").click();
  await p.locator('[role=slider][aria-valuemax="52"]').waitFor();
  console.log("ok   a quiet period still shows current work and access to earlier weeks");
  assert.deepEqual(errors, []);
}

if (import.meta.main) {
  const root = mkdtempSync(join(tmpdir(), "lific-insights-"));
  try {
    const fixture = await startFixture(process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific"), root);
    try {
      const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
      try { await run(browser, fixture, root); } finally { await browser.close(); }
    } finally { await fixture.stop(); }
  } finally { rmSync(root, { recursive: true, force: true }); }
}
