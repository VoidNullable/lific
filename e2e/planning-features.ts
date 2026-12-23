#!/usr/bin/env bun
/**
 * Features (4.0): the index, a Feature's page, deliberate links and
 * recovery, against a real server.
 *
 * Spawns the debug binary on a scratch config and database. PAY has Billing
 * and Email modules, a retry Issue reached through a nested Plan step, an
 * email Issue in the Email module and two Plans; SOLO has one ordinary
 * Issue. Signs in and checks at 1440x900 that:
 *
 *   1. an ordinary Issue is filed and closed with no Feature anywhere on its
 *      page, and the Features index of a project without any says so calmly;
 *   2. C on the index opens the name row, Enter creates Refunds and opens it
 *      with the caret in the statement, which saves as typed;
 *   3. the home Module is set from the aside;
 *   4. "Link a plan" and "Link an issue" link through their pickers; the
 *      retry Issue says which nested step reaches it, the email Issue keeps
 *      and shows its own Module, the home-Module Issue shows none;
 *   5. Receipts linked to the same Plan shows only that Plan and no work,
 *      and Refunds names Receipts as sharing it;
 *   6. finishing the Plan keeps it on the rail; a second Plan joins it, newest
 *      first;
 *   7. a linked Issue's page names the Feature, Back returns to the Feature,
 *      and the Issue's own link opens it again;
 *   8. unlinking an Issue offers Undo, which links it back;
 *   9. archiving from the "…" menu moves the Feature under Archived on the
 *      index, J and K move between rows, and Restore brings it back;
 *  10. a viewer reads the same page with no link, unlink or create controls;
 *
 * and at 390x844 (touch) that neither page scrolls sideways and the strip
 * under the title opens the details drawer.
 *
 * Run:  cd e2e && bun planning-features.ts
 * Binary: $LIFIC_BIN, else target/debug/lific (debug rust-embed reads
 * web/dist from disk, so build the web UI first).
 * Screenshots: $SHOTS, else $TMPDIR/planning-features-e2e.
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
const SHOTS = process.env.SHOTS ?? join(tmpdir(), "planning-features-e2e");
const PASSWORD = "planning-features-password-123";

interface Seed {
  pay: number;
  solo: number;
  modules: { billing: number; email: number };
  issues: { retry: Issue; email: Issue; ledger: Issue; solo: Issue };
  plans: { retries: { id: number; identifier: string }; receipts: { id: number; identifier: string } };
}
interface Issue {
  id: number;
  identifier: string;
  title: string;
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

async function signIn(context: BrowserContext, base: string, identity: string) {
  const page = await context.newPage();
  await page.goto(`${base}/login`, { waitUntil: "load" });
  await page.fill("#login-identity", identity);
  await page.fill("#login-password", PASSWORD);
  await page.click("button[type=submit]");
  await page.waitForURL((url) => !url.href.includes("login"), { timeout: 15_000 });
  return page;
}

async function shot(page: Page, name: string) {
  await page.waitForTimeout(300);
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

const railPlans = (page: Page) =>
  page.$$eval('[data-testid="feature-plans"] [data-plan]', (els) => els.map((e) => e.getAttribute("data-plan")));
const workIssues = (page: Page) =>
  page.$$eval('[data-testid="feature-work"] [data-issue]', (els) => els.map((e) => e.getAttribute("data-issue")));
const workRow = (page: Page, identifier: string) => page.locator(`[data-testid="feature-work"] [data-issue="${identifier}"]`);
const railRow = (page: Page, identifier: string) => page.locator(`[data-testid="feature-plans"] [data-plan="${identifier}"]`);

async function feature(page: Page, identifier: string): Promise<any> {
  return api(page, "GET", `/features/resolve/${identifier}`);
}

async function seed(page: Page): Promise<Seed> {
  const projects = await api(page, "GET", "/projects");
  const pay = projects.find((p: { identifier: string }) => p.identifier === "PAY").id as number;
  const solo = projects.find((p: { identifier: string }) => p.identifier === "SOLO").id as number;
  const billing = (await api(page, "POST", "/modules", { project_id: pay, name: "Billing" })).id as number;
  const email = (await api(page, "POST", "/modules", { project_id: pay, name: "Email" })).id as number;
  const issue = async (project_id: number, title: string, module_id?: number): Promise<Issue> =>
    api(page, "POST", "/issues", { project_id, title, ...(module_id ? { module_id } : {}) });
  const retry = await issue(pay, "Retrying a refund after a timeout can pay twice", billing);
  const ledger = await issue(pay, "Record one ledger credit per refund request", billing);
  const mail = await issue(pay, "Send a receipt email when a refund settles", email);
  const soloIssue = await issue(solo, "Fix the spelling of Refund on the receipt");
  const retries = await api(page, "POST", "/plans", {
    project_id: pay,
    title: "Make refund retries safe",
    steps: [
      { title: "Save the request ID before sending" },
      { title: "Reuse it after a timeout", steps: [{ title: "Simulate a lost reply" }, { title: "Fix the retry", issue_id: retry.id }] },
      { title: "Check the ledger", issue_id: ledger.id },
    ],
  });
  const receipts = await api(page, "POST", "/plans", {
    project_id: pay,
    title: "Refund receipt emails",
    steps: [{ title: "Draft the template" }, { title: "Send on settle", issue_id: mail.id }],
  });
  return {
    pay,
    solo,
    modules: { billing, email },
    issues: { retry, email: mail, ledger, solo: soloIssue },
    plans: {
      retries: { id: retries.id, identifier: retries.identifier },
      receipts: { id: receipts.id, identifier: receipts.identifier },
    },
  };
}

async function pickInRecordPicker(page: Page, query: string) {
  const input = page.locator("[data-record-picker] input");
  await input.waitFor({ state: "visible" });
  await input.fill(query);
  await page.locator('[data-record-picker] [role="option"][aria-selected="true"]', { hasText: new RegExp(query, "i") }).waitFor();
  await page.keyboard.press("Enter");
  try {
    await page.locator("[data-record-picker]").waitFor({ state: "detached" });
  } catch (err) {
    const text = await page.locator("[data-record-picker]").innerText().catch(() => "");
    throw new Error(`the picker stayed open: ${text}`, { cause: err });
  }
}

async function pickIssue(page: Page, query: string, identifier: string) {
  // IssuePickerModal: a search field focused on open, rows with data-idx.
  const input = page.getByPlaceholder(/^Search PAY issues/);
  await input.waitFor({ state: "visible" });
  await input.fill(query);
  const hit = page.locator("[data-idx]", { hasText: identifier }).first();
  await hit.waitFor();
  await hit.click();
  await input.waitFor({ state: "detached" });
}

async function overflowX(page: Page): Promise<number> {
  return page.evaluate(() => {
    let worst = 0;
    for (const el of document.querySelectorAll<HTMLElement>("main, main *")) {
      const s = getComputedStyle(el);
      if (s.overflowX === "auto" || s.overflowX === "scroll") worst = Math.max(worst, el.scrollWidth - el.clientWidth);
    }
    return Math.max(worst, document.documentElement.scrollWidth - window.innerWidth);
  });
}

async function desktop(browser: Browser, base: string, errors: string[]): Promise<Seed> {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await signIn(context, base, "ada");
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (err) => errors.push(`desktop: ${err}`));
  const s = await seed(page);
  const { retry, email, solo } = s.issues;

  // ── 1. An Issue is enough ────────────────────────────────────────────
  await page.goto(`${base}/#/SOLO/issues/${solo.identifier}`);
  await page.getByTestId("issue-summary-status").waitFor();
  assert.equal(await page.getByTestId("issue-summary-feature").count(), 0);
  assert.equal(await page.getByTestId("issue-summary-milestone").count(), 0);
  await page.getByRole("button", { name: "Show details" }).click();
  await api(page, "PUT", `/issues/${solo.id}`, { status: "done" });
  await waitFor(page, async () => (await api(page, "GET", `/issues/${solo.id}`)).status, (v) => v === "done", "the ordinary issue closes");
  await page.waitForTimeout(500);
  assert.equal(await page.locator("[data-planning-field]").count(), 0, "an ordinary issue shows no feature or milestone field");
  await page.goto(`${base}/#/SOLO/features`);
  await page.getByTestId("features-empty").waitFor();
  assert.equal(await page.locator("[data-feature-row]").count(), 0);
  console.log("ok   an ordinary issue closes with no feature anywhere; an unused index says so calmly");

  // ── 2. Create from the index ─────────────────────────────────────────
  await page.goto(`${base}/#/PAY/features`);
  await page.getByTestId("features-empty").waitFor();
  await shot(page, "01-index-empty");
  await page.keyboard.press("c");
  const name = page.locator("#feature-create-name");
  await name.waitFor();
  assert.ok(await name.evaluate((el) => el === document.activeElement), "C focuses the name field");
  await page.keyboard.press("Escape");
  await name.waitFor({ state: "detached" });
  await page.keyboard.press("c");
  await name.fill("Refunds");
  const choose = page.getByRole("button", { name: "Choose icon", exact: true });
  const picker = page.getByRole("dialog", { name: "Choose icon" });
  await choose.click();
  await picker.getByRole("textbox").fill("Wallet");
  await picker.getByTitle("Wallet", { exact: true }).click();
  assert.equal(await name.inputValue(), "Refunds", "choosing an icon keeps the name draft");
  await name.focus();
  await page.keyboard.press("Enter");
  await page.waitForURL(/#\/PAY\/features\/PAY-FEAT-1$/);
  await page.locator(".cm-content").first().waitFor();
  await waitFor(page, () => page.evaluate(() => !!document.activeElement?.closest(".cm-editor")), (v) => v, "the caret lands in the statement");
  const statement = "Customers can return all or part of a payment to its original method.";
  await page.keyboard.type(statement);
  // Blur the editor on empty space, which saves at once.
  await page.mouse.click(700, 860);
  await waitFor(page, async () => (await feature(page, "PAY-FEAT-1")).description, (d) => d.trim() === statement, "the statement saves");
  assert.equal((await feature(page, "PAY-FEAT-1")).emoji, "lucide:Wallet");
  await choose.click();
  await page.keyboard.press("Escape");
  await picker.waitFor({ state: "detached" });
  assert.ok(page.url().endsWith("PAY-FEAT-1"), "Escape dismisses only the icon picker");
  await choose.click();
  await picker.getByRole("button", { name: "Emoji", exact: true }).click();
  await picker.getByRole("textbox").fill("fire");
  await picker.getByTitle("fire", { exact: true }).click();
  await waitFor(page, async () => (await feature(page, "PAY-FEAT-1")).emoji, (icon) => icon === "🔥", "emoji saves");
  console.log("ok   C opens the name row, Enter creates Refunds and opens it with the caret in its statement");

  // ── 2b. Someone else edits the same Feature ──────────────────────────
  const refunds = await feature(page, "PAY-FEAT-1");
  await page.route("**/api/events/**", (route) => route.abort());
  await page.getByRole("button", { name: "Refunds", exact: true }).click();
  await page.getByRole("textbox", { name: "Title" }).fill("Refunds, mine");
  await api(page, "PUT", `/features/${refunds.id}`, { title: "Refunds, theirs" });
  await page.keyboard.press("Enter");
  const notice = page.locator("[data-edit-notice]");
  await notice.getByText("Refunds, theirs").waitFor();
  assert.equal((await feature(page, "PAY-FEAT-1")).title, "Refunds, theirs", "their name is not replaced unseen");
  await notice.getByRole("button", { name: "Save mine" }).click();
  await notice.waitFor({ state: "detached" });
  await waitFor(page, async () => (await feature(page, "PAY-FEAT-1")).title, (v) => v === "Refunds, mine", "the chosen name saves");
  await api(page, "PUT", `/features/${refunds.id}`, { title: "Refunds" });
  await page.reload();
  const body = page.locator(".cm-content").first();
  await body.click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" Mine.");
  await api(page, "PUT", `/features/${refunds.id}`, { description: `${statement} Theirs.` });
  const clash = page.locator(".em-conflict");
  await clash.waitFor();
  assert.ok((await body.innerText()).includes("Mine."), "the typed statement stays");
  assert.equal((await feature(page, "PAY-FEAT-1")).description, `${statement} Theirs.`);
  await clash.getByRole("button", { name: "Use the other version" }).click();
  await clash.waitFor({ state: "detached" });
  await body.click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" Theirs again.");
  await page.mouse.click(700, 860);
  await waitFor(page, async () => (await feature(page, "PAY-FEAT-1")).description, (d) => d.endsWith("Theirs. Theirs again."), "typing goes on from the chosen text");
  await api(page, "PUT", `/features/${refunds.id}`, { description: statement });
  console.log("ok   a name or statement changed elsewhere mid-edit is shown, never replaced unseen");

  // ── 3. Home module ───────────────────────────────────────────────────
  const home = page.getByTestId("feature-home-module");
  await home.getByRole("button", { name: /Choose a module/ }).click();
  await page.getByRole("menuitemradio", { name: "Billing" }).click();
  await waitFor(page, async () => (await feature(page, "PAY-FEAT-1")).module_id, (v) => v === s.modules.billing, "home module set");
  await home.getByText("Billing").waitFor();
  console.log("ok   the home module is set from the aside");

  // ── 4. Deliberate links ──────────────────────────────────────────────
  await page.getByRole("button", { name: "Link a plan" }).click();
  await pickInRecordPicker(page, "retries");
  await waitFor(page, () => railPlans(page), (v) => v.length === 1 && v[0] === s.plans.retries.identifier, "the plan is on the rail");
  await page.getByRole("button", { name: "Link an issue" }).click();
  await pickIssue(page, "timeout", retry.identifier);
  await waitFor(page, () => workIssues(page), (v) => v.includes(retry.identifier), "the retry issue is linked");
  await page.getByRole("button", { name: "Link an issue" }).click();
  await pickIssue(page, "receipt email", email.identifier);
  await waitFor(page, () => workIssues(page), (v) => v.length === 2, "the email issue is linked");
  await waitFor(page, () => workRow(page, retry.identifier).innerText(), (t) => t.includes(`Step 2.2 of ${s.plans.retries.identifier}`), "the nested step is named");
  assert.ok((await workRow(page, email.identifier).innerText()).includes("Email"), "the email issue shows its own module");
  assert.ok(!(await workRow(page, retry.identifier).innerText()).includes("Billing"), "a home-module issue shows no module");
  assert.equal((await api(page, "GET", `/issues/${email.id}`)).module_id, s.modules.email, "linking never moves an issue");
  const plan = await api(page, "GET", `/plans/${s.plans.retries.id}`);
  const ref = await feature(page, "PAY-FEAT-1");
  assert.equal(ref.issues.length, 2, "a plan link pulls none of the plan's issues in");
  assert.equal(plan.step_count, 5);
  await shot(page, "02-refunds-linked");
  console.log("ok   pickers link a plan and two issues; nested step and cross-module issue read correctly");

  // ── 5. Shared plan isolation ─────────────────────────────────────────
  const receipts = await api(page, "POST", "/features", { project_id: s.pay, title: "Receipts", module_id: s.modules.billing, plan_ids: [s.plans.retries.id] });
  await page.goto(`${base}/#/PAY/features/${receipts.identifier}`);
  await waitFor(page, () => railPlans(page), (v) => v.length === 1 && v[0] === s.plans.retries.identifier, "Receipts shows the shared plan");
  assert.equal(await page.getByTestId("feature-work").count(), 0, "Receipts shows no work of Refunds");
  assert.ok((await railRow(page, s.plans.retries.identifier).innerText()).includes("also linked to Refunds"));
  await shot(page, "03-receipts-shared-plan");
  console.log("ok   a feature sharing a plan shows only the plan, and names who shares it");

  // ── 6. Finished plans stay; a second plan joins, newest first ────────
  await api(page, "PUT", `/plans/${s.plans.retries.id}`, { status: "done" });
  await page.goto(`${base}/#/PAY/features/PAY-FEAT-1`);
  await waitFor(page, () => railRow(page, s.plans.retries.identifier).innerText(), (t) => t.includes("Finished") && t.includes("also linked to Receipts"), "the finished plan stays");
  await page.getByRole("button", { name: "Link a plan" }).click();
  await pickInRecordPicker(page, "receipt emails");
  await waitFor(page, () => railPlans(page), (v) => JSON.stringify(v) === JSON.stringify([s.plans.receipts.identifier, s.plans.retries.identifier]), "newest plan first");
  await shot(page, "04-refunds-two-plans");
  console.log("ok   a finished plan stays on the rail and a second plan joins it, newest first");

  // ── 7. To a linked issue and back ────────────────────────────────────
  await workRow(page, retry.identifier).locator("a").click();
  await page.waitForURL(new RegExp(`#/PAY/issues/${retry.identifier}$`));
  await page.getByTestId("issue-summary-feature").filter({ hasText: "Refunds" }).waitFor();
  await page.getByRole("button", { name: "Show details" }).click();
  const field = page.locator('[data-planning-field="feature"]');
  await field.getByText("🔥", { exact: true }).waitFor();
  await field.getByText("Refunds").waitFor();
  await page.goBack();
  await page.waitForURL(/#\/PAY\/features\/PAY-FEAT-1$/);
  await page.getByTestId("feature-plans").waitFor();
  await page.goForward();
  await page.getByTestId("issue-summary-feature").click();
  await page.waitForURL(/#\/PAY\/features\/PAY-FEAT-1$/);
  await page.getByTestId("feature-work").waitFor();
  console.log("ok   a linked issue names the feature; Back and its own link both return to it");

  // ── 8. Unlink with Undo ──────────────────────────────────────────────
  await workRow(page, email.identifier).hover();
  await workRow(page, email.identifier).getByRole("button", { name: `Unlink ${email.identifier} from Refunds` }).click();
  await waitFor(page, () => workIssues(page), (v) => !v.includes(email.identifier), "the issue is unlinked");
  await page.getByRole("button", { name: "Undo" }).click();
  await waitFor(page, async () => (await feature(page, "PAY-FEAT-1")).issues.map((i: Issue) => i.id), (v) => v.includes(email.id), "Undo links it back");
  await waitFor(page, () => workIssues(page), (v) => v.includes(email.identifier), "the row returns");
  console.log("ok   unlinking offers Undo, which links the issue back");

  // ── 9. Archive, index keys, restore ──────────────────────────────────
  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Archive feature" }).click();
  await waitFor(page, async () => (await feature(page, "PAY-FEAT-1")).status, (v) => v === "archived", "archived");
  await page.goto(`${base}/#/PAY/features`);
  await page.getByTestId("features-archived").locator('[data-feature-row="PAY-FEAT-1"]').waitFor();
  assert.ok(await page.getByTestId("features-active").locator(`[data-feature-row="${receipts.identifier}"]`).isVisible());
  await page.keyboard.press("j");
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("data-feature-row")), receipts.identifier, "J focuses the first row");
  await page.keyboard.press("j");
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("data-feature-row")), "PAY-FEAT-1", "J moves to the next row");
  await page.keyboard.press("k");
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("data-feature-row")), receipts.identifier, "K moves back");
  await shot(page, "05-index-archived");
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await page.waitForURL(/#\/PAY\/features\/PAY-FEAT-1$/);
  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Restore feature" }).click();
  await waitFor(page, async () => (await feature(page, "PAY-FEAT-1")).status, (v) => v === "active", "restored");
  await page.goto(`${base}/#/PAY/features`);
  await page.getByTestId("features-active").locator('[data-feature-row="PAY-FEAT-1"]').waitFor();
  assert.equal(await page.getByTestId("features-archived").count(), 0, "no archived group when none are archived");
  const change = page.getByRole("button", { name: "Choose icon for Refunds" });
  assert.equal((await change.innerText()).trim(), "🔥");
  await change.click();
  await picker.getByRole("button", { name: "Remove icon" }).click();
  await waitFor(page, async () => (await feature(page, "PAY-FEAT-1")).emoji, (icon) => !icon, "icon removed from the directory");
  const openIssues = page.getByRole("button", { name: "Open issues" });
  await openIssues.click();
  assert.deepEqual(await page.locator("[data-feature-row]").evaluateAll((els) => els.map((el) => el.getAttribute("data-feature-row"))), ["PAY-FEAT-1"]);
  const search = page.getByRole("textbox", { name: /Search features/ });
  await search.fill("Receipts");
  await page.getByRole("button", { name: "Clear filters" }).click();
  assert.equal(await page.locator("[data-feature-row]").count(), 2);
  assert.ok((await overflowX(page)) <= 0, "a long statement stays within the desktop feature list");
  await shot(page, "06-index");
  console.log("ok   archive moves it under Archived, J/K/Enter navigate the index, Restore brings it back");

  await context.close();
  return s;
}

async function viewer(browser: Browser, base: string, errors: string[]) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await signIn(context, base, "vera");
  page.on("pageerror", (err) => errors.push(`viewer: ${err}`));
  await page.goto(`${base}/#/PAY/features/PAY-FEAT-1`);
  await page.getByTestId("feature-work").waitFor();
  await page.waitForTimeout(500);
  assert.equal(await page.getByRole("button", { name: "Link a plan" }).count(), 0, "a viewer cannot link plans");
  assert.equal(await page.getByRole("button", { name: "Link an issue" }).count(), 0, "a viewer cannot link issues");
  assert.equal(await page.locator('button[aria-label^="Unlink"]').count(), 0, "a viewer cannot unlink");
  assert.equal(await page.getByTestId("feature-home-module").getByRole("button").count(), 0, "a viewer cannot change the home module");
  assert.equal(await page.getByRole("button", { name: "Choose icon" }).count(), 0);
  await shot(page, "07-viewer");
  await page.goto(`${base}/#/PAY/features`);
  await page.locator("[data-feature-row]").first().waitFor();
  assert.equal(await page.getByRole("button", { name: /Choose icon for/ }).count(), 0);
  assert.equal(await page.getByRole("button", { name: /Feature$/ }).count(), 0, "a viewer has no create button");
  await page.keyboard.press("c");
  await page.waitForTimeout(200);
  assert.equal(await page.locator("#feature-create-name").count(), 0, "C does nothing for a viewer");
  console.log("ok   a viewer reads the feature with no link, unlink or create controls");
  await context.close();
}

async function phone(browser: Browser, base: string, errors: string[]) {
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 });
  const page = await signIn(context, base, "ada");
  page.on("pageerror", (err) => errors.push(`phone: ${err}`));
  await page.goto(`${base}/#/PAY/features`);
  await page.locator("[data-feature-row]").first().waitFor();
  assert.ok((await overflowX(page)) <= 0, "the index does not scroll sideways");
  await shot(page, "08-phone-index");
  await page.goto(`${base}/#/PAY/features/PAY-FEAT-1`);
  await page.getByTestId("feature-work").waitFor();
  assert.ok((await overflowX(page)) <= 0, "the feature page does not scroll sideways");
  await shot(page, "09-phone-feature");
  await page.getByRole("button", { name: "Open feature details" }).tap();
  const drawer = page.getByRole("dialog", { name: "Details" });
  await waitFor(page, async () => (await drawer.boundingBox())?.x ?? 9999, (x) => x < 390, "the drawer slides in");
  await drawer.getByTestId("feature-home-module").waitFor();
  const hidden = await drawer.evaluate((el) => {
    const bar = el.querySelector("[data-drawer-close]")!.parentElement!.getBoundingClientRect();
    const label = el.querySelector(".issue-meta-field-label")!.getBoundingClientRect();
    return bar.bottom - label.top;
  });
  assert.ok(hidden <= 0, `the close bar covers ${hidden}px of the first label`);
  await shot(page, "10-phone-drawer");
  const project = (await feature(page, "PAY-FEAT-1")).project_id;
  const empty = await api(page, "POST", "/features", { project_id: project, title: "Refund exports" });
  await page.goto(`${base}/#/PAY/features/${empty.identifier}`);
  await page.locator(".cm-placeholder").waitFor();
  await page.locator(".cm-content").first().focus();
  // Focus opens the editor's own footer; only typing is measured here.
  await page.locator(".md-editor__footer").first().waitFor();
  const below = () => page.getByRole("button", { name: "Link an issue" }).evaluate((el) => el.getBoundingClientRect().top);
  const prompted = await below();
  await page.keyboard.type("R");
  await page.locator(".cm-placeholder").waitFor({ state: "detached" });
  assert.ok(Math.abs((await below()) - prompted) <= 1, `the page below stays put at the first character (${prompted} to ${await below()})`);
  console.log("ok   phone: no sideways scroll; the strip opens the details drawer");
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

  const scratch = mkdtempSync(join(tmpdir(), "lific-planning-features-"));
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "features.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  let serverLog = "";
  const deadline = setTimeout(() => {
    console.error("planning-features test deadline exceeded");
    server?.kill("SIGKILL");
    process.exit(1);
  }, 300_000);

  try {
    cli(config, db, ["init", "--no-service", "--json", "--name", "Features Admin", "--auth-mode", "passwords", "--password", PASSWORD]);
    cli(config, db, ["user", "create", "--username", "ada", "--email", "ada@example.test", "--password", PASSWORD, "--admin"]);
    cli(config, db, ["user", "create", "--username", "vera", "--email", "vera@example.test", "--password", PASSWORD, "--json"]);
    cli(config, db, ["project", "create", "--name", "Payments", "--identifier", "PAY", "--json"]);
    cli(config, db, ["project", "create", "--name", "Side project", "--identifier", "SOLO", "--json"]);
    cli(config, db, ["member", "add", "--project", "PAY", "--user", "vera", "--role", "viewer", "--json"]);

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
    await desktop(browser, base, errors);
    await viewer(browser, base, errors);
    await phone(browser, base, errors);

    assert.deepEqual(errors, [], "no page errors");
    console.log(`planning-features: all checks passed (screenshots in ${SHOTS})`);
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
