#!/usr/bin/env bun
// A real project and server: switch issue views from the dock, create the
// first planning records, and watch a second writer change an open menu.
import { strict as assert } from "node:assert";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page, type Locator } from "playwright";
import { startFixture } from "./dock-fixture";
import { checkIssueList } from "./issue-list";

const bin = process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific");
const dir = mkdtempSync(join(tmpdir(), "lific-dock-menus-"));
const errors: string[] = [];

function controls(page: Page, phone: boolean) {
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(10_000);
  const dock = page.locator(phone ? "[data-mobile-dock]" : "[data-dock]");
  const click = (item: Locator) => phone ? item.tap() : item.click();
  const leaf = (name: string) => page.locator(`[data-dock-leaf="${name}"]`);
  const open = async (name: string) => {
    await click(dock.locator(`[data-dock-menu-trigger="${name}"]`));
    await page.locator(`[data-dock-menu="${name}"]:not([aria-busy=true])`).waitFor();
  };
  const choose = async (section: string, name: string) => {
    if (phone) await open(section);
    await click(leaf(name));
    if (phone) {
      await page.locator("[data-dock-menu]").waitFor({ state: "detached" });
      await dock.locator(`[data-dock-menu-trigger="${section}"][aria-current=page]`).waitFor();
    } else {
      await dock.locator(`[data-dock-group="${section}"][data-current]`).waitFor();
      await dock.locator(`#dock-group-${section} [data-dock-leaf="${name}"][aria-current="page"]`).waitFor();
    }
  };
  return { open, choose, click, leaf };
}

async function attr(el: Locator, name: string, value: string | null) {
  await el.evaluate((node, args) => new Promise<void>((resolve, reject) => {
    const end = performance.now() + 4000;
    function check() {
      if (node.getAttribute(args.name) === args.value) resolve();
      else if (performance.now() > end) reject(new Error(`${args.name}: expected ${args.value}, got ${node.getAttribute(args.name)}`));
      else requestAnimationFrame(check);
    }
    check();
  }), { name, value });
}

async function desktopMenus(page: Page, base: string) {
  const { open, leaf } = controls(page, false);
  await page.goto(`${base}/#/PAY/issues`);
  const dock = page.locator("[data-dock]");
  const settle = (node: Locator) => node.evaluate(async el => {
    const finite = el.getAnimations({ subtree: true }).filter(a => Number.isFinite(a.effect?.getComputedTiming().endTime));
    await Promise.allSettled(finite.map(a => a.finished));
  });

  const planningGroup = dock.locator('[data-dock-group="planning"]');
  await planningGroup.waitFor();
  await attr(planningGroup, "aria-expanded", "true");
  await dock.locator('#dock-group-planning [data-dock-leaf="plans"]').waitFor();
  assert.equal(await page.locator("[data-dock-menu]").count(), 0, "Expanded groups open inline");
  await planningGroup.click();
  await attr(planningGroup, "aria-expanded", "false");
  assert.equal(await dock.locator("#dock-group-planning [data-dock-leaf]").count(), 0, "A collapsed group hides its rows");
  await planningGroup.click();
  await attr(planningGroup, "aria-expanded", "true");
  await dock.locator('#dock-group-planning [data-dock-leaf="plans"]').waitFor();
  assert.equal(new URL(page.url()).hash, "#/PAY/issues", "Toggling a group never navigates");

  await dock.locator("[data-dock-toggle]").click();
  const planning = dock.locator('[data-dock-menu-trigger="planning"]');
  const menu = page.locator("[data-dock-menu]");
  const artwork = () => planning.evaluate(el => {
    const box = el.getBoundingClientRect();
    const paths = [...el.querySelectorAll(".dock-mark path")].map(path => path.getBoundingClientRect());
    const left = Math.min(...paths.map(p => p.left));
    const arrow = el.querySelector("svg:last-of-type path")!.getBoundingClientRect();
    return {
      arrow: [arrow.x, arrow.y, arrow.width, arrow.height],
      offset: (left + arrow.right - box.left - box.right) / 2,
      bars: paths.map(p => p.x),
    };
  });

  const before = await artwork();
  assert.ok(Math.abs(before.offset) < 0.5, "Visible icon and arrow share the center of the trigger");
  await planning.hover();
  await page.mouse.down();
  await settle(planning);
  assert.deepEqual((await artwork()).arrow, before.arrow, "The arrow stays still during a press");
  await page.mouse.up();
  await page.locator('[data-dock-menu="planning"]:not([aria-busy=true])').waitFor();
  await settle(planning);
  const opened = await artwork();
  assert.deepEqual(opened.arrow, before.arrow, "The arrow stays still while open");
  assert.notDeepEqual(opened.bars, before.bars, "The bars inside the Planning icon move");
  assert.ok(Math.abs(opened.offset) < 0.5);

  await leaf("features").hover();
  assert.ok(await leaf("features").evaluate(el => el === document.activeElement));
  for (const key of ["Enter", "Space"]) {
    await page.keyboard.press("Escape");
    await page.locator(".dock-flyout").waitFor({ state: "detached" });
    assert.ok(await planning.evaluate(el => el === document.activeElement));
    await page.keyboard.press(key);
    await menu.waitFor();
    await settle(menu);
    assert.ok(await leaf("plans").evaluate(el => el === document.activeElement), `${key} returns to the first choice`);
    assert.equal(new URL(page.url()).hash, "#/PAY/issues");
  }
  await page.keyboard.press("Escape");
  await open("issues");
  await open("library");
  assert.equal(await page.locator(".dock-flyout").count(), 1, "A new menu replaces any departing one");
  await page.keyboard.press("Escape");
  await page.locator(".dock-flyout").waitFor({ state: "detached" });
}

