#!/usr/bin/env bun
/**
 * GitHub #109: the page view keeps prose at a readable measure.
 *
 * Spawns the debug binary against a scratch config + DB, seeds a page with
 * headings, long paragraphs, a wide table and a fenced code block with a long
 * line, and checks, in the live editor (admin) and the rendered body (a
 * project viewer):
 *
 *   - at 1920x1080 a paragraph is 41rem wide, and the title
 *     starts where the paragraphs start;
 *   - the wide table and the code block may grow past the paragraphs, but
 *     stay left of the "On this page" outline and inside the viewport;
 *   - at 390px wide the page does not scroll sideways;
 *   - a command in a table cell stays on one line, very long code wraps
 *     between words, and the sentence beside them keeps a readable width;
 *   - a table shades each side that has more, and only those.
 *
 * Run:  cd e2e && bun page-measure.ts
 * Binary: $LIFIC_BIN, else target/debug/lific (debug rust-embed reads
 * web/dist from disk, so build the web UI first).
 * Screenshots: $SHOTS (optional), saved as {editor,viewer}-{wide,narrow}.png.
 */
import { strict as assert } from "node:assert";
import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const ROOT = resolve(import.meta.dir, "..");
const BIN = process.env.LIFIC_BIN ?? join(ROOT, "target", "debug", "lific");
const SHOTS = process.env.SHOTS;
const ADMIN_PASSWORD = "measure-admin-password-123";
const VIEWER_PASSWORD = "measure-viewer-password-123";
const PROJ = "MEAS";

const PARAGRAPH =
  "Pages hold the longer writing of a project: design notes, runbooks and the decisions behind them. " +
  "On a large monitor a line that runs the full width of the window is hard to follow, because the eye " +
  "loses its place on the way back to the start of the next line. A measure of about seventy five " +
  "characters keeps reading comfortable without wasting the space that tables and code can use.";

const cols = ["Area", "Owner", "Status", "Target release", "Depends on", "Risk", "Notes for the next review"];
const BODY = [
  "## Why a measure",
  "",
  PARAGRAPH,
  "",
  PARAGRAPH,
  "",
  "## A wide table",
  "",
  `| ${cols.join(" | ")} |`,
  `| ${cols.map(() => "---").join(" | ")} |`,
  "| Web UI | Blake | In progress | 3.0.3 | Editor theme | Low | Check the outline still fits beside the body |",
  "| Server | Ada | Done | 3.0.2 | Nothing | None | Shipped with the previous patch release, no follow-up |",
  "| Docs | Grace | Planned | 3.1.0 | Web UI | Medium | Screenshots need a refresh once the layout settles |",
  "",
  "## Commands",
  "",
  "| Step | Command | Expected |",
  "| --- | --- | --- |",
  "| Replay | `refund-replay --drop-first-reply --store northgate --count 100` | One refund ID per request and one ledger credit per original refund |",
  `| Audit | \`ledger audit ${"--since 1h --group-by request_id ".repeat(8)}--url https://ledger.test/${"a".repeat(120)}\` | No request ID with two credits |`,
  "",
  "| Request | First attempt | Notes |",
  "| --- | --- | --- |",
  "| req_01HZX4A9F3K2M7Q8R1T6V0W5Y | accepted | the second credit appears after 41 seconds |",
  "",
  "| Before the change | After the change |",
  "| --- | --- |",
  "| A retry could pay the refund twice | A retry finds the first refund |",
  "",
  "| Key | Value |",
  "| --- | --- |",
  "| Fits | `yes` |",
  "",
  "## A code block",
  "",
  "```rust",
  "fn main() {",
  '    let measure = "a fairly long line of code that should be allowed to run wider than the paragraphs above it";',
  '    println!("{measure}");',
  "}",
  "```",
  "",
  PARAGRAPH,
].join("\n");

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

