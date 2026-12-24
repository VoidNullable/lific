#!/usr/bin/env bun
/**
 * Pages and panels that arrive in files of their own.
 *
 *   1. A first visit to the Board fetches the Board, not the editor, the
 *      icon set or the other pages.
 *   2. A page that arrives late leaves the current one up, whole, until it can
 *      be drawn, and going back meanwhile wins.
 *   3. A preview that arrives late still opens, and still slides in.
 *   4. The shell never appears before its project's icon.
 *   5. A file that failed once is never asked for again by the same page. With
 *      the server away the app says so and stays where it is; with it back, the
 *      page opens afresh, styles included.
 *   6. The server was upgraded under an open tab, so the file is gone. Going to
 *      a page saves what was typed and opens it in the new build. Something on
 *      the page waits for the reader if there is text to lose, and otherwise
 *      reloads by itself, once.
 *   7. An issue or a page that was left does not stay in memory.
 *
 * Run:  cd e2e && bun split-parts.ts   (needs web/dist built)
 * Binary: $LIFIC_BIN, else target/debug/lific. Screenshots: $SHOTS, if set.
 */
import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Page, type Route } from "playwright";
import { startFixture, type Fixture } from "./dock-fixture";

const BIN = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const SHOTS = process.env.SHOTS;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const scratch = mkdtempSync(join(tmpdir(), "parts-"));
const ok = (message: string) => console.log(`ok  ${message}`);

/** Built files by the name before their hash. */
const file = (...names: string[]) => new RegExp(`/assets/(${names.join("|")})-[\\w-]+\\.(js|css)$`);