async function issueViews(page: Page, base: string, phone: boolean) {
  const { click, choose } = controls(page, phone);
  await page.goto(`${base}/#/PAY/issues`);
  await click(page.getByRole("button", { name: /All issues/i }));
  await click(page.getByRole("menuitemradio", { name: /^Open/ }));
  const ids = async (selector: string) => page.locator(selector).evaluateAll((nodes) =>
    nodes.map((el) => el.getAttribute("aria-label") ?? el.textContent!.trim()).sort());
  const list = "main [data-issue-index]";
  await page.waitForFunction((s) => document.querySelectorAll(s).length === 10, list);
  const expected = await ids(list);
  await choose("issues", "board");
  await page.locator("[data-board-cell] .font-mono").first().waitFor();
  assert.deepEqual(await ids("[data-board-cell] span.font-mono"), expected);
  assert.equal(await page.locator("[data-scope-rail]").count(), 2);
  await choose("issues", "graph");
  await page.locator('[data-issue-scope="open"]').waitFor();
  const total = async (label: string) => {
    const btn = page.getByRole("button", { name: new RegExp(`^${label} [1-9]`) });
    return Number((await btn.innerText()).trim().split(/\s+/).at(-1));
  };
  assert.equal(await total("Linked") + await total("Unlinked"), expected.length);
  const detail = await page.context().newPage();
  try {
    await detail.goto(`${base}/PAY/issues/PAY-1`);
    await detail.getByRole("navigation", { name: "Breadcrumb" }).getByText("PAY-1", { exact: true }).waitFor();
    await detail.getByTestId("issue-summary").waitFor();
    await detail.goBack({ timeout: 5000 });
    await detail.waitForURL("**/#/PAY/graph");
    await detail.locator('[data-issue-scope="open"]').waitFor();
  } finally {
    await detail.close();
  }
  await click(page.locator('[data-issue-scope="open"]'));
  await click(page.getByRole("menuitemradio", { name: /^Closed/ }));
  await choose("issues", "issues");
  await page.getByRole("button", { name: /Closed issues/i }).waitFor();
  await page.locator(list).first().waitFor();
  assert.deepEqual(await ids(list), ["PAY-2", "PAY-9"]);
  await choose("library", "pages");
  await click(page.getByTestId("conventions-entry"));
  await page.waitForURL("**/#/PAY/conventions");
  if (phone) await page.locator('[data-dock-menu-trigger="library"][aria-current=page]:visible').waitFor();
  else await page.locator('#dock-group-library [data-dock-leaf="pages"][aria-current="page"]:visible').waitFor();
  await page.close();
}

