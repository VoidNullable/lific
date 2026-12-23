#!/usr/bin/env bun
/**
 * A change that lands after a page has loaded but before its live connection
 * opens is sent to nobody. A connection that was slow to open catches up.
 *
 * Run: cd e2e && LIFIC_BIN=../target/release/lific bun live-updates.ts
 */
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright";
import { startFixture } from "./dock-fixture";

const scratch = mkdtempSync(join(tmpdir(), "lific-live-"));
const f = await startFixture(process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific"), scratch);
const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
try {
  for (const route of ["inbox", "assigned", "PAY/issues"]) {
    const context = await browser.newContext({ serviceWorkers: "block" });
    await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
    let connect = () => {};
    const held = new Promise<void>((resolve) => (connect = resolve));
    await context.routeWebSocket(/\/api\/events\/ws/, async (ws) => {
      await held;
      ws.connectToServer();
    });
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    await page.goto(`${f.base}/#/${route}`);
    const main = page.locator("main");
    await main.getByText("Turn on refunds").first().waitFor();
    await page.waitForTimeout(1_200);
    const title = `Turn on refunds, seen from ${route}`;
    const res = await fetch(`${f.base}/api/issues/${f.ids.issues.pilot.id}`, {
      method: "PUT",
      headers: { Cookie: `lific_token=${f.token}`, "Content-Type": "application/json", Origin: f.base },
      body: JSON.stringify({ title }),
    });
    assert.equal(res.status, 200);
    connect();
    await main.getByText(title).first().waitFor();
    console.log(`ok   ${route} shows a change made while its connection was opening`);
    await context.close();
  }
} finally {
  await browser.close();
  await f.stop();
  rmSync(scratch, { recursive: true, force: true });
}
