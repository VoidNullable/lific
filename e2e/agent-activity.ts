#!/usr/bin/env bun
/**
 * Agent activity layout (LIF-633). The activity response is mocked in the
 * browser, so names, statuses and counts are exact:
 *
 *   roster     at container widths from 260 to 1200 px and two text sizes, no
 *              two text boxes in a row intersect, the sparkline touches no
 *              text, nothing leaves the row and names are never cut off
 *   counts     two by two without dividers when narrow, one line otherwise
 *   order      phones: agents, recent, chart. Wider: chart, agents, recent
 *   switching  changing the window moves neither its buttons nor the roster
 *
 * Run: cd e2e && LIFIC_BIN=../target/release/lific bun agent-activity.ts
 * Env: LIFIC_BIN, AGENT_ACTIVITY_OUT (folder for screenshots, off by default)
 */
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Page } from "playwright";
import { startFixture } from "./dock-fixture";

const bin = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const out = process.env.AGENT_ACTIVITY_OUT;
if (out) mkdirSync(out, { recursive: true });

type Window = "1h" | "24h" | "7d";
type Counts = [read: number, edit: number, create: number, close: number];
const counts = ([read, edit, create, close]: Counts) => ({ read, edit, create, close });
const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

const LONG = "Overnight release verification and changelog agent";
const UNBROKEN = "continuous_integration_regression_triage_agent_01";
const OWNER = "Wilhelmina Featherstonehaugh-Cholmondeley";
type Row = [name: string, owner: string | null, status: string, seen: number | null, counts: Counts];
const EIGHT: Row[] = [
  ["OpenCode", "ada", "active", 1, [1234, 5678, 9012, 3456]],
  [LONG, OWNER, "active", 2, [0, 1, 0, 0]],
  [UNBROKEN, OWNER, "idle", 38, [9999, 9999, 9999, 9999]],
  ["Claude Code", "Blake", "idle", 59, [12, 3, 1, 1]],
  [LONG, null, "inactive", 60 * 30, [0, 0, 0, 0]],
  ["Cursor", OWNER, "inactive", 60 * 24 * 5, [0, 0, 0, 0]],
  ["Codex", "James", "inactive", null, [0, 0, 0, 0]],
  ["Zed", "max", "inactive", 60 * 24 * 40, [0, 0, 0, 0]],
];
const ONE: Row[] = [["OpenCode", "ada", "active", 1, [0, 1, 0, 0]]];

function response(window: Window, rows: Row[]) {
  const n = { "1h": 12, "24h": 24, "7d": 7 }[window];
  const seconds = { "1h": 300, "24h": 3600, "7d": 86_400 }[window];
  // Only the wider windows are busy, so each switch changes every length.
  const agents = rows.map(([name, owner, status, seen, c], i) => {
    const used: Counts = window === "1h" && rows.length > 1 ? [0, 0, 0, 0] : c;
    return {
      user_id: i + 10, username: `agent-${i}`, display_name: name, tool_id: i ? null : "opencode",
      owner: owner && { user_id: 1, username: "owner", display_name: owner },
      status, last_seen: seen === null ? null : ago(seen), counts: counts(used),
      series: Array.from({ length: n }, (_, k) => (k % 3 ? 0 : used[0] + used[1])),
    };
  });
  const sum = (k: "read" | "edit" | "create" | "close") => agents.reduce((t, a) => t + a.counts[k], 0);
  const totals = { read: sum("read"), edit: sum("edit"), create: sum("create"), close: sum("close") };
  return {
    window, now: ago(0), bucket_seconds: seconds, totals, agents,
    buckets: Array.from({ length: n }, (_, k) => ({
      start: ago(((n - k) * seconds) / 60), ...(k === n - 1 ? totals : counts([0, 0, 0, 0])),
    })),
    active_count: rows.filter((r) => r[2] === "active").length,
    recent: (["read", "edit", "create", "close"] as const).map((kind, i) => ({
      at: ago(i), kind, agent: { user_id: 10, display_name: rows[0][0], owner_username: "ada" }, entity_type: "issue",
      identifier: `PAY-${i + 1}`, title: "Verify provider webhook signatures", detail: null, route: `/PAY/issues/PAY-${i + 1}`, tool: null,
    })),
  };
}

/** Every layout defect in the roster, as readable sentences. */
function rosterDefects(page: Page) {
  return page.getByTestId("agent-list").evaluate((section) => {
    const found: string[] = [];
    const hits = (a: DOMRect, b: DOMRect) =>
      a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
    for (const row of section.querySelectorAll<HTMLElement>("li")) {
      const edge = row.getBoundingClientRect();
      const boxes: { text: string; rect: DOMRect }[] = [];
      const walk = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
      for (let node = walk.nextNode(); node; node = walk.nextNode()) {
        if (!node.textContent!.trim()) continue;
        const range = document.createRange();
        range.selectNodeContents(node);
        // One box per text run, so a wrapped name must clear its neighbours too.
        boxes.push({ text: node.textContent!.trim(), rect: range.getBoundingClientRect() });
        for (let el = node.parentElement!; el !== row; el = el.parentElement!)
          if (getComputedStyle(el).overflowX !== "visible" && el.scrollWidth > el.clientWidth) found.push(`"${boxes.at(-1)!.text}" is cut off`);
      }
      const spark = row.querySelector(".spark svg")!.getBoundingClientRect();
      const icon = row.querySelector("li > span")!.getBoundingClientRect();
      if (spark.width) boxes.push({ text: "<sparkline>", rect: spark });
      boxes.push({ text: "<icon>", rect: icon });
      boxes.forEach((a, i) => {
        if (a.rect.left < edge.left - 0.5 || a.rect.right > edge.right + 0.5) found.push(`"${a.text}" leaves the row`);
        for (const b of boxes.slice(i + 1)) if (hits(a.rect, b.rect)) found.push(`"${a.text}" overlaps "${b.text}"`);
      });
      const cells = [...row.querySelectorAll<HTMLElement>("dl > div")];
      const tops = new Set(cells.map((c) => Math.round(c.getBoundingClientRect().top))).size;
      const dividers = cells.filter((c) => parseFloat(getComputedStyle(c).borderLeftWidth) > 0).length;
      if (!(tops === 1 && dividers === 3) && !(tops === 2 && dividers === 0)) found.push(`counts on ${tops} lines with ${dividers} dividers`);
      // A divider must not run through the count or label before it.
      cells.slice(1).forEach((cell, i) => {
        const x = cell.getBoundingClientRect().left;
        if (tops === 1 && [...cells[i].children].some((part) => {
          const text = document.createRange();
          text.selectNodeContents(part);
          return text.getBoundingClientRect().right > x;
        })) found.push(`divider ${i + 1} crosses a count`);
      });
    }
    return found;
  });
}