const scratch = await startFixture(bin, dir).catch((error) => {
  rmSync(dir, { recursive: true, force: true });
  throw error;
});
try {
  const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  try {
    const { base, token } = scratch;
    const api = async (path: string, data?: unknown) => {
      const response = await fetch(`${base}/api${path}`, {
        method: data ? "POST" : "GET",
        headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
        body: data ? JSON.stringify(data) : undefined,
      });
      assert.equal(response.status < 300, true, `${path}: ${response.status}`);
      return response.json();
    };
    const project = await api("/projects", { name: "Operations", identifier: "OPS" });
    const context = await browser.newContext({ reducedMotion: "reduce" });
    await context.addCookies([{ name: "lific_token", url: base, value: token, httpOnly: true }]);
    const desktop = await browser.newPage({ reducedMotion: "no-preference" });
    await desktop.context().addCookies(await context.cookies());
    await desktopMenus(desktop, base);
    await desktop.close();
    console.log("ok   sidebar and rail arrows, interrupted menus and keyboard reopening with the pointer still");
    await issueViews(await context.newPage(), base, false);
    const mobile = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
    await mobile.addCookies(await context.cookies());
    await issueViews(await mobile.newPage(), base, true);
    console.log("ok   the same issue set across List, Board and Graph, then Library to Conventions");

    await checkIssueList(browser, scratch);

    // Visiting Graph first must not let a later List mount overwrite the
    // current search or redirect to a saved Board default.
    const projects = await api("/projects");
    const pay = projects.find((x: { identifier: string }) => x.identifier === "PAY");
    await api(`/projects/${pay.id}/views`, {
      name: "Backlog", is_default: true,
      config: JSON.stringify({ version: 1, layout: "board", filterStatus: ["backlog"] }),
    });
    const graph = await context.newPage();
    const graphDock = controls(graph, false);
    await graph.goto(`${base}/#/PAY/graph`);
    await graph.locator("[data-issue-scope]").click();
    await graph.getByRole("menuitemradio", { name: /^Open/ }).click();
    await graph.getByRole("textbox", { name: "Search issues" }).fill("VAT ID on each invoice");
    await graph.getByRole("button", { name: "Unlinked 1", exact: true }).waitFor();
    const loaded = graph.waitForResponse((r) => r.url().endsWith("/views"));
    await graphDock.choose("issues", "issues");
    await loaded;
    await graph.getByRole("group", { name: "PAY-8", exact: true }).waitFor();
    assert.equal(await graph.getByRole("textbox", { name: "Search issues" }).inputValue(), "VAT ID on each invoice");
    assert.equal(await graph.locator("main [data-issue-index]").count(), 1);
    await graph.close();
    console.log("ok   a saved Board default leaves the Graph search intact on switching to List");

    // A fresh tab must load the saved default even if View is never opened.
    const fresh = await context.newPage();
    await fresh.goto(`${base}/#/PAY/issues`);
    await fresh.waitForURL("**/#/PAY/board");
    await fresh.locator("[data-board-cell] article").first().waitFor();
    assert.deepEqual(await fresh.locator("[data-board-cell] span.font-mono").allInnerTexts().then(ids => ids.sort()), ["PAY-12", "PAY-5"]);
    await fresh.close();

    const p = await mobile.newPage();
    const { open, leaf, click } = controls(p, true);
    await p.goto(`${base}/#/OPS/overview`);
    await open("planning");
    for (const kind of ["plans", "modules", "features", "milestones"]) {
      await click(p.locator(`button[data-dock-leaf="${kind}"]`));
      const form = p.locator("[data-dock-menu] [role=dialog]");
      await form.getByRole("textbox").fill(`First ${kind}`);
      await click(form.getByRole("button", { name: "Create", exact: true }));
      await p.waitForURL(`**/#/OPS/${kind}/*`);
      await open("planning");
      await p.locator(`a[data-dock-leaf="${kind}"]`).waitFor();
      assert.match(await leaf(kind).innerText(), /\b1\b/);
    }
    assert.deepEqual(await api(`/projects/${project.id}/planning-counts`), {
      plans: 1, modules: 1, features: 1, milestones: 1,
    });
    console.log("ok   all four first-create forms on a phone, each opens its new record");

    await p.goto(`${base}/#/MAP/overview`);
    await p.locator("[data-dock-menu]").waitFor({ state: "detached" });
    await open("planning");
    await p.locator('button[data-dock-leaf="features"]').waitFor();
    const map = projects.find((x: { identifier: string }) => x.identifier === "MAP");
    await leaf("features").focus();
    const feature = await api("/features", { project_id: map.id, title: "Offline maps" });
    await p.locator('a[data-dock-leaf="features"]:focus').waitFor();
    assert.match(await leaf("features").innerText(), /\b1\b/);
    await click(leaf("features"));
    await p.locator(`[data-feature-row="${feature.identifier}"]`).waitFor();
    console.log("ok   a second writer's first feature lights the open menu without a reload");

    await p.setViewportSize({ width: 563, height: 248 });
    await open("planning");
    const panel = await p.locator("[data-dock-menu]").boundingBox();
    const tabs = await p.locator("[data-mobile-dock]").boundingBox();
    assert.ok(panel && tabs && panel.y + panel.height <= tabs.y, "short landscape menu clears the dock");
    await click(leaf("milestones"));
    await p.locator("[data-dock-create=milestones] input").fill("Pilot");
    await click(p.getByRole("button", { name: "Cancel", exact: true }));
    await leaf("milestones").waitFor();
    console.log("ok   the last row and first-create controls are reachable in landscape");

    const reader = await browser.newPage();
    const read = controls(reader, false);
    await reader.goto(`${base}/#/PAY/overview`);
    const readerPlanning = reader.locator("#dock-group-planning");
    await readerPlanning.locator('[data-dock-leaf="plans"]').waitFor();
    assert.equal(await readerPlanning.locator("a[data-dock-leaf]").count(), 4);
    assert.equal(await readerPlanning.locator("button[data-dock-leaf]").count(), 0);
    await read.click(read.leaf("plans"));
    await reader.waitForURL("**/#/PAY/plans");
    assert.deepEqual(errors, []);
    console.log("ok   published planning links work without a session");
  } finally {
    await browser.close();
  }
} finally {
  await scratch.stop();
  rmSync(dir, { recursive: true, force: true });
}
