#!/usr/bin/env bun
/**
 * A detail page's bar holds still while the page loads.
 *
 * Opens an issue, plan, module, feature, Milestone and page from their list,
 * from another record, back to the list, directly, with a failed load, a
 * missing record and signed out, with the API answering after 0, 60 and
 * 400 ms, at 1440, 820 and 390. Samples every frame from the first one that
 * shows the new route, and checks that:
 *
 *   - the bar is there from that frame, at one position and height;
 *   - the content panel under it never moves;
 *   - the breadcrumb and every control in the bar stay where they first show;
 *   - nothing still names the record the reader just left.
 *
 * Run:  cd e2e && bun detail-bar.ts
 * Binary: $LIFIC_BIN, else target/debug/lific (reads web/dist from disk).
 * WIDTHS, DELAYS and KINDS narrow a run (comma separated); SCALE=lg sets
 * larger text.
 */
import { strict as assert } from "node:assert";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Browser, type Page } from "playwright";
import { startFixture, type Fixture } from "./dock-fixture";

const pick = (name: string, all: string[]) => process.env[name]?.split(",") ?? all;
const BIN = process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific");
const SCALE = process.env.SCALE;
const WIDTHS = pick("WIDTHS", ["1440", "820", "390"]).map(Number);
const DELAYS = pick("DELAYS", ["0", "60", "400"]).map(Number);

interface Kind { name: string; list: string; first: string; second: string; missing: string; api: RegExp }

/** Records every frame in the page: where each part of the bar and the panel
 *  sits. Text keeps its identity by role, so a re-rendered control counts as
 *  the same one. */
function recorder() {
  type Box = [number, number, number, number];
  const w = window as unknown as { __bar: { start(direct: boolean): void; stop(): unknown } };
  let on = false;
  // Until the page for the new address is drawn, frames still show the old
  // one: its file may be on its way.
  let routed = false;
  const arrived = () => document.querySelector<HTMLElement>("[data-dock-shell]")?.dataset.route === location.hash.slice(1);
  let frames: { t: number; trail: string; parts: Record<string, Box> }[] = [];
  const box = (el: Element): Box => {
    const r = el.getBoundingClientRect();
    return [r.left, r.top, r.width, r.height];
  };
  const visible = (el: Element) => {
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden";
  };
  const sample = () => {
    const main = document.querySelector("main");
    if (!main || !(routed ||= arrived())) return;
    const parts: Record<string, Box> = { panel: box(main) };
    const slot = main.parentElement!.previousElementSibling;
    if (slot?.querySelector('nav[aria-label="Breadcrumb"]')) {
      parts.bar = box(slot);
      for (const [i, el] of [...slot.querySelectorAll('nav[aria-label="Breadcrumb"] :is(a, [aria-current], .part > span)')].entries())
        if (visible(el)) parts[`crumb ${i}`] = box(el);
      for (const el of slot.querySelectorAll("button, a, [title]")) {
        if (el.closest("nav") || !visible(el)) continue;
        const name = (el.getAttribute("aria-label") ?? el.getAttribute("title") ?? el.textContent ?? "").replace(/\d+\+?/g, "N").trim();
        parts[`control ${name}`] = box(el);
      }
    }
    frames.push({ t: performance.now(), trail: slot?.querySelector('nav[aria-label="Breadcrumb"]')?.textContent ?? "", parts });
  };
  const loop = () => {
    if (!on) return;
    sample();
    requestAnimationFrame(loop);
  };
  w.__bar = {
    start(direct) { routed = direct; frames = []; if (!on) { on = true; requestAnimationFrame(loop); } },
    stop() { on = false; const out = frames; frames = []; return out; },
  };
}

type Frames = { t: number; trail: string; parts: Record<string, [number, number, number, number]> }[];

/** What moved: the left and top of everything (right edge for controls, which
 *  hang from the right), plus the height of the bar and panel. */
