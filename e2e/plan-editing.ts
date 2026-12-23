#!/usr/bin/env bun
/**
 * Editing a plan in the browser, against a real server with every plan write
 * counted.
 *
 * Deleting (LIF-624), at 1440x900 with a mouse and 390x844 with touch:
 *   - the hover X, the row menu, right click and the keyboard all ask first,
 *     naming the step and how many steps go with it;
 *   - Cancel and Escape send nothing and return focus;
 *   - a double click on the X sends nothing;
 *   - confirming sends one DELETE, removes only that branch and survives a
 *     reload; a failed delete keeps the tree and can be retried.
 *
 * Editing (LIF-632), at both sizes:
 *   - one submit creates one plan, and a failed one keeps the typed title;
 *   - a failed toggle, rename, note, link, unlink, move or add keeps the tree
 *     and the draft, says so on the row and can be retried;
 *   - quick edits don't overwrite each other's result;
 *   - Enter adds a step and keeps the field open; Escape or an empty Enter
 *     closes it;
 *   - Move up and Move down change places with one neighbour, tied sort keys
 *     included, and keep focus on the moved row;
 *   - text someone else saved meanwhile is shown, not replaced;
 *   - unsaved text survives leaving the plan, until it is saved or cancelled;
 *   - closing the issue picker, or losing the step being deleted, keeps focus
 *     in the tree, and a tap below an open field is not lost;
 *   - opening, typing in and closing a field moves nothing around it, at 1440,
 *     390 and 320 px with large text.
 *
 * Run:  cd e2e && bun plan-editing.ts
 * Binary: $LIFIC_BIN, else target/debug/lific (debug rust-embed reads
 * web/dist from disk, so build the web UI first).
 */
import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Page } from "playwright";
import { POPULATED, startFixture, type Fixture } from "./dock-fixture";

const BIN = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "..", "target/debug/lific");
const SHOTS = process.env.SHOTS;

interface Step { id: number; title: string; done: boolean; description: string; position: number; issue_identifier?: string; children: Step[] }
interface Write { method: string; path: string; body: any }

const flat = (steps: Step[]): Step[] => steps.flatMap((s) => [s, ...flat(s.children)]);
const titles = (steps: Step[]) => flat(steps).map((s) => s.title);

let f: Fixture;
let projectId: number;

