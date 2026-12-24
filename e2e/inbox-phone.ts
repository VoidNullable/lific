#!/usr/bin/env bun
// The Inbox on phones and other narrow panes, on a disposable server: the
// first issue starts in the top half of the screen, project, sort and group
// sit behind one Filter control that shows and clears what is set, and
// nothing below the controls moves when the answer or a new count arrives.
// Run with `bun run inbox-phone` after building web/dist and the server.
// INBOX_PHONE_SHOTS=<folder> also saves a screenshot of each state.
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Locator, type Page } from "playwright";
import { EMPTY, POPULATED, startFixture, type Fixture } from "./dock-fixture";

const bin = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const shots = process.env.INBOX_PHONE_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const scratch = mkdtempSync(join(tmpdir(), "lific-inbox-phone-"));
let fixture: Fixture | undefined;
let browser: Browser | undefined;

const SMALL = { name: "small", width: 320, height: 640, scale: "lg", theme: "light" };
const PHONE = { name: "phone", width: 390, height: 844, scale: "md", theme: "dark" };
const attention = (url: URL) => url.pathname === "/api/issues/attention";
const NOTHING = { assigned: [], human: [], waiting: [], hidden: { assigned: [], human: [] } };

const rowTop = (page: Page) =>
  page.getByTestId("inbox-scroller").locator("[data-identifier]").first().evaluate((el) => el.getBoundingClientRect().top);
const filter = (page: Page) => page.getByTestId("inbox-bar").getByRole("button", { name: /^Filter/ });
const sheet = (page: Page) => page.getByRole("dialog", { name: "Inbox filters" });
const active = (page: Page) => page.getByTestId("inbox-active-filters");

async function eventually(what: string, check: () => Promise<boolean>) {
  const deadline = Date.now() + 10_000;
  while (!(await check())) {
    if (Date.now() > deadline) assert.fail(what);
    await Bun.sleep(50);
  }
}

/** The bar's controls are whole, apart from each other and 44px to a thumb. */
async function checkBar(page: Page, what: string) {
  const problems = await page.getByTestId("inbox-bar").evaluate((bar) => {
    const out: string[] = [];
    const row = bar.firstElementChild!;
    const boxes = [...row.querySelectorAll("button, input")].map((el) => ({ el, r: el.getBoundingClientRect() }));
    for (const { el, r } of boxes) {
      const name = el.getAttribute("aria-label") ?? el.textContent!.trim();
      if (r.left < 0 || r.right > innerWidth) out.push(`${name} leaves the screen`);
      if (el instanceof HTMLButtonElement) {
        const text = document.createRange();
        text.selectNodeContents(el);
        const t = text.getBoundingClientRect();
        if (t.left < r.left || t.right > r.right || t.height > r.height) out.push(`${name} does not fit its button`);
        const x = r.left + r.width / 2, y = r.top + r.height / 2;
        if (matchMedia("(pointer: coarse)").matches) for (const dy of [-21, 21]) if (!el.contains(document.elementFromPoint(x, y + dy))) out.push(`${name} misses a tap ${dy}px away`);
      }
    }
    for (let i = 1; i < boxes.length; i++) {
      const a = boxes[i - 1].r, b = boxes[i].r;
      const inside = b.left >= a.left && b.right <= a.right;
      if (!inside && b.left < a.right - 0.5) out.push("two controls overlap");
    }
    if (document.documentElement.scrollWidth > document.documentElement.clientWidth) out.push("the page scrolls sideways");
    return out;
  });
  assert.deepEqual(problems, [], what);
}

/** A sheet's handle follows the finger, springs back from a short pull,
 *  closes past the threshold, and leaves the sheet's own scrolling alone. */