function judge(frames: Frames, detail: boolean): string[] {
  const problems: string[] = [];
  if (frames.length < 2) return ["no frames recorded"];
  if (detail && !frames[0].parts.bar) problems.push(`no bar until ${Math.round((frames.find((f) => f.parts.bar)?.t ?? Infinity) - frames[0].t)} ms`);
  const first: Record<string, { at: number; edges: number[] }> = {};
  for (const f of frames) {
    for (const [name, [x, y, width, height]] of Object.entries(f.parts)) {
      const edges = name === "bar" || name === "panel" ? [x, y, width, height] : name.startsWith("crumb") ? [x, y + height / 2] : [x + width, y + height / 2];
      const start = (first[name] ??= { at: f.t, edges });
      const by = Math.max(...edges.map((v, i) => Math.abs(v - start.edges[i])));
      if (by > 0.5) problems.push(`${name} moved ${by.toFixed(1)}px (${start.edges.map(Math.round)} to ${edges.map(Math.round)}) after ${Math.round(f.t - frames[0].t)} ms`);
    }
  }
  // One line per part is enough.
  const seen = new Set<string>();
  return problems.filter((p) => { const k = p.split(" moved")[0]; return !seen.has(k) && !!seen.add(k); });
}

async function run(browser: Browser, f: Fixture, width: number, delay: number, signedIn: boolean, kinds: Kind[]): Promise<string[]> {
  const phone = width < 768;
  const context = await browser.newContext({
    viewport: { width, height: phone ? 844 : 900 }, isMobile: phone, hasTouch: width < 1000, serviceWorkers: "block",
    reducedMotion: "reduce",
  });
  if (signedIn) await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
  await context.route("https://fonts.googleapis.com/**", (r) => r.fulfill({ contentType: "text/css", body: "" }));
  let failing: RegExp | null = null;
  await context.route("**/api/**", async (route) => {
    if (delay) await Bun.sleep(delay);
    const path = new URL(route.request().url()).pathname;
    if (failing?.test(path)) return route.fulfill({ status: 500, json: { error: "The server is busy" } }).catch(() => {});
    return route.continue().catch(() => {});
  });
  await context.addInitScript(recorder);
  if (SCALE) await context.addInitScript((s) => { if (location.protocol !== "about:") localStorage.setItem("lific_font_scale", s); }, SCALE);
  const page: Page = await context.newPage();
  const found: string[] = [];
  page.on("response", (r) => { if (r.status() === 429) found.push(`${width}px, ${delay} ms: rate limited, nothing was measured`); });
  page.on("pageerror", (e) => found.push(`${width}px, ${delay} ms: page error ${e.message}`));
  const quiet = async () => {
    await page.waitForLoadState("networkidle");
    await page.waitForTimeout(150 + delay * 2);
  };
  const step = async (label: string, path: string, detail = true, direct = false) => {
    // The identifier or name on screen now, which the next page mustn't show.
    const left = label.endsWith("another") ? await page.locator('nav[aria-label="Breadcrumb"] [aria-current="page"]').first().textContent({ timeout: 500 }).catch(() => null) : null;
    const hash = `#${path}`;
    if (direct) {
      await page.goto("about:blank");
      await page.addInitScript(() => {
        (window as unknown as { __bar: { start(direct: boolean): void } }).__bar.start(true);
      });
      await page.goto(`${f.base}/${hash}`);
      await page.locator("main").waitFor();
    } else {
      await page.evaluate((hash) => {
        (window as unknown as { __bar: { start(direct: boolean): void } }).__bar.start(false);
        location.hash = hash;
      }, hash);
    }
    await quiet();
    const frames = (await page.evaluate(() => (window as unknown as { __bar: { stop(): unknown } }).__bar.stop())) as Frames;
    if (left?.trim() && frames[0]?.trail.includes(left.trim())) found.push(`${width}px, ${delay} ms, ${label}: the new bar still says "${left.trim()}"`);
    if (label.startsWith("missing")) {
      const said = await page.locator("main").innerText();
      if (!said.includes("Couldn't find") || (left?.trim() && said.includes(left.trim()))) found.push(`${width}px, ${delay} ms, ${label}: the page says "${said.slice(0, 80)}"`);
    }
    for (const p of judge(frames, detail)) found.push(`${width}px, ${delay} ms${signedIn ? "" : ", signed out"}, ${label}: ${p}`);
  };
  await page.goto(`${f.base}/#/PAY/issues`);
  await quiet();
  for (const k of kinds) {
    await page.evaluate((path) => { location.hash = path; }, k.list);
    await quiet();
    await step(`${k.name} from its list`, k.first);
    await step(`${k.name} to another`, k.second);
    await step(`missing ${k.name} from another`, k.missing);
    await step(`${k.name} back to the list`, k.list, false);
    if (signedIn) {
      await page.evaluate((path) => { location.hash = path; }, k.list);
      await quiet();
      failing = k.api;
      await step(`failed ${k.name}`, k.first);
      failing = null;
    }
  }
  for (const k of kinds) await step(`${k.name} opened directly`, k.first, true, true);
  await context.close();
  return found;
}

