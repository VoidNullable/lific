#!/usr/bin/env bun
/**
 * What the project pages show when their records cannot be read.
 *
 *   1. A failed first read (500, 503, 429, 403, 404, dropped connection)
 *      ends the skeleton on every page that reads the project index: a
 *      message with a Try again that works, or "Couldn't find" when the
 *      project is hidden or gone;
 *   2. Modules says the same when its own request fails, never "No moving
 *      parts yet";
 *   3. a refresh that fails, an interrupted resync and a reload with the
 *      server down keep what is on screen, and later changes still arrive;
 *   4. losing access while reading takes the content away;
 *   5. the palette says when a search or a preview failed.
 *
 * Run:  cd e2e && bun load-failures.ts
 * Binary: $LIFIC_BIN, else target/debug/lific. Screenshots: $SHOTS, if set.
 */
import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Page, type Route, type WebSocketRoute } from "playwright";
import { startFixture, type Fixture } from "./dock-fixture";

const BIN = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const SHOTS = process.env.SHOTS;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const scratch = mkdtempSync(join(tmpdir(), "loadfail-"));
const ok = (message: string) => console.log(`ok  ${message}`);

type Mode = 500 | 503 | 429 | 403 | 404 | "dropped";
const MODES: Mode[] = [500, 503, 429, 403, 404, "dropped"];
const answer = (mode: Mode) => (route: Route) =>
  mode === "dropped" ? route.abort() : route.fulfill({ status: mode, json: { error: "Fixture read failed" } });
const INDEX = /\/api\/projects\/\d+\/(index|changes)(\?|$)/;
const MODULES = /\/api\/modules\?/;

