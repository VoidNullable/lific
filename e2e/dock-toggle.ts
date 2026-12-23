#!/usr/bin/env bun
// Folding and unfolding the desktop dock slides other controls under the
// pointer. Until it moves, a second click must reach none of them and no
// hover or tooltip may appear. Checked by mouse, touch, keyboard and shortcut.
import { strict as assert } from "node:assert";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page } from "playwright";
import { startFixture } from "./dock-fixture";

const dir = mkdtempSync(join(tmpdir(), "lific-dock-toggle-"));
const toggle = (page: Page) => page.locator("[data-dock-toggle]");
const collapsed = (page: Page, want: boolean) =>
  page.locator(want ? "[data-dock][data-collapsed]" : "[data-dock]:not([data-collapsed])").waitFor();
const tips = (page: Page) => page.getByRole("tooltip").allInnerTexts();

async function center(page: Page) {
  const box = (await toggle(page).boundingBox())!;
  return [box.x + box.width / 2, box.y + box.height / 2] as const;
}

/** Nothing opened, moved, or lit up under the resting pointer. */
async function quiet(page: Page, what: string) {
  await page.waitForTimeout(350);
  assert.equal(await page.locator("[role=dialog]").count(), 0, `${what}: opened a dialog`);
  assert.equal(new URL(page.url()).hash, "#/PAY/issues", `${what}: navigated`);
  assert.deepEqual(await tips(page), [], `${what}: left a tooltip`);
  assert.equal(await page.evaluate(() =>
    [...document.querySelectorAll(":hover")].some((el) => el.matches("a, button, [data-issue-index]"))), false, `${what}: something is hovered`);
}

try {
  const fixture = await startFixture(process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific"), dir);
  const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  try {
    const errors: string[] = [];
    const open = async (hasTouch = false) => {
      const context = await browser.newContext({ viewport: { width: 1200, height: 800 }, hasTouch });
      await context.addCookies([{ name: "lific_token", value: fixture.token, url: fixture.base, httpOnly: true }]);
      const page = await context.newPage();
      page.setDefaultTimeout(10_000);
      page.on("pageerror", (e) => errors.push(e.message));
      await page.goto(`${fixture.base}/#/PAY/issues`);
      await page.locator("[data-issue-index]").first().waitFor();
      return page;
    };

    const page = await open();
    for (const fold of [true, false]) {
      const what = fold ? "collapse" : "expand";
      const [x, y] = await center(page);
      await page.mouse.move(x, y);
      await page.mouse.click(x, y);
      await collapsed(page, fold);
      await quiet(page, `${what} click`);
      // A hand is never perfectly still between two clicks.
      await page.mouse.move(x + 2, y + 1);
      await page.mouse.click(x + 2, y + 1);
      await quiet(page, `${what} second click`);
      await collapsed(page, fold);
      await page.mouse.move(600, 500);
      assert.equal(await page.locator("[data-dock-patch]").count(), 0);
    }
    await page.locator("[data-dock-search]").hover();
    await page.getByRole("tooltip").filter({ hasText: "Search" }).waitFor();
    console.log("ok   a double-click on either toggle reaches nothing else, and moving on restores hover");

    // The shortcut, with the pointer resting on a tile it moves.
    for (const fold of [true, false]) {
      await page.keyboard.press("Control+\\");
      await collapsed(page, fold);
      await quiet(page, `shortcut, collapsed ${fold}`);
    }
    // Over the page the pointer keeps working, with nothing in its way.
    await page.mouse.move(700, 500);
    await page.keyboard.press("Control+\\");
    await collapsed(page, true);
    assert.equal(await page.locator("[data-dock-patch]").count(), 0);
    await page.keyboard.press("Control+\\");
    await collapsed(page, false);
    console.log("ok   the shortcut leaves no tooltip, and leaves the pointer alone over the page");

    await toggle(page).focus();
    for (const [key, fold] of [["Enter", true], ["Space", false], ["Enter", true], ["Enter", false]] as const) {
      await page.keyboard.press(key);
      await collapsed(page, fold);
      await page.waitForFunction(() => document.activeElement?.matches("[data-dock-toggle]"));
    }
    await page.keyboard.down("Enter");
    for (let i = 0; i < 3; i++) await page.keyboard.down("Enter");
    await page.keyboard.up("Enter");
    await collapsed(page, true);
    console.log("ok   keyboard focus stays on the toggle, and a held Enter folds once");

    const tablet = await open(true);
    for (const fold of [true, false]) {
      const [x, y] = await center(tablet);
      await tablet.touchscreen.tap(x, y);
      await collapsed(tablet, fold);
      await tablet.touchscreen.tap(x + 6, y + 4);
      await tablet.waitForTimeout(700);
      assert.equal(await tablet.locator("[role=dialog]").count(), 0, "a double tap opened a dialog");
      assert.equal(new URL(tablet.url()).hash, "#/PAY/issues", "a double tap navigated");
      await collapsed(tablet, fold);
    }
    await tablet.locator("[data-dock-search]").tap();
    await tablet.locator("[data-command-palette]").waitFor();
    console.log("ok   a double tap reaches nothing else, and Search works right after");
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
    await fixture.stop();
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
