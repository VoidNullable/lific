#!/usr/bin/env bun
/**
 * Project activity across its whole history (LIF-630).
 *
 *   * An actor whose work is entirely past the first page: choosing them
 *     shows their entries, the count is their total, and Load more reaches
 *     the last one without repeating any.
 *   * New work arriving while the filter is on: the chosen actor's appears on
 *     top, other people's does not, and Load more still loses nothing.
 *   * System changes (no user) can be chosen too.
 *   * A signed-out reader's counts match the entries they can page through.
 *   * Both feeds name a failed check, and nothing prints a raw action.
 *   * An issue's own history and Home use the same words: the history calls
 *     the issue "this", and Home says which project a row is about.
 *
 * Run:  cd e2e && bun project-activity.ts   ($LIFIC_BIN, else target/debug/lific)
 * Screenshots: $SHOTS, else a folder in the temp dir.
 */
import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Page } from "playwright";
import { PASSWORD, POPULATED as P, startFixture } from "./dock-fixture";

const BIN = process.env.LIFIC_BIN ?? join(resolve(import.meta.dir, ".."), "target", "debug", "lific");
const SHOTS = process.env.SHOTS ?? join(tmpdir(), "project-activity-e2e");
const OLD = 57;
const RECENT = 60;

mkdirSync(SHOTS, { recursive: true });
const scratch = mkdtempSync(join(tmpdir(), "pa-"));
const f = await startFixture(BIN, scratch);
const browser = await chromium.launch();

const feed = (page: Page) => page.getByTestId("activity-feed");
const rows = (page: Page) => feed(page).locator("[role=button][aria-expanded]");
const more = (page: Page) => feed(page).getByRole("button", { name: "Load more" });
const actor = (page: Page, name: string) => page.locator("#activity-actors button").filter({ hasText: name });
const shown = async (page: Page) => Number((await page.locator("#activity-actors button[aria-pressed=true] .tabular-nums").innerText()).replace(/\D/g, ""));

async function loadAll(page: Page) {
  while (await more(page).isVisible()) {
    const before = await rows(page).count();
    await more(page).click();
    await page.waitForFunction(
      (n) => document.querySelectorAll("[data-testid=activity-feed] [role=button][aria-expanded]").length > n,
      before,
    );
  }
}

/** The comment quotes on the page, so a repeat or a gap is visible. */
async function quotes(page: Page): Promise<string[]> {
  return (await rows(page).allInnerTexts()).map((t) => t.match(/“(old|new) \d+”/)?.[0] ?? t);
}

