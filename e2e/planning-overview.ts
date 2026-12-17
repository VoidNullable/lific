#!/usr/bin/env bun
/**
 * The Overview's delivery band (LIF-515) in the three states that matter:
 *
 *   A. A busy project with no Milestone: the Overview is exactly the
 *      issue-first page it always was. No band, no rule, no prompt, and a
 *      planned (draft) Milestone does not change that: a draft is never a
 *      commitment.
 *   B. The same project with two active Milestones: the band shows the one
 *      with the soonest target, names its blocked scope Issue, and a switch
 *      (tabs, arrow keys) moves between the two. The choice survives a
 *      reload.
 *   C. The pilot with every Issue closed and its first check failed: the
 *      line reads 4 of 4 delivered, the gate stamps C1 failed, the aside
 *      names C1 with the failure note, and its Evidence link opens the check
 *      on the Milestone. Back returns to the Overview with the pilot still
 *      selected.
 *   D. A scope Issue blocked only from a project the reader can't open:
 *      the aside counts it as blocked without naming the blocker, and
 *      never says nothing is blocking.
 *
 * Desktop (1440x1000) and phone (390x844, touch) in light, plus dark
 * desktop, with screenshots of each state.
 *
 * Run:  cd e2e && bun planning-overview.ts
 * Binary: $LIFIC_BIN, else target/debug/lific (debug rust-embed reads
 * web/dist from disk, so build the web UI first).
 * Screenshots: $SHOTS, else a planning-overview-e2e folder in the temp dir.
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
const SHOTS = process.env.SHOTS ?? join(tmpdir(), "planning-overview-e2e");
const PASSWORD = "planning-overview-password-123";
const PROJ = "PAY";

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

async function signIn(context: BrowserContext, base: string, who = "ada"): Promise<Page> {
  const page = await context.newPage();
  await page.goto(`${base}/login`, { waitUntil: "load" });
  await page.fill("#login-identity", who);
  await page.fill("#login-password", PASSWORD);
  await page.click("button[type=submit]");
  await page.waitForURL((url) => !url.href.includes("login"), { timeout: 15_000 });
  return page;
}

async function shot(page: Page, name: string, full = false) {
  await page.waitForTimeout(350);
  await page.screenshot({ path: join(SHOTS, `${name}.png`) });
  if (full) {
    // The page scrolls inside the Overview, not the window: grow the
    // viewport to the scroller's height for a whole-page capture.
    const size = page.viewportSize()!;
    const height = await page.evaluate(() => document.querySelector(".overview")?.scrollHeight ?? 0);
    await page.setViewportSize({ width: size.width, height: Math.max(size.height, height + 60) });
    await page.waitForTimeout(250);
    await page.screenshot({ path: join(SHOTS, `${name}.full.png`) });
    await page.setViewportSize(size);
  }
}

function day(offset: number): string {
  const d = new Date(Date.now() + offset * 86_400_000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

const ISSUES = [
  "Save the refund request ID before sending it to the provider",
  "Retrying a refund after a timeout can pay twice",
  "Write one ledger credit per original refund request",
  "Show the refund button only to pilot stores",
  "Invoice PDF shows the wrong tax line for reverse-charge customers in the European Union when the customer's VAT ID was added after the order",
  "Store the customer's VAT ID on each invoice",
  "Upgrade the payment provider SDK to v9",
  "Checkout loses the coupon after a 3-D Secure challenge",
  "Rate limit the refunds endpoint per store",
  "Bounced receipt emails retry forever",
];

interface Seed {
  projectId: number;
  issues: { id: number; identifier: string }[];
}

async function seedIssues(page: Page): Promise<Seed> {
  const projects = await api(page, "GET", "/projects");
  const project = projects.find((p: { identifier: string }) => p.identifier === PROJ);
  assert.ok(project, `project ${PROJ} exists`);
  const issues = [];
  for (const [i, title] of ISSUES.entries()) {
    issues.push(
      await api(page, "POST", "/issues", {
        project_id: project.id,
        title,
        priority: i < 4 ? "high" : "medium",
        status: i === 7 ? "active" : "todo",
      }),
    );
  }
  // PAY-7 (the SDK upgrade) blocks PAY-6 (VAT IDs).
  await api(page, "POST", "/issues/link", { source: issues[6].identifier, target: issues[5].identifier, relation_type: "blocks" });
  return { projectId: project.id, issues };
}

const band = (page: Page) => page.getByTestId("overview-delivery");

async function openOverview(page: Page, base: string) {
  await page.goto(`${base}/${PROJ}/overview`);
  await page.getByTestId("overview-work").waitFor({ timeout: 15_000 });
}

/** State A: nothing new anywhere on the page. */
async function assertIssueFirst(page: Page, where: string) {
  assert.equal(await band(page).count(), 0, `${where}: no delivery band without an active Milestone`);
  // Recent activity may log a Milestone being written; nothing else may.
  const text = await page.locator(".overview").evaluate((el) => {
    const copy = el.cloneNode(true) as HTMLElement;
    copy.querySelector("[data-testid=overview-activity]")?.remove();
    return copy.innerText;
  });
  const hit = text.match(/.{0,40}(milestone|delivery).{0,40}/i);
  assert.ok(!hit, `${where}: the Overview mentions Milestones or delivery: "${hit?.[0]}"`);
  // The pulse still follows the header directly.
  const next = await page.evaluate(() => {
    const header = document.querySelector(".overview header");
    return header?.nextElementSibling?.getAttribute("aria-label") ?? null;
  });
  assert.equal(next, "Project pulse", `${where}: something sits between the header and the pulse`);
}