async function api(method: string, path: string, body?: unknown): Promise<any> {
  const res = await fetch(`${f.base}/api${path}`, {
    method,
    headers: { Authorization: `Bearer ${f.token}`, "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${await res.text()}`);
  return res.json();
}

const newPlan = async () =>
  (await api("POST", "/plans", {
    project_id: projectId,
    title: "Ship refunds",
    steps: [
      { title: "Alpha" },
      { title: "Beta", steps: [{ title: "Beta one", done: true }, { title: "Beta two" }] },
      { title: "Gamma", issue_id: f.ids.issues.vat.id },
      { title: "Delta" },
    ],
  })).id as number;
const steps = async (id: number): Promise<Step[]> => (await api("GET", `/plans/${id}`)).steps;

/** Signed-in page that records plan writes. */
async function open(browser: Browser, touch: boolean, viewport = touch ? { width: 390, height: 844 } : { width: 1440, height: 900 }, large = false) {
  const context = await browser.newContext({
    viewport,
    hasTouch: touch,
    isMobile: touch,
    serviceWorkers: "block",
  });
  await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
  if (large) await context.addInitScript(() => localStorage.setItem("lific_font_scale", "lg"));
  const page = await context.newPage();
  page.setDefaultTimeout(8_000);
  const writes: Write[] = [];
  page.on("request", (r) => {
    const path = new URL(r.url()).pathname;
    if (r.method() !== "GET" && path.startsWith("/api/plans")) writes.push({ method: r.method(), path, body: r.postDataJSON() });
  });
  return { context, page, writes };
}

async function visit(page: Page, planId: number, first = "Alpha") {
  await page.goto(`${f.base}/#/${POPULATED}/plans/${planId}`);
  await title(page, first).waitFor();
}

const title = (page: Page, name: string) => page.locator("[data-step-title]").filter({ hasText: new RegExp(`^\\s*${name}\\s*$`) });
const row = (page: Page, name: string) => page.locator(".step-row").filter({ has: title(page, name) });
const dialog = (page: Page) => page.getByRole("alertdialog");
const focused = (page: Page) => page.evaluate(() => document.activeElement?.textContent?.trim() || document.activeElement?.getAttribute("title") || document.activeElement?.tagName);
const quiet = (page: Page) => page.waitForTimeout(500);

async function menu(page: Page, name: string, item: string | RegExp, touch: boolean) {
  if (touch) await row(page, name).locator(".step-more").tap();
  else await title(page, name).click({ button: "right" });
  const entry = page.getByRole("menuitem", { name: item });
  if (touch) await entry.tap();
  else await entry.click();
}

async function shot(page: Page, name: string) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  await page.waitForTimeout(250);
  await page.screenshot({ path: join(SHOTS, `${name}.png`) });
}

async function deleting(browser: Browser, touch: boolean) {
  const { context, page, writes } = await open(browser, touch);
  const size = touch ? "touch" : "desktop";
  const id = await newPlan();
  await visit(page, id);

  const asks = async () => {
    await dialog(page).waitFor();
    assert.match((await dialog(page).textContent())!, /Delete “Beta”\?.*deletes the 2 steps under it/s);
    assert.equal(await focused(page), "Cancel", "Cancel has focus first");
  };

  // The row menu: from right click with a mouse, from "…" on touch.
  await menu(page, "Beta", /Delete step/, touch);
  await asks();
  await shot(page, `delete-${size}`);
  await quiet(page);
  await dialog(page).getByRole("button", { name: "Cancel" }).click();
  await dialog(page).waitFor({ state: "detached" });
  assert.ok(await page.evaluate(() => !!document.activeElement?.closest(".step-row")), "focus returns to the row");

  if (!touch) {
    const x = row(page, "Beta").getByTitle("Delete step…");
    await row(page, "Beta").hover();
    await x.click();
    await asks();
    await page.keyboard.press("Escape");
    await dialog(page).waitFor({ state: "detached" });
    assert.ok(await x.evaluate((el) => el === document.activeElement), "Escape returns focus to the X");
    assert.match(page.url(), /plans\/\d+$/, "Escape stays on the plan");

    await page.keyboard.press("Enter");
    await asks();
    await page.keyboard.press("Enter");
    await dialog(page).waitFor({ state: "detached" });

    const box = (await x.boundingBox())!;
    await page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2);
    await asks();
    await page.keyboard.press("Escape");
  }
  await quiet(page);
  assert.deepEqual(writes, [], `${size}: nothing is sent before confirming`);
  assert.equal(flat(await steps(id)).length, 6);

  // A refused delete keeps the plan and the question.
  await page.route("**/api/plans/*/steps/*", (r) => r.fulfill({ status: 500, contentType: "application/json", body: '{"error":"disk full"}' }), { times: 1 });
  await menu(page, "Beta", /Delete step/, touch);
  await quiet(page);
  const confirm = dialog(page).getByRole("button", { name: "Delete 3 steps" });
  await confirm.click();
  await dialog(page).getByRole("alert").filter({ hasText: "disk full" }).waitFor();
  assert.equal(await page.locator("[data-step-title]").count(), 6);

  writes.length = 0;
  await confirm.dblclick();
  await dialog(page).waitFor({ state: "detached" });
  await quiet(page);
  assert.equal(await dialog(page).count(), 0);
  assert.equal(writes.length, 1, `${size}: one confirmation, one request`);
  assert.equal(writes[0].method, "DELETE");
  assert.equal(await focused(page), "Gamma", "focus lands on the next step");
  await page.reload();
  await title(page, "Alpha").waitFor();
  assert.deepEqual(titles(await steps(id)), ["Alpha", "Gamma", "Delta"]);
  assert.equal(await page.locator("[data-step-title]").count(), 3);

  // A step with nothing under it asks too, without a count.
  await menu(page, "Delta", /Delete step/, touch);
  assert.doesNotMatch((await dialog(page).textContent())!, /under it/);
  await quiet(page);
  await dialog(page).getByRole("button", { name: "Delete step" }).click();
  await title(page, "Delta").waitFor({ state: "detached" });
  assert.deepEqual(titles(await steps(id)), ["Alpha", "Gamma"]);
  await context.close();
  console.log(`ok deleting (${size})`);
}

/** Refuse the next plan write. (Playwright's `times` would count reads too.) */
function failNext(page: Page) {
  let armed = true;
  return page.route("**/api/plans/**", async (r) => {
    if (!armed || r.request().method() === "GET") return r.fallback();
    armed = false;
    await r.fulfill({ status: 500, contentType: "application/json", body: '{"error":"disk full"}' });
  });
}

async function creating(browser: Browser, touch: boolean) {
  const { context, page, writes } = await open(browser, touch);
  const size = touch ? "touch" : "desktop";
  const count = async () => (await api("GET", `/plans?project_id=${projectId}`)).length as number;
  const before = await count();
  await page.goto(`${f.base}/#/${POPULATED}/plans`);
  await page.getByRole("button", { name: "Plan", exact: true }).click();
  const field = page.getByLabel("New plan title");

  await page.route("**/api/plans", (r) => r.fulfill({ status: 500, contentType: "application/json", body: '{"error":"disk full"}' }), { times: 1 });
  await field.fill("Refund emails");
  await field.press("Enter");
  await page.getByRole("alert").filter({ hasText: "Couldn't create the plan. disk full" }).waitFor();
  assert.equal(await field.inputValue(), "Refund emails", "the typed title stays");
  await shot(page, `create-failed-${size}`);
  assert.equal(await count(), before);

  await page.route("**/api/plans", async (r) => { await Bun.sleep(400); await r.continue(); });
  writes.length = 0;
  await field.press("Enter");
  await field.press("Enter");
  await field.press("Escape");
  await page.waitForURL(/plans\/\d+$/);
  await quiet(page);
  assert.equal(writes.length, 1, "Enter twice creates one plan");

  await page.goto(`${f.base}/#/${POPULATED}/plans`);
  await page.getByRole("button", { name: "Plan", exact: true }).click();
  await field.fill("Refund texts");
  const button = page.getByRole("button", { name: "Create", exact: true });
  await button.dblclick();
  await page.waitForURL(/plans\/\d+$/);
  await quiet(page);
  assert.equal(writes.length, 2, "a double click on Create creates one plan");
  assert.equal(await count(), before + 2);

  // The list says when each plan last changed; the ring already has progress.
  await page.goto(`${f.base}/#/${POPULATED}/plans`);
  const listed = page.locator(".plan-row").filter({ hasText: "Refund texts" });
  assert.equal(await listed.first().locator("time").textContent(), "just now");
  assert.doesNotMatch((await listed.first().textContent())!, /\d+\/\d+/);
  await context.close();
  console.log(`ok creating (${size})`);
}

async function failing(browser: Browser, touch: boolean) {
  const { context, page, writes } = await open(browser, touch);
  const size = touch ? "touch" : "desktop";
  const id = await newPlan();
  await visit(page, id);
  const problem = (text: string) => page.locator(".step-problem").filter({ hasText: text });
  const retry = (text: string) => problem(text).getByRole("button", { name: "Try again" });
  const whole = async (n = 6) => {
    assert.equal(await page.getByText("Couldn't load this plan").count(), 0);
    assert.equal(await page.locator(".step-box").count(), n, "the tree stays");
  };
  const find = async (name: string) => flat(await steps(id)).find((s) => s.title === name);

  // Toggle.
  await failNext(page);
  await row(page, "Alpha").locator(".step-check").click();
  await problem("Couldn't check off the step. disk full").waitFor();
  await whole();
  assert.equal(await row(page, "Alpha").locator(".step-problem").count(), 1, "the error is on the step's own row");
  await shot(page, `toggle-failed-${size}`);
  await retry("check off").click();
  await row(page, "Alpha").locator(".step-box-done").waitFor();
  assert.equal(await page.locator(".step-problem").count(), 0);

  // Rename.
  await failNext(page);
  await menu(page, "Delta", "Rename", touch);
  const rename = page.getByLabel("Step title", { exact: true });
  await rename.fill("Delta renamed");
  await rename.press("Enter");
  await problem("Couldn't rename the step").waitFor();
  assert.equal(await rename.inputValue(), "Delta renamed", "the draft stays");
  await whole();
  await shot(page, `rename-failed-${size}`);
  writes.length = 0;
  await retry("rename").click();
  await title(page, "Delta renamed").waitFor();
  assert.equal(writes.length, 1);
  assert.equal(await focused(page), "Delta renamed", "focus stays on the renamed step");

  // Note.
  await failNext(page);
  await menu(page, "Alpha", "Add details", touch);
  const note = page.getByLabel("Step details");
  await note.fill("Check the ledger first.");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await page.getByRole("alert").filter({ hasText: "Couldn't save the details" }).waitFor();
  assert.equal(await note.inputValue(), "Check the ledger first.");
  await whole();
  await page.getByRole("button", { name: "Try again" }).click();
  await note.waitFor({ state: "detached" });
  assert.equal((await find("Alpha"))!.description, "Check the ledger first.");

  // Unlink, then link.
  await failNext(page);
  const linked = (await find("Gamma"))!.issue_identifier!;
  await menu(page, "Gamma", `Unlink ${linked}`, touch);
  await problem(`Couldn't unlink ${linked}`).waitFor();
  await whole();
  assert.equal(await row(page, "Gamma").locator(".step-chip").count(), 1);
  await retry("unlink").click();
  await row(page, "Gamma").locator(".step-chip").waitFor({ state: "detached" });
  await failNext(page);
  await menu(page, "Gamma", /Link an issue/, touch);
  await page.getByPlaceholder(/^Search PAY issues/).fill(linked);
  await page.locator(".fixed").getByText(linked, { exact: true }).first().click();
  await problem(`Couldn't link ${linked}`).waitFor();
  await retry("link").click();
  await row(page, "Gamma").locator(".step-chip").waitFor();
  assert.equal((await find("Gamma"))!.issue_identifier, linked);

  // Move.
  await failNext(page);
  await menu(page, "Alpha", "Move down", touch);
  await problem("Couldn't move the step down").waitFor();
  await whole();
  assert.equal(titles(await steps(id))[0], "Alpha");
  await problem("move").getByRole("button", { name: "Dismiss" }).click();
  assert.equal(await page.locator(".step-problem").count(), 0);

  // Add: the title comes back; if the next one is being typed, it waits.
  await page.locator(".step-add").click();
  const add = page.getByLabel("New step title");
  await failNext(page);
  await add.fill("Epsilon");
  await add.press("Enter");
  await problem("Couldn't add the step. disk full").waitFor();
  assert.equal(await add.inputValue(), "Epsilon");
  await whole();
  await shot(page, `add-failed-${size}`);
  await add.press("Enter");
  await title(page, "Epsilon").waitFor();
  await page.route("**/api/plans/*/steps", async (r) => {
    await Bun.sleep(400);
    await r.fulfill({ status: 500, contentType: "application/json", body: '{"error":"disk full"}' });
  }, { times: 1 });
  await add.fill("Zeta");
  await add.press("Enter");
  await add.pressSequentially("Eta");
  await problem("Couldn't add “Zeta”").waitFor();
  assert.equal(await add.inputValue(), "Eta", "typing ahead is not overwritten");
  await add.press("Enter");
  await title(page, "Eta").waitFor();
  await retry("Zeta").click();
  await title(page, "Zeta").waitFor();
  assert.deepEqual(titles(await steps(id)).slice(-3), ["Epsilon", "Eta", "Zeta"]);

  // The plan's own title.
  await page.keyboard.press("Escape");
  await failNext(page);
  await page.getByRole("button", { name: "Ship refunds" }).click();
  await page.getByLabel("Title", { exact: true }).fill("Ship refunds in May");
  await page.keyboard.press("Enter");
  await retry("Couldn't rename the plan").click();
  await page.getByRole("button", { name: "Ship refunds in May" }).waitFor();

  // Only a failed load replaces the page.
  await page.route("**/api/plans/*", (r) => r.fulfill({ status: 500, contentType: "application/json", body: '{"error":"disk full"}' }), { times: 1 });
  await page.reload();
  await page.getByText("Couldn't load this plan").waitFor();
  await page.getByRole("button", { name: /try again/i }).click();
  await title(page, "Alpha").waitFor();
  await context.close();
  console.log(`ok failing (${size})`);
}

async function quickEdits(browser: Browser) {
  const { context, page, writes } = await open(browser, false);
  const id = await newPlan();
  await visit(page, id);
  // The first answer is slow. Without a queue it lands last and puts back a
  // tree where the second edit never happened.
  let slow = true;
  await page.route("**/api/plans/*/steps/*", async (r) => {
    const response = await r.fetch();
    if (slow) { slow = false; await Bun.sleep(700); }
    await r.fulfill({ response });
  });
  await row(page, "Alpha").locator(".step-check").click();
  await row(page, "Gamma").locator(".step-check").click();
  await row(page, "Delta").locator(".step-check").click();
  await page.waitForFunction(() => document.querySelectorAll(".step-box-done").length === 4);
  await page.waitForTimeout(1_200); // past the slow answer
  assert.equal(await page.locator(".step-box-done").count(), 4);
  assert.equal(writes.length, 3);
  assert.equal(flat(await steps(id)).filter((s) => s.done).length, 4);

  // Enter then blur, and a click elsewhere while renaming, send one rename.
  writes.length = 0;
  await title(page, "Alpha").dblclick();
  await page.getByLabel("Step title", { exact: true }).fill("Alpha two");
  await page.keyboard.press("Enter");
  await page.mouse.click(700, 700);
  await title(page, "Alpha two").waitFor();
  await quiet(page);
  assert.equal(writes.length, 1);
  await context.close();
  console.log("ok quick edits");
}

async function adding(browser: Browser, touch: boolean) {
  const { context, page, writes } = await open(browser, touch);
  const size = touch ? "touch" : "desktop";
  const id = await newPlan();
  await visit(page, id);
  await page.locator(".step-add").click();
  const add = page.getByLabel("New step title");
  for (const name of ["One", "Two", "Three"]) {
    await add.pressSequentially(name);
    await page.keyboard.press("Enter");
  }
  await title(page, "Three").waitFor();
  assert.ok(await add.evaluate((el) => el === document.activeElement), "the field stays open and focused");
  await shot(page, `add-open-${size}`);
  await page.keyboard.press("Enter");
  await add.waitFor({ state: "detached" });
  assert.equal(await focused(page), "Add step");

  await menu(page, "Beta", "Add sub-step", touch);
  const sub = page.getByLabel("New sub-step title");
  await sub.fill("Beta three");
  await sub.press("Enter");
  await title(page, "Beta three").waitFor();
  await page.keyboard.press("Escape");
  await sub.waitFor({ state: "detached" });
  assert.equal(await focused(page), "Beta");
  assert.match(page.url(), /plans\/\d+$/);

  // Leaving the field with text in it still saves, and the click that left
  // lands on what it was aimed at although the field above it closes.
  await menu(page, "Beta", "Add sub-step", touch);
  await sub.fill("Beta four");
  await row(page, "Delta").locator(".step-check").click();
  await title(page, "Beta four").waitFor();
  await row(page, "Delta").locator(".step-box-done").waitFor();
  assert.deepEqual(titles(await steps(id)), ["Alpha", "Beta", "Beta one", "Beta two", "Beta three", "Beta four", "Gamma", "Delta", "One", "Two", "Three"]);
  assert.equal(writes.filter((w) => w.method === "POST").length, 5, "one request per step");
  await context.close();
  console.log(`ok adding (${size})`);
}

async function moving(browser: Browser, touch: boolean) {
  const { context, page } = await open(browser, touch);
  const size = touch ? "touch" : "desktop";
  const id = await newPlan();
  // An agent moved Delta onto Alpha's key: a tie, which the older step wins.
  const delta = (await steps(id)).find((s) => s.title === "Delta")!;
  await api("PUT", `/plans/${id}/steps/${delta.id}`, { move_position: 0 });
  await visit(page, id);
  const order = async (want: string[]) => {
    await page.waitForFunction((w) => [...document.querySelectorAll("[data-step-title]")].map((el) => el.textContent!.trim()).join() === w, want.join());
    assert.deepEqual(titles(await steps(id)), want);
  };
  await order(["Alpha", "Delta", "Beta", "Beta one", "Beta two", "Gamma"]);

  await menu(page, "Delta", "Move up", touch);
  await order(["Delta", "Alpha", "Beta", "Beta one", "Beta two", "Gamma"]);
  assert.ok(await row(page, "Delta").evaluate((el) => el.contains(document.activeElement)), "focus stays on the moved row");
  await menu(page, "Alpha", "Move down", touch);
  await order(["Delta", "Beta", "Beta one", "Beta two", "Alpha", "Gamma"]);
  assert.ok(await row(page, "Alpha").evaluate((el) => el.contains(document.activeElement)));
  await menu(page, "Beta two", "Move up", touch);
  await order(["Delta", "Beta", "Beta two", "Beta one", "Alpha", "Gamma"]);
  await page.reload();
  await order(["Delta", "Beta", "Beta two", "Beta one", "Alpha", "Gamma"]);

  if (touch) await row(page, "Delta").locator(".step-more").tap();
  else await title(page, "Delta").click({ button: "right" });
  assert.ok(await page.getByRole("menuitem", { name: "Move up" }).isDisabled(), "the first step can't move up");
  await shot(page, `menu-${size}`);
  await context.close();
  console.log(`ok moving (${size})`);
}

async function conflicts(browser: Browser, touch: boolean) {
  const { context, page } = await open(browser, touch);
  const size = touch ? "touch" : "desktop";
  const id = await newPlan();
  await visit(page, id);
  const alpha = async () => (await steps(id)).find((s) => s.title.startsWith("Alpha"))!;
  const other = async (body: unknown) => api("PUT", `/plans/${id}/steps/${(await alpha()).id}`, body);
  const note = page.getByLabel("Step details");
  const save = page.getByRole("button", { name: "Save", exact: true });

  await menu(page, "Alpha", "Add details", touch);
  await note.fill("mine");
  await other({ description: "theirs, at length" });
  await save.click();
  await page.getByRole("alert").filter({ hasText: /ada changed these details/i }).waitFor();
  await page.locator(".step-text").getByText("theirs, at length").waitFor();
  assert.equal(await note.inputValue(), "mine", "the draft stays");
  assert.equal((await alpha()).description, "theirs, at length", "nothing is replaced unasked");
  await shot(page, `conflict-${size}`);
  // It can change again while the question is up.
  await other({ description: "theirs again" });
  await page.getByRole("button", { name: "Save mine" }).click();
  await page.locator(".step-text").getByText("theirs again").waitFor();
  await page.getByRole("button", { name: "Save mine" }).click();
  await note.waitFor({ state: "detached" });
  assert.equal((await alpha()).description, "mine");

  await menu(page, "Alpha", "Edit details", touch);
  await note.fill("mine, second");
  await other({ description: "theirs, second" });
  await save.click();
  await page.getByRole("button", { name: "Keep theirs" }).click();
  await page.locator(".prose-step").getByText("theirs, second").waitFor();
  assert.equal((await alpha()).description, "theirs, second");

  // Opened, left alone and saved: not an edit.
  await menu(page, "Alpha", "Edit details", touch);
  await other({ description: "theirs, third" });
  await save.click();
  await quiet(page);
  assert.equal((await alpha()).description, "theirs, third");

  await menu(page, "Alpha", "Rename", touch);
  const rename = page.getByLabel("Step title", { exact: true });
  await rename.fill("Alpha mine");
  await other({ title: "Alpha theirs" });
  await rename.press("Enter");
  await page.locator(".step-problem").filter({ hasText: "changed this title to “Alpha theirs”" }).waitFor();
  assert.equal((await alpha()).title, "Alpha theirs");
  assert.equal(await rename.inputValue(), "Alpha mine");
  await page.getByRole("button", { name: "Save mine" }).click();
  await title(page, "Alpha mine").waitFor();
  assert.equal((await alpha()).title, "Alpha mine");

  // The plan's own title.
  await page.getByRole("button", { name: "Ship refunds" }).click();
  await page.getByLabel("Title", { exact: true }).fill("Plan mine");
  await api("PUT", `/plans/${id}`, { title: "Plan theirs" });
  await page.keyboard.press("Enter");
  await page.locator(".step-problem").filter({ hasText: "Plan theirs" }).waitFor();
  assert.equal((await api("GET", `/plans/${id}`)).title, "Plan theirs");
  await page.getByRole("button", { name: "Save mine" }).click();
  await page.getByRole("button", { name: "Plan mine" }).waitFor();
  assert.equal((await api("GET", `/plans/${id}`)).title, "Plan mine");
  await context.close();
  console.log(`ok conflicts (${size})`);
}

async function unsaved(browser: Browser, touch: boolean) {
  const { context, page, writes } = await open(browser, touch);
  const size = touch ? "touch" : "desktop";
  const id = await newPlan();
  await visit(page, id);
  const note = page.getByLabel("Step details");
  const sub = page.getByLabel("New sub-step title");
  const add = page.getByLabel("New step title");
  const leave = async () => {
    await page.getByRole("link", { name: "Plans", exact: true }).first().click();
    await page.getByLabel("New step title").or(page.locator("[data-step-title]")).first().waitFor({ state: "detached" });
    await quiet(page);
  };

  await menu(page, "Alpha", "Add details", touch);
  await note.fill("a long note");
  await menu(page, "Beta", "Add sub-step", touch);
  await sub.fill("half a st");
  await leave();
  assert.deepEqual(writes, [], "leaving adds and saves nothing");
  await visit(page, id);
  assert.equal(await note.inputValue(), "a long note");
  assert.equal(await sub.inputValue(), "half a st");
  await shot(page, `restored-${size}`);

  // Another plan doesn't get them, and a reload keeps them.
  await visit(page, await newPlan());
  assert.equal(await note.count() + await sub.count(), 0);
  await visit(page, id);
  await page.reload();
  await note.waitFor();

  // Saved and cancelled drafts are over.
  await sub.press("Escape");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await note.waitFor({ state: "detached" });
  await leave();
  await visit(page, id);
  assert.equal(await note.count() + await sub.count(), 0);
  assert.equal((await steps(id))[0].description, "a long note");

  // A step refused after the reader left is waiting when they return.
  await page.route("**/api/plans/*/steps", async (r) => {
    await Bun.sleep(900);
    await r.fulfill({ status: 500, contentType: "application/json", body: '{"error":"disk full"}' });
  }, { times: 1 });
  await page.locator(".step-add").click();
  await add.fill("Refused late");
  await add.press("Enter");
  await leave();
  await page.waitForTimeout(700);
  await visit(page, id);
  await page.locator(".step-problem").filter({ hasText: "“Refused late” wasn't added" }).getByRole("button", { name: "Try again" }).click();
  await title(page, "Refused late").waitFor();
  await add.press("Escape");

  // The step is deleted while the note is unsaved: the text is still there.
  await menu(page, "Delta", "Add details", touch);
  await note.fill("about delta");
  await leave();
  await api("DELETE", `/plans/${id}/steps/${(await steps(id)).find((s) => s.title === "Delta")!.id}`);
  await visit(page, id);
  await page.locator(".step-text").getByText("about delta").waitFor();
  await page.getByRole("button", { name: "Discard" }).click();
  assert.equal(await page.locator(".step-text").count(), 0);
  await context.close();
  console.log(`ok unsaved (${size})`);
}

async function focusReturns(browser: Browser, touch: boolean) {
  const { context, page } = await open(browser, touch);
  const size = touch ? "touch" : "desktop";
  const id = await newPlan();
  await visit(page, id);
  const inRow = (name: string) => row(page, name).evaluate((el) => el.contains(document.activeElement));

  await menu(page, "Alpha", /Link an issue/, touch);
  const search = page.getByPlaceholder(/^Search PAY issues/);
  await search.press("Escape");
  await search.waitFor({ state: "detached" });
  assert.ok(await inRow("Alpha"), "Escape in the picker returns to the step");
  assert.match(page.url(), /plans\/\d+$/);

  await menu(page, "Gamma", /Delete step/, touch);
  await dialog(page).waitFor();
  await api("DELETE", `/plans/${id}/steps/${(await steps(id)).find((s) => s.title === "Gamma")!.id}`);
  await dialog(page).waitFor({ state: "detached" });
  await page.getByText("Someone already deleted “Gamma”.").waitFor();
  assert.ok(await inRow("Delta"), "focus lands on the next step");

  // A tap on a row below an open sub-step field does what it was aimed at.
  for (const typed of ["", "Beta three"]) {
    await menu(page, "Beta", "Add sub-step", touch);
    const sub = page.getByLabel("New sub-step title");
    await sub.fill(typed);
    const done = await row(page, "Delta").locator(".step-box-done").count();
    const box = (await row(page, "Delta").locator(".step-check").boundingBox())!;
    const at = [box.x + box.width / 2, box.y + box.height / 2] as const;
    if (touch) await page.touchscreen.tap(...at);
    else await page.mouse.click(...at);
    await row(page, "Delta").locator(".step-box-done").waitFor({ state: done ? "detached" : "attached" });
    await sub.waitFor({ state: "detached" });
  }
  await title(page, "Beta three").waitFor();
  await context.close();
  console.log(`ok focus and taps (${size})`);
}

/** Opening, typing in and closing a field leaves everything else in place. */
async function steady(browser: Browser, width: number, large: boolean) {
  const touch = width < 768;
  const { context, page } = await open(browser, touch, { width, height: 900 }, large);
  const id = (await api("POST", "/plans", {
    project_id: projectId,
    title: "Ship refunds to every pilot store",
    steps: [
      { title: "Alpha" },
      { title: "Beta", steps: [{ title: "Beta one" }] },
      { title: "Gamma", issue_id: f.ids.issues.vat.id },
      { title: "Replay each accepted refund one hundred times at every pilot store and read the ledger", issue_id: f.ids.issues.pilot.id },
      { title: "Delta" },
    ],
  })).id;
  // A web font arriving halfway would reflow the page by itself.
  await page.route("https://fonts.g*.com/**", (r) => r.abort());
  await visit(page, id);
  await quiet(page);
  // Rows, their checkboxes and chips, the add row's icon, and what follows.
  const places = () => page.evaluate(() => {
    const out: Record<string, [number, number]> = {};
    const put = (key: string, el: Element | null | undefined) => {
      if (!el) return;
      const r = el.getBoundingClientRect();
      out[key] = [r.x, r.y];
    };
    for (const el of document.querySelectorAll(".step-box")) put(`box ${el.closest("button")!.getAttribute("aria-label")}`, el);
    for (const el of document.querySelectorAll(".step-chip")) put(`chip ${el.textContent!.trim()}`, el);
    let scroller = document.querySelector(".step-tree")!.parentElement!;
    while (scroller.parentElement && !/auto|scroll/.test(getComputedStyle(scroller).overflowY)) scroller = scroller.parentElement;
    out.scroll = [0, -scroller.scrollTop];
    put("plus", [...document.querySelectorAll(".step-tree svg.lucide-plus")].at(-1));
    put("strip", document.querySelector(".plan-strip"));
    put("activity", [...document.querySelectorAll("h2, h3, button, span")].find((el) => /^\s*activity/i.test(el.textContent ?? "") && !el.closest("nav, [data-dock]") && el.getBoundingClientRect().x > (innerWidth > 800 ? 256 : 0)));
    return out;
  });
  const same = (a: Record<string, [number, number]>, b: Record<string, [number, number]>, what: string) => {
    // A long page may scroll to show the field; that is not a shift.
    const scrolled = b.scroll[1] - a.scroll[1];
    assert.ok("activity" in a && "plus" in a, "the page is measured to its end");
    for (const key of Object.keys(a)) {
      assert.ok(b[key], `${what}: ${key} is still there`);
      const moved = Math.max(Math.abs(b[key][0] - a[key][0]), Math.abs(b[key][1] - a[key][1] - scrolled));
      assert.ok(moved <= 0.5, `${width}px, ${what}: ${key} moved ${moved.toFixed(2)}px`);
    }
  };
  const check = async (what: string, field: ReturnType<Page["getByLabel"]>, start: () => Promise<void>) => {
    const before = await places();
    await start();
    await field.waitFor();
    same(before, await places(), `${what}, opening`);
    await quiet(page);
    same(before, await places(), `${what}, open`);
    await field.fill("A much longer title than the one before it, long enough to pass the end of the line");
    same(before, await places(), `${what}, typing`);
    await shot(page, `steady-${what.replace(/\W+/g, "-")}-${width}`);
    await field.press("Escape");
    await field.waitFor({ state: "detached" });
    same(before, await places(), `${what}, closed`);
  };
  await check("add step", page.getByLabel("New step title"), () => page.locator(".step-add").click());
  for (const name of ["Alpha", "Beta one", "Gamma", "Replay each accepted refund.*"]) {
    await check(`rename ${name}`, page.getByLabel("Step title", { exact: true }), () => menu(page, name, "Rename", touch));
  }

  // The plan's title wraps as it grows, so only opening and closing count.
  const before = await places();
  await page.getByRole("button", { name: "Ship refunds to every pilot store" }).click();
  const heading = page.getByLabel("Title", { exact: true });
  await heading.waitFor();
  same(before, await places(), "plan title, open");
  await heading.press("Escape");
  await heading.waitFor({ state: "detached" });
  same(before, await places(), "plan title, closed");

  // A sub-step needs a row of its own: it takes one, and typing takes no more.
  await menu(page, "Alpha", "Add sub-step", touch);
  const sub = page.getByLabel("New sub-step title");
  await sub.waitFor();
  await quiet(page);
  const opened = await places();
  await sub.fill("A much longer title than the one before it, long enough to pass the end of the line");
  same(opened, await places(), "sub-step, typing");
  await sub.press("Escape");
  await context.close();
  console.log(`ok steady (${width}px${large ? ", large text" : ""})`);
}

const scratch = mkdtempSync(join(tmpdir(), "plan-editing-"));
f = await startFixture(BIN, scratch);
const browser = await chromium.launch();
try {
  projectId = (await api("GET", "/projects")).find((p: { identifier: string }) => p.identifier === POPULATED).id;
  for (const touch of [false, true]) {
    await deleting(browser, touch);
    await creating(browser, touch);
    await failing(browser, touch);
    await adding(browser, touch);
    await moving(browser, touch);
    await conflicts(browser, touch);
    await unsaved(browser, touch);
    await focusReturns(browser, touch);
  }
  for (const width of [1440, 390, 320]) await steady(browser, width, width === 320);
  await quickEdits(browser);
  console.log("plan-editing: all checks passed");
} finally {
  await browser.close();
  await f.stop();
  rmSync(scratch, { recursive: true, force: true });
}