const scratch = mkdtempSync(join(tmpdir(), "agents-"));
const fixture = await startFixture(bin, scratch);
const browser = await chromium.launch();
try {
  const open = async (width: number, rows: Row[], scale = "md", window: Window = "24h") => {
    const phone = width < 768;
    const context = await browser.newContext({
      viewport: { width, height: 844 }, isMobile: phone, hasTouch: phone, reducedMotion: "reduce", serviceWorkers: "block",
    });
    await context.addInitScript(([size, win]) => {
      localStorage.setItem("lific_font_scale", size);
      localStorage.setItem("lific:agent-activity-window", win);
    }, [scale, window]);
    await context.addCookies([{ name: "lific_token", value: fixture.token, url: fixture.base, httpOnly: true, sameSite: "Lax" }]);
    await context.route("https://fonts.googleapis.com/**", (route) => route.fulfill({ contentType: "text/css", body: "" }));
    await context.route("**/api/agents/activity?*", (route) =>
      route.fulfill({ json: response(new URL(route.request().url()).searchParams.get("window") as Window, rows) }));
    const page = await context.newPage();
    await page.goto(`${fixture.base}/#/agents`);
    await page.getByTestId("agent-list").locator("li").nth(rows.length - 1).waitFor();
    return page;
  };

  const failures: string[] = [];
  for (const scale of ["md", "lg"]) {
    for (const [label, rows] of [["one", ONE], ["eight", EIGHT]] as const) {
      const page = await open(1440, rows, scale);
      for (let width = 260; width <= 1200; width += 20) {
        await page.getByTestId("agent-list").locator("ul").evaluate((ul, w) => {
          ul.style.width = `${w}px`;
          return new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
        }, width);
        for (const defect of new Set(await rosterDefects(page))) failures.push(`${label} agents, ${scale} text, ${width} px: ${defect}`);
        if (out && scale === "md" && label === "eight" && [260, 340, 480, 660, 700, 1000].includes(width))
          await page.getByTestId("agent-list").locator("ul").screenshot({ path: join(out, `roster-${width}.png`) });
      }
      await page.context().close();
    }
  }
  assert.equal(failures.length, 0, `${failures.length} roster defects, starting with:\n  ${failures.slice(0, 20).join("\n  ")}`);
  console.log("ok   roster rows keep every part apart from 260 to 1200 px");

  for (const width of [320, 390, 767, 768, 1440]) {
    const page = await open(width, EIGHT);
    const order = await page.locator('[data-testid="agent-list"], [data-testid="agent-recent"], [data-testid="agent-chart"]')
      .evaluateAll((els) => els.map((el) => ({ id: el.getAttribute("data-testid"), top: el.getBoundingClientRect().top })));
    const want = width < 768 ? ["agent-list", "agent-recent", "agent-chart"] : ["agent-chart", "agent-list", "agent-recent"];
    assert.deepEqual(order.map((o) => o.id), want, `section order at ${width} px`);
    assert.ok(order.every((o, i) => !i || o.top >= order[i - 1].top), `reading order matches the screen at ${width} px`);
    await page.context().close();
  }
  console.log("ok   phones list agents and recent work before the chart");

  for (const [width, scale] of [[320, "md"], [320, "lg"], [390, "md"], [430, "lg"], [768, "lg"], [820, "md"], [1440, "md"]] as const) {
    const page = await open(width, EIGHT, scale, "1h");
    const group = page.getByRole("group", { name: "Time window" });
    const place = () => page.evaluate(() =>
      ['[aria-label="Time window"]', '[data-testid="agent-list"]', '[data-testid="agent-list"] li:last-child'].map((s) => {
        const r = document.querySelector(s)!.getBoundingClientRect();
        return [r.left, r.top, r.width, r.height].map(Math.round);
      }));
    const start = await place();
    for (const window of ["24h", "7d", "1h"] as const) {
      await group.getByRole("button", { name: window, exact: true }).click();
      await page.locator('[aria-busy="false"]').getByTestId("agent-list").waitFor();
      await page.getByTestId("agent-summary").filter({ hasText: window === "1h" ? "No actions" : "actions by 4 agents" }).waitFor();
      assert.deepEqual(await place(), start, `${window} moved the page at ${width} px, ${scale} text`);
    }
    if (width < 768) for (const button of await group.getByRole("button").all()) assert.ok(Math.round((await button.boundingBox())!.height) >= 44, "window buttons are 44 px tall on touch");
    if (out) await page.screenshot({ path: join(out, `page-${width}-${scale}.png`) });
    await page.context().close();
  }
  console.log("ok   switching the window moves nothing");
} finally {
  await browser.close();
  await fixture.stop();
  rmSync(scratch, { recursive: true, force: true });
}
