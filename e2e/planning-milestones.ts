#!/usr/bin/env bun
// Milestones in the web UI, end to end (LIF-507 scope and starting baseline,
// LIF-527 acceptance kept apart from closing the work).
//
// Self-terminating: starts a lific binary on a free port with a throwaway
// database, seeds ordinary Issues and a Plan through the REST API, then
// drives the real pages in Chromium:
//
//   - an ordinary project gets a calm empty index, no setup;
//   - a planned pilot of ordinary Issues is made from the index and filled
//     through "Add work"; work started before activation records no baseline;
//   - Activate records the starting scope; an Issue added and one removed
//     afterwards show as changes, and the removed one is never delivered;
//   - a shared Plan that reaches an Issue already in scope counts it once,
//     and a step added to the Plan later leaves the commitment alone;
//   - with every Issue closed and the replay check failed, the page says not
//     ready, Complete stays locked and leads to the failed check's evidence;
//   - passing the check completes nothing; the explicit Complete does, and
//     the final figures are frozen;
//   - a viewer reads the same page without any write control.
//
// Usage: LIFIC_BIN=<debug lific built with this web/dist> bun planning-milestones.ts
import { strict as assert } from "node:assert";
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Page } from "playwright";

const BIN = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const PW = "milestone-e2e-password-2026";
const UA = "Mozilla/5.0 (X11; Linux x86_64) Chrome/130.0 Safari/537.36";

function cli(config: string, db: string, args: string[]) {
  execFileSync(BIN, ["--config", config, "--db", db, ...args], { stdio: ["ignore", "pipe", "pipe"] });
}

function freePort(): Promise<number> {
  return new Promise((res, rej) => {
    const srv = createServer();
    srv.listen(0, "127.0.0.1", () => {
      const a = srv.address();
      if (a && typeof a === "object") srv.close(() => res(a.port));
      else srv.close(() => rej(new Error("no port")));
    });
  });
}

let base = "";
const cookies: Record<string, string> = {};

async function login(who: string): Promise<string> {
  const res = await fetch(`${base}/api/auth/login`, {
    method: "POST",
    headers: { "Content-Type": "application/json", Origin: base, "User-Agent": UA },
    body: JSON.stringify({ identity: who, password: PW }),
  });
  const cookie = res.headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
  if (!res.ok || !cookie) throw new Error(`login ${who}: ${res.status}`);
  return cookie;
}