async function selectedTab(page: Page): Promise<string> {
  return (await band(page).locator("[role=tab][aria-selected=true]").innerText()).trim();
}

async function goal(page: Page): Promise<string> {
  return (await band(page).getByTestId("delivery-goal").innerText()).trim();
}

async function noSideways(page: Page, where: string) {
  const over = await page.evaluate(() => {
    const el = document.querySelector(".overview") as HTMLElement | null;
    return el ? el.scrollWidth - el.clientWidth : 0;
  });
  assert.ok(over <= 1, `${where}: the Overview scrolls sideways by ${over}px`);
}

async function run(browser: Browser, base: string, errors: string[]) {
  const desktop = await browser.newContext({
    viewport: { width: 1440, height: 1000 },
    colorScheme: "light",
    reducedMotion: "reduce",
    timezoneId: "America/Chicago",
  });
  const phone = await browser.newContext({
    viewport: { width: 390, height: 844 },
    deviceScaleFactor: 2,
    isMobile: true,
    hasTouch: true,
    colorScheme: "light",
    reducedMotion: "reduce",
    timezoneId: "America/Chicago",
  });
  const page = await signIn(desktop, base);
  const mobile = await signIn(phone, base);
  for (const [name, p] of [["desktop", page], ["phone", mobile]] as const) {
    p.setDefaultTimeout(10_000);
    p.on("pageerror", (err) => errors.push(`${name}: ${err}`));
  }

  const seed = await seedIssues(page);
  const I = seed.issues;

  // ── A. No Milestone ──────────────────────────────────────────
  await openOverview(page, base);
  await assertIssueFirst(page, "desktop, no milestone");
  await shot(page, "a-no-milestone.desktop.light", true);
  await openOverview(mobile, base);
  await assertIssueFirst(mobile, "phone, no milestone");
  await noSideways(mobile, "phone, no milestone");
  await shot(mobile, "a-no-milestone.phone.light", true);

  // A planned Milestone with a target date is a draft, not a commitment.
  const draft = await api(page, "POST", "/milestones", {
    project_id: seed.projectId,
    title: "Draft rollout",
    goal: "Roll refunds out to every store.",
    target_date: day(60),
    issue_ids: [I[8].id],
  });
  assert.equal(draft.status, "planned");
  await openOverview(page, base);
  await assertIssueFirst(page, "desktop, planned milestone only");
  console.log("ok   A: no band without an active Milestone, a draft included");

  // ── B and C. Two active Milestones; the pilot's work is all closed ──
  const pilot = await api(page, "POST", "/milestones", {
    project_id: seed.projectId,
    title: "Refunds pilot",
    goal: "Open refunds to ten pilot stores once retries are safe.",
    target_date: day(14),
    issue_ids: I.slice(0, 4).map((i) => i.id),
    checks: [
      { title: "Replay each accepted refund 100 times at every pilot store", description: "One credit per original request." },
      { title: "Retain the replay test report" },
    ],
  });
  await api(page, "POST", `/milestones/${pilot.id}/activate`);
  const tax = await api(page, "POST", "/milestones", {
    project_id: seed.projectId,
    title: "Reverse-charge invoices for business customers in the European Union",
    goal: "Business customers in the EU get invoices their accountants accept.",
    target_date: day(10),
    issue_ids: [I[4].id, I[5].id],
  });
  await api(page, "POST", `/milestones/${tax.id}/activate`);
  for (const issue of I.slice(0, 4)) await api(page, "PUT", `/issues/${issue.id}`, { status: "done" });
  const full = await api(page, "GET", `/milestones/${pilot.id}`);
  const [c1, c2] = full.checks;
  await api(page, "POST", `/milestones/${pilot.id}/checks/${c1.id}/results`, {
    result: "failed",
    note: "Store 7 received two credits on replay 63 of 100. Ledger rows 88412 and 88413 share one request ID.",
    url: "https://ci.example.test/pilot/retry-report/63",
  });
  await api(page, "POST", `/milestones/${pilot.id}/checks/${c2.id}/results`, { result: "passed", note: "Report kept." });

  await openOverview(page, base);
  await band(page).waitFor();
  const tabs = band(page).locator("[role=tab]");
  assert.equal(await tabs.count(), 2, "one tab per active Milestone, the planned one left out");
  assert.equal(await selectedTab(page), tax.title, "the soonest target is shown first");
  assert.equal(await goal(page), tax.goal);
  const blocked = band(page).getByTestId("delivery-outstanding");
  await blocked.getByText("Blocked by").waitFor();
  const blockedText = await blocked.innerText();
  assert.ok(blockedText.includes(I[5].identifier) && blockedText.includes(I[6].identifier),
    `the tax aside names ${I[5].identifier} blocked by ${I[6].identifier} (saw: ${blockedText})`);
  assert.ok(/No checks yet/.test(await band(page).innerText()), "a Milestone without checks says so in the gate");
  await shot(page, "b-two-active.tax.desktop.light");

  // Switch to the pilot by pointer.
  await tabs.filter({ hasText: "Refunds pilot" }).click();
  await waitText(page, () => goal(page), pilot.goal, "the pilot's goal after switching");
  console.log("ok   B: two active Milestones, switch by pointer");

  // ── C. Why the pilot is not ready ─────────────────────────────
  const line = band(page).locator("[data-planning-instrument] [role=img]");
  assert.equal(await line.getAttribute("aria-label"), "4 of 4 delivered", "every Issue in the pilot is delivered");
  const stamp = band(page).locator("[data-planning-instrument] a[data-check='1']");
  assert.equal(await stamp.getAttribute("aria-label"), "C1 failed");
  assert.equal(await band(page).locator("[data-planning-instrument] a[data-check='2']").getAttribute("aria-label"), "C2 passed");
  const row = band(page).getByTestId("delivery-outstanding").locator("a[data-check='1']");
  const rowText = await row.innerText();
  assert.ok(/Failed/.test(rowText) && /two credits on replay 63/.test(rowText) && /Evidence/.test(rowText),
    `the outstanding row explains the failure (saw: ${rowText})`);
  assert.equal(await band(page).getByTestId("delivery-outstanding").locator("a[data-check='2']").count(), 0,
    "a passed check is not outstanding");
  await shot(page, "c-pilot-failed.desktop.light");
  await page.evaluate(() => localStorage.setItem("lific_theme", "dark"));
  await page.emulateMedia({ colorScheme: "dark" });
  await openOverview(page, base);
  await band(page).waitFor();
  await shot(page, "c-pilot-failed.desktop.dark", true);
  await page.evaluate(() => localStorage.setItem("lific_theme", "light"));
  await page.emulateMedia({ colorScheme: "light" });

  // The choice survives a reload; arrow keys move between Milestones.
  await openOverview(page, base);
  await band(page).waitFor();
  assert.equal(await selectedTab(page), "Refunds pilot", "the chosen Milestone is remembered");
  await band(page).locator("[role=tab][aria-selected=true]").focus();
  await page.keyboard.press("ArrowRight");
  await waitText(page, () => goal(page), tax.goal, "ArrowRight selects the next Milestone");
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("aria-selected")), "true",
    "focus follows the selected tab");
  await page.keyboard.press("ArrowLeft");
  await waitText(page, () => goal(page), pilot.goal, "ArrowLeft selects the previous Milestone");

  // Evidence opens the failed check on its Milestone; Back keeps the place.
  await band(page).getByTestId("delivery-outstanding").locator("a[data-check='1']").click();
  const evidence = `/${PROJ}/milestones/${pilot.identifier}?check=1`;
  await waitText(page, async () => {
    const url = new URL(page.url());
    return url.hash ? url.hash.slice(1) : url.pathname + url.search;
  }, evidence, "Evidence opens the failed check");
  await page.goBack();
  await band(page).waitFor();
  assert.equal(await selectedTab(page), "Refunds pilot", "Back returns to the pilot");
  // The stamp is a link to the same place.
  assert.equal(await stamp.getAttribute("href"), `#/${PROJ}/milestones/${pilot.identifier}?check=1`);
  console.log("ok   C: all Issues closed, C1 failed, evidence one click away");

  // ── Phone ─────────────────────────────────────────────────────
  await openOverview(mobile, base);
  await band(mobile).waitFor();
  await noSideways(mobile, "phone, two active");
  assert.equal(await selectedTab(mobile), tax.title, "a new device starts at the soonest target");
  await mobile.waitForTimeout(200);
  await shot(mobile, "b-two-active.tax.phone.light");
  await band(mobile).locator("[role=tab]").filter({ hasText: "Refunds pilot" }).tap();
  await waitText(mobile, () => goal(mobile), pilot.goal, "tapping the pilot tab");
  await noSideways(mobile, "phone, pilot");
  const tabBox = await band(mobile).locator("[role=tab][aria-selected=true]").boundingBox();
  assert.ok(tabBox && tabBox.height >= 36, `the phone tab is a comfortable target (${tabBox?.height}px)`);
  await shot(mobile, "c-pilot-failed.phone.light", true);
  console.log("ok   phone: band fits, tabs switch by touch");

  // ── D. A blocker in a project the reader can't open ─────────────
  // The visible blocker resolves; a private one holds PAY-5 instead.
  await api(page, "PUT", `/issues/${I[6].id}`, { status: "done" });
  const projects = await api(page, "GET", "/projects");
  const sec = projects.find((p: { identifier: string }) => p.identifier === "SEC");
  const secret = await api(page, "POST", "/issues", { project_id: sec.id, title: "Rotate the acquirer signing key" });
  await api(page, "POST", "/issues/link", { source: secret.identifier, target: I[4].identifier, relation_type: "blocks" });
  const taxRead = await api(page, "GET", `/milestones/${tax.id}`);
  assert.equal(taxRead.figures.blocked, 1, "the tax milestone counts one blocked Issue");

  // The admin reads every project and sees the blocker by name.
  await openOverview(page, base);
  await band(page).waitFor();
  await band(page).locator("[role=tab]").filter({ hasText: tax.title }).click();
  await waitText(page, () => goal(page), tax.goal, "the tax milestone on the admin's Overview");
  await band(page).getByTestId("delivery-outstanding").getByText(secret.identifier).waitFor();

  const readers: [string, Page][] = [];
  const viewerDesktop = await browser.newContext({ viewport: { width: 1440, height: 1000 }, colorScheme: "light", reducedMotion: "reduce", timezoneId: "America/Chicago" });
  const viewerPhone = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, colorScheme: "light", reducedMotion: "reduce", timezoneId: "America/Chicago" });
  readers.push(["desktop", await signIn(viewerDesktop, base, "vic")], ["phone", await signIn(viewerPhone, base, "vic")]);
  for (const [where, p] of readers) {
    p.setDefaultTimeout(10_000);
    p.on("pageerror", (err) => errors.push(`viewer ${where}: ${err}`));
    await openOverview(p, base);
    await band(p).waitFor();
    assert.equal(await selectedTab(p), tax.title, `viewer ${where}: starts at the soonest target`);
    const aside = band(p).getByTestId("delivery-outstanding");
    const row = aside.getByTestId("delivery-unseen-blocked");
    await row.waitFor();
    const rowText = await row.innerText();
    assert.ok(/1 Issue is blocked/.test(rowText) && /project you can’t open/.test(rowText),
      `viewer ${where}: the private blocker is counted (saw: ${rowText})`);
    const asideText = await aside.innerText();
    assert.ok(!asideText.includes(secret.identifier) && !asideText.includes(secret.title) && !asideText.includes("SEC"),
      `viewer ${where}: the private blocker is never named (saw: ${asideText})`);
    assert.ok(!/No check or blocker/.test(asideText), `viewer ${where}: never says nothing is blocking`);
    if (where === "phone") await noSideways(p, "viewer phone, private blocker");
    await shot(p, `d-private-blocker.${where}.light`);
  }
  await viewerDesktop.close();
  await viewerPhone.close();
  console.log("ok   D: a private blocker is counted, never named, on desktop and phone");

  await desktop.close();
  await phone.close();
}