async function signIn(context: BrowserContext, base: string, identity: string, password: string) {
  const page = await context.newPage();
  await page.goto(`${base}/login`, { waitUntil: "load" });
  await page.fill("#login-identity", identity);
  await page.fill("#login-password", password);
  await page.click("button[type=submit]");
  await page.waitForURL((url) => !url.href.includes("login"), { timeout: 15_000 });
  return page;
}

interface Box {
  left: number;
  right: number;
  width: number;
}

/** Where the title, a paragraph, the table, the code block and the outline sit. */
function measure(page: Page, mode: "editor" | "viewer") {
  return page.evaluate((mode) => {
    const box = (el: Element | null | undefined): Box | null => {
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { left: r.left, right: r.right, width: r.width };
    };
    const body = document.querySelector(mode === "editor" ? ".cm-content" : ".em-rendered")!;
    const paragraph =
      mode === "editor"
        ? [...body.querySelectorAll(".cm-line")].find((l) => l.textContent?.startsWith("Pages hold"))
        : [...body.querySelectorAll("p")].find((p) => p.textContent?.startsWith("Pages hold"));
    const code =
      mode === "editor" ? body.querySelector(".cm-md-codeblock-first") : body.querySelector("pre");
    const font = getComputedStyle(paragraph!);
    return {
      viewport: window.innerWidth,
      scrollWidth: document.documentElement.scrollWidth,
      rem: parseFloat(getComputedStyle(document.documentElement).fontSize),
      textSize: parseFloat(font.fontSize),
      reader: box(document.querySelector(".page-scroll")),
      title: box([...document.querySelectorAll("h1, button")].find((e) => e.textContent?.trim() === "Reading measure on wide screens")),
      paragraph: box(paragraph),
      table: box(body.querySelector("table")),
      code: box(code),
      outline: box(document.querySelector('nav[aria-label="On this page"]')),
    };
  }, mode);
}

/** Commands in cells, and the shade on a table with more to either side. */
async function checkTables(page: Page, mode: "editor" | "viewer") {
  const body = page.locator(mode === "editor" ? ".cm-content" : ".em-rendered");
  const table = body.locator("table").filter({ hasText: "refund-replay" });
  await table.scrollIntoViewIfNeeded();
  const cells = await table.evaluate((el) => {
    const [short, long] = [...el.querySelectorAll("code")];
    const line = parseFloat(getComputedStyle(short).lineHeight);
    return {
      line,
      short: short.getBoundingClientRect().height,
      long: long.getBoundingClientRect().width,
      split: [...long.children].filter((w) => w.textContent!.length < 60 && w.getBoundingClientRect().height > line * 1.5).length,
      words: long.children.length,
      sentence: el.querySelector("tbody td:last-child")!.getBoundingClientRect().width,
      right: long.getBoundingClientRect().right - el.getBoundingClientRect().left,
      scroll: el.scrollWidth,
      room: el.clientWidth,
    };
  });
  assert.ok(cells.short < cells.line * 1.5, `${mode}: a command stays on one line: ${JSON.stringify(cells)}`);
  assert.ok(cells.words > 8 && cells.split === 0, `${mode}: long code breaks between words only: ${JSON.stringify(cells)}`);
  assert.ok(cells.long < 700 && cells.right <= cells.scroll, `${mode}: long code can be scrolled to: ${JSON.stringify(cells)}`);
  assert.ok(cells.sentence >= 150, `${mode}: the sentence keeps a readable width: ${JSON.stringify(cells)}`);
  assert.ok(cells.scroll > cells.room, `${mode}: the table scrolls on a phone`);

  // The same holds beside a plain id, while two columns of prose still fit.
  const notes = await body.locator("td", { hasText: "the second credit" }).evaluate((el) => el.getBoundingClientRect().width);
  assert.ok(notes >= 150, `${mode}: a sentence beside a long id keeps a readable width (${notes}px)`);
  const prose = await body.locator("table").filter({ hasText: "Before the change" }).evaluate((el) => el.scrollWidth - el.clientWidth);
  assert.equal(prose, 0, `${mode}: two columns of prose wrap instead of scrolling`);

  // [before, after] as computed, at the start, in the middle and at the end.
  const shade = async (target: typeof table, x: number) => {
    await target.evaluate((el, x) => { el.scrollLeft = x; }, x);
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    return target.evaluate((el) => {
      const css = getComputedStyle(el);
      return [css.getPropertyValue("--more-before"), css.getPropertyValue("--more-after")].map(Number);
    });
  };
  for (const reducedMotion of ["no-preference", "reduce"] as const) {
    await page.emulateMedia({ reducedMotion });
    const where = `${mode}, motion ${reducedMotion}`;
    assert.deepEqual(await shade(table, 0), [0, 1], `${where}: more to the right`);
    assert.deepEqual(await shade(table, 100), [1, 1], `${where}: more on both sides`);
    if (SHOTS) await page.screenshot({ path: join(SHOTS, `${mode}-table-middle.png`) });
    assert.deepEqual(await shade(table, 9999), [1, 0], `${where}: nothing more at the end`);
    assert.deepEqual(await shade(body.locator("table").filter({ hasText: /^\s*Key/ }), 0), [0, 0], `${where}: a table that fits has no shade`);
  }
}