async function api(method: string, path: string, body?: unknown): Promise<any> {
  const res = await fetch(`${base}/api${path}`, {
    method,
    headers: { Cookie: cookies.blake, Origin: base, "User-Agent": UA, "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${text}`);
  return text ? JSON.parse(text) : null;
}

async function signIn(browser: Browser, who: string, phone = false): Promise<Page> {
  const ctx = await browser.newContext(
    phone
      ? { viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, reducedMotion: "reduce" }
      : { viewport: { width: 1440, height: 1000 }, reducedMotion: "reduce" },
  );
  const page = await ctx.newPage();
  page.setDefaultTimeout(15_000);
  page.on("pageerror", (e) => pageErrors.push(`${who}: ${e.message}`));
  await page.goto(`${base}/login`);
  await page.fill("#login-identity", who);
  await page.fill("#login-password", PW);
  await page.click("button[type=submit]");
  await page.waitForURL((u) => !u.href.includes("login"));
  return page;
}

const pageErrors: string[] = [];
const ok = (msg: string) => console.log(`ok   ${msg}`);

async function scopeIdentifiers(page: Page): Promise<string[]> {
  return page.locator("[data-scope-issue]").evaluateAll((els) => els.map((e) => e.getAttribute("data-scope-issue")!));
}

async function addIssueFromPicker(page: Page, identifier: string) {
  await page.locator("[data-add-work]").click();
  await page.getByRole("menuitem", { name: /An Issue/ }).click();
  const input = page.getByPlaceholder(/Search PILOT issues/);
  await input.waitFor();
  await input.fill(identifier);
  await page.locator('[data-idx="0"]', { hasText: identifier }).waitFor();
  await page.keyboard.press("Enter");
  await page.locator(`[data-scope-issue="${identifier}"]`).waitFor();
}

async function main(): Promise<number> {
  const dir = mkdtempSync(join(tmpdir(), "lific-ms-e2e-"));
  const config = join(dir, "lific.toml");
  const db = join(dir, "lific.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  const deadline = setTimeout(() => {
    console.error("planning-milestones: deadline exceeded");
    server?.kill("SIGKILL");
    process.exit(1);
  }, 420_000);
  try {
    cli(config, db, ["init", "--no-service", "--json", "--name", "Blake", "--auth-mode", "passwords", "--password", PW]);
    cli(config, db, ["user", "create", "--username", "vera", "--email", "vera@example.com", "--password", PW]);
    cli(config, db, ["project", "create", "--name", "Refund pilot", "--identifier", "PILOT", "--json"]);
    cli(config, db, ["project", "create", "--name", "Plain", "--identifier", "PLAIN", "--json"]);
    cli(config, db, ["member", "add", "--project", "PILOT", "--user", "vera", "--role", "viewer"]);
    const port = await freePort();
    base = `http://127.0.0.1:${port}`;
    server = spawn(BIN, ["--config", config, "--db", db, "start", "--port", String(port), "--host", "127.0.0.1"], {
      stdio: "ignore",
    });
    for (let i = 0; ; i++) {
      try {
        if ((await fetch(`${base}/`)).ok) break;
      } catch {}
      if (i > 200) throw new Error("server did not start");
      await Bun.sleep(150);
    }
    cookies.blake = await login("blake");

    // ── Seed: ordinary Issues and a Plan, nothing else ──
    const projects = await api("GET", "/projects");
    const pilotProject = projects.find((p: any) => p.identifier === "PILOT");
    const issue = async (title: string) =>
      api("POST", "/issues", { project_id: pilotProject.id, title, status: "todo", priority: "medium" });
    const reqid = await issue("Save the refund request ID before calling the provider");
    const retry = await issue("Retrying a refund after a timeout can pay twice");
    const ratelimit = await issue("Rate limit the refunds endpoint per store");
    const button = await issue("Refund button stays enabled after the first click");
    const ledger = await issue("Simulate a lost provider reply and check the ledger");
    const plan = await api("POST", "/plans", {
      project_id: pilotProject.id,
      title: "Make refund retries safe",
      steps: [
        { title: "Reuse the request ID after a timeout", issue_id: retry.id },
        { title: "Simulate a lost reply", issue_id: ledger.id },
      ],
    });

    browser = await chromium.launch(
      process.env.PLAYWRIGHT_EXECUTABLE_PATH ? { executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH } : {},
    );
    const page = await signIn(browser, "blake");

    // ── An ordinary project: no setup, no prompt ──
    await page.goto(`${base}/#/PLAIN/milestones`);
    await page.locator("[data-milestones-empty]").waitFor();
    assert.equal(await page.locator("[data-milestone-row]").count(), 0);
    ok("an ordinary project shows a calm empty index with no setup");

    // ── Create the pilot from a name ──
    await page.goto(`${base}/#/PILOT/milestones`);
    // An empty index offers creation once, in its empty state (the topbar
    // button appears once a milestone exists); C does the same.
    assert.equal(await page.locator("[data-new-milestone]").count(), 0, "no duplicate create action on an empty index");
    await page.locator("[data-milestones-empty]").getByRole("button", { name: "New milestone" }).click();
    await page.getByLabel("Milestone name").fill("Refunds pilot");
    await page.keyboard.press("Enter");
    await page.waitForURL(/\/milestones\/PILOT-MS-1/);
    await page.locator('[data-milestone-status="planned"]').waitFor();
    await page.locator('[data-milestone-readiness][data-verdict="not-started"]').waitFor();
    assert.equal(await page.locator("[data-planning-instrument]").count(), 0, "no line before activation");
    ok("a milestone is created from its name and starts planned, with no line");

    // ── Explicit membership: ordinary Issues through Add work ──
    for (const i of [reqid, retry, ratelimit]) await addIssueFromPicker(page, i.identifier);
    // Work starts before activation: still no starting scope.
    await api("PUT", `/issues/${reqid.id}`, { status: "active" });
    await page.reload();
    await page.locator(`[data-scope-issue="${reqid.identifier}"]`).waitFor();
    assert.equal(await page.locator('[data-field="started"]').count(), 0, "no baseline before activation");
    assert.equal(await page.locator('[data-milestone-readiness][data-verdict="not-started"]').count(), 1);
    ok("work started before activation records no starting scope");

    // ── Activate: the starting scope is recorded once ──
    await page.locator('[data-primary="activate"]').click();
    const confirm = page.locator("[data-milestone-confirm]");
    await confirm.waitFor();
    assert.match(await confirm.innerText(), /3 Issues/);
    await confirm.getByRole("button", { name: "Activate" }).click();
    await page.locator('[data-milestone-status="active"]').waitFor();
    await page.locator("[data-baseline-toggle]", { hasText: "Starting scope: 3 Issues" }).waitFor();
    ok("Activate confirms the starting scope and records it");

    // ── Change the scope after the start ──
    await addIssueFromPicker(page, button.identifier);
    await page
      .locator(`[data-scope-issue="${button.identifier}"]`)
      .getByText(/^Added /)
      .waitFor();
    await api("PUT", `/issues/${ratelimit.id}`, { status: "done" });
    await page.reload();
    const row = page.locator(`[data-scope-issue="${ratelimit.identifier}"]`);
    await row.hover();
    await row.getByRole("button", { name: `Remove ${ratelimit.identifier} from this milestone` }).click();
    const removed = page.locator("[data-scope-removed]");
    await removed.getByText("Not counted").waitFor();
    assert.ok((await removed.innerText()).includes(ratelimit.identifier));
    await page.locator("[data-baseline-toggle]").click();
    const baseline = page.locator("#ms-baseline");
    for (const i of [reqid, retry, ratelimit]) await baseline.getByText(i.identifier, { exact: true }).waitFor();
    assert.equal(await baseline.getByText(button.identifier, { exact: true }).count(), 0, "added work is not in the baseline");
    let ms = await api("GET", "/milestones/resolve/PILOT-MS-1");
    assert.deepEqual(
      { baseline: ms.figures.baseline, added: ms.figures.added, removed: ms.figures.removed, delivered: ms.figures.delivered },
      { baseline: 3, added: 1, removed: 1, delivered: 0 },
    );
    ok("an added Issue is marked added, a removed done Issue is not delivered, the starting scope is intact");

    // ── A shared Plan reaches an Issue already in scope: counted once ──
    await page.locator("[data-add-work]").click();
    await page.getByRole("menuitem", { name: /Plan/ }).click();
    await page.locator('[data-record-picker] [role="option"]').first().waitFor();
    await page.keyboard.type("refund retries");
    await page.locator('[data-record-picker] [role="option"]', { hasText: plan.identifier }).waitFor();
    await page.keyboard.press("Enter");
    const dialog = page.locator("[data-plan-scope-dialog]");
    await dialog.getByText("Already in scope, counted once").waitFor();
    await dialog.locator("[data-confirm]:not([disabled])").click();
    await dialog.waitFor({ state: "detached" });
    await page
      .locator(`[data-scope-issue="${retry.identifier}"]`)
      .getByText(`Also in ${plan.identifier}, counted once`)
      .waitFor();
    await page.locator(`[data-scope-plan="${plan.identifier}"]`).waitFor();
    const ids = await scopeIdentifiers(page);
    assert.equal(ids.filter((i) => i === retry.identifier).length, 1, "the shared Issue is one row");
    assert.equal(new Set(ids).size, ids.length);
    ok("a shared Plan's Issue already in scope is shown and counted once");

    // An exploratory step added to the Plan later leaves the commitment alone.
    const before = (await api("GET", "/milestones/resolve/PILOT-MS-1")).figures.scope;
    const extra = await issue("Explore provider webhooks for refunds");
    await api("POST", `/plans/${plan.id}/steps`, { title: "Explore webhooks", issue_id: extra.id });
    await page.reload();
    await page.locator(`[data-scope-plan="${plan.identifier}"]`).waitFor();
    assert.equal(await page.locator(`[data-scope-issue="${extra.identifier}"]`).count(), 0);
    assert.equal((await api("GET", "/milestones/resolve/PILOT-MS-1")).figures.scope, before);
    ok("a step added to the Plan later does not join the committed scope");

    // ── A blocker outside the scope says so where it is listed ──
    await api("POST", "/issues/link", { source: extra.identifier, target: ledger.identifier, relation_type: "blocks" });
    await api("POST", "/issues/link", { source: retry.identifier, target: button.identifier, relation_type: "blocks" });
    await page.reload();
    await page
      .locator(`[data-scope-issue="${ledger.identifier}"]`)
      .getByText(`Blocked by ${extra.identifier}, not in this milestone`)
      .waitFor();
    const held = page.locator('[data-field="blocking"] li');
    await held.filter({ hasText: extra.identifier }).getByText("Not in this milestone").waitFor();
    assert.equal(await held.filter({ hasText: button.identifier }).locator("[data-blocker-outside]").count(), 0);
    ok("a blocker outside the milestone is named as outside; one in scope is not");

    // ── Acceptance: closed work is not a verified outcome ──
    ms = await api("POST", `/milestones/${ms.id}/checks`, {
      title: "Replay each accepted refund 100 times",
      description: "For each pilot store, replay the same accepted refund 100 times after losing its response. One credit per original request.",
    });
    const c1 = ms.checks[0];
    for (const i of [reqid, retry, button, ledger]) await api("PUT", `/issues/${i.id}`, { status: "done" });
    await api("POST", `/milestones/${ms.id}/checks/${c1.id}/results`, {
      result: "failed",
      note: "Store 7 received two credits on replay 63 of 100.",
      url: "https://ci.example.com/pilot/63",
    });
    await page.reload();
    await page.locator('[data-milestone-readiness][data-verdict="blocked"]').waitFor();
    const caption = await page.locator("[data-planning-instrument]").innerText();
    assert.match(caption, /4 of 4/, "all work delivered");
    const locked = page.locator('[data-primary="complete-locked"]');
    assert.equal(await locked.getAttribute("aria-disabled"), "true");
    assert.match((await page.locator("#ms-lock-reason").textContent()) ?? "", /C1 failed/);
    // aria-disabled, not disabled: it still answers a click by showing why.
    await locked.click({ force: true });
    await page.waitForURL(/check=1/);
    await page.getByText("Store 7 received two credits on replay 63 of 100.").first().waitFor();
    ok("every Issue closed with C1 failed: not ready, Complete locked, and it leads to the evidence");

    // A fresh session reads the same failure.
    const fresh = await signIn(browser, "blake");
    await fresh.goto(`${base}/#/PILOT/milestones/PILOT-MS-1`);
    await fresh.locator("[data-evidence-link]").click();
    await fresh.waitForURL(/check=1/);
    await fresh.getByText("Store 7 received two credits on replay 63 of 100.").first().waitFor();
    await fresh.context().close();
    ok("a fresh session follows the evidence link to the failed check");

    // Passing the check completes nothing by itself.
    await api("POST", `/milestones/${ms.id}/checks/${c1.id}/results`, { result: "passed", note: "100 of 100 replays, one credit each." });
    await page.goto(`${base}/#/PILOT/milestones/PILOT-MS-1`);
    await page.locator('[data-milestone-readiness][data-verdict="ready"]').waitFor();
    await page.locator('[data-milestone-status="active"]').waitFor();
    assert.equal((await api("GET", "/milestones/resolve/PILOT-MS-1")).status, "active");
    await page.locator('[data-primary="complete"]').click();
    await page.locator("[data-milestone-confirm]").getByRole("button", { name: "Complete milestone" }).click();
    await page.locator('[data-milestone-status="completed"]').waitFor();
    await page.locator('[data-field="closed"]').getByText(/Final: 4 of 4 delivered/).waitFor();
    assert.equal(await page.locator("[data-add-work]").count(), 0, "a closed milestone takes no new work");
    ok("passing the check leaves it active; the explicit Complete closes it with frozen figures");

    // The index shows it closed, with its record.
    await page.goto(`${base}/#/PILOT/milestones`);
    await page.locator('[data-milestone-group="closed"] [data-milestone-row="PILOT-MS-1"]').waitFor();
    ok("the index lists it under Closed");

    // ── Activation counts cancelled scope the way the server records it ──
    const cutA = await issue("Drop the legacy refund form");
    const cutB = await issue("Translate the refund emails");
    await api("PUT", `/issues/${cutB.id}`, { status: "cancelled" });
    const cut = await api("POST", "/milestones", {
      project_id: pilotProject.id,
      title: "Refund cleanup",
      issue_ids: [cutA.id, cutB.id],
    });
    await page.goto(`${base}/#/PILOT/milestones/${cut.identifier}`);
    await page.locator('[data-primary="activate"]').click();
    const cutConfirm = page.locator("[data-milestone-confirm]");
    await cutConfirm.waitFor();
    assert.match(await cutConfirm.innerText(), /starting scope: 2 Issues, including 1 cancelled\./);
    await cutConfirm.getByRole("button", { name: "Activate" }).click();
    await page.locator('[data-milestone-status="active"]').waitFor();
    await page.locator("[data-baseline-toggle]", { hasText: "Starting scope: 2 Issues" }).waitFor();
    assert.equal((await api("GET", `/milestones/${cut.id}`)).figures.baseline, 2);
    ok("the activation preview counts a cancelled Issue, as the recorded starting scope does");

    // ── Two people on one Milestone ──
    // The date notice includes the year only outside the browser's current year.
    const nextYear = await page.evaluate(() => new Date().getFullYear() + 1);
    const shared = await api("POST", "/milestones", {
      project_id: pilotProject.id, title: "Shared", goal: "First goal.", target_date: `${nextYear}-03-01`, issue_ids: [cutA.id],
    });
    const stored = () => api("GET", `/milestones/${shared.id}`);
    const elsewhere = (body: unknown) => api("PUT", `/milestones/${shared.id}`, body);
    const notice = page.locator("[data-edit-notice]");
    await page.goto(`${base}/#/PILOT/milestones/${shared.identifier}`);
    const goal = page.getByLabel("Goal", { exact: true });
    await page.getByText("First goal.").click();
    await goal.fill("My goal.");
    await elsewhere({ goal: "Their goal." });
    await page.keyboard.press("Tab");
    await notice.getByText("Their goal.").waitFor();
    assert.equal(await goal.inputValue(), "My goal.", "the draft stays");
    assert.equal((await stored()).goal, "Their goal.", "nothing is replaced unseen");
    // A third version is caught too.
    await elsewhere({ goal: "Their second goal." });
    await notice.getByRole("button", { name: "Save mine" }).click();
    await notice.getByText("Their second goal.").waitFor();
    await notice.getByRole("button", { name: "Save mine" }).click();
    await goal.waitFor({ state: "detached" });
    assert.equal((await stored()).goal, "My goal.");
    const title = page.getByLabel("Milestone name");
    await page.getByRole("button", { name: "Shared", exact: true }).click();
    await title.fill("Mine");
    await elsewhere({ title: "Theirs" });
    await page.keyboard.press("Enter");
    await notice.getByText("Theirs", { exact: true }).waitFor();
    await notice.getByRole("button", { name: "Use the current one" }).click();
    await page.getByRole("heading", { level: 1, name: "Theirs" }).waitFor();
    assert.equal((await stored()).title, "Theirs");
    await page.locator('[data-date-trigger="target_date"]').click();
    const date = page.locator('[data-date-input="target_date"]');
    await elsewhere({ target_date: `${nextYear}-04-02` });
    await date.fill(`${nextYear}-05-03`);
    await notice.getByText(`Apr 2, ${nextYear}`, { exact: true }).waitFor();
    assert.equal(await date.inputValue(), `${nextYear}-05-03`, "the picked date stays");
    await notice.getByRole("button", { name: "Save mine" }).click();
    await date.waitFor({ state: "detached" });
    assert.equal((await stored()).target_date, `${nextYear}-05-03`);
    ok("a goal, name or date changed elsewhere mid-edit is shown, never replaced unseen");

    await page.getByText("My goal.").click();
    await goal.fill("Typed offline.");
    await page.route("**/api/milestones/**", (route) => route.abort());
    await page.keyboard.press("Enter");
    await notice.getByRole("button", { name: "Try again" }).waitFor();
    assert.equal(await goal.inputValue(), "Typed offline.");
    await page.unroute("**/api/milestones/**");
    await notice.getByRole("button", { name: "Try again" }).click();
    await goal.waitFor({ state: "detached" });
    assert.equal((await stored()).goal, "Typed offline.");
    ok("a failed save keeps the draft in its field and can be tried again");

    // ── One-way moves: fast input and a second session ──
    const panel = page.locator("[data-milestone-confirm]");
    await page.locator('[data-primary="activate"]').dblclick();
    await panel.waitFor();
    assert.equal(await panel.count(), 1, "a double click leaves the confirmation open");
    await api("POST", `/milestones/${shared.id}/issues`, { issue_id: cutB.id });
    await panel.getByRole("button", { name: "Activate" }).dblclick();
    await panel.getByText(/changed while this was open/).waitFor();
    await panel.getByText(/starting scope: 2 Issues/).waitFor();
    assert.equal((await stored()).status, "planned", "a double click never accepts figures it hasn't shown");
    await page.waitForTimeout(450);
    await panel.getByRole("button", { name: "Activate" }).click();
    await page.locator('[data-milestone-status="active"]').waitFor();
    await page.locator('[data-primary="complete"]').focus();
    await page.keyboard.press("Enter");
    await panel.waitFor();
    await page.keyboard.press("Enter");
    await page.waitForTimeout(500);
    assert.equal((await stored()).status, "active", "the Enter that opens the confirmation can't also complete");
    await api("POST", `/milestones/${shared.id}/checks`, { title: "Support signs off" });
    await page.keyboard.press("Enter");
    await panel.getByText(/Locked while this was open: C1 pending/).waitFor();
    assert.equal((await stored()).status, "active");
    const late = (await stored()).checks[0];
    await api("POST", `/milestones/${shared.id}/checks/${late.id}/results`, { result: "passed" });
    await api("POST", `/milestones/${shared.id}/complete`);
    await page.waitForTimeout(450);
    await panel.getByRole("button", { name: "Complete milestone" }).click();
    await page.getByText(`${shared.identifier} is already completed`).waitFor();
    await panel.waitFor({ state: "detached" });
    await page.locator('[data-milestone-status="completed"]').waitFor();
    assert.equal(await page.evaluate(() => document.activeElement?.id), "ms-verdict", "focus lands on the outcome");
    ok("fast input never completes unread, and a check, scope or status changed elsewhere stops the confirmation");

    // ── A Milestone made from Plan detail takes only the chosen Issues ──
    const stepA = await issue("Alert on refunds stuck in pending");
    const stepB = await issue("Document the refund retry runbook");
    const harden = await api("POST", "/plans", {
      project_id: pilotProject.id,
      title: "Harden refund operations",
      steps: [
        { title: "Alerting", issue_id: stepA.id },
        { title: "Runbook", issue_id: stepB.id },
      ],
    });
    const named = async (title: string) =>
      ((await api("GET", `/milestones?project_id=${pilotProject.id}`)) as any[]).filter((m) => m.title === title);
    const createFromPlan = async (name: string) => {
      await page.goto(`${base}/#/PILOT/plans/${harden.id}`);
      await page.getByRole("button", { name: "More actions" }).first().click();
      await page.getByRole("menuitem", { name: "Add to a milestone…" }).click();
      await page.locator('[data-record-picker="milestone"]').waitFor();
      await page.keyboard.type(name);
      await page.locator('[data-record-picker] [role="option"]', { hasText: `Create milestone “${name}”` }).click();
      const dialog = page.locator("[data-plan-scope-dialog]");
      await dialog.getByText(stepB.identifier).waitFor();
      return dialog;
    };

    // Creating shows the preview first; nothing joins before a choice.
    let scopeDialog = await createFromPlan("Refund draft");
    let made = await named("Refund draft");
    assert.equal(made.length, 1);
    assert.equal(made[0].figures.scope, 0, "nothing is in scope while the choice is open");
    assert.equal(made[0].plan_count, 0, "the plan is not linked while the choice is open");
    await api("PUT", `/milestones/${made[0].id}`, { goal: "A concurrent edit" });
    await scopeDialog.getByRole("button", { name: "Skip for now" }).click();
    await scopeDialog.waitFor({ state: "detached" });
    await page.getByText(`Created ${made[0].identifier} without linking this plan`).waitFor();
    const kept = await api("GET", `/milestones/${made[0].id}`);
    assert.equal(kept.goal, "A concurrent edit");
    assert.equal(kept.plan_count, 0);
    assert.equal(kept.figures.scope, 0);
    ok("skipping the plan selection preserves the saved milestone and concurrent edits");

    scopeDialog = await createFromPlan("Refund operations");
    await scopeDialog.getByRole("checkbox").nth(1).uncheck();
    await scopeDialog.getByRole("button", { name: "Add 1 Issue" }).click();
    await scopeDialog.waitFor({ state: "detached" });
    made = await named("Refund operations");
    assert.equal(made.length, 1);
    const chosen = await api("GET", `/milestones/${made[0].id}`);
    assert.deepEqual(chosen.issues.map((i: any) => i.identifier), [stepA.identifier], "only the chosen Issue joins");
    assert.equal(chosen.plans.length, 1, "the plan is linked for context");
    await page.locator('[data-planning-field="milestone"]').getByText("Refund operations").waitFor();
    ok("confirming takes exactly the Issues left checked");

    // ── A viewer reads without write controls ──
    const viewer = await signIn(browser, "vera");
    await viewer.goto(`${base}/#/PILOT/milestones/PILOT-MS-1`);
    await viewer.locator("[data-milestone-scope]").waitFor();
    assert.equal(await viewer.locator("[data-add-work]").count(), 0);
    assert.equal(await viewer.locator("[data-primary]").count(), 0);
    assert.equal(await viewer.getByRole("button", { name: /^Remove / }).count(), 0);
    await viewer.goto(`${base}/#/PILOT/milestones`);
    await viewer.locator("[data-milestone-row]").first().waitFor();
    assert.equal(await viewer.locator("[data-new-milestone]").count(), 0);
    ok("a viewer sees no primary, no Add work, no remove and no New milestone");

    // ── Phone: rows are full-width touch targets ──
    const phone = await signIn(browser, "blake", true);
    await phone.goto(`${base}/#/PILOT/milestones/PILOT-MS-1`);
    await phone.locator("[data-scope-issue]").first().waitFor();
    const heights = await phone
      .locator("[data-scope-issue] a")
      .evaluateAll((els) => els.map((e) => e.getBoundingClientRect().height));
    assert.ok(heights.every((h) => h >= 40), `phone rows at least 40px: ${heights.join(", ")}`);
    const overflow = await phone.evaluate(() => {
      const el = document.querySelector<HTMLElement>("[data-milestone-detail]")!;
      return el.scrollWidth - el.clientWidth;
    });
    assert.ok(overflow <= 1, `no sideways scroll on a phone (${overflow}px)`);
    ok("on a phone scope rows are at least 40px tall and nothing scrolls sideways");

    // ── Many checks and long unbroken words, at every size ──
    const word = `Reconcile_${"refundledgeridempotencykey".repeat(6)}`;
    const crowd: any[] = [];
    for (const n of [1, 2, 8, 12, 25, 60]) {
      const m = await api("POST", "/milestones", {
        project_id: pilotProject.id, title: `Pilot ${n}`, goal: n === 12 ? word : "Short goal.", issue_ids: [cutA.id, stepA.id],
        checks: Array.from({ length: n }, (_, i) => ({ title: n === 12 && i === 0 ? word : `Check ${i + 1}` })),
      });
      crowd.push({ n, ...(await api("POST", `/milestones/${m.id}/activate`)) });
    }
    const home = await api("POST", "/modules", { project_id: pilotProject.id, name: word.slice(0, 110), status: "active" });
    const wordy = await api("POST", "/features", { project_id: pilotProject.id, title: "Reconciliation", module_id: home.id });
    /** Text or controls that reach past `scope`'s right edge without an ellipsis. */
    const escapes = (scope: string) =>
      page.locator(scope).first().evaluate((root) => {
        const edge = Math.min(root.getBoundingClientRect().right, innerWidth) + 1;
        const range = document.createRange();
        return [...root.querySelectorAll("*")].flatMap((el) => {
          if (!el.getClientRects().length || el.closest(".sr-only, .truncate, .dv-switch, [inert]")) return [];
          if (getComputedStyle(el).visibility === "hidden") return [];
          if (getComputedStyle(el).textOverflow === "ellipsis") return [];
          return [...el.childNodes].filter((c) => c.nodeType === 3 && c.textContent!.trim()).flatMap((c) => {
            range.selectNodeContents(c);
            return Math.max(...[...range.getClientRects()].map((r) => r.right)) > edge ? [c.textContent!.trim().slice(0, 30)] : [];
          });
        });
      });
    for (const [width, height] of [[320, 640], [390, 844], [820, 600], [1440, 900]]) {
      await page.setViewportSize({ width, height });
      for (const m of crowd) {
        for (const where of ["overview", `milestones/${m.identifier}`]) {
          await page.goto(`${base}/#/PILOT/${where}`);
          if (where === "overview") await page.locator(`[data-milestone="${m.identifier}"]`).click();
          await page.waitForFunction((n) => document.querySelectorAll("[data-planning-instrument] a[data-check]").length === n, m.n);
          const at = `${m.n} checks on ${where} at ${width}`;
          const seen = await page.locator("[data-planning-instrument]").evaluate((el) => {
            const [line, gate] = [...el.children].map((c) => c.getBoundingClientRect());
            const caption = el.querySelector("p.caption")!;
            const stamps = [...el.querySelectorAll("a[data-check]")].map((a) => a.getBoundingClientRect());
            return {
              line: line.width,
              apart: gate.top >= line.bottom - 1 || stamps.every((s) => s.left >= line.right),
              over: Math.max(...stamps.map((s) => s.right)) - el.getBoundingClientRect().right,
              under: Math.min(...stamps.map((s) => s.left)) - el.getBoundingClientRect().left,
              lines: caption.getBoundingClientRect().height / parseFloat(getComputedStyle(caption).lineHeight),
              beside: gate.top < line.bottom - 1,
            };
          });
          assert.ok(seen.apart && seen.over <= 1 && seen.under >= -1, `stamps keep to their own space, ${at}: ${JSON.stringify(seen)}`);
          assert.ok(seen.line >= 120 && seen.lines < 2.5, `the work line stays readable, ${at}: ${JSON.stringify(seen)}`);
          if (m.n <= 2 && width >= 390) assert.ok(seen.beside, `a few checks stay beside the line, ${at}`);
          if (m.n !== 12) continue;
          if (where === "overview") {
            assert.deepEqual(await escapes("[data-testid=overview-delivery]"), [], at);
            const title = page.locator("[data-testid=delivery-outstanding] .line-clamp-2").first();
            const rows = await title.evaluate((el) => el.clientHeight / parseFloat(getComputedStyle(el).lineHeight));
            assert.ok(rows < 2.5, `a long outstanding title is cut at two lines, ${at}: ${rows}`);
          } else {
            assert.deepEqual(await escapes("[data-milestone-detail]"), [], at);
            const head = await page.locator('[data-check-row="1"]').evaluate((row) => {
              const range = document.createRange();
              range.selectNodeContents(row.querySelector(".name-text")!);
              const meta = row.querySelector(".meta")!.getBoundingClientRect();
              return [...range.getClientRects()].some((r) => r.right > meta.left + 1 && r.bottom > meta.top + 1 && r.top < meta.bottom - 1);
            });
            assert.ok(!head, `a long check title stays off its result, ${at}`);
          }
        }
      }
      await page.goto(`${base}/#/PILOT/milestones/${crowd[2].identifier}`);
      const add = page.locator("[data-add-work]");
      await add.waitFor();
      // "low" leaves room for the first choice only, so focusing it scrolls nothing.
      for (const place of ["end", "low", "start"] as const) {
        await add.evaluate((el, place) => {
          el.scrollIntoView({ block: place === "start" ? "start" : "end" });
          if (place === "low") el.closest("[data-milestone-detail]")!.scrollTop += 70;
        }, place);
        await add.click();
        const menu = page.getByRole("menu", { name: "Add work" });
        await menu.waitFor();
        const fits = await menu.evaluate((el) => {
          const m = el.getBoundingClientRect(), v = document.querySelector("main")!.getBoundingClientRect();
          return m.top >= v.top && m.bottom <= v.bottom;
        });
        assert.ok(fits, `Add work opens in view with its button at ${place}, ${width}px`);
        await page.keyboard.press("Escape");
        await menu.waitFor({ state: "detached" });
      }
      await page.goto(`${base}/#/PILOT/features/${wordy.identifier}`);
      await page.getByTestId("feature-summary").waitFor();
      assert.deepEqual(await escapes("main"), [], `the Feature at ${width}`);
    }
    ok("1 to 60 checks, long unbroken words and Add work hold from 320 to 1440 px");

    if (pageErrors.length) throw new Error(`page errors: ${pageErrors.join("; ")}`);
    return 0;
  } catch (err) {
    console.error(err);
    return 1;
  } finally {
    clearTimeout(deadline);
    await browser?.close().catch(() => {});
    if (server && server.exitCode === null) {
      server.kill("SIGTERM");
      await new Promise((r) => setTimeout(r, 300));
    }
    rmSync(dir, { recursive: true, force: true });
  }
}

process.exit(await main());