async function waitText(page: Page, read: () => Promise<string>, want: string, what: string) {
  const deadline = Date.now() + 10_000;
  let last = await read();
  while (last !== want && Date.now() < deadline) {
    await page.waitForTimeout(100);
    last = await read();
  }
  assert.equal(last, want, what);
}

async function main(): Promise<number> {
  if (!existsSync(BIN)) {
    console.error(`no lific binary at ${BIN}; build it (cargo build) or set LIFIC_BIN`);
    return 1;
  }
  mkdirSync(SHOTS, { recursive: true });

  const scratch = mkdtempSync(join(tmpdir(), "lific-planning-overview-"));
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "overview.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  let serverLog = "";
  const deadline = setTimeout(() => {
    console.error("planning-overview test deadline exceeded");
    server?.kill("SIGKILL");
    process.exit(1);
  }, 300_000);

  try {
    cli(config, db, ["init", "--no-service", "--json", "--name", "Overview Admin", "--auth-mode", "passwords", "--password", PASSWORD]);
    cli(config, db, ["user", "create", "--username", "ada", "--email", "ada@example.test", "--password", PASSWORD, "--admin"]);
    cli(config, db, ["project", "create", "--name", "Payments", "--identifier", PROJ, "--json"]);
    cli(config, db, ["project", "create", "--name", "Security", "--identifier", "SEC", "--json"]);
    // A viewer of PAY who cannot open SEC.
    cli(config, db, ["user", "create", "--username", "vic", "--email", "vic@example.test", "--password", PASSWORD, "--json"]);
    cli(config, db, ["member", "add", "--project", PROJ, "--user", "vic", "--role", "viewer", "--json"]);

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
    await run(browser, base, errors);

    assert.deepEqual(errors, [], "no page errors");
    console.log(`planning-overview: all checks passed (screenshots in ${SHOTS})`);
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
