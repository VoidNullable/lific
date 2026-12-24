#!/usr/bin/env bun
/**
 * Nothing on an opening issue or page list moves after it is first drawn.
 *
 * Frames are recorded from the first one that shows content, on a phone and a
 * desktop:
 *   1. an issue opened from the Board, with its features, milestones and files
 *      answering a little after the rest;
 *   2. the same with the editor's file held back until the text has shown, so
 *      the editor takes over from the rendered text in place;
 *   3. a page list whose folders answer after its pages, and one reopened with
 *      the folders not answering at all: rows are under their folder from the
 *      first frame.
 *
 * Run:  cd e2e && bun opening-still.ts   (needs web/dist built)
 * Binary: $LIFIC_BIN, else target/debug/lific.
 */
import { strict as assert } from "node:assert";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Page } from "playwright";
import { startFixture, type Fixture } from "./dock-fixture";

const BIN = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const scratch = mkdtempSync(join(tmpdir(), "still-"));
/** Rounding between two ways of drawing the same line. */
const SLACK_PX = 2;

let fixture: Fixture | undefined;
let browser: Browser | undefined;
try {
  const f = (fixture = await startFixture(BIN, scratch));
  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  const errors: string[] = [];
  const api = async (method: string, path: string, body?: unknown) => {
    const res = await fetch(`${f.base}/api${path}`, {
      method,
      headers: { Authorization: `Bearer ${f.token}`, "Content-Type": "application/json" },
      body: body ? JSON.stringify(body) : undefined,
    });
    assert.ok(res.ok, `${method} ${path}: ${res.status}`);
    return res.json();
  };
  const issue = f.ids.issues.retry.identifier;
  const project = (await api("GET", "/projects")).find((p: { identifier: string }) => p.identifier === "PAY").id;
  const folder = await api("POST", "/folders", { project_id: project, name: "Kept together" });
  const filed = await api("POST", "/pages", { project_id: project, folder_id: folder.id, title: "Filed page", content: "In a folder." });
  assert.equal(filed.folder_id, folder.id);

  const open = async (width: number, path: string) => {
    const context = await browser!.newContext({ viewport: { width, height: 900 }, serviceWorkers: "block", ...(width < 500 ? { hasTouch: true, isMobile: true } : {}) });
    await context.route(/fonts\.(googleapis|gstatic)\.com/, (r) => r.abort());
    await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
    await context.addInitScript(() => {
      const w = window as any;
      /** What is drawn, every frame it differs, from the first with content. */
      w.record = (look: () => unknown) => {
        const seen: string[] = (w.frames = []);
        const frame = () => {
          const now = look();
          if (now && JSON.stringify(now) !== seen.at(-1)) seen.push(JSON.stringify(now));
          requestAnimationFrame(frame);
        };
        requestAnimationFrame(frame);
      };
      w.issueParts = () => {
        const main = document.querySelector("main");
        const table = main?.querySelector("table");
        const comments = main?.querySelector("#detail-comments");
        const text = main?.querySelector(".md-editor, .em-rendered");
        if (!table || !comments || !text) return null;
        const top = (el: Element) => Math.round(el.getBoundingClientRect().top);
        return { text: top(text), table: top(table), comments: top(comments) };
      };
      w.pageRows = () => {
        const text = (document.querySelector("main") as HTMLElement | null)?.innerText ?? "";
        const lines = text.split("\n").map((line) => line.trim());
        return lines.includes("Filed page") ? lines.filter((l) => ["Kept together", "Filed page"].includes(l)) : null;
      };
    });
    const page = await context.newPage();
    page.setDefaultTimeout(15_000);
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(`${f.base}/#${path}`);
    return page;
  };
  const late = (page: Page, url: RegExp, ms: number) =>
    page.route(url, async (route) => {
      await Bun.sleep(ms);
      await route.continue().catch(() => {});
    });
  const go = (page: Page, path: string, look: string) =>
    page.evaluate(([path, look]) => {
      (window as any).record((window as any)[look]);
      location.hash = path;
    }, [path, look]);
  const frames = async (page: Page) => (await page.evaluate(() => (window as any).frames as string[])).map((x) => JSON.parse(x));
  const still = (seen: Record<string, number>[], what: string) => {
    assert.ok(seen.length > 0, `${what}: nothing was recorded ${errors.join("; ")}`);
    for (const part of Object.keys(seen[0])) {
      const tops = seen.map((frame) => frame[part]);
      assert.ok(Math.max(...tops) - Math.min(...tops) <= SLACK_PX, `${what}: the ${part} moved: ${tops.join(" > ")}`);
    }
  };

  for (const width of [390, 1440]) {
    // 1. Everything around the text, a little late.
    let page = await open(width, "/PAY/board");
    await page.locator("main article").first().waitFor();
    await page.waitForTimeout(1500);
    await late(page, /\/api\/(attachments|features|milestones)\?/, 40);
    await go(page, `/PAY/issues/${issue}`, "issueParts");
    await page.locator(".md-editor .cm-content table").waitFor();
    await page.getByText("Also attached").waitFor();
    await page.waitForTimeout(600);
    still(await frames(page), `${width}px, issue`);
    await page.context().close();

    // 2. The editor long after the text.
    page = await open(width, "/PAY/board");
    let release = () => {};
    const held = new Promise<void>((done) => (release = done));
    await page.route("**/assets/cm-*.js", async (route) => {
      await held;
      await route.continue().catch(() => {});
    });
    await page.locator("main article").first().waitFor();
    await go(page, `/PAY/issues/${issue}`, "issueParts");
    await page.locator(".md-editor--loading table").waitFor();
    await page.getByText("Also attached").waitFor();
    await page.waitForTimeout(300);
    release();
    await page.locator(".md-editor .cm-content table").waitFor();
    await page.waitForTimeout(400);
    still(await frames(page), `${width}px, issue with a late editor`);
    await page.context().close();
    console.log(`ok  ${width}px: an issue holds still while its links, files and editor arrive`);

    // 3. Folders.
    page = await open(width, "/settings");
    await page.locator("[data-settings-nav]").waitFor();
    await late(page, /\/api\/folders\?/, 60);
    await go(page, "/PAY/pages", "pageRows");
    await page.locator("main").getByText("Filed page").waitFor();
    await page.waitForTimeout(700);
    assert.deepEqual(await frames(page), [["Kept together", "Filed page"]], `${width}px: a page starts out in its folder`);

    await page.route(/\/api\/folders\?/, () => {});
    await page.addInitScript(() => (window as any).record((window as any).pageRows));
    await page.reload();
    await page.locator("main").getByText("Filed page").waitFor();
    await page.waitForTimeout(700);
    assert.deepEqual(await frames(page), [["Kept together", "Filed page"]], `${width}px: the local copy knows the folders`);
    await page.context().close();
    console.log(`ok  ${width}px: pages are in their folders from the first frame`);
  }
  assert.deepEqual(errors, []);
} finally {
  await browser?.close();
  await fixture?.stop();
  rmSync(scratch, { recursive: true, force: true });
}
