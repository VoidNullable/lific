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

/** A real activation, 40 completions and 60 selections from a Feature.
 *  The 61st Feature issue is intentionally outside the commitment. */
export async function seedGrowth(scratch: string, api: Awaited<ReturnType<typeof seedReports>>["api"]) {
  const release = await api("/projects", { name: "Store opening", identifier: "SHIP" });
  const db = new Database(join(scratch, "dock-quality.db"));
  const ids: number[] = [];
  try {
    db.run("PRAGMA busy_timeout=5000");
    db.transaction(() => {
      const add = db.prepare("INSERT INTO issues(project_id,sequence,title,status) VALUES(?,?,?,'todo')");
      for (let i = 1; i <= 161; i++) {
        const title = i <= 100 ? `Configure checkout for store ${i}` : `Test the handheld scanner at store ${i - 100}`;
        ids.push(Number(add.run(release.id, i, title).lastInsertRowid));
      }
    })();
    const ms = await api("/milestones", {
      project_id: release.id, title: "Open the new stores", issue_ids: ids.slice(0, 100),
      goal: "Every store can take a payment and print the receipt.",
    });
    await api(`/milestones/${ms.id}/activate`, undefined, "POST");
    db.run("UPDATE issues SET status='done' WHERE project_id=? AND sequence<=40", [release.id]);
    const feature = await api("/features", { project_id: release.id, title: "Handheld checkout", issue_ids: ids.slice(100, 160) });
    await api(`/milestones/${ms.id}/features`, { feature_id: feature.id, issue_ids: ids.slice(100, 160) });
    await api(`/features/${feature.id}/issues`, { issue_id: ids[160] });
    const plan = await api("/plans", { project_id: release.id, title: "First store rehearsal", steps: [
      { title: "Confirm checkout", issue_id: ids[0] }, { title: "Try the scanner", issue_id: ids[100] },
    ] });
    await api(`/milestones/${ms.id}/plans`, { plan_id: plan.id, issue_ids: [ids[0], ids[100]] });
    return { ms, ids, feature, plan };
  } finally { db.close(); }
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
    const bad = document.querySelectorAll<HTMLElement>(".insights,.ir-report,.group-row,.ir-head,.readout,.results,.record,.balance,.source-row,.week,.attention");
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
  assert.equal(await p.getByTestId("insights-scope").count(), 0);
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

  const pilot = await api(`/milestones/resolve/${f.ids.milestones.pilot}`);
  const planned = await api(`/milestones/resolve/${f.ids.milestones.planned}`);
  const scope = p.getByTestId("insights-scope");
  const pay = `${f.base}/PAY/insights`;
  const delivery = p.getByTestId("insights-delivery");
  await p.goto(pay);
  await delivery.getByText(/Too little completion history/).waitFor();
  assert.equal(await scope.inputValue(), String(pilot.id));
  const attention = p.getByTestId("scope-attention");
  await attention.getByText(/Store 7 received two credits/).waitFor();
  await attention.getByText("C2 pending").waitFor();
  await attention.getByText("C1 failed").click();
  await p.waitForURL(/PAY-MS-1\?check=1/);
  await p.goBack();
  await scope.selectOption(String(planned.id));
  await delivery.getByText("Not started").waitFor();
  await delivery.getByText(/Target .+, draft/).waitFor();
  assert.equal(await delivery.getByText("At start").count(), 0);
  await scope.selectOption("project");
  await work.waitFor();
  await p.reload();
  await delivery.waitFor();
  assert.equal(await scope.inputValue(), String(pilot.id));
  await p.route(`**/api/milestones/${planned.id}`, route => route.fulfill({ status: 503, json: { error: "Milestone unavailable" } }), { times: 1 });
  await scope.selectOption(String(planned.id));
  await p.getByText("Milestone unavailable", { exact: true }).waitFor();
  assert.equal(await delivery.count(), 0, "a failed switch must not display the previous milestone under another name");
  await exact("Try again").click();
  await delivery.getByText("Not started").waitFor();
  await p.evaluate(() => { location.hash = "/GUIDE/insights"; });
  await p.getByTestId("insight-pages").waitFor();
  assert.equal(await scope.count(), 0);
  assert.equal(await delivery.count(), 0);
  console.log("ok   active, planned and whole project, including required check evidence");

  // One moment, one day: the report and the Milestone page agree on both
  // sides of the reader's midnight.
  for (const [timezoneId, ...moments] of [
    ["America/Chicago", "2026-12-23T05:59:00Z", "2026-12-23T06:00:00Z"],
    ["UTC", "2026-12-22T23:59:00Z", "2026-12-23T00:00:00Z"],
    ["Asia/Tokyo", "2026-12-22T14:59:00Z", "2026-12-22T15:00:00Z"],
  ]) {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, timezoneId, reducedMotion: "reduce" });
    await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true }]);
    for (const [i, moment] of moments.entries()) {
      const day = ["Dec 22", "Dec 23"][i];
      const q = await context.newPage();
      await q.clock.setFixedTime(moment);
      // The server never rewrites an activation, so date it on the way in.
      await q.route(`**/api/milestones/**`, async route => {
        const response = await route.fetch();
        const json = await response.json();
        if (json.id === pilot.id) Object.assign(json, { activated_at: moment.slice(0, 19).replace("T", " "), target_date: "2026-12-20" });
        await route.fulfill({ response, json });
      });
      await q.goto(pay);
      const report = q.getByTestId("insights-delivery");
      await report.waitFor();
      const text = await report.innerText();
      assert.ok(text.includes(`Matches starting scope · ${day}`), `${timezoneId} ${moment}: ${text}`);
      assert.ok(text.includes(`Target Dec 20 · ${i + 2} days past`), `${timezoneId} ${moment}: ${text}`);
      await q.goto(`${f.base}/PAY/milestones/${pilot.identifier}`);
      const started = q.locator('[data-field="started"]').first();
      await started.waitFor({ state: "attached" });
      assert.ok((await started.textContent())!.includes(`${day},`), `${timezoneId} ${moment}: Milestone page`);
      await q.close();
    }
    await context.close();
  }
  console.log("ok   start dates match the Milestone page around midnight in Chicago, UTC and Tokyo");

  const secret = await api("/issues", { project_id: shop.id, title: "Private contract review" });
  await api("/issues/link", { source: secret.identifier, target: f.ids.issues.retry.identifier, relation_type: "blocks" });
  const visitor = await visit(320, false);
  await visitor.goto(pay);
  await visitor.getByTestId("scope-attention").getByText(/in a project you can’t open/).waitFor();
  assert.doesNotMatch(await visitor.getByTestId("insights").innerText(), /SHOP-|Private contract review/);
  await visitor.getByTestId("scope-weeks").locator("summary").tap();
  assert.deepEqual(await overflow(visitor), []);
  await visitor.getByTestId("insights-scope").selectOption("project");
  await visitor.getByRole("button", { name: /^\d+ blocked$/ }).tap();
  const visible = await visitor.getByTestId("insight-records").innerText();
  assert.doesNotMatch(visible, /SHOP-|Private contract review/);
  assert.match(visible, /Blocked/);
  await visitor.close();
  console.log("ok   published phone view counts restricted blockers without naming them");

  const { ms, ids, feature, plan } = await seedGrowth(scratch, api);
  const ship = `${f.base}/SHIP/insights`;
  const sources = p.getByTestId("scope-sources");
  await p.goto(ship);
  await delivery.getByText("120 issues remaining").waitFor();
  await delivery.getByText(/40 of 160 delivered\. 20 more open/).waitFor();
  await exact("At start · Open: 100").waitFor();
  await exact("Added since the start: 60").click();
  await records.getByRole("searchbox").fill("scanner at store 60");
  assert.equal(await records.getByRole("link").count(), 1);
  await p.keyboard.press("Escape");
  await sources.getByRole("button", { name: "Handheld checkout · Open: 60" }).click();
  await records.getByRole("searchbox").fill("scanner at store 61");
  await records.getByText("No matching records.").waitFor();
  await p.keyboard.press("Escape");
  assert.equal(await sources.getByRole("link", { name: /Handheld checkout/ }).getAttribute("href"), `#/SHIP/features/${feature.identifier}`);
  assert.equal(await sources.getByRole("link", { name: /First store rehearsal/ }).getAttribute("href"), `#/SHIP/plans/${plan.id}`);
  await sources.getByRole("button", { name: "First store rehearsal · Open: 1" }).waitFor();
  const weekly = p.getByTestId("scope-weeks");
  await weekly.locator("summary").click();
  await weekly.getByRole("button", { name: /Done: 40/ }).waitFor();
  await weekly.getByRole("button", { name: /Added: 60/ }).waitFor();
  await p.getByTestId("project-view-switch").getByText("Overview").click();
  await p.getByTestId("overview-delivery").getByText("40 of 160", { exact: true }).waitFor();
  await p.getByTestId("delivery-open").click();
  await p.locator("[data-planning-instrument]").getByText("40 of 160", { exact: true }).waitFor();
  await phone.goto(ship);
  await phone.getByTestId("scope-weeks").locator("summary").tap();
  assert.deepEqual(await overflow(phone), []);
  console.log("ok   100 open, 40 done, 60 added, 120 left, matched with Overview and Milestones");

  await api(`/milestones/${ms.id}/issues/${ids[44]}`, undefined, "DELETE");
  await api(`/issues/${ids[45]}`, { status: "cancelled" }, "PUT");
  await p.goto(ship);
  await delivery.getByText("118 issues remaining").waitFor();
  await exact("Now · Done: 40").waitFor();
  await exact("Removed since the start: 1").click();
  await records.getByText("SHIP-45", { exact: false }).waitFor();
  await p.keyboard.press("Escape");
  await weekly.locator("summary").click();
  await weekly.getByRole("button", { name: /Removed: 1/ }).waitFor();
  await weekly.getByRole("button", { name: /Cancelled: 1/ }).waitFor();
  await api(`/milestones/${ms.id}/complete`, undefined, "POST");
  await api(`/issues/${ids[0]}`, { status: "active" }, "PUT");
  await p.reload();
  await work.waitFor();
  await scope.selectOption(String(ms.id));
  await delivery.getByText(/118 issues open at close/).waitFor();
  const close = delivery.locator(".balance.line").last();
  assert.deepEqual(await close.locator(".value").allTextContents(), ["118", "40", "1", "159"]);
  assert.equal(await close.getByRole("button").count(), 0);
  assert.equal(await sources.count(), 0);
  console.log("ok   removals and cancellations never deliver work, closed figures survive reopening");

  await api(`/milestones/${planned.id}/activate`, undefined, "POST");
  await p.goto(pay);
  await scope.selectOption(String(planned.id));
  await p.reload();
  await delivery.waitFor();
  assert.equal(await scope.inputValue(), String(planned.id));
  await p.getByTestId("project-view-switch").getByText("Overview").click();
  await p.getByTestId("overview-delivery").getByRole("tab", { selected: true, name: planned.title }).waitFor();
  console.log("ok   the active choice is shared with Overview and survives reload");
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