let fixture: Fixture | undefined;
let browser: Browser | undefined;
try {
  const f = (fixture = await startFixture(BIN, scratch));
  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  const pageErrors: string[] = [];
  const api = async (method: string, path: string, body?: unknown) => {
    const res = await fetch(`${f.base}/api${path}`, {
      method,
      headers: { Authorization: `Bearer ${f.token}`, "Content-Type": "application/json" },
      body: body ? JSON.stringify(body) : undefined,
    });
    assert.ok(res.ok, `${method} ${path}: ${res.status}`);
    return res.json();
  };
  const project = (await api("GET", "/projects")).find((p: { identifier: string }) => p.identifier === "PAY");
  await api("PUT", `/projects/${project.id}`, { emoji: "lucide:Rocket" });

  const open = async (path: string, width = 1440, prepare?: (page: Page) => Promise<unknown>, signedIn = true) => {
    const ctx = await browser!.newContext({ viewport: { width, height: 900 }, serviceWorkers: "block" });
    await ctx.route(/fonts\.(googleapis|gstatic)\.com/, (r) => r.abort());
    if (signedIn) await ctx.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
    const page = await ctx.newPage();
    page.setDefaultTimeout(15_000);
    page.on("pageerror", (e) => pageErrors.push(e.message));
    await prepare?.(page);
    await page.goto(`${f.base}/#${path}`);
    return page;
  };
  /** Hold requests for some files until released. */
  const hold = async (page: Page, url: RegExp) => {
    const held: Route[] = [];
    let open = false;
    await page.route(url, (route) => (open ? route.continue() : void held.push(route)));
    return {
      held,
      release: async () => {
        open = true;
        await Promise.all(held.splice(0).map((route) => route.continue()));
      },
    };
  };
  const card = (page: Page) => page.locator("main article").first();
  const pagesList = (page: Page) => page.locator("main").getByText("Pilot store shortlist").first();
  const goTo = (page: Page, path: string) => page.evaluate((p) => void (location.hash = p), path);

  // 1. What the first visit costs.
  {
    const sizes = new Map<string, number>();
    const page = await open("/PAY/board", 1440, async (page) => {
      page.on("response", async (res) => {
        const name = /\/assets\/(.+)$/.exec(res.url())?.[1];
        if (name) sizes.set(name, (await res.body().catch(() => Buffer.alloc(0))).length);
      });
    });
    await card(page).waitFor();
    const first = [...sizes.keys()];
    for (const later of [/^cm-/, /^IconPanel-/, /^DocumentDetail-/, /^Insights-/, /^DependencyGraph-/, /mermaid/, /katex/]) {
      assert.ok(!first.some((name) => later.test(name)), `the Board waited for ${later}: ${first.join(", ")}`);
    }
    const script = [...sizes].filter(([name]) => name.endsWith(".js")).reduce((sum, [, size]) => sum + size, 0);
    assert.ok(script < 1_100_000, `the Board's first visit took ${script} bytes of script`);
    await page.context().close();
    ok(`a first visit to the Board: ${first.length} files, ${Math.round(script / 1000)} kB of script before compression`);
  }

  // 2. A page that arrives late.
  for (const width of [1440, 390]) {
    let gate!: Awaited<ReturnType<typeof hold>>;
    const page = await open("/PAY/board", width, async (page) => (gate = await hold(page, file("PageList"))));
    await card(page).waitFor();
    // Every frame from here on: is there a page, and is it a whole one?
    await page.evaluate(() => {
      const seen: string[] = ((window as any).frames_ = []);
      const look = () => {
        const surface = document.querySelector(".route-surface");
        const board = surface?.querySelector("article");
        const text = (surface as HTMLElement | null)?.innerText.trim() ?? "";
        const now = board ? "board" : surface && (text || surface.querySelector('[class*="skeleton"], [aria-busy]')) ? "next" : "empty";
        if (seen.at(-1) !== now) seen.push(now);
        requestAnimationFrame(look);
      };
      look();
    });
    await goTo(page, "/PAY/pages");
    await page.waitForFunction(() => performance.now() > 0 && location.hash === "#/PAY/pages");
    await page.waitForTimeout(400);
    assert.ok(gate.held.length > 0, "the Pages file was asked for");
    assert.ok(await card(page).isVisible(), "the Board stays while Pages is on its way");
    if (SHOTS) await page.screenshot({ path: join(SHOTS, `late-page-waiting-${width}.png`) });

    // Changing your mind wins over the page still on its way.
    await goTo(page, "/PAY/board");
    await gate.release();
    await page.waitForTimeout(400);
    assert.ok(await card(page).isVisible(), "a page left behind does not open when it arrives");

    await goTo(page, "/PAY/pages");
    await pagesList(page).waitFor();
    const frames = await page.evaluate(() => (window as any).frames_ as string[]);
    assert.ok(!frames.includes("empty"), `no empty frame between pages: ${frames.join(" > ")}`);
    await page.context().close();
  }
  ok("a late page: the current one stays whole until it arrives, and going back wins");

  // Signed out, on the way to the sign-in screen, the reader opens the same
  // link again and by then it is public.
  {
    const map = (await api("GET", "/projects")).find((p: { identifier: string }) => p.identifier === "MAP");
    let gate!: Awaited<ReturnType<typeof hold>>;
    const page = await open("/MAP/issues", 1440, async (page) => (gate = await hold(page, file("Login"))), false);
    await page.waitForFunction(() => location.hash.startsWith("#/login"));
    await api("PUT", `/projects/${map.id}`, { is_public: true });
    await goTo(page, "/MAP/issues");
    await page.locator("main").waitFor();
    await gate.release();
    await page.waitForTimeout(300);
    assert.equal(await page.evaluate(() => location.hash), "#/MAP/issues");
    await api("PUT", `/projects/${map.id}`, { is_public: false });
    await page.context().close();
    ok("a sign-in screen still on its way gives up when the reader goes elsewhere");
  }

  // 3. A preview that arrives late.
  {
    let gate!: Awaited<ReturnType<typeof hold>>;
    const page = await open("/PAY/board", 1440, async (page) => (gate = await hold(page, file("PeekPanel"))));
    await card(page).waitFor();
    await card(page).click({ modifiers: ["Shift"] });
    await page.waitForTimeout(300);
    const dialog = page.getByRole("dialog", { name: /preview/i });
    assert.equal(await dialog.count(), 0);
    await page.evaluate(() => {
      const xs: number[] = ((window as any).xs = []);
      const look = () => {
        const panel = document.querySelector('[role="dialog"][aria-label$="preview"]');
        if (panel) xs.push(Math.round(panel.getBoundingClientRect().left));
        requestAnimationFrame(look);
      };
      look();
    });
    await gate.release();
    await dialog.waitFor();
    await page.waitForTimeout(500);
    const xs = await page.evaluate(() => (window as any).xs as number[]);
    assert.ok(xs[0] > xs.at(-1)! + 40, `the preview slides in from the edge: ${xs.slice(0, 6)} to ${xs.at(-1)}`);
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "detached" });
    await page.context().close();
    ok("a late preview opens by itself and slides in");
  }

  // 4. The project's icon and the shell appear together.
  {
    let gate!: Awaited<ReturnType<typeof hold>>;
    const page = await open("/PAY/board", 1440, async (page) => (gate = await hold(page, /\/assets\/[^/]*icons-\d+-[\w-]+\.js$/)));
    await page.waitForFunction(() => performance.getEntriesByName(`${location.origin}/api/project-groups/layout`).length > 0);
    await page.waitForTimeout(500);
    assert.ok(gate.held.length > 0, "the icon was asked for");
    assert.equal(await page.locator("[data-dock-shell]").count(), 0, "the shell waits for its icon");
    await gate.release();
    await page.locator("[data-dock-shell]").waitFor();
    assert.ok((await page.locator("[data-dock-shell] .lucide-icon path").count()) > 0);
    await page.context().close();
    ok("the shell appears with its project's icon");
  }

  // 5. A network that drops files.
  for (const kind of ["js", "css"]) {
    let down = true;
    const page = await open("/PAY/board", 1440, async (page) => {
      await page.route(new RegExp(`/assets/PageList-[\\w-]+\\.${kind}$`), (r) => (down ? r.abort() : r.continue()));
      await page.route(`${f.base}/index.html`, (r) => (down ? r.abort() : r.continue()));
    });
    await card(page).waitFor();
    await goTo(page, "/PAY/pages");
    await page.getByText("Couldn't load that page.").waitFor();
    assert.ok(await card(page).isVisible(), "still on the Board");
    assert.equal(await page.evaluate(() => location.hash), "#/PAY/board", "and the address says so");
    down = false;
    await page.getByRole("button", { name: "Try again" }).click();
    await pagesList(page).waitFor();
    const styled = await page.evaluate(() =>
      [...document.styleSheets].some((sheet) => /\/assets\/PageList-/.test(sheet.href ?? "") && sheet.cssRules.length > 0),
    );
    assert.ok(styled, "the page has its styles");
    await page.context().close();
  }
  ok("a dropped script or stylesheet: the app stays put, says so, and recovers whole");

  // 6. An upgrade under an open tab. The new server answers every file of the
  // old build with index.html, whose entry script has another name.
  const upgradeUnder = async (page: Page, gone: RegExp) => {
    const state = { upgraded: true, reloads: 0 };
    const index = await (await fetch(`${f.base}/index.html`)).text();
    const newIndex = index.replace(/\/assets\/index-[\w-]+\.js/, "/assets/index-NEWBUILD.js");
    assert.notEqual(index, newIndex);
    const html = (route: Route) => route.fulfill({ status: 200, contentType: "text/html", headers: { "x-content-type-options": "nosniff" }, body: newIndex });
    await page.route(gone, (route) => (state.upgraded ? html(route) : route.continue()));
    await page.route(`${f.base}/index.html`, (route) => (state.upgraded ? html(route) : route.continue()));
    page.on("request", (request) => {
      // The reload gets the new build whole.
      if (request.isNavigationRequest() && request.frame() === page.mainFrame() && page.url() !== "about:blank") {
        state.upgraded = false;
        state.reloads++;
      }
    });
    return state;
  };
  const issue = (key: string) => f.ids.issues[key];

  {
    const page = await open(`/PAY/issues/${issue("coupon").identifier}`, 1440, (page) => page.route(file("PageList"), (r) => r.abort()));
    const body = page.locator(".md-editor .cm-content");
    await body.waitFor();
    await page.unroute(file("PageList"));
    const state = await upgradeUnder(page, file("PageList"));
    await body.click();
    await page.keyboard.type("Typed just before the upgrade was noticed.");
    await goTo(page, "/PAY/pages");
    await pagesList(page).waitFor();
    assert.equal(state.reloads, 1, "the page came from the new build");
    assert.equal(await page.evaluate(() => location.hash), "#/PAY/pages");
    const saved = await api("GET", `/issues/${issue("coupon").id}`);
    assert.ok(saved.description.includes("Typed just before the upgrade was noticed."), `saved: ${saved.description}`);
    await page.context().close();
    ok("after an upgrade, a page not seen yet opens from the new build and typed text is saved");
  }

  {
    await api("POST", `/issues/${issue("reqid").id}/comments`, { content: `The same as ${issue("retry").identifier}.` });
    const page = await open(`/PAY/issues/${issue("reqid").identifier}`, 1440, (page) => page.route(file("PeekPanel"), (r) => r.abort()));
    await page.locator(".md-editor .cm-content").waitFor();
    await page.unroute(file("PeekPanel"));
    const comment = page.getByPlaceholder(/comment/i).first();
    await comment.fill("Half a comment");
    const state = await upgradeUnder(page, file("PeekPanel"));
    await page.locator(".prose a.identifier-link").first().click({ modifiers: ["Shift"] });
    await page.getByText("Lific was updated.").waitFor();
    assert.equal(state.reloads, 0, "nothing reloads while there is text to lose");
    assert.equal(await comment.inputValue(), "Half a comment");
    if (SHOTS) await page.screenshot({ path: join(SHOTS, "updated-notice.png") });
    await comment.fill("");
    await page.getByRole("button", { name: "Reload", exact: true }).click();
    await page.locator(".md-editor .cm-content").waitFor();
    assert.equal(state.reloads, 1);
    await page.context().close();
    ok("after an upgrade, a panel that needs a missing file asks before reloading over typed text");
  }

  {
    const page = await open("/PAY/board", 1440, (page) => page.route(file("cm"), (r) => r.abort()));
    await card(page).waitFor();
    await page.unroute(file("cm"));
    const state = await upgradeUnder(page, file("cm"));
    await goTo(page, `/PAY/issues/${issue("sdk").identifier}`);
    await page.locator(".md-editor .cm-content").waitFor();
    assert.equal(state.reloads, 1, "with nothing to lose it reloads by itself, once");
    await page.context().close();
    ok("after an upgrade, the editor recovers by itself when nothing is typed");
  }

  {
    // A cache that keeps handing out the old page must not become a loop.
    let documents = 0;
    const page = await open("/PAY/board", 1440, async (page) => {
      await page.route(/\/assets\/cm-[\w-]+\.js$/, (r) => r.fulfill({ status: 200, contentType: "text/html", body: "<!doctype html>" }));
      await page.route(`${f.base}/index.html`, (r) =>
        r.fulfill({ status: 200, contentType: "text/html", body: '<script src="/assets/index-NEWBUILD.js"></script>' }));
      page.on("request", (r) => r.isNavigationRequest() && documents++);
    });
    await card(page).waitFor();
    await goTo(page, `/PAY/issues/${issue("sdk").identifier}`);
    await page.getByText("The editor didn't load.").waitFor();
    await page.getByText("Lific was updated.").waitFor();
    await page.waitForTimeout(1500);
    assert.equal(documents, 2, "one load and one reload");
    await page.context().close();
    ok("a cache stuck on the old build reloads once, then asks");
  }

  // 7. A page that was left is gone from memory.
  for (const path of [`/PAY/issues/${issue("retry").identifier}`, `/PAY/pages/${Object.values(f.ids.pages)[0]}`]) {
    const page = await open("/PAY/settings", 1440);
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Performance.enable");
    const visit = async () => {
      await goTo(page, path);
      await page.locator(".md-editor .cm-content").waitFor();
      await goTo(page, "/PAY/settings");
      await page.locator("[data-document]").waitFor({ state: "detached" });
    };
    const nodes = async () => {
      await page.waitForTimeout(500);
      for (let i = 0; i < 3; i++) await cdp.send("HeapProfiler.collectGarbage");
      const { metrics } = await cdp.send("Performance.getMetrics");
      return metrics.find((m) => m.name === "Nodes")!.value;
    };
    for (let i = 0; i < 3; i++) await visit();
    const before = await nodes();
    for (let i = 0; i < 6; i++) await visit();
    const kept = (await nodes()) - before;
    assert.ok(kept < 300, `${path}: six visits left ${kept} elements behind`);
    await page.context().close();
  }
  ok("issues and pages that were left are gone from memory");

  assert.deepEqual(pageErrors, []);
} finally {
  await browser?.close();
  await fixture?.stop();
  rmSync(scratch, { recursive: true, force: true });
}