async function check(page: Page, mode: "editor" | "viewer", url: string) {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await page.goto(url);
  const ready = mode === "editor" ? ".cm-content .cm-md-block table" : ".em-rendered table";
  await page.locator(ready).first().waitFor({ timeout: 15_000 });
  await page.waitForTimeout(400);
  if (SHOTS) await page.screenshot({ path: join(SHOTS, `${mode}-wide.png`) });
  const wide = await measure(page, mode);
  console.log(`${mode} 1920:`, JSON.stringify(wide));

  // A laptop: less room beside the prose, still nothing under the outline.
  await page.setViewportSize({ width: 1366, height: 900 });
  await page.waitForTimeout(400);
  if (SHOTS) await page.screenshot({ path: join(SHOTS, `${mode}-laptop.png`) });
  const laptop = await measure(page, mode);
  console.log(`${mode} 1366:`, JSON.stringify(laptop));

  await page.setViewportSize({ width: 390, height: 1700 });
  await page.waitForTimeout(400);
  if (SHOTS) await page.screenshot({ path: join(SHOTS, `${mode}-narrow.png`) });
  const narrow = await measure(page, mode);
  console.log(`${mode} 390:`, JSON.stringify(narrow));

  if (process.env.MEASURE_ONLY) return;
  const w = wide;
  assert.ok(w.paragraph && w.table && w.code && w.outline, `${mode}: everything renders`);
  assert.equal(w.textSize, w.rem * 17 / 16, `${mode}: desktop prose scales with the text setting`);
  assert.ok(Math.abs(w.paragraph!.width - w.rem * 41) < 2, `${mode}: a paragraph uses the full reading measure`);
  assert.ok(Math.abs(w.paragraph!.left + w.paragraph!.right - w.reader!.left - w.reader!.right) < 3,
    `${mode}: the outline does not shift the writing column`);
  assert.ok(w.title && Math.abs(w.title.left - w.paragraph!.left) <= 2, `${mode}: the title lines up with the body`);
  assert.ok(w.table!.width > w.paragraph!.width + 50, `${mode}: the wide table grows past the paragraphs`);
  assert.ok(w.code!.width > w.paragraph!.width + 50, `${mode}: the code block grows past the paragraphs`);
  for (const [name, b] of [["table", w.table!], ["code", w.code!]] as const) {
    assert.ok(b.right <= w.outline!.left, `${mode}: the ${name} stays left of the outline`);
    assert.ok(b.right <= w.viewport, `${mode}: the ${name} stays in the viewport`);
  }
  assert.equal(w.scrollWidth, w.viewport, `${mode}: no sideways scroll at 1920`);
  assert.equal(laptop.scrollWidth, laptop.viewport, `${mode}: no sideways scroll at 1366`);
  for (const b of [laptop.table!, laptop.code!]) {
    assert.ok(!laptop.outline || laptop.outline.width === 0 || b.right <= laptop.outline.left, `${mode}: 1366 blocks stay left of the outline`);
  }
  assert.equal(narrow.scrollWidth, narrow.viewport, `${mode}: no sideways scroll at 390`);
  assert.equal(narrow.textSize, narrow.rem, `${mode}: phone prose uses 1rem`);
  assert.ok(narrow.paragraph!.right <= narrow.viewport, `${mode}: paragraphs fit a phone`);
  await checkTables(page, mode);
}

