#!/usr/bin/env bun
// Home and Assigned to me, on a disposable server: urgent work survives both
// cuts, every wait shows at 320, 390 and 1440 px, a phone has one search, and
// recent activity reads as words.
// Run with `bun home-assigned.ts` after building web/dist and the server.
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Locator, type Page } from "playwright";
import { EMPTY, POPULATED, startFixture, type Fixture } from "./dock-fixture";

const bin = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const SHOTS = process.env.LIFIC_SHOTS;
const scratch = mkdtempSync(join(tmpdir(), "lific-home-"));
let fixture: Fixture | undefined;
let browser: Browser | undefined;

const day = (offset: number) => new Date(Date.now() + offset * 86_400_000).toISOString().slice(0, 10);

/** The row shows one chip with this text, whole, inside the row and clear of
 *  the title. */
async function expectChip(row: Locator, want: RegExp, what: string) {
  await row.scrollIntoViewIfNeeded();
  const chip = row.locator(".wait-chip:visible");
  assert.equal(await chip.count(), 1, `${what}: one wait chip`);
  assert.match((await chip.innerText()).replace(/\s+/g, " ").trim(), want, what);
  const problem = await chip.evaluate((el) => {
    const row = el.closest("[data-identifier]")!;
    const c = el.getBoundingClientRect();
    const r = row.getBoundingClientRect();
    if (c.left < r.left || c.right > r.right || c.top < r.top || c.bottom > r.bottom) return "chip leaves its row";
    const label = el.querySelector(".truncate")!;
    if (label.scrollWidth > label.clientWidth) return `label is cut: ${label.textContent}`;
    const walker = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      if (el.contains(n) || !n.textContent!.trim() || !n.parentElement!.checkVisibility()) continue;
      if (n.parentElement!.closest(".sr-only")) continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      // A truncated line's text runs on under its clip; its box is what shows.
      const box = n.parentElement!.getBoundingClientRect();
      for (const t of range.getClientRects()) {
        const right = Math.min(t.right, box.right);
        if (t.left < c.right - 1 && right > c.left + 1 && t.top < c.bottom - 1 && Math.min(t.bottom, box.bottom) > c.top + 1) {
          return `chip covers "${n.textContent!.trim()}"`;
        }
      }
    }
    return null;
  });
  assert.equal(problem, null, what);
}

const ids = (scope: Locator | Page) =>
  scope.locator("[data-identifier]").evaluateAll((els) => els.map((el) => el.getAttribute("data-identifier")!));

