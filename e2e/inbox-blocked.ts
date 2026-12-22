#!/usr/bin/env bun
// "Hide blocked" in the Inbox, on a disposable server: off by default, kept
// for the account in this browser, the same count in the Inbox and on its
// badge, and an issue that returns by itself when its blocker is done.
// Run with `bun run inbox-blocked` after building web/dist and the server.
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Page } from "playwright";
import { EMPTY, POPULATED, startFixture, type Fixture } from "./dock-fixture";

const bin = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const scratch = mkdtempSync(join(tmpdir(), "lific-inbox-blocked-"));
let fixture: Fixture | undefined;
let browser: Browser | undefined;

const rows = (page: Page) => page.getByTestId("inbox-scroller").locator("[data-identifier]")
  .evaluateAll((els) => [...new Set(els.map((el) => el.getAttribute("data-identifier")!))].sort());
const toggle = (page: Page) => page.getByRole("button", { name: /^Hide blocked/ });

/** Click the toggle while its read answers 503. The setting, the rows and
 *  what the browser remembers must all stay as they were. */
async function failToggle(page: Page, from: boolean, want: string[]) {
  // Only the switched read: the badge still asks with the old setting.
  const read = (url: URL) => url.pathname === "/api/issues/attention" && url.searchParams.has("hide_blocked") !== from;
  await page.route(read, (route) => route.fulfill({ status: 503, json: { error: "Fixture read failed" } }));
  const failed = page.waitForResponse((r) => read(new URL(r.url())) && r.status() === 503);
  await toggle(page).click();
  await failed;
  await page.getByText("Couldn't change Hide blocked. Try again.").last().waitFor();
  assert.equal(await toggle(page).getAttribute("aria-pressed"), String(from), "a failed switch keeps the setting");
  await expectInbox(page, want, "a failed switch keeps the rows and the badge");
  // Reload with the failure still in place: remembering the switch would
  // send the failing read again.
  await page.reload();
  await expectInbox(page, want, "a failed switch is not remembered");
  assert.equal(await toggle(page).getAttribute("aria-pressed"), String(from));
  await page.unroute(read);
}

async function expectInbox(page: Page, want: string[], what: string) {
  const sorted = [...want].sort();
  const deadline = Date.now() + 10_000;
  for (;;) {
    const got = await rows(page);
    const total = (await page.getByTestId("inbox-total").innerText()).trim();
    // The strip shows a dot; its label carries the number.
    const badge = (await page.locator('[data-dock-workspace="inbox"]').getAttribute("aria-label"))!.replace(/\D/g, "");
    if (got.join() === sorted.join() && total === String(want.length) && Number(badge || 0) === want.length) return;
    if (Date.now() > deadline) {
      assert.deepEqual({ got, total, badge }, { got: sorted, total: String(want.length), badge: String(want.length) }, what);
    }
    await Bun.sleep(100);
  }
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
  // The fixture assigns ada the retry issue (its blocker is done) and the
  // pilot issue (blocked). Add one blocked from another project, one blocked
  // and waiting on ada, and one blocked issue for anyone.
  const projects: { id: number; identifier: string }[] = await api("GET", "/projects");
  const pid = (identifier: string) => projects.find((p) => p.identifier === identifier)!.id;
  const create = (project: string, title: string, assignees: string[] = []) =>
    api("POST", "/issues", { project_id: pid(project), title, status: "todo", assignees });
  const blocker = await create(EMPTY, "Sign the provider contract");
  const across = await create(POPULATED, "Announce the pilot", ["ada"]);
  const asked = await create(POPULATED, "Choose the pilot date", ["ada"]);
  const anyone = await create(POPULATED, "Print the store guide", ["human"]);
  for (const target of [across, asked, anyone]) {
    await api("POST", "/issues/link", { source: blocker.identifier, target: target.identifier, relation_type: "blocks" });
  }
  await api("POST", `/issues/${asked.id}/waits`, { user: "ada", note: "Which week?" });
  const { retry, pilot } = fixture.ids.issues;
  const everything = [retry, pilot, across, asked, anyone].map((i) => i.identifier);

  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, reducedMotion: "reduce" });
  await context.addCookies([{ name: "lific_token", value: token, url: base, httpOnly: true }]);
  await context.route("https://fonts.googleapis.com/**", (route) => route.fulfill({ contentType: "text/css", body: "" }));
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));

  await page.goto(`${base}/inbox`);
  await expectInbox(page, everything, "off by default");
  assert.equal(await toggle(page).getAttribute("aria-pressed"), "false");

  await failToggle(page, false, everything);

  await toggle(page).click();
  const actionable = [retry.identifier, asked.identifier];
  await expectInbox(page, actionable, "blocked issues hidden, the one waiting on ada kept");
  assert.match(await toggle(page).innerText(), /3/);
  await page.reload();
  await expectInbox(page, actionable, "remembered after a reload");
  assert.equal(await toggle(page).getAttribute("aria-pressed"), "true");

  await failToggle(page, true, actionable);

  // Nothing was ever put off and every row is read, so neither tab may blame
  // the hidden issues for being empty. Nor may a search that finds nothing.
  const empty = page.getByTestId("inbox-empty");
  const blamesBlocked = () => empty.getByText(/blocked/i).count();
  await page.getByRole("tab", { name: /^Later/ }).click();
  await empty.getByText("Nothing put off", { exact: true }).waitFor();
  assert.equal(await blamesBlocked(), 0, "Later");
  await page.getByRole("tab", { name: /^Unread/ }).click();
  await empty.getByText("All caught up", { exact: true }).waitFor();
  assert.equal(await blamesBlocked(), 0, "Unread");
  await page.getByRole("tab", { name: /^All/ }).click();
  await page.getByLabel("Search the inbox").fill("no such issue");
  await empty.getByText("Nothing matches", { exact: true }).waitFor();
  assert.equal(await blamesBlocked(), 0, "search");
  await empty.getByRole("button", { name: "Clear filters" }).click();

  await page.getByRole("tab", { name: /^For anyone/ }).click();
  await empty.getByText("1 blocked issue is hidden.").waitFor();
  await empty.getByRole("button", { name: "Show blocked issues" }).waitFor();
  await page.getByRole("tab", { name: /^All/ }).click();

  // No reload: the open Inbox hears that the blocker is done.
  await api("PUT", `/issues/${blocker.id}`, { status: "done" });
  await expectInbox(page, everything.filter((id) => id !== pilot.identifier), "unblocked issues return");

  await page.setViewportSize({ width: 390, height: 844 });
  await toggle(page).waitFor();
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  assert.equal(overflow, 0, "no sideways scroll on a phone");
  await page.setViewportSize({ width: 1400, height: 900 });

  await toggle(page).click();
  await expectInbox(page, everything, "turned off again");
  assert.deepEqual(errors, []);
  console.log("ok  Hide blocked: default, badge, memory, failed switches, empty states, automatic return and phone width");
} finally {
  await browser?.close();
  await fixture?.stop();
  rmSync(scratch, { recursive: true, force: true });
}