async function checkDrag(page: Page, dialog: Locator, open: () => Promise<void>, what: string) {
  const cdp = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", x = 0, y = 0) =>
    cdp.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y }] });
  const top = () => dialog.evaluate((el) => el.getBoundingClientRect().top);
  const pull = async (x: number, y: number, by: number) => {
    await touch("touchStart", x, y);
    for (let i = 1; i <= 10; i++) { await touch("touchMove", x, y + (by * i) / 10); await Bun.sleep(30); }
    await Bun.sleep(200);
  };
  await open();
  const box = (await dialog.boundingBox())!;
  const x = box.x + box.width / 2, handle = box.y + 10;
  await pull(x, handle, 60);
  assert.ok(Math.abs((await top()) - box.y - 60) <= 1, `${what}: the sheet follows the finger`);
  await touch("touchEnd");
  await eventually(`${what}: a short pull springs back`, async () => (await top()) === box.y);
  await pull(x, handle, -60);
  assert.equal(await top(), box.y, `${what}: the sheet does not rise`);
  await touch("touchEnd");
  // A swipe on the content scrolls the content and leaves the sheet.
  const y = box.y + box.height - 40;
  await pull(x, y, -120);
  await touch("touchEnd");
  assert.equal(await top(), box.y, `${what}: scrolling moved the sheet`);
  await pull(x, handle, Math.round(box.height * 0.28) + 20);
  assert.equal(await dialog.count(), 1, `${what}: the sheet waits for release`);
  await touch("touchEnd");
  await dialog.waitFor({ state: "detached" });
  await cdp.detach();
}

/** The chosen tab is whole, clear of the faded edges, which show only where
 *  there are more tabs. */
