#!/usr/bin/env bun
/**
 * The text cursor and the selection stay with the text around a picture
 * (LIF-656). A picture gets its height when it loads, which on a short page
 * changes nothing the editor watches, so each case compares where they are
 * drawn with where the browser put the text:
 *
 *   paste    into empty, short and long pages and an issue, with the picture
 *            arriving at once, just after the edit and late. The cursor is right
 *            from the first frame that shows the picture
 *   arrows   onto the picture's line and off it. The picture never blinks and
 *            the text below never jumps
 *   select   everything, before the picture has loaded
 *   html     a picture inside an HTML block
 *   blank    the space below a short page takes a click and a dropped file
 *
 * Run: cd e2e && LIFIC_BIN=../target/release/lific bun image-caret.ts
 * Env: LIFIC_BIN, PLAYWRIGHT_EXECUTABLE_PATH
 */
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page } from "playwright";
import { startFixture } from "./dock-fixture";
import { png } from "./png";

const HEIGHT = 270;
const scratch = mkdtempSync(join(tmpdir(), "lific-caret-"));
const f = await startFixture(process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific"), scratch);
const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
const failures: string[] = [];
const auth = { Authorization: `Bearer ${f.token}` };

async function api(path: string, body: unknown) {
  const res = await fetch(`${f.base}/api${path}`, {
    method: "POST",
    headers: { ...auth, "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  assert.ok(res.ok, `POST ${path}: ${res.status}`);
  return res.json();
}

const project = (await (await fetch(`${f.base}/api/projects`, { headers: auth })).json()).find(
  (p: { identifier: string }) => p.identifier === "PAY",
).id as number;

const form = new FormData();
form.append("file", new File([png(480, HEIGHT)], "stored.png", { type: "image/png" }));
const stored = await (await fetch(`${f.base}/api/attachments`, { method: "POST", headers: auth, body: form })).json();

/** A new page or issue, open with the cursor at its end. `wait` delays every picture. */
async function open(kind: "page" | "issue", body: string, wait = 0): Promise<Page> {
  const made =
    kind === "page"
      ? await api("/pages", { project_id: project, title: "Release notes", content: body })
      : await api("/issues", { project_id: project, title: "Release notes", description: body });
  const context = await browser.newContext({ viewport: { width: 1200, height: 800 }, serviceWorkers: "block" });
  await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
  if (wait) {
    await context.route(/\/api\/attachments\/\d+/, async (route) => {
      await Bun.sleep(wait);
      await route.continue().catch(() => {});
    });
  }
  await context.route(/fonts\.(googleapis|gstatic)\.com/, (route) => route.abort());
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (error) => failures.push(`page error: ${error.message}`));
  await page.goto(`${f.base}/#/PAY/${kind === "page" ? `pages/${made.id}` : `issues/${made.identifier}`}`, {
    waitUntil: "domcontentloaded",
  });
  await page.locator(".cm-content").first().waitFor();
  await page.locator(".cm-content").first().focus();
  await page.keyboard.press("Control+End");
  await page.locator(".cm-cursor-primary").waitFor();
  return page;
}

/** Records what each frame painted, when it differs from the one before it. */
const record = (page: Page) =>
  page.evaluate(() => {
    const frames: Frame[] = [];
    (window as unknown as { frames: Frame[] }).frames = frames;
    // A new observer reports after the page's own ones, right before the frame
    // is painted. Any later, and a picture can have loaded for the next frame.
    const tick = () => {
      const last = new ResizeObserver(() => {
        last.disconnect();
        sample();
      });
      last.observe(document.documentElement);
      requestAnimationFrame(tick);
    };
    const sample = () => {
      const box = (el?: Element | null) => el?.getBoundingClientRect();
      const node = getSelection()?.focusNode;
      const line = (node instanceof Element ? node : node?.parentElement)?.closest(".cm-line");
      const frame: Frame = {
        picture: Math.round(box(document.querySelector(".cm-md-image img"))?.height ?? 0),
        last: Math.round(box([...document.querySelectorAll(".cm-line")].at(-1))?.top ?? 0),
        cursor: [box(document.querySelector(".cm-cursor-primary"))].map((r) => (r ? [Math.round(r.top), Math.round(r.bottom)] : null))[0],
        line: [box(line)].map((r) => (r ? [Math.round(r.top), Math.round(r.bottom)] : null))[0],
      };
      if (JSON.stringify(frame) !== JSON.stringify(frames.at(-1))) frames.push(frame);
    };
    requestAnimationFrame(tick);
  });
interface Frame {
  picture: number;
  last: number;
  cursor: number[] | null;
  line: number[] | null;
}
const frames = (page: Page) => page.evaluate(() => (window as unknown as { frames: Frame[] }).frames);

/** How far the cursor is drawn outside the line it is on. */
const stray = ({ cursor, line }: Frame) =>
  cursor && line ? Math.max(line[0] - cursor[0], cursor[1] - line[1], 0) : 0;

/** Pastes or drops a picture the way a browser delivers one. */
const deliver = (page: Page, type: "paste" | "drop", at?: { x: number; y: number }) =>
  page.evaluate(
    ([data, type, at]) => {
      const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
      const files = new DataTransfer();
      files.items.add(new File([bytes], "shot.png", { type: "image/png" }));
      const init = { bubbles: true, cancelable: true };
      const target = at ? document.elementFromPoint(at.x, at.y)! : document.querySelector(".cm-content")!;
      target.dispatchEvent(
        type === "paste"
          ? new ClipboardEvent("paste", { ...init, clipboardData: files })
          : new DragEvent("drop", { ...init, dataTransfer: files, clientX: at!.x, clientY: at!.y }),
      );
    },
    [png(480, HEIGHT).toString("base64"), type, at] as const,
  );

async function check(name: string, run: () => Promise<void>) {
  try {
    await run();
    console.log(`ok   ${name}`);
  } catch (error) {
    failures.push(name);
    console.error(`FAIL ${name}: ${error instanceof Error ? error.message : error}`);
  }
}

const LONG = `${Array.from({ length: 45 }, (_, i) => `Paragraph ${i + 1} about refunds.`).join("\n\n")}\n\n`;
const PASTES: [kind: "page" | "issue", name: string, body: string][] = [
  ["page", "an empty page", ""],
  ["page", "a short page", "The refund screen after the change:\n\n"],
  ["page", "a long page", LONG],
  ["issue", "an issue", "The refund screen after the change:\n\n"],
];

try {
  for (const [kind, name, body] of PASTES) {
    for (const wait of [0, 40, 400]) {
      await check(`paste into ${name}, picture after ${wait} ms`, async () => {
        const page = await open(kind, body, wait);
        await record(page);
        await deliver(page, "paste");
        await page.waitForFunction(
          (h) => (document.querySelector(".cm-md-image img")?.getBoundingClientRect().height ?? 0) >= h,
          HEIGHT,
        );
        await page.waitForTimeout(400);
        const shown = (await frames(page)).filter((frame) => frame.picture >= HEIGHT);
        assert.ok(shown.at(-1)!.cursor, "the cursor is drawn");
        assert.ok(stray(shown.at(-1)!) <= 3, `the cursor is ${stray(shown.at(-1)!)} px off its line`);
        assert.ok(stray(shown[0]) <= 3, `the cursor is ${stray(shown[0])} px off when the picture appears`);
        await page.context().close();
      });
    }
  }

  for (const kind of ["page", "issue"] as const) {
    await check(`arrow keys across a picture in a short ${kind}`, async () => {
      const page = await open(kind, `First line\n\n![shot](/api/attachments/${stored.id})\n\nLast line`);
      await page.waitForFunction((h) => document.querySelector(".cm-md-image img")!.getBoundingClientRect().height >= h, HEIGHT);
      await page.keyboard.press("Control+Home");
      await page.waitForTimeout(200);
      await record(page);
      for (const key of ["ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp"]) {
        await page.keyboard.press(key);
        await page.waitForTimeout(120);
        const now = (await frames(page)).at(-1)!;
        assert.ok(stray(now) <= 3, `after ${key} the cursor is ${stray(now)} px off its line`);
      }
      const seen = await frames(page);
      assert.ok(Math.min(...seen.map((x) => x.picture)) >= HEIGHT, `the picture shrank to ${Math.min(...seen.map((x) => x.picture))} px`);
      const moved = Math.max(...seen.map((x) => x.last)) - Math.min(...seen.map((x) => x.last));
      assert.ok(moved < 60, `the text below the picture moved ${moved} px`);
      await page.context().close();
    });
  }

  await check("select everything before the picture has loaded", async () => {
    const page = await open("page", `First line\n\n![shot](/api/attachments/${stored.id})\n\nLast line`, 600);
    await page.keyboard.press("Control+a");
    await page.waitForFunction((h) => document.querySelector(".cm-md-image img")!.getBoundingClientRect().height >= h, HEIGHT);
    await page.waitForTimeout(300);
    const short = await page.evaluate(() => {
      const bottom = (all: Iterable<Element>) => Math.max(...[...all].map((el) => el.getBoundingClientRect().bottom));
      return bottom(document.querySelectorAll(".cm-line")) - bottom(document.querySelectorAll(".cm-selectionBackground"));
    });
    assert.ok(short <= 6, `the highlight ends ${Math.round(short)} px above the last line`);
    await page.context().close();
  });

  await check("a picture inside an HTML block", async () => {
    const page = await open("page", `First line\n\n<p><img src="/api/attachments/${stored.id}" alt="shot"></p>\n\nLast line`, 500);
    await record(page);
    await page.waitForFunction((h) => (document.querySelector(".cm-md-block img")?.getBoundingClientRect().height ?? 0) >= h, HEIGHT);
    await page.waitForTimeout(300);
    const now = (await frames(page)).at(-1)!;
    assert.ok(now.cursor && stray(now) <= 3, `the cursor is ${stray(now)} px off its line`);
    await page.context().close();
  });

  await check("the space below a short page takes a click and a dropped file", async () => {
    const page = await open("page", "First line\n\nLast line");
    await page.keyboard.press("Control+Home");
    const content = (await page.locator(".cm-content").first().boundingBox())!;
    const at = { x: Math.round(content.x + content.width / 2), y: Math.round(content.y + content.height - 60) };
    await page.mouse.click(at.x, at.y);
    await page.keyboard.type(" typed");
    assert.match((await page.locator(".cm-line").last().innerText()).trim(), /Last line typed$/);
    await page.keyboard.press("Control+Home");
    await deliver(page, "drop", at);
    await page.locator(".cm-md-image img").first().waitFor();
    const order = await page.evaluate(() => {
      const top = (el: Element) => el.getBoundingClientRect().top;
      const text = [...document.querySelectorAll(".cm-line")].find((l) => l.textContent?.includes("Last line"))!;
      return top(document.querySelector(".cm-md-image")!) - top(text);
    });
    assert.ok(order > 0, "the dropped picture goes below the text");
    await page.context().close();
  });
} finally {
  await browser.close();
  await f.stop();
  rmSync(scratch, { recursive: true, force: true });
}
if (failures.length) {
  console.error(`${failures.length} failed`);
  process.exit(1);
}
