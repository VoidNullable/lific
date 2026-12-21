import { strict as assert } from "node:assert";
import { join } from "node:path";
import type { BrowserContext } from "playwright";

export async function checkDiscordFeedback(context: BrowserContext, base: string) {
  const modifier = process.platform === "darwin" ? "Meta" : "Control";
  for (const width of [1440, 390]) {
    const page = await context.newPage();
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    try {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${base}/DEMO/issues`);
      const rows = page.locator("[data-issue-index]");
      await rows.nth(2).waitFor();
      const selected = page.locator('[data-issue-index] [role="checkbox"][aria-checked="true"]');
      const all = page.getByRole("button", { name: /^(Select all|Deselect all)$/ });
      const clear = page.getByRole("button", { name: "Exit selection", exact: true });
      const selectionCount = page.getByText(/^\d+ selected$/, { exact: true });
      async function assertSelection(identifiers: string[], visibleCount: number) {
        await page.waitForFunction((count) =>
          document.querySelectorAll('[data-issue-index] [role="checkbox"][aria-checked="true"]').length === count,
        identifiers.length);
        assert.deepEqual(await selected.evaluateAll((els) =>
          els.map((el) => el.getAttribute("aria-label")).sort()),
        identifiers.map((id) => `Select ${id}`).sort());
        if (identifiers.length) {
          await selectionCount.waitFor();
          assert.equal(await selectionCount.innerText(), `${identifiers.length} selected`);
          assert(await clear.isVisible());
          const complete = identifiers.length === visibleCount;
          assert.equal((await all.innerText()).trim(), complete ? "Deselect all" : "Select all");
        } else {
          await selectionCount.waitFor({ state: "hidden" });
          await clear.waitFor({ state: "hidden" });
          assert.equal(await all.isVisible(), false, "select all belongs to selection mode");
        }
      }
      async function selectVisible() {
        // Leave search focus without changing the row selection.
        await rows.first().focus();
        await page.keyboard.press(`${modifier}+a`);
      }
      const checkbox = page.getByRole("checkbox", { name: "Select DEMO-1", exact: true });
      await assertSelection([], 3);
      const initialUrl = page.url();
      // Use the row's top padding, clear of the project sidebar resize handle.
      await rows.first().click({ position: { x: 32, y: 2 } });
      assert.equal(page.url(), initialUrl, "clicking whitespace with a mouse must not navigate");
      await page.keyboard.press(`${modifier}+a`);
      await assertSelection(["DEMO-1", "DEMO-2", "DEMO-3"], 3);
      await clear.click();
      await assertSelection([], 3);
      if (width >= 768) {
        await page.getByRole("group", { name: "DEMO-1", exact: true }).hover();
      } else {
        await page.getByRole("button", { name: "View options", exact: true }).click();
        await page.getByRole("button", { name: "Select issues", exact: true }).click();
      }
      await checkbox.waitFor();
      await checkbox.click();
      await page.getByRole("checkbox", { name: "Select DEMO-2", exact: true }).click();
      await assertSelection(["DEMO-1", "DEMO-2"], 3);
      await all.click();
      await assertSelection(["DEMO-1", "DEMO-2", "DEMO-3"], 3);
      await page.getByRole("checkbox", { name: "Select DEMO-3", exact: true }).click();
      await assertSelection(["DEMO-1", "DEMO-2"], 3);

      const more = page.getByRole("button", { name: "More actions for 2 issues", exact: true });
      const exportAction = page.getByRole("menuitem", { name: "Export", exact: true });
      await more.click();
      const downloadEvent = page.waitForEvent("download");
      await exportAction.click();
      const download = await downloadEvent;
      assert.equal(download.suggestedFilename(), "DEMO-selected-issues.md");
      const text = await Bun.file((await download.path())!).text();
      assert(text.includes("Smoke issue") && text.includes("Second smoke issue") && text.includes("First smoke comment"));
      assert(!text.includes("Excluded smoke issue"));
      await more.click();
      await page.route("**/api/export/issues/*", (route) => route.fulfill({ status: 503, body: "unavailable" }));
      let partialDownload = false;
      page.on("download", () => { partialDownload = true; });
      await exportAction.click();
      await page.getByRole("alert").filter({ hasText: "Could not export" }).waitFor();
      assert.equal(partialDownload, false);
      await page.unroute("**/api/export/issues/*");
      await clear.click();
      await assertSelection([], 3);

      // Collapsed groups must not join the select-all set.
      const backlog = page.getByRole("button", { name: /^Backlog\s+1$/i });
      await backlog.click();
      await rows.nth(2).waitFor({ state: "detached" });
      await selectVisible();
      await assertSelection(["DEMO-1", "DEMO-2"], 2);
      await clear.click();
      await assertSelection([], 2);
      await backlog.click();
      await rows.nth(2).waitFor();

      await rows.first().focus();
      await page.keyboard.press("/");
      const search = page.getByRole("textbox", { name: "Search issues" });
      await search.fill("Second smoke");
      await page.waitForFunction(() => document.querySelectorAll("[data-issue-index]").length === 1);
      await search.press(`${modifier}+a`);
      assert.equal(await search.evaluate((el: HTMLInputElement) => el.selectionEnd! - el.selectionStart!), "Second smoke".length);
      assert.equal(await selected.count(), 0, "Ctrl+A in search must select text, not rows");
      await assertSelection([], 1);
      await selectVisible();
      await assertSelection(["DEMO-2"], 1);
      await clear.click();
      await assertSelection([], 1);
      if (width < 768) await page.keyboard.press("/");
      await search.fill("");
      await search.press("Escape");
      await rows.nth(2).waitFor();

      const overflow = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth);
      assert.equal(overflow, false, `list overflow at ${width}px`);
      assert(!(await page.locator("body").innerText()).includes("Lucide:Terminal"), "malformed icon leaked text");
      if (process.env.LIFIC_SCREENSHOT_DIR) await page.screenshot({ path: join(process.env.LIFIC_SCREENSHOT_DIR, `lific-discord-list-${width}.png`) });
      await page.getByRole("button", { name: "Smoke issue", exact: true }).click();
      await page.waitForURL(/DEMO-1$/);
      assert.equal(errors.length, 0, errors.join("\n"));
      console.log(`ok   Discord issue selection, export, icons (${width}px)`);
    } finally {
      await page.close();
    }
  }

  const page = await context.newPage();
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  try {
    await page.setViewportSize({ width: 390, height: 900 });
    await page.goto(`${base}/settings`);
    for (const id of ["codex-laptop", "codex-desktop", "custom-agent"]) {
      await page.getByRole("button", { name: "New agent account" }).click();
      const dialog = page.getByRole("dialog");
      await dialog.getByRole("radio", { name: id.startsWith("codex") ? "Codex" : "Other MCP client", exact: true }).click();
      await dialog.getByLabel("Account ID", { exact: true }).fill(id);
      await dialog.getByLabel("Name", { exact: true }).fill(id);
      await dialog.getByRole("button", { name: "Create account and key", exact: true }).click();
      await dialog.getByRole("button", { name: "Copy key", exact: true }).waitFor();
      if (id === "custom-agent") {
        assert((await dialog.innerText()).includes("HTTP MCP settings"));
        assert(!(await dialog.innerText()).includes("same everywhere"));
      }
      await dialog.getByRole("button", { name: "Done", exact: true }).click();
    }
    await page.reload();
    const laptop = page.locator('[data-connection-id="codex-laptop"]');
    const desktop = page.locator('[data-connection-id="codex-desktop"]');
    const revoke = async () => {
      await laptop.getByRole("button", { name: "Revoke key", exact: true }).click();
      await laptop.getByRole("button", { name: "Yes, revoke", exact: true }).click();
      await laptop.getByRole("button", { name: "New key", exact: true }).waitFor();
    };
    await revoke();
    assert(await desktop.getByRole("button", { name: "Revoke key", exact: true }).isVisible());
    await laptop.getByRole("button", { name: "New key", exact: true }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Copy key", exact: true }).waitFor();
    await page.getByRole("dialog").getByRole("button", { name: "Done", exact: true }).click();
    assert.equal(await laptop.count(), 1);
    await revoke();
    await laptop.getByRole("button", { name: "Delete", exact: true }).click();
    await laptop.getByRole("button", { name: "Delete account", exact: true }).click();
    await laptop.waitFor({ state: "detached" });
    assert(await desktop.getByRole("button", { name: "Revoke key", exact: true }).isVisible());
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
    if (process.env.LIFIC_SCREENSHOT_DIR) await page.screenshot({ path: join(process.env.LIFIC_SCREENSHOT_DIR, "lific-discord-tools-390.png"), fullPage: true });
    assert.equal(errors.length, 0, errors.join("\n"));
    console.log("ok   Discord custom/named connection lifecycle (390px)");
  } finally {
    await page.close();
  }
}