try {
  fixture = await startFixture(bin, scratch);
  const { base, token } = fixture;
  const api = async (method: string, path: string, body?: unknown) => {
    const res = await fetch(`${base}/api${path}`, {
      method,
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const text = await res.text();
    assert.ok(res.ok, `${method} ${path}: ${res.status} ${text}`);
    return text ? JSON.parse(text) : null;
  };
  const projects: { id: number; identifier: string }[] = await api("GET", "/projects");
  const pid = (identifier: string) => projects.find((p) => p.identifier === identifier)!.id;
  const create = (project: string, title: string, fields: Record<string, unknown>) =>
    api("POST", "/issues", { project_id: pid(project), title, status: "todo", assignees: ["ada"], ...fields });

  // The fixture gives ada an urgent issue (no wait) and a high one waiting on
  // max. Add the other kinds of wait, all with titles long enough to wrap.
  const both = await create(POPULATED, "Agree the refund limits with the ten pilot stores before launch", { priority: "urgent" });
  await api("POST", `/issues/${both.id}/waits`, { user: "max", note: "Which limits?" });
  await api("POST", `/issues/${both.id}/waits`, { from: day(20), until: day(21) });
  const dated = await create(POPULATED, "Check the provider's answer about duplicate refund requests", { priority: "high" });
  await api("POST", `/issues/${dated.id}/waits`, { from: day(20), until: day(20) });
  const late = await create(POPULATED, "Chase the signed agreement with the payment provider", { priority: "urgent" });
  // Keep the year visible year-round, including during the first days of January.
  const previousYear = new Date().getFullYear() - 1;
  await api("POST", `/issues/${late.id}/waits`, { from: `${previousYear}-12-20`, until: `${previousYear}-12-21` });
  await api("POST", `/issues/${late.id}/waits`, { user: "max" });
  // Waits on ada and on max: under "Waiting on you" only max is news.
  const asked = await create(POPULATED, "Choose the date the pilot opens to every store", { priority: "low", assignees: [] });
  await api("POST", `/issues/${asked.id}/waits`, { user: "ada", note: "Which week?" });
  await api("POST", `/issues/${asked.id}/waits`, { user: "max" });
  // Newer, less urgent work that used to push the urgent issues out.
  for (let n = 0; n < 5; n++) await create(POPULATED, `Tidy the receipt footer ${n}`, { priority: "low" });
  // A page edit is stored as a content diff.
  const page0 = await api("POST", "/pages", { project_id: pid(POPULATED), title: "Pilot notes", content: "First draft." });
  await api("PUT", `/pages/${page0.id}`, { content: "Second draft, with the store list." });

  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  const errors: string[] = [];
  const open = async (width: number, scale = "md") => {
    const context = await browser!.newContext({
      viewport: { width, height: 844 },
      reducedMotion: "reduce",
      ...(width < 768 ? { hasTouch: true, isMobile: true } : {}),
    });
    await context.addInitScript((s) => localStorage.setItem("lific_font_scale", s), scale);
    await context.addCookies([{ name: "lific_token", value: token, url: base, httpOnly: true }]);
    await context.route("https://fonts.googleapis.com/**", (route) => route.fulfill({ contentType: "text/css", body: "" }));
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    page.on("pageerror", (e) => errors.push(e.message));
    return page;
  };
  const noSideways = async (page: Page, what: string) => {
    const over = await page.evaluate(() =>
      [document.documentElement, ...document.querySelectorAll("main, main .home")].some((el) => el.scrollWidth > el.clientWidth),
    );
    assert.equal(over, false, `${what}: no sideways scroll`);
  };

  const month = "[A-Z][a-z]{2} \\d{1,2}(, \\d{4})?";
  const waits: [string, RegExp][] = [
    [both.identifier, /^@max \+1$/],
    [late.identifier, new RegExp(`^overdue Dec 22, ${previousYear} \\+1$`)],
    [fixture.ids.issues.pilot.identifier, /^@max$/],
    [dated.identifier, new RegExp(`^until ${month}$`)],
  ];
  const retry = fixture.ids.issues.retry.identifier;

  for (const [width, scale] of [[320, "lg"], [320, "md"], [390, "md"], [820, "md"], [1024, "md"], [1440, "md"]] as const) {
    const at = `${width}px ${scale}`;
    const page = await open(width, scale);
    await page.goto(`${base}/`);
    const assigned = page.locator('[data-attention-group="assigned"]');
    await assigned.waitFor();
    const top = await ids(assigned);
    assert.deepEqual(top.slice(0, 4).sort(), [retry, both.identifier, late.identifier, dated.identifier].sort(), `${at}: the four most urgent show first`);
    await assigned.getByRole("button", { name: /^Show all/ }).click();
    for (const [id, want] of waits) await expectChip(assigned.locator(`[data-identifier="${id}"]`), want, `Home ${at}: ${id}`);
    assert.equal(await assigned.locator(`[data-identifier="${retry}"] .wait-chip`).count(), 0, `Home ${at}: no wait, no chip`);
    await expectChip(page.locator(`[data-attention-group="waiting"] [data-identifier="${asked.identifier}"]`), /^@max$/, `Home ${at}: the other wait`);
    await noSideways(page, `Home ${at}`);

    // Exactly one New issue; below md, one search and no second bar.
    assert.equal(await page.locator('button[title^="New issue in"]:visible').count(), 1, `${at}: one New issue`);
    const jump = await page.getByRole("button", { name: "Jump to", exact: true }).count();
    if (width < 768) {
      assert.equal(await page.locator("[data-mobile-header]").getByRole("button", { name: "Search", exact: true }).count(), 1, `${at}: header search`);
      assert.equal(jump, 0, `${at}: no second search`);
      const gap = await page.evaluate(() => document.querySelector("main")!.getBoundingClientRect().top - document.querySelector("[data-mobile-header]")!.getBoundingClientRect().bottom);
      assert.ok(gap <= 1, `${at}: the page starts under the header, not ${gap}px below`);
      const add = (await page.locator('button[title^="New issue in"]:visible').boundingBox())!;
      assert.ok(add.height >= 44 && add.width >= 44, `${at}: New issue is a thumb target`);
    } else {
      assert.equal(jump, 1, `${at}: Jump to stays in the bar`);
    }
    const feed = await page.locator("section", { has: page.getByRole("heading", { name: "Recent activity" }) }).locator("ol").innerText();
    assert.doesNotMatch(feed, /_/, `${at}: no raw names in recent activity`);
    assert.match(feed, /(edited|updated)\s+PAY-DOC-\d+/, `${at}: the page edit reads as words`);
    if (SHOTS) {
      await page.locator(".home").evaluate((el) => (el.scrollTop = 0));
      await page.screenshot({ path: join(SHOTS, `home-waits-${width}-${scale}.png`) });
    }

    await page.goto(`${base}/assigned`);
    await page.getByTestId("assigned-total").waitFor();
    for (const [id, want] of waits) await expectChip(page.locator(`main [data-identifier="${id}"]`), want, `Assigned ${at}: ${id}`);
    assert.equal(await page.locator(`main [data-identifier="${retry}"] .wait-chip`).count(), 0, `Assigned ${at}: no wait, no chip`);
    await noSideways(page, `Assigned ${at}`);
    if (SHOTS) await page.screenshot({ path: join(SHOTS, `assigned-waits-${width}-${scale}.png`) });
    await page.context().close();
  }
  console.log("ok   urgent issues lead Needs you, and waits read whole at every width");

  // One backlog request returns at most 500 rows. The urgent issue is the
  // oldest of 501, so loading by last update would drop it.
  const urgent = await create(EMPTY, "Rotate the leaked provider key", { priority: "urgent", status: "backlog" });
  await Bun.sleep(1100);
  for (let n = 0; n < 500; n += 25) {
    await Promise.all(Array.from({ length: 25 }, (_, i) => create(EMPTY, `Filler ${n + i}`, { priority: "low", status: "backlog" })));
  }
  const page = await open(1440);
  await page.goto(`${base}/assigned`);
  const backlog = page.locator('[data-group="backlog"]');
  await backlog.getByText("Showing the 500 highest priority.").waitFor();
  assert.equal((await ids(backlog))[0], urgent.identifier, "the old urgent issue is loaded and first");
  console.log("ok   Assigned keeps an old urgent issue past the row limit");
  assert.deepEqual(errors, []);
} finally {
  await browser?.close();
  await fixture?.stop();
  rmSync(scratch, { recursive: true, force: true });
}
