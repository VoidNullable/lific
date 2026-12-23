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
async function open(browser: Browser, touch: boolean) {
  const context = await browser.newContext({
    viewport: touch ? { width: 390, height: 844 } : { width: 1440, height: 900 },
    hasTouch: touch,
    isMobile: touch,
    serviceWorkers: "block",
  });
  await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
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

const scratch = mkdtempSync(join(tmpdir(), "plan-editing-"));
f = await startFixture(BIN, scratch);
const browser = await chromium.launch();
try {
  projectId = (await api("GET", "/projects")).find((p: { identifier: string }) => p.identifier === POPULATED).id;
  for (const touch of [false, true]) {
    await deleting(browser, touch);
  }
  console.log("plan-editing: all checks passed");
} finally {
  await browser.close();
  await f.stop();
  rmSync(scratch, { recursive: true, force: true });
}
