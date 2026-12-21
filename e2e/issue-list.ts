// Use the populated, published project from dock-fixture. Each reader gets
// their own scope, seen snapshot and panel preference.
import { strict as assert } from "node:assert";
import type { Browser } from "playwright";
import type { Fixture } from "./dock-fixture";

export async function checkIssueList(browser: Browser, { base, token, ids }: Fixture) {
  const desktop = await browser.newPage({ viewport: { width: 1320, height: 804 }, reducedMotion: "reduce" });
  const errors: string[] = [];
  try {
    desktop.on("pageerror", (e) => errors.push(e.message));
    desktop.setDefaultTimeout(8_000);
    await desktop.context().addCookies([{ name: "lific_token", url: base, value: token, httpOnly: true }]);
    await desktop.goto(`${base}/#/PAY/issues`);
    const row = desktop.getByRole("group", { name: ids.issues.ledger.identifier, exact: true });
    const title = row.getByText("Simulate a lost provider reply and check the ledger", { exact: true });
    await title.waitFor();
    await desktop.evaluate(() => document.fonts.ready);
    const panel = desktop.locator(".pulse");
    assert.equal(await panel.isVisible(), false);
    const atRest = await title.boundingBox();
    await row.hover();
    await row.getByRole("button", { name: /preview/i }).waitFor();
    const hovered = await title.boundingBox();
    assert.ok(atRest && hovered && atRest.x === hovered.x && atRest.y === hovered.y,
      "revealing row controls must not move the title");
    await desktop.getByRole("button", { name: "View options", exact: true }).click();
    await desktop.getByRole("switch", { name: "Statistics" }).click();
    await panel.waitFor();
    await desktop.reload();
    await panel.waitFor();
    assert.ok((await panel.innerText()).includes("Billing"), "reopened project statistics survive reload");
    assert.deepEqual(errors, []);
    console.log("ok   desktop list: stable title on hover and remembered project statistics");
  } finally {
    await desktop.close();
  }

  for (const editor of [true, false]) {
    const context = await browser.newContext({
      viewport: { width: 384, height: 752 }, hasTouch: true, isMobile: true, reducedMotion: "reduce",
    });
    try {
      if (editor) await context.addCookies([{ name: "lific_token", url: base, value: token, httpOnly: true }]);
      await context.addInitScript(() => localStorage.setItem("lific:seen:PAY", "{}"));
      const page = await context.newPage();
      page.setDefaultTimeout(8_000);
      page.on("pageerror", (e) => errors.push(e.message));
      const row = (key: string) => page.getByRole("group", { name: ids.issues[key].identifier, exact: true });
      const selection = page.locator('[data-issue-index] [role=checkbox][aria-checked=true]');
      await page.goto(`${base}/#/PAY/issues`);
      const ledger = row("ledger");
      const preview = ledger.getByRole("button", { name: /preview/i });
      await preview.waitFor();
      assert.equal(await ledger.getByRole("checkbox").isVisible(), false);
      const hit = await preview.boundingBox();
      assert.ok(hit && hit.width >= 44 && hit.height >= 44, "preview has a full touch target");
      const title = ledger.getByText("Simulate a lost provider reply and check the ledger", { exact: true });
      const box = await title.boundingBox();
      assert.ok(box && box.x <= 24 && box.width >= 300, "the title gets most of the phone width");
      await row("pilot").locator(".assignee-marker").waitFor();
      await row("pilot").locator(".wait-chip").waitFor();

      // With all six Todo issues changed, the count in the header is enough.
      // Stepping through it reads this group only, even with Backlog above it.
      const todo = page.locator('[data-group-key="todo"]');
      const updates = (n: number) => todo.getByRole("button", { name: new RegExp(`^${n} updated`) });
      assert.equal(await todo.locator("[data-changed-dot]").count(), 0);
      await updates(6).tap();
      await updates(5).tap();
      await updates(4).waitFor();
      assert.equal(await todo.locator("[data-changed-dot]").count(), 4);
      await page.locator('[data-group-key="backlog"]').getByRole("button", { name: /^2 updated/ }).waitFor();

      await preview.tap();
      const panel = page.getByRole("dialog", { name: `${ids.issues.ledger.identifier} preview` });
      const select = panel.getByRole("button", { name: /^Select\b/ });
      if (editor) {
        await panel.getByRole("button", { name: "Priority: Medium", exact: true }).tap();
        const saved = page.waitForResponse((res) =>
          res.request().method() === "PUT" && res.url() === `${base}/api/issues/${ids.issues.ledger.id}`);
        await panel.getByRole("button", { name: "High", exact: true }).tap();
        const response = await saved;
        assert.ok(response.ok());
        assert.equal((await response.json()).priority, "high");
        await select.tap();
        await panel.waitFor({ state: "hidden" });
        await ledger.getByRole("checkbox", { checked: true }).waitFor();
        // A title tap toggles a second row while selecting. It opens the
        // issue again as soon as selection mode is dismissed.
        const sdk = row("sdk").getByText("Upgrade the payment provider SDK to v9", { exact: true });
        await sdk.tap();
        await row("sdk").getByRole("checkbox", { checked: true }).waitFor();
        assert.equal(await selection.count(), 2);
        const bar = await page.locator(".bulk-bar").boundingBox();
        const dock = await page.locator("[data-mobile-dock]").boundingBox();
        assert.ok(bar && dock && bar.y + bar.height <= dock.y, "bulk actions clear the dock");
        await page.getByRole("button", { name: /^Select all/ }).tap();
        assert.equal(await selection.count(), 12);
        await page.getByRole("button", { name: "Exit selection", exact: true }).tap();
        await ledger.getByRole("checkbox").waitFor({ state: "hidden" });
        await sdk.tap();
        await page.waitForURL(`**/PAY/issues/${ids.issues.sdk.identifier}`);
      } else {
        await panel.getByText("Read-only access").waitFor();
        assert.equal(await select.count(), 0);
        assert.equal(await page.getByRole("checkbox").count(), 0);
        assert.equal(await panel.locator("[data-peek-property] button").count(), 0);
      }
      assert.deepEqual(errors, []);
      console.log(`ok   touch list: updated groups, title space, ${editor ? "preview editing and bulk selection" : "read-only preview"}`);
    } finally {
      await context.close();
    }
  }
}