async function checkTabs(page: Page, what: string) {
  await eventually(`${what}: the chosen tab is in view`, () => page.locator('[role="tablist"]').evaluate((list) => {
    const strip = list.parentElement!;
    const s = strip.getBoundingClientRect();
    const t = list.querySelector('[aria-selected="true"]')!.getBoundingClientRect();
    const more = { start: strip.scrollLeft > 1, end: strip.scrollLeft + strip.clientWidth < strip.scrollWidth - 1 };
    return strip.hasAttribute("data-fade-start") === more.start && strip.hasAttribute("data-fade-end") === more.end
      && (getComputedStyle(strip).maskImage !== "none") === (more.start || more.end)
      && t.left >= s.left + (more.start ? 32 : 0) && t.right <= s.right - (more.end ? 32 : 0);
  }));
}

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
  const projects: { id: number; identifier: string; name: string }[] = await api("GET", "/projects");
  const long = projects.find((p) => p.identifier === EMPTY)!;
  const { retry, pilot } = fixture.ids.issues;

  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  const errors: string[] = [];
  const open = async (p: typeof SMALL, touch = true) => {
    const context = await browser!.newContext({
      viewport: { width: p.width, height: p.height }, isMobile: touch, hasTouch: touch,
      colorScheme: p.theme as "light", reducedMotion: "reduce", serviceWorkers: "block",
    });
    await context.addInitScript(({ theme, scale }) => {
      localStorage.setItem("lific_theme", theme);
      localStorage.setItem("lific_font_scale", scale);
    }, p);
    await context.addCookies([{ name: "lific_token", value: token, url: base, httpOnly: true }]);
    await context.route("https://fonts.googleapis.com/**", (route) => route.fulfill({ contentType: "text/css", body: "" }));
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    page.on("pageerror", (e) => errors.push(e.message));
    return page;
  };
  const shot = async (page: Page, p: { name: string }, state: string) => {
    if (shots) await page.screenshot({ path: join(shots, `${p.name}-${state}.png`) });
  };

  // ── Two issues ──
  for (const p of [SMALL, PHONE]) {
    const page = await open(p);
    // Hold the first answer: the controls are already there and the rows
    // land where the placeholders were.
    let release = () => {};
    const held = new Promise<void>((r) => (release = r));
    await page.route(attention, async (route) => { await held; await route.continue().catch(() => {}); });
    await page.goto(`${base}/#/inbox`);
    await filter(page).waitFor();
    const before = await page.getByTestId("inbox-bar").boundingBox();
    const placeholder = await page.getByTestId("inbox-scroller").locator(".rounded-lg").first().boundingBox();
    await shot(page, p, "loading");
    release();
    await page.locator(`[data-identifier="${retry.identifier}"]`).waitFor();
    await page.unroute(attention);
    assert.deepEqual(await page.getByTestId("inbox-bar").boundingBox(), before, `${p.name}: the bar moved when the counts arrived`);
    const top = await rowTop(page);
    assert.ok(Math.abs(top - placeholder!.y) <= 2, `${p.name}: the first row landed ${top - placeholder!.y}px from its placeholder`);
    assert.ok(top < p.height / 2, `${p.name}: the first row starts at ${top}px of ${p.height}`);
    if (p === PHONE) assert.ok(top < 240, `the first row starts at ${top}px on a 390px phone`);
    await checkBar(page, `${p.name}, read`);
    await checkTabs(page, p.name);
    assert.equal(await page.getByTestId("inbox-stats").count(), 0, "no stat chips on a phone");
    await shot(page, p, "two");

    // An unread issue adds its count and Mark all read, and moves nothing.
    // Change times are whole seconds, and the issue's last change may be in this one.
    await Bun.sleep(1_020 - (Date.now() % 1_000));
    await api("PUT", `/issues/${pilot.id}`, { description: `Changed for ${p.name}` });
    const markAll = page.getByRole("button", { name: "Mark all read", exact: true });
    await markAll.waitFor();
    assert.equal(await markAll.innerText(), "Mark all read");
    assert.equal(await rowTop(page), top, `${p.name}: an unread count moved the rows`);
    await checkBar(page, `${p.name}, unread`);
    await shot(page, p, "unread");
    await markAll.tap();
    await markAll.waitFor({ state: "detached" });
    assert.equal(await rowTop(page), top, `${p.name}: marking read moved the rows`);

    // Search is one tap away, takes the keyboard and leaves the rows alone.
    await page.getByRole("button", { name: "Search the inbox" }).tap();
    const field = page.getByRole("textbox", { name: "Search the inbox" });
    await eventually("search takes focus", () => field.evaluate((el) => el === document.activeElement));
    await checkBar(page, `${p.name}, searching`);
    await field.fill("pilot stores");
    await eventually("search narrows the list", async () => (await page.locator("[data-identifier]").count()) === 1);
    assert.equal(await rowTop(page), top, `${p.name}: searching moved the rows`);
    await shot(page, p, "search");
    await field.press("Enter");
    assert.ok(await field.isVisible(), "a search in use stays visible");
    await page.getByRole("button", { name: "Clear search" }).tap();
    await field.waitFor({ state: "detached" });

    // Every tab, empty or not, is brought into view and says what it is.
    for (const [tab, text] of [["Unread", "All caught up"], ["For anyone", "Nothing for anyone"], ["Waiting", "No one is waiting on you"], ["Later", "Nothing put off"]]) {
      await page.getByRole("tab", { name: new RegExp(`^${tab}`) }).tap();
      await page.getByTestId("inbox-empty").getByText(text, { exact: true }).waitFor();
      await checkTabs(page, `${p.name}, ${tab}`);
      await shot(page, p, `empty-${tab.replace(" ", "-").toLowerCase()}`);
    }
    await page.reload();
    await page.getByTestId("inbox-empty").waitFor();
    await checkTabs(page, `${p.name}, Later after a reload`);
    await page.getByRole("tab", { name: /^All/ }).tap();

    // Nothing at all.
    await page.route(attention, (route) => route.fulfill({ json: NOTHING }));
    await page.reload();
    await page.getByTestId("inbox-empty").getByText("Inbox zero", { exact: true }).waitFor();
    await checkBar(page, `${p.name}, zero`);
    await shot(page, p, "zero");
    await page.context().close();
  }

  // ── 60 issues, a long project name and blocked work ──
  // Four are blocked: three here and the pilot issue from the fixture.
  const blocker = await api("POST", "/issues", { project_id: long.id, title: "Sign the provider contract", status: "todo" });
  const PRIORITIES = ["low", "none", "high", "medium", "urgent"];
  for (let i = 0; i < 58; i++) {
    const issue = await api("POST", "/issues", {
      project_id: long.id, title: `Move store ${i + 1} to the new provider`, status: "todo",
      priority: PRIORITIES[i % 5], assignees: [i % 2 ? "ada" : "human"],
    });
    if (i < 3) await api("POST", "/issues/link", { source: blocker.identifier, target: issue.identifier, relation_type: "blocks" });
  }
  for (const p of [SMALL, PHONE]) {
    const page = await open(p);
    await page.goto(`${base}/#/inbox`);
    await eventually("60 rows", async () => (await page.locator("[data-identifier]").count()) === 60);
    const top = await rowTop(page);
    assert.ok(top < p.height / 2, `${p.name}: with 60 issues the first row starts at ${top}px`);
    await checkBar(page, `${p.name}, 60`);
    await shot(page, p, "sixty");

    // The sheet: every control in view of a scroll, 44px tall, focus kept in
    // and given back, and list keys off while it is open.
    await filter(page).tap();
    await sheet(page).waitFor();
    await shot(page, p, "sheet");
    const small = await sheet(page).locator("button").evaluateAll((els) =>
      els.filter((el) => el.getBoundingClientRect().height < 43.9 || el.scrollWidth > el.clientWidth + 1).map((el) => el.textContent!.trim()));
    assert.deepEqual(small, [], "sheet controls that are short or clipped");
    assert.equal(await sheet(page).evaluate((el) => el.scrollWidth - el.clientWidth), 0, "the sheet does not scroll sideways");
    await page.keyboard.press("6");
    assert.equal(await page.locator('[data-tab="all"]').getAttribute("aria-selected"), "true", "list keys are off under the sheet");
    await page.keyboard.press("Shift+Tab");
    assert.ok(await sheet(page).evaluate((el) => el.contains(document.activeElement)), "focus stays in the sheet");
    await page.keyboard.press("Escape");
    await sheet(page).waitFor({ state: "detached" });
    assert.ok(await filter(page).evaluate((el) => el === document.activeElement), "focus returns to Filter");

    await checkDrag(page, sheet(page), async () => { await filter(page).tap(); await sheet(page).waitFor(); }, `${p.name}, Inbox filters`);
    assert.ok(await filter(page).evaluate((el) => el === document.activeElement), "focus returns to Filter after a drag");

    // Set everything. The control counts it, one line names it, and the
    // first issue still starts in the top half.
    await filter(page).tap();
    // No switch moves anything in the sheet, on or off.
    const places = () => sheet(page).evaluate((el) =>
      [el, ...el.querySelectorAll("h2, h3, [role=switch], [role=switch] > *, [role=group] button")].map((c) => {
        const r = c.getBoundingClientRect();
        return [r.x, r.y, r.width, r.height].map((n) => Math.round(n * 10) / 10).join(" ");
      }).join("\n"));
    const still = await places();
    for (const name of [/^Hide blocked/, /^Only urgent/, /^Only overdue/]) {
      const control = sheet(page).getByRole("switch", { name });
      for (const on of ["true", "false"]) {
        await control.tap();
        await eventually(`${name} is ${on}`, async () => (await control.getAttribute("aria-checked")) === on);
        await Bun.sleep(100);
        assert.equal(await places(), still, `${p.name}: ${name} turned ${on} moved the sheet`);
      }
    }
    await sheet(page).getByRole("switch", { name: /^Hide blocked/ }).tap();
    await sheet(page).getByText("4 hidden").waitFor();
    await sheet(page).getByRole("group", { name: "Sort by" }).getByRole("button", { name: "Oldest" }).tap();
    await sheet(page).getByRole("group", { name: "Group by" }).getByRole("button", { name: "Priority" }).tap();
    await sheet(page).getByRole("group", { name: "Project" }).getByRole("button", { name: long.name }).tap();
    await shot(page, p, "sheet-set");
    await sheet(page).getByRole("button", { name: "Close filters" }).tap();
    assert.equal(await filter(page).getAttribute("aria-label"), "Filter, 4 active");
    const line = await active(page).innerText();
    for (const part of ["Hide blocked", "4 hidden", "An extraordinarily", "Oldest", "Priority"]) assert.ok(line.includes(part), `${part} in "${line}"`);
    const setTop = await rowTop(page);
    assert.ok(setTop < p.height / 2, `${p.name}: with filters set the first row starts at ${setTop}px`);
    await checkBar(page, `${p.name}, filters set`);
    await shot(page, p, "set");

    // Remembered settings are named before the answer, so it moves nothing.
    let release = () => {};
    const held = new Promise<void>((r) => (release = r));
    await page.route(attention, async (route) => { await held; await route.continue().catch(() => {}); });
    await page.reload();
    await active(page).getByText("Hide blocked").waitFor();
    const bar = await page.getByTestId("inbox-bar").boundingBox();
    release();
    await active(page).getByText("4 hidden").waitFor();
    await page.unroute(attention);
    assert.deepEqual(await page.getByTestId("inbox-bar").boundingBox(), bar, `${p.name}: the hidden count moved the bar`);

    // Each clears from the line, without the sheet.
    await active(page).getByRole("button", { name: "Sort by priority again" }).tap();
    await active(page).getByRole("button", { name: "Group by project again" }).tap();
    assert.equal(await filter(page).getAttribute("aria-label"), "Filter, 1 active");
    await active(page).getByRole("button", { name: "Show blocked issues" }).tap();
    await active(page).waitFor({ state: "detached" });
    await eventually("blocked issues are back", async () => (await page.locator("[data-identifier]").count()) === 60);
    assert.equal(await filter(page).getAttribute("aria-label"), "Filter");
    assert.equal(await sheet(page).count(), 0);
    assert.equal(await rowTop(page), top);

    // The last row clears the dock, and a new tab brings the bar back.
    const scroller = page.getByTestId("inbox-scroller");
    await scroller.evaluate((el) => (el.scrollTop = el.scrollHeight));
    await shot(page, p, "sixty-bottom");
    await page.getByRole("tab", { name: /^Assigned/ }).tap();
    await eventually("a new tab starts at the top", () => scroller.evaluate((el) => el.scrollTop === 0));
    await page.context().close();
  }

  // ── A narrow pane that is not a phone, and the unchanged desktop ──
  const pane = { name: "pane", width: 800, height: 900, scale: "lg", theme: "light" };
  const page = await open(pane, false);
  await page.goto(`${base}/#/inbox`);
  await filter(page).waitFor();
  await page.locator("[data-identifier]").first().waitFor();
  await page.keyboard.press("/");
  const field = page.getByRole("textbox", { name: "Search the inbox" });
  await eventually("/ opens search in a narrow pane", async () => (await field.count()) === 1 && field.evaluate((el) => el === document.activeElement));
  await page.keyboard.press("Escape");
  await field.waitFor({ state: "detached" });
  await checkBar(page, "narrow pane");
  await shot(page, pane, "sixty");
  await filter(page).click();
  await sheet(page).waitFor();
  await shot(page, pane, "sheet");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.getByTestId("inbox-stats").waitFor();
  await sheet(page).waitFor({ state: "detached" });
  await page.getByTestId("inbox-pane").waitFor();
  assert.equal(await page.getByTestId("inbox-bar").count(), 0, "desktop keeps its own toolbar");
  for (const title of ["Project", "Sort by", "Group by"]) await page.getByTitle(title, { exact: true }).waitFor();

  // ── Keys and bulk actions only change rows on screen ──
  // A small inbox again: the two fixture issues and three more in PAY.
  for (const i of (await api("GET", `/issues?project_id=${long.id}&limit=200`)) as { id: number }[]) await api("PUT", `/issues/${i.id}`, { status: "done" });
  const { vat, sdk, receipt } = fixture.ids.issues;
  const mine = [retry, pilot, vat, sdk, receipt];
  const reset = async () => {
    for (const i of mine) {
      await api("PUT", `/issues/${i.id}`, { status: "todo", assignees: ["ada"] });
      for (const w of (await api("GET", `/issues/${i.id}`)).waits ?? []) await api("DELETE", `/issues/${i.id}/waits/${w.id}`);
    }
  };
  /** What an action could have changed on the server. */
  const saved = async () => Object.fromEntries(await Promise.all(mine.map(async (i) => {
    const issue = await api("GET", `/issues/${i.id}`);
    return [i.identifier, `${issue.status}${(issue.waits ?? []).length ? " put off" : ""}`];
  }))) as Record<string, string>;
  for (const width of [900, 1440]) {
    await reset();
    const p = await open({ name: `keys-${width}`, width, height: 900, scale: "md", theme: "light" }, false);
    await p.goto(`${base}/#/inbox`);
    const list = p.getByTestId("inbox-scroller").locator("[data-identifier]");
    const bulk = p.getByTestId("inbox-bulk");
    const search = p.getByRole("searchbox", { name: "Search the inbox" });
    // Out of the field too, so the next key is a shortcut again.
    const clearSearch = async () => { await search.fill(""); await search.blur(); };
    const at = () => p.url().split("#")[1];
    const readStamp = () => p.evaluate(() => localStorage.getItem("lific_inbox_read"));
    const five = () => eventually("five rows", async () => (await list.count()) === 5);
    const cursor = () => p.locator('[data-identifier][data-active="true"]');
    await five();
    /** Every key that acts on an issue, with nothing on screen to act on. */
    const nothingHappens = async (what: string) => {
      const before = await saved(), read = await readStamp(), url = at();
      for (const key of ["e", "l", "u", "x", "o", "Enter", "Shift+A"]) await p.keyboard.press(key);
      await Bun.sleep(400);
      assert.deepEqual(await saved(), before, `${width}, ${what}: a hidden issue changed`);
      assert.equal(await readStamp(), read, `${width}, ${what}: a hidden issue changed its read state`);
      assert.equal(at(), url, `${width}, ${what}: a hidden issue opened`);
      assert.equal(await bulk.count(), 0, `${width}, ${what}: a hidden issue was selected`);
    };
    const group = p.locator("h2 button[aria-expanded]").first();

    // The cursor's row hidden by each tab that is empty, a search and a group.
    await p.keyboard.press("j");
    await cursor().waitFor();
    for (const n of ["2", "3", "4", "5", "6"]) {
      await p.keyboard.press("1");
      await five();
      await p.keyboard.press("j");
      await p.keyboard.press(n);
      if (n === "3") { await five(); continue; }
      await p.getByTestId("inbox-empty").waitFor();
      await nothingHappens(`tab ${n}`);
    }
    await p.keyboard.press("1");
    await five();
    await p.keyboard.press("j");
    await search.fill("no such issue");
    await p.getByTestId("inbox-empty").waitFor();
    await search.blur();
    await nothingHappens("search");
    await clearSearch();
    await five();
    await p.keyboard.press("j");
    await group.click();
    await eventually("a collapsed group", async () => (await list.count()) === 0);
    await group.blur();
    await nothingHappens("collapsed group");
    await group.click();
    await five();

    // A row that leaves the selection's screen leaves the selection.
    const selectAll = async () => {
      await p.keyboard.press("j");
      await p.keyboard.press("x");
      await bulk.waitFor();
      if (await bulk.getByRole("button", { name: "All", exact: true }).count()) await bulk.getByRole("button", { name: "All", exact: true }).click();
      await bulk.getByText("5 selected").waitFor();
    };
    const only = (state: string) => ({ ...Object.fromEntries(mine.map((i) => [i.identifier, "todo"])), [vat.identifier]: state });
    await selectAll();
    await group.click();
    await bulk.waitFor({ state: "detached" });
    await group.click();
    await five();
    assert.equal(await bulk.count(), 0, "a collapsed selection does not come back");
    for (const [how, act, want] of [
      ["Mark done", () => bulk.getByRole("button", { name: "Mark done" }).click(), "done"],
      ["E", () => p.keyboard.press("e"), "done"],
      ["Put off", () => bulk.getByRole("button", { name: "Put off until tomorrow" }).click(), "todo put off"],
      ["L", () => p.keyboard.press("l"), "todo put off"],
    ] as const) {
      await reset();
      await five();
      await selectAll();
      await search.fill("VAT");
      await bulk.getByText("1 selected").waitFor();
      assert.equal(await list.count(), 1);
      await search.blur();
      await act();
      await eventually(`${how} changes the issue on screen`, async () => (await saved())[vat.identifier] === want);
      await Bun.sleep(300);
      assert.deepEqual(await saved(), only(want), `${width}, ${how}: only the issue on screen changes`);
      await clearSearch();
      await eventually("the rest are back", async () => (await list.count()) === 4);
      assert.equal(await bulk.count(), 0, `${how}: hidden rows do not come back selected`);
      if (want === "todo put off") {
        await p.keyboard.press("6");
        await eventually("the put-off row", async () => (await list.count()) === 1);
        await p.keyboard.press("j");
        await p.keyboard.press("x");
        await bulk.waitFor();
        assert.equal(await bulk.getByRole("button", { name: "Put off until tomorrow" }).count(), 0, "nothing to put off twice");
        await p.keyboard.press("1");
      }
    }
    await reset();
    await five();
    await selectAll();
    await search.fill("VAT");
    await bulk.getByText("1 selected").waitFor();
    await bulk.getByRole("button", { name: /^Mark (un)?read$/ }).click();
    await clearSearch();
    await five();
    const unread = await p.locator('[data-identifier][data-unread="true"]').count();
    assert.ok(unread === 1 || unread === 4, `${width}: read state changed for ${unread} of 5 rows`);

    // A live change elsewhere takes a row from the cursor and the selection.
    await p.getByRole("button", { name: "Clear selection" }).click().catch(() => {});
    await selectAll();
    await api("PUT", `/issues/${sdk.id}`, { assignees: [] });
    await bulk.getByText("4 selected").waitFor();
    await bulk.getByRole("button", { name: "Mark done" }).click();
    await eventually("the four on screen close", async () => Object.values(await saved()).filter((s) => s === "done").length === 4);
    assert.equal((await saved())[sdk.identifier], "todo", `${width}: an issue that left was closed`);

    // Enter: from search it only moves to the first match; then it opens it.
    await reset();
    await five();
    await search.fill("VAT");
    await eventually("one match", async () => (await list.count()) === 1);
    await search.press("Enter");
    await eventually("the cursor is on the match", async () => (await cursor().getAttribute("data-identifier")) === vat.identifier);
    await Bun.sleep(200);
    assert.equal(at(), "/inbox", "Enter in search opens nothing");
    await clearSearch();
    await five();
    // On a control it presses that control; on a row it tabbed to, that row.
    await p.getByRole("tab", { name: /^Assigned/ }).focus();
    await p.keyboard.press("Enter");
    await eventually("Enter presses the tab", async () => (await p.locator('[data-tab="assigned"]').getAttribute("aria-selected")) === "true");
    assert.equal(at(), "/inbox");
    const third = list.nth(2), name = await third.getAttribute("data-identifier");
    await p.keyboard.press("Tab");
    await third.getByRole("link").focus();
    await eventually("the cursor follows focus", async () => (await cursor().getAttribute("data-identifier")) === name);

    if (width === 1440) {
      // The pane may outlive its row; its own buttons still act on it.
      await p.keyboard.press("6");
      await p.getByTestId("inbox-empty").waitFor();
      const shown = p.getByTestId("inbox-pane");
      await shown.getByText(name!).first().waitFor();
      await nothingHappens("pane only");
      await shown.getByRole("button", { name: /done/i }).click();
      await eventually("the pane closes its issue", async () => (await saved())[name!] === "done");
      assert.equal(Object.values(await saved()).filter((s) => s === "done").length, 1);
    } else {
      await p.keyboard.press("Enter");
      await p.waitForURL(`**/issues/${name}`);
    }
    await p.context().close();
  }
  // ── The issue list's Filters sheet drags the same way, motion on or off ──
  for (const motion of ["reduce", "no-preference"] as const) {
    const p = await open(PHONE);
    await p.emulateMedia({ reducedMotion: motion });
    await p.goto(`${base}/#/${POPULATED}/issues`);
    const filters = p.getByRole("dialog", { name: "Filters" });
    await checkDrag(p, filters, async () => { await p.locator("[data-filter-trigger]").tap(); await filters.waitFor(); }, `issue list, ${motion}`);
    await p.goto(`${base}/#/inbox`);
    await filter(p).waitFor();
    await checkDrag(p, sheet(p), async () => { await filter(p).tap(); await sheet(p).waitFor(); }, `Inbox, ${motion}`);
    await p.context().close();
  }

  // ── The Later menu and long text ──
  // Text without spaces wraps in the pane, ids stay whole, and opening Later
  // from the pane or a row never slides anything sideways.
  await reset();
  await api("POST", `/issues/${retry.id}/waits`, { user: "ada", note: "refund_".repeat(30) });
  await api("PUT", `/issues/${retry.id}`, { title: "RefundRequestIdentifier".repeat(8), priority: "urgent" });
  const longest = await api("POST", "/issues", { project_id: long.id, title: "PilotStoreAgreement".repeat(9), status: "todo", priority: "urgent", assignees: ["ada"] });
  const slid = (page: Page) => page.evaluate(() =>
    [...document.querySelectorAll("*")].filter((el) => el.scrollLeft !== 0).map((el) => `${el.tagName}.${el.className} by ${el.scrollLeft}`));
  const whole = async (page: Page, what: string) => {
    const menu = page.getByRole("menu").filter({ hasText: "Put off until" });
    await menu.waitFor();
    await Bun.sleep(200);
    assert.deepEqual(await slid(page), [], `${what}: opening Later scrolled sideways`);
    const m = (await menu.boundingBox())!, v = page.viewportSize()!;
    assert.ok(m.x >= 0 && m.x + m.width <= v.width && m.y >= 0 && m.y + m.height <= v.height, `${what}: the menu at ${JSON.stringify(m)} leaves the window`);
    await page.keyboard.press("Escape");
    await menu.waitFor({ state: "detached" });
  };
  for (const scale of ["md", "lg"]) {
    const p = await open({ name: `later-${scale}`, width: 1440, height: 900, scale, theme: "light" }, false);
    await p.goto(`${base}/#/inbox`);
    const shown = p.getByTestId("inbox-pane");
    for (const width of [1100, 1200, 1280, 1366, 1440, 1536, 1600, 1728, 1920]) {
      await p.setViewportSize({ width, height: 900 });
      for (const issue of [retry, longest]) {
        await p.locator(`[data-identifier="${issue.identifier}"]`).getByRole("link").click();
        const id = shown.locator("header").getByText(issue.identifier, { exact: true });
        await id.waitFor();
        assert.equal(await id.evaluate((el) => { const r = document.createRange(); r.selectNodeContents(el); return r.getClientRects().length; }), 1, `${width}, ${scale}: ${issue.identifier} breaks in two`);
        const past = await shown.evaluate((el) => {
          const edge = el.getBoundingClientRect().right;
          return [...el.querySelectorAll("h2, h2 *, li *, button")].filter((c) => {
            const r = document.createRange();
            r.selectNodeContents(c);
            return r.getBoundingClientRect().right > edge;
          }).map((c) => c.textContent!.trim().slice(0, 30));
        });
        assert.deepEqual(past, [], `${width}, ${scale}: text past the pane`);
        await shown.getByRole("button", { name: "Later", exact: true }).click();
        if (width === 1100 && issue === retry) await shot(p, { name: `later-${scale}` }, "pane");
        await whole(p, `${width}, ${scale}, pane`);
      }
    }
    // From a row's hover actions, first and last.
    for (const row of [p.locator("[data-identifier]").first(), p.locator("[data-identifier]").last()]) {
      await row.hover();
      await row.getByRole("button", { name: "Put off until later" }).click();
      await whole(p, `${scale}, row`);
    }
    await p.context().close();
  }
  for (const size of [SMALL, PHONE]) {
    const p = await open(size);
    await p.goto(`${base}/#/inbox`);
    const buttons = p.getByRole("button", { name: /^Actions for / });
    await buttons.first().waitFor();
    for (const last of [false, true]) {
      await (last ? buttons.last() : buttons.first()).tap();
      await p.getByRole("menuitem", { name: "Put off until…" }).tap();
      await p.getByLabel("Pick a day").waitFor();
      if (last) await shot(p, size, "later");
      await whole(p, `${size.name}, row`);
    }
    await p.context().close();
  }

  assert.deepEqual(errors, []);
  console.log("ok  Inbox on phones: first row, Filter sheet, active filters, search, tabs, steady rows, 0, 2 and 60 issues");
} finally {
  await browser?.close();
  await fixture?.stop();
  rmSync(scratch, { recursive: true, force: true });
}