try {
  const login = async (identity: string) => {
    const res = await fetch(`${f.base}/api/auth/login`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ identity, password: PASSWORD }),
    });
    assert.ok(res.ok, `login ${identity}: ${res.status}`);
    return res.headers.getSetCookie().map((c) => c.match(/^lific_token=([^;]+)/)?.[1]).find(Boolean)!;
  };
  const call = async (token: string, method: string, path: string, body: unknown) => {
    const res = await fetch(`${f.base}/api${path}`, {
      method,
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    assert.ok(res.ok, `${method} ${path}: ${res.status} ${await res.clone().text()}`);
  };
  const max = await login("max");
  const issue = f.ids.issues;

  const open = async (path: string, signedIn = true, viewport = { width: 1440, height: 900 }) => {
    const context = await browser.newContext({ viewport, reducedMotion: "reduce", serviceWorkers: "block" });
    if (signedIn) await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
    const page = await context.newPage();
    page.on("pageerror", (e) => { throw e; });
    await page.goto(`${f.base}/#${path}`);
    return page;
  };

  // The words, before anything buries the seeded history.
  const overview = await open(`/${P}/overview`);
  const recent = overview.getByTestId("overview-activity");
  const failedLine = recent.locator("li").filter({ hasText: "marked C1 failed on PAY-MS-1" });
  await failedLine.waitFor();
  assert.match(await failedLine.innerText(), /Replay each accepted refund 100 times/);
  assert.equal(await failedLine.locator("a").getAttribute("href"), `#/${P}/milestones/PAY-MS-1?check=1`);
  assert.doesNotMatch(await recent.innerText(), /labeled|plan_step/);
  await recent.scrollIntoViewIfNeeded();
  await overview.screenshot({ path: join(SHOTS, "overview.png") });
  await overview.close();

  const words = await open(`/${P}/activity`);
  await rows(words).first().waitFor();
  await loadAll(words);
  const text = (await rows(words).allInnerTexts()).join("\n").replace(/\s+/g, " ");
  for (const phrase of [
    "assigned PAY-1 to @max",
    "set PAY-7 to wait on @max",
    "marked PAY-6 as a blocker of PAY-7",
    "added a step to PAY-PLAN-1 Look up the ID on retry",
    "added PAY-7 to PAY-MS-1",
    "marked C1 failed on PAY-MS-1 Replay each accepted refund",
    "mentioned @max on PAY-1",
    "set the target date of PAY-1 to",
  ]) assert.ok(text.includes(phrase), `the log says "${phrase}"`);
  assert.doesNotMatch(text, /plan_step|target_date|relates_to|\bmention PAY|\bassign PAY|\bwait PAY/);
  await words.close();

  // Home and a record's own history use the same words.
  const { ledger } = issue;
  await call(f.token, "POST", `/issues/${ledger.id}/comments`, { content: "@max please look" });
  await call(f.token, "DELETE", `/issues/${ledger.id}`, undefined);
  await call(f.token, "POST", `/issues/${ledger.id}/restore`, undefined);
  await call(f.token, "PUT", `/issues/${ledger.id}`, { target_date: "2031-12-28", status: "active" });
  await call(f.token, "PUT", `/issues/${ledger.id}`, { labels: ["tax"] });
  await call(f.token, "POST", "/issues/link", { source: issue.coupon.identifier, target: issue.vat.identifier, relation_type: "relates_to" });
  const history = await open(`/${P}/issues/${ledger.identifier}`);
  await history.getByRole("region", { name: "Discussion" }).getByRole("button", { name: /^Activity/ }).click();
  const timeline = history.getByRole("region", { name: "Activity", exact: true });
  await timeline.getByRole("button", { name: /^Show all/ }).click();
  const lines = (await timeline.locator("li").allInnerTexts()).map((t) => t.replace(/\s+/g, " ").replace(/ · .*/, ""));
  for (const line of [
    "ada moved this to Active (was Todo)",
    "ada set the target date to Dec 28, 2031",
    "ada restored this",
    "ada deleted this",
    "ada mentioned @max",
    "ada added this to PAY-MS-1 Refunds pilot",
    "ada marked this as a blocker of PAY-7",
    "ada opened this issue",
  ]) assert.ok(lines.includes(line), `the issue's history says "${line}": ${lines.join(" | ")}`);
  assert.ok(!lines.some((l) => l.includes(ledger.identifier)), "the issue's own identifier goes unsaid");
  // Values are drawn as themselves, and a related issue opens or previews.
  const line = (text: string) => timeline.locator("li").filter({ hasText: text });
  assert.equal(await line("moved this to").locator("svg").count(), 2, "both statuses keep their icon");
  assert.equal(await line("added the label").first().locator("span.rounded-full.border", { hasText: "tax" }).count(), 1, "a label is a pill");
  const related = line("as a blocker of").getByRole("link", { name: "PAY-7" });
  await related.click({ modifiers: ["Shift"] });
  await history.getByRole("dialog", { name: /PAY-7/ }).waitFor();
  assert.match(history.url(), new RegExp(`${ledger.identifier}$`), "a preview stays on the page");
  await history.keyboard.press("Escape");
  await history.getByRole("dialog", { name: /PAY-7/ }).waitFor({ state: "hidden" });
  await related.click();
  await history.waitForURL(/issues\/PAY-7$/);
  await history.close();

  // On the Overview the row opens its record and the other one stays a link.
  const digest = await open(`/${P}/overview`);
  const relation = digest.getByTestId("overview-activity").locator("li").filter({ hasText: `linked ${issue.coupon.identifier} to` });
  await relation.getByRole("link", { name: issue.vat.identifier }).click();
  await digest.waitForURL(new RegExp(`issues/${issue.vat.identifier}$`));
  await digest.goBack();
  // Its link covers the row, so aim at a far corner rather than an element.
  await relation.waitFor();
  await relation.scrollIntoViewIfNeeded();
  const box = (await relation.boundingBox())!;
  await digest.mouse.click(box.x + box.width - 8, box.y + 8);
  await digest.waitForURL(new RegExp(`issues/${issue.coupon.identifier}$`));
  await digest.close();

  // In the log neither link opens the row it sits in.
  const log = await open(`/${P}/activity`);
  const logged = rows(log).filter({ hasText: `linked ${issue.coupon.identifier} to` });
  await logged.getByRole("link", { name: issue.vat.identifier }).click({ modifiers: ["Shift"] });
  await log.getByRole("dialog", { name: new RegExp(issue.vat.identifier) }).waitFor();
  assert.equal(await logged.getAttribute("aria-expanded"), "false");
  await log.close();

  const projects = await (await fetch(`${f.base}/api/projects`, { headers: { Authorization: `Bearer ${f.token}` } })).json();
  const pay = projects.find((p: { identifier: string }) => p.identifier === P);
  await call(f.token, "PUT", `/projects/${pay.id}`, { description: "Checkout, billing and refunds." });
  const home = await open("/");
  const latest = home.locator("section", { has: home.getByRole("heading", { name: "Recent activity" }) }).locator("ol li").first();
  await latest.waitFor();
  assert.equal((await latest.innerText()).replace(/\s+/g, " ").trim(), "ada edited the project description in PAY");
  await home.close();

  for (let i = 1; i <= OLD; i++) await call(max, "POST", `/issues/${issue.vat.id}/comments`, { content: `old ${i}` });
  for (let i = 1; i <= RECENT; i++) await call(f.token, "PUT", `/issues/${issue.vat.id}`, { priority: i % 2 ? "high" : "low" });

  const page = await open(`/${P}/activity`);
  await rows(page).first().waitFor();
  assert.equal(await rows(page).count(), 50);
  assert.equal(await rows(page).filter({ hasText: "max" }).filter({ hasText: "commented" }).count(), 0, "max has nothing on the first page");

  const top = async () => (await rows(page).first().boundingBox())!.y;
  const unfiltered = await top();
  await actor(page, "max").click();
  await rows(page).filter({ hasText: `“old ${OLD}”` }).waitFor();
  assert.equal(await rows(page).count(), 50, "a full page of max's entries");
  assert.equal(await shown(page), OLD);
  assert.ok(await more(page).isVisible(), "Load more stays while filtered");
  assert.equal(await top(), unfiltered, "the feed stays where it was");
  await page.screenshot({ path: join(SHOTS, "filtered.png") });

  // Work arrives while the filter is on and only one page is loaded.
  for (let i = 1; i <= 3; i++) await call(f.token, "PUT", `/issues/${issue.vat.id}`, { priority: i % 2 ? "high" : "low" });
  for (let i = 1; i <= 2; i++) await call(max, "POST", `/issues/${issue.vat.id}/comments`, { content: `new ${i}` });
  await rows(page).filter({ hasText: "“new 2”" }).waitFor({ timeout: 15_000 });
  await loadAll(page);
  const expected = [
    ...[2, 1].map((i) => `“new ${i}”`),
    ...Array.from({ length: OLD }, (_, i) => `“old ${OLD - i}”`),
  ];
  assert.deepEqual(await quotes(page), expected, "every entry once, in order");
  assert.equal(await shown(page), expected.length);
  assert.equal(await more(page).count(), 0);

  await actor(page, "system").click();
  await page.locator("#activity-actors button[aria-pressed=true]").filter({ hasText: "system" }).waitFor();
  await rows(page).filter({ hasText: "created the project" }).waitFor();
  assert.equal(await rows(page).count(), await shown(page), "system entries match their count");

  await page.getByRole("button", { name: "Clear actor filter" }).click();
  await more(page).waitFor();
  assert.equal(await rows(page).count(), 50, "everyone's first page again");
  await page.close();

  // The label describes the rows on screen, whatever happens to the requests.
  const race = await open(`/${P}/activity`);
  await rows(race).first().waitFor();
  /** The filter label and whose rows are shown, which must agree. */
  const agree = async (label: string | null, where: string) => {
    const chip = race.getByRole("button", { name: "Clear actor filter" });
    assert.equal(await chip.count(), label ? 1 : 0, `${where}: ${label ?? "no"} label`);
    if (label) assert.match(await chip.locator("..").innerText(), new RegExp(`^${label}\\s+only`), where);
    const names = new Set((await rows(race).allInnerTexts()).map((t) => t.trim().split(/\s/)[0]));
    if (label) assert.deepEqual([...names], [label], `${where}: only ${label}'s rows`);
    else assert.ok(names.size > 1, `${where}: everyone's rows, not ${[...names]}`);
  };
  const failure = { status: 500, contentType: "application/json", body: '{"error":"disk full"}' };
  type Answer = (route: import("playwright").Route) => Promise<void>;
  /** Answer the next feed requests in turn; later ones reach the server. */
  const answer = (...answers: Answer[]) =>
    race.route(/\/activity\?/, (route) => (answers.length ? answers.shift()!(route) : route.continue()));
  const reset = () => race.unroute(/\/activity\?/);
  const slow: Answer = async (route) => { await Bun.sleep(700); await route.continue().catch(() => {}); };
  const fail: Answer = (route) => route.fulfill(failure);
  const failed = race.getByRole("alert").filter({ hasText: "Couldn't change the filter" });

  // max reads slowly, ada is chosen meanwhile and fails: still everyone's rows.
  await call(max, "POST", `/issues/${issue.vat.id}/comments`, { content: "race 1" });
  await rows(race).filter({ hasText: "“race 1”" }).waitFor({ timeout: 15_000 });
  await answer(slow, fail);
  await actor(race, "max").click();
  await agree(null, "while max's rows are on the way");
  await actor(race, "ada").first().click();
  await failed.waitFor();
  await Bun.sleep(900);
  await agree(null, "after both");
  assert.equal(await race.locator("#activity-actors button[aria-pressed=true]").count(), 0, "nobody is chosen");
  await reset();

  // With max shown, a failed change keeps max, even over a Load more in flight.
  await actor(race, "max").click();
  await race.getByRole("button", { name: "Clear actor filter" }).waitFor();
  await agree("max", "max chosen");
  await answer(slow, fail);
  await more(race).click();
  await actor(race, "system").click();
  await failed.waitFor();
  await Bun.sleep(900);
  await agree("max", "a failed change during Load more");
  await reset();
  await loadAll(race);
  await agree("max", "Load more after the failure");
  assert.equal(await rows(race).count(), await shown(race), "nothing was skipped");

  // A refresh of max's rows is in flight when system is chosen and fails: the
  // label holds, and the entry that refresh was bringing still arrives.
  await answer(slow, fail);
  const refreshing = race.waitForRequest(/\/activity\?.*offset=0/);
  await call(max, "POST", `/issues/${issue.vat.id}/comments`, { content: "race 2" });
  await refreshing;
  await actor(race, "system").click();
  await failed.waitFor();
  await rows(race).filter({ hasText: "“race 2”" }).waitFor({ timeout: 15_000 });
  await agree("max", "a failed change during a refresh");
  assert.equal(await rows(race).count(), await shown(race), "the refresh was not lost");

  // The same with a change that works: the late refresh must not mix in.
  await reset();
  await answer(slow);
  const late = race.waitForRequest(/\/activity\?.*offset=0/);
  await call(max, "POST", `/issues/${issue.vat.id}/comments`, { content: "race 3" });
  await late;
  await actor(race, "system").click();
  await rows(race).filter({ hasText: "created the project" }).waitFor();
  await Bun.sleep(900);
  await agree("system", "a refresh of max's rows landing after the change");
  await race.close();

  // Signed out, on a phone: the counts leave out what the reader cannot see.
  const visitor = await open(`/${P}/activity`, false, { width: 390, height: 844 });
  await rows(visitor).first().waitFor();
  await visitor.getByRole("button", { name: /^Actors/ }).click();
  await actor(visitor, "system").click();
  await rows(visitor).filter({ hasText: "created the project" }).waitFor();
  await visitor.getByRole("button", { name: /^Actors/ }).click();
  assert.equal(await rows(visitor).count(), await shown(visitor), "the visitor's count matches their rows");
  assert.equal(await rows(visitor).filter({ hasText: "to the project as" }).count(), 0, "membership stays with members");
  await visitor.close();

  console.log("project-activity: ok");
} finally {
  await browser.close();
  await f.stop();
  rmSync(scratch, { recursive: true, force: true });
}