/** The kinds to visit, with a second record of each to go to. */
async function seed(f: Fixture): Promise<Kind[]> {
  const request = async (path: string, body?: unknown) => {
    const res = await fetch(`${f.base}/api${path}`, {
      method: body ? "POST" : "GET",
      headers: { Authorization: `Bearer ${f.token}`, "Content-Type": "application/json" },
      body: body && JSON.stringify(body),
    });
    assert.ok(res.ok, `${path}: ${res.status} ${await res.clone().text()}`);
    return res.json();
  };
  const pay = (await request("/projects")).find((p: { identifier: string }) => p.identifier === "PAY").id;
  const extra = async (kind: string, body: object) => (await request(`/${kind}`, { project_id: pay, ...body }));
  const plan = await extra("plans", { title: "A second plan", steps: [{ title: "Only step" }] });
  const feature = await extra("features", { title: "A second feature" });
  const milestone = await extra("milestones", { title: "A second Milestone" });
  const long = await extra("modules", { name: "Customer notifications and every receipt they read", status: "active" });
  const sheet = await extra("pages", { title: "A second page", content: "## One\\n\\nText.\\n\\n## Two\\n\\nMore." });
  const { issues, plans, modules, pages, features, milestones } = f.ids;
  const wanted = pick("KINDS", ["issue", "plan", "module", "feature", "Milestone", "page"]);
  return [
    { name: "issue", list: "/PAY/issues", first: `/PAY/issues/${issues.retry.identifier}`, second: `/PAY/issues/${issues.pilot.identifier}`, missing: "/PAY/issues/PAY-9999", api: /\/api\/issues\/resolve\// },
    { name: "plan", list: "/PAY/plans", first: `/PAY/plans/${plans.retries}`, second: `/PAY/plans/${plan.id}`, missing: "/PAY/plans/99999", api: /\/api\/plans\/\d+$/ },
    { name: "module", list: "/PAY/modules", first: `/PAY/modules/${modules.Billing}`, second: `/PAY/modules/${long.id}`, missing: "/PAY/modules/99999", api: /\/api\/modules\/\d+$/ },
    { name: "feature", list: "/PAY/features", first: `/PAY/features/${features.refunds}`, second: `/PAY/features/${feature.identifier}`, missing: "/PAY/features/PAY-FEAT-9999", api: /\/api\/features\/resolve\// },
    { name: "Milestone", list: "/PAY/milestones", first: `/PAY/milestones/${milestones.pilot}`, second: `/PAY/milestones/${milestone.identifier}`, missing: "/PAY/milestones/PAY-MS-9999", api: /\/api\/milestones\/resolve\// },
    { name: "page", list: "/PAY/pages", first: `/PAY/pages/${pages.runbook}`, second: `/PAY/pages/${sheet.id}`, missing: "/PAY/pages/99999", api: /\/api\/pages\/\d+$/ },
  ].filter((k) => wanted.includes(k.name));
}

const scratch = mkdtempSync(join(tmpdir(), "lific-bar-"));
const deadline = setTimeout(() => { console.error("detail-bar deadline exceeded"); process.exit(1); }, 540_000);
let failed = false;
try {
  const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  try {
    const problems: string[] = [];
    for (const width of WIDTHS) {
      // A server each: signed-out readers at one address share a request budget.
      const runs = DELAYS.flatMap((delay) => [true, false].map(async (signedIn) => {
        const f = await startFixture(BIN, mkdtempSync(join(scratch, "s-")));
        try {
          return await run(browser, f, width, delay, signedIn, await seed(f));
        } finally {
          await f.stop();
        }
      }));
      const found = (await Promise.all(runs)).flat();
      problems.push(...found);
      console.log(`${found.length ? "FAIL" : "ok  "} ${width}px: bar and content hold still at ${DELAYS.join(", ")} ms, signed in and out`);
    }
    failed = problems.length > 0;
    if (failed) console.error(problems.join("\n"));
    else console.log("detail-bar: all checks passed");
  } finally {
    await browser.close();
  }
} finally {
  clearTimeout(deadline);
  rmSync(scratch, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