async function main(): Promise<number> {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const scratch = mkdtempSync(join(tmpdir(), "lific-page-measure-"));
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "measure.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  let serverLog = "";
  const deadline = setTimeout(() => {
    console.error("page-measure test deadline exceeded");
    server?.kill("SIGKILL");
    process.exit(1);
  }, 180_000);

  try {
    cli(config, db, [
      "init", "--no-service", "--json",
      "--name", "Measure Admin",
      "--auth-mode", "passwords",
      "--password", ADMIN_PASSWORD,
    ]);
    cli(config, db, [
      "user", "create", "--username", "ada",
      "--email", "ada@example.test", "--password", ADMIN_PASSWORD, "--admin",
    ]);
    cli(config, db, [
      "user", "create", "--username", "reader",
      "--email", "reader@example.test", "--password", VIEWER_PASSWORD,
    ]);
    cli(config, db, ["project", "create", "--name", "Measure", "--identifier", PROJ, "--json"]);
    cli(config, db, ["member", "add", "--project", PROJ, "--user", "reader", "--role", "viewer"]);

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

    const adminContext = await browser.newContext({ reducedMotion: "reduce" });
    const admin = await signIn(adminContext, base, "ada", ADMIN_PASSWORD);
    admin.setDefaultTimeout(10_000);
    admin.on("pageerror", (err) => errors.push(`editor: ${err}`));
    const created = await admin.evaluate(
      async ([proj, content]) => {
        const projects = await (await fetch("/api/projects")).json();
        const project = projects.find((p: { identifier: string }) => p.identifier === proj);
        const res = await fetch("/api/pages", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ project_id: project.id, title: "Reading measure on wide screens", content }),
        });
        if (!res.ok) throw new Error(`create page: ${res.status} ${await res.text()}`);
        return res.json();
      },
      [PROJ, BODY] as const,
    );
    const url = `${base}/#/${PROJ}/pages/${created.id}`;
    await check(admin, "editor", url);

    const viewerContext = await browser.newContext({ reducedMotion: "reduce" });
    const viewer = await signIn(viewerContext, base, "reader", VIEWER_PASSWORD);
    viewer.setDefaultTimeout(10_000);
    viewer.on("pageerror", (err) => errors.push(`viewer: ${err}`));
    await check(viewer, "viewer", url);
    // A viewer can comment while the Markdown stays read-only. The
    // author's next visit flags that reply until they open the thread.
    await viewer.getByRole("button", { name: "Comments", exact: true }).click();
    const thread = viewer.locator("#page-discussion");
    await thread.locator("textarea").fill("The table fits the page.");
    await thread.getByRole("button", { name: "Comment", exact: true }).click();
    await thread.getByText("The table fits the page.").waitFor();
    assert.equal(await viewer.locator(".cm-content").count(), 0);
    await admin.reload();
    await admin.getByRole("button", { name: /Comments, 1, new comments/ }).click();
    await admin.locator("#page-discussion").getByText("The table fits the page.").waitFor();
    await admin.getByRole("button", { name: "Close discussion" }).click();
    await admin.getByRole("button", { name: "Comments, 1", exact: true }).waitFor();

    assert.deepEqual(errors, [], "no page errors");
    console.log("page-measure: all checks passed");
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