let fixture: Fixture | undefined;
let browser: Browser | undefined;
try {
  const f = (fixture = await startFixture(BIN, scratch));
  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  const pageErrors: string[] = [];
  const api = async (method: string, path: string, body: unknown) => {
    const res = await fetch(`${f.base}/api${path}`, {
      method,
      headers: { Authorization: `Bearer ${f.token}`, "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    assert.ok(res.ok, `${method} ${path}: ${res.status}`);
  };
  const context = async () => {
    const ctx = await browser!.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: "reduce", serviceWorkers: "block" });
    await ctx.route(/fonts\.(googleapis|gstatic)\.com/, (r) => r.abort());
    await ctx.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
    const page = await ctx.newPage();
    page.setDefaultTimeout(12_000);
    page.on("pageerror", (e) => pageErrors.push(e.message));
    return page;
  };
  const failure = (page: Page) => page.locator("main [data-error-state]");
  const shot = async (page: Page, name: string) => {
    if (SHOTS) await page.screenshot({ path: join(SHOTS, `${name}.png`) });
  };

  const moduleId = f.ids.modules.Billing;
  /** Each page, its failure title and something only its content has. */
  const ROUTES: { name: string; path: string; title: string; content: (page: Page) => ReturnType<Page["locator"]>; missing?: string }[] = [
    { name: "issues", path: "/PAY/issues", title: "Couldn't load issues", content: (p) => p.locator(`main [data-issue-id="${f.ids.issues.retry.id}"]`) },
    { name: "board", path: "/PAY/board", title: "Couldn't load this board", content: (p) => p.locator("main").getByText("Retrying a refund after a timeout") },
    { name: "pages", path: "/PAY/pages", title: "Couldn't load pages", content: (p) => p.locator("main").getByText("Pilot store shortlist").first() },
    { name: "modules", path: "/PAY/modules", title: "Couldn't load modules", content: (p) => p.getByTestId("modules-summary") },
    { name: "conventions", path: "/PAY/conventions", title: "Couldn't load conventions", content: (p) => p.locator("main").getByText("One issue per change.") },
    { name: "graph", path: "/PAY/graph", title: "Couldn't load the graph", content: (p) => p.locator("main").getByText("Retrying a refund after a timeout").first() },
    { name: "overview", path: "/PAY/overview", title: "Couldn't load this project", content: (p) => p.getByTestId("overview-modules") },
    { name: "module", path: `/PAY/modules/${moduleId}`, title: "Couldn't load this module", content: (p) => p.locator('main [data-group="active"]'), missing: "Couldn't find this module" },
  ];

  /** One failed first read: what it says, then a retry that succeeds. */
  async function firstRead(route: (typeof ROUTES)[number], mode: Mode, url: RegExp, label: string) {
    const page = await context();
    await page.route(url, answer(mode));
    await page.goto(`${f.base}/#${route.path}`);
    await failure(page).waitFor();
    const text = await failure(page).innerText();
    const retry = failure(page).getByRole("button", { name: "Try again" });
    assert.equal(await page.getByText("No moving parts yet").count(), 0, label);
    if (mode === 403 || mode === 404) {
      assert.ok(text.includes(route.missing ?? "Couldn't find PAY"), `${label}: ${text}`);
      assert.equal(await retry.count(), 0, label);
    } else {
      assert.ok(text.includes(route.title), `${label}: ${text}`);
      assert.ok(text.includes(mode === "dropped" ? "Couldn't reach the server" : "Fixture read failed"), `${label}: ${text}`);
      // Still failing: it says so again instead of hanging.
      const again = page.waitForRequest(url);
      await retry.click();
      await again;
      await page.waitForTimeout(300);
      await retry.waitFor();
      if (mode === 500) await shot(page, `${route.name}-500`);
      await page.unroute(url);
      await retry.click();
      await route.content(page).waitFor();
      assert.equal(await failure(page).count(), 0, label);
    }
    await page.context().close();
  }

  for (const route of ROUTES) {
    await Promise.all(MODES.map((mode) => firstRead(route, mode, INDEX, `${route.name} ${mode}`)));
    ok(`${route.name}: ${MODES.join(", ")} each explained, and Try again recovers`);
  }
  const modules = ROUTES.find((r) => r.name === "modules")!;
  await Promise.all(MODES.map((mode) => firstRead(modules, mode, MODULES, `modules' own request ${mode}`)));
  ok("modules: its own failed request is not an empty project");

  // 3. Content on screen outlives failed refreshes.
  let n = 0;
  for (const route of ROUTES) {
    const page = await context();
    let socket: WebSocketRoute | undefined;
    await page.routeWebSocket(/\/api\/events\/ws/, (ws) => { socket = ws; ws.connectToServer(); });
    await page.goto(`${f.base}/#${route.path}`);
    await route.content(page).waitFor();
    for (const mode of [500, "dropped"] as const) {
      await page.route(INDEX, answer(mode));
      const refused = () => page.waitForEvent("requestfinished", { predicate: (r) => INDEX.test(r.url()) }).catch(() => null);
      const failed = mode === "dropped" ? page.waitForEvent("requestfailed", (r) => INDEX.test(r.url())) : refused();
      await api("PUT", `/issues/${f.ids.issues.bounce.id}`, { title: `Bounced receipt emails retry forever ${++n}` });
      await failed;
      const resync = page.waitForRequest((r) => /\/index(\?|$)/.test(r.url()));
      socket!.send(JSON.stringify({ type: "resync.required" }));
      await resync;
      await page.waitForTimeout(300);
      assert.equal(await failure(page).count(), 0, `${route.name}: a failed refresh (${mode}) replaced the content`);
      assert.ok(await route.content(page).isVisible(), `${route.name}: content gone after ${mode}`);
      await page.unroute(INDEX);
    }
    if (route.name === "issues") {
      // The next change after the outage still lands.
      await api("PUT", `/issues/${f.ids.issues.bounce.id}`, { title: "Bounced receipts, fixed" });
      await page.locator("main").getByText("Bounced receipts, fixed").waitFor();
      // A reload with the project unreadable paints the cached rows.
      await page.waitForTimeout(600);
      await page.route(INDEX, answer(503));
      await page.reload();
      await route.content(page).waitFor();
      assert.equal(await failure(page).count(), 0);
      await page.unroute(INDEX);
    }
    // 4. Access lost while reading.
    await page.route(INDEX, answer(403));
    await api("PUT", `/issues/${f.ids.issues.bounce.id}`, { title: `Bounced receipt emails retry forever ${++n}` });
    await failure(page).getByText(route.missing ?? "Couldn't find PAY").waitFor();
    assert.equal(await route.content(page).count(), 0, `${route.name}: content stays after access is lost`);
    await page.context().close();
  }
  ok("a failed refresh keeps the content, and losing access removes it");

  // 5. The palette, from a page without a read model.
  const page = await context();
  await page.route(/\/api\/pages\/\d+/, answer(500));
  await page.goto(`${f.base}/#/PAY/plans`);
  await page.locator("main").getByText("Make refund retries safe").waitFor();
  await page.keyboard.press("Control+k");
  await page.keyboard.type("shortlist");
  await page.getByRole("option", { name: /Pilot store shortlist/ }).hover();
  await page.getByText("Couldn't load a preview.").waitFor();
  await page.route(/\/api\/search/, answer("dropped"));
  await page.keyboard.press("Control+a");
  await page.keyboard.type("zzqx");
  await page.getByText("Couldn't search.").waitFor();
  await page.context().close();
  ok("palette: a failed preview and a failed search say so");

  assert.deepEqual(pageErrors, []);
} finally {
  await browser?.close();
  await fixture?.stop();
  rmSync(scratch, { recursive: true, force: true });
}
