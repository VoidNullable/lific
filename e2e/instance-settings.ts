#!/usr/bin/env bun
/**
 * Instance settings against a real server (dock-fixture.ts), with real
 * clicks, touch and keys:
 *
 *   sections   all five are in the index at every width; links open theirs
 *   access     opening sign-ups and skipping web sign-in send nothing until
 *              acknowledged and confirmed, and keep showing the stored value
 *   password   a sign-in older than 15 minutes asks beside the change, then
 *              finishes that change; wrong password and Cancel change nothing
 *   members    labelled menu, confirmation in place, the last-admin refusal
 *   failures   a refused or lost save never looks saved
 *   others     non-admins, long names, a long roster, archived projects
 *
 * Run: cd e2e && LIFIC_BIN=../target/debug/lific bun instance-settings.ts
 * INSTANCE_SHOTS=<dir> also writes screenshots of the open states.
 */
import { chromium, type BrowserContext, type Locator, type Page } from "playwright";
import { Database } from "bun:sqlite";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { PASSWORD, startFixture } from "./dock-fixture";

const BIN = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const SHOTS = process.env.INSTANCE_SHOTS;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const scratch = mkdtempSync(join(tmpdir(), "is-"));
const LONG = "Maximiliana Featherstonehaugh-Cholmondeley of the Payments Reconciliation and Refunds Working Group";
const errors: string[] = [];
const watchdog = setTimeout(() => { console.error("instance-settings exceeded 400 seconds"); process.exit(2); }, 400_000);

const f = await startFixture(BIN, scratch);
const db = new Database(join(scratch, "dock-quality.db"));
db.run("PRAGMA busy_timeout = 5000");
const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });

const stored = () =>
  db.query("SELECT allow_signup, web_auto_login, instance_name, login_message, signup_email_domains, session_lifetime_days FROM instance_settings").get() as Record<string, unknown>;
const person = (name: string) => db.query("SELECT id, is_admin, is_active FROM users WHERE username = ?").get(name) as { id: number; is_admin: number; is_active: number } | null;
/** Every session now counts as signed in an hour ago. */
const age = () => db.run("UPDATE sessions SET created_at = datetime('now', '-1 hour')");
const renew = () => db.run("UPDATE sessions SET created_at = datetime('now')");

async function login(identity: string) {
  const res = await fetch(`${f.base}/api/auth/login`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ identity, password: PASSWORD }) });
  assert.equal(res.status, 200, await res.clone().text());
  return res.headers.getSetCookie().map((c) => c.match(/^lific_token=([^;]+)/)?.[1]).find(Boolean)!;
}

interface Opened { page: Page; context: BrowserContext; writes: string[] }
async function open(size: { width: number; height: number; touch?: boolean; dark?: boolean; large?: boolean }, path = "/settings/instance", identity = "ada"): Promise<Opened> {
  const context = await browser.newContext({
    viewport: { width: size.width, height: size.height },
    isMobile: !!size.touch && size.width < 768,
    hasTouch: !!size.touch,
    colorScheme: size.dark ? "dark" : "light",
    reducedMotion: "reduce",
    serviceWorkers: "block",
  });
  await context.addInitScript((large) => { if (large) localStorage.setItem("lific_font_scale", "lg"); }, !!size.large);
  await context.addCookies([{ name: "lific_token", value: await login(identity), url: f.base, httpOnly: true, sameSite: "Lax" }]);
  await context.route("https://fonts.g*.com/**", (route) => route.abort());
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (e) => errors.push(String(e)));
  const writes: string[] = [];
  page.on("request", (r) => {
    const url = new URL(r.url());
    if (r.method() !== "GET" && /^\/api\/(instance|users|auth\/me\/refresh|archived)/.test(url.pathname)) writes.push(`${r.method()} ${url.pathname.slice(4)} ${/refresh/.test(url.pathname) ? "" : (r.postData() ?? "")}`.trim());
  });
  await page.goto(`${f.base}/#${path}`);
  await page.locator("main").getByRole("heading", { level: 1 }).filter({ hasText: /Instance|Admins only/ }).waitFor();
  return { page, context, writes };
}

const row = (page: Page, field: string) => page.locator(`[data-setting="${field}"]`);
const member = (page: Page, name: string) => page.locator(`[data-member="${person(name)!.id}"]`);
const prompt = (page: Page) => page.locator("[data-reauth]");
const focused = (at: Locator) => at.evaluate((el) => el === document.activeElement);
async function until(what: string, check: () => unknown) {
  const deadline = Date.now() + 8000;
  while (!(await check())) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for: ${what}`);
    await Bun.sleep(30);
  }
}
const pressed = async (at: Locator, name: string) => (await at.getByRole("button", { name, exact: true }).first().getAttribute("aria-pressed")) === "true";
async function shot(page: Page, name: string) {
  if (SHOTS) await page.screenshot({ path: join(SHOTS, `${name}.png`), caret: "hide" });
}
/** Whole and uncovered, so neither the section picker nor the dock hides it. */
async function readable(at: Locator, what: string) {
  await until(`${what} on screen and uncovered`, () => at.evaluate((el) => {
    const r = el.getBoundingClientRect();
    return [r.top + 1, r.bottom - 1].every((y) => el.contains(document.elementFromPoint(r.left + r.width / 2, y)));
  }));
}
/** Full-size targets on touch. The checkbox counts with its label. */
async function tappable(at: Locator, what: string) {
  const small = await at.evaluate((el) => [...el.querySelectorAll<HTMLElement>("button, input:not([type=checkbox]), label:has([type=checkbox])")]
    .filter((c) => c.getClientRects().length && !c.classList.contains("touch-target") && c.getBoundingClientRect().height < 40)
    .map((c) => `${c.innerText || c.id} ${c.getBoundingClientRect().height}`));
  assert.deepEqual(small, [], `${what} has small touch targets`);
}
async function noSideways(page: Page, what: string) {
  const wide = await page.evaluate(() => [document.scrollingElement!, ...document.querySelectorAll("main, main *")]
    .filter((el) => el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX) && el.tagName !== "TEXTAREA" && el.tagName !== "INPUT").map((el) => el.className));
  assert.deepEqual(wide, [], `${what} scrolls sideways`);
}
async function chooseAction(page: Page, name: string, action: string, how: "click" | "tap" = "click") {
  const trigger = member(page, name).getByRole("button", { name: /^Actions for/ });
  await trigger.scrollIntoViewIfNeeded();
  await trigger[how]();
  await page.getByRole("menuitem", { name: action })[how]();
}

const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844, touch: true, dark: true };
const SMALL = { width: 320, height: 640, touch: true, large: true };
const TABLET = { width: 820, height: 600, touch: true, dark: true };
const SECTIONS = ["General", "Sign-in", "Members", "Webhooks", "Archived projects"];
const inView = (page: Page, id: string) => page.evaluate((id) => {
  const r = document.getElementById(`settings-${id}-heading`)!.getBoundingClientRect();
  const hit = document.elementFromPoint(r.left + 4, r.top + r.height / 2);
  return r.top >= 0 && r.bottom <= innerHeight && !!hit?.closest(`#settings-${id}`);
}, id);

const tests: [string, () => Promise<void>][] = [
  ["every section is one step away at every width, and links open theirs", async () => {
    for (const size of [DESKTOP, PHONE, SMALL, TABLET]) {
      const { page, context } = await open(size);
      const nav = page.getByRole("navigation", { name: "Settings sections" });
      const select = nav.getByRole("combobox");
      if (await select.isVisible()) {
        assert.deepEqual((await select.locator("option").allTextContents()).map((s) => s.trim()), SECTIONS);
        await select.selectOption("archived");
      } else {
        assert.deepEqual((await nav.getByRole("button").allTextContents()).map((s) => s.trim()), SECTIONS);
        await nav.getByRole("button", { name: "Archived projects" }).click();
      }
      await until(`archived in view at ${size.width}`, () => inView(page, "archived"));
      await noSideways(page, `the page at ${size.width}`);
      for (const field of ["allow_signup", "web_auto_login"]) {
        const spills = await row(page, field).getByRole("group").first().evaluate((group) => {
          const box = group.getBoundingClientRect();
          const buttons = [...group.querySelectorAll("button")];
          const rects = buttons.map((b) => b.getBoundingClientRect());
          if (rects.some((r) => r.left < box.left || r.right > box.right + 0.5) || buttons.some((b) => b.scrollWidth > b.clientWidth)) return "a choice leaves its control";
          // Side by side or stacked, the two line up.
          const [a, b] = rects;
          const beside = Math.abs(a.top - b.top) < 1 && Math.abs(a.height - b.height) < 1;
          const stacked = Math.abs(a.left - b.left) < 1 && Math.abs(a.width - b.width) < 1;
          return beside || stacked ? null : "the choices do not line up";
        });
        assert.equal(spills, null, `${field} at ${size.width}`);
      }
      await context.close();
      for (const [query, id] of [["tab=webhooks", "webhooks"], ["section=webhooks", "webhooks"], ["section=archived", "archived"]]) {
        const linked = await open(size, `/settings/instance?${query}`);
        await linked.page.getByRole("heading", { name: "Recent deliveries" }).waitFor();
        await until(`?${query} in view at ${size.width}`, () => inView(linked.page, id));
        // The same address with another section, without a reload.
        await linked.page.evaluate(() => { location.hash = "/settings/instance?section=members"; });
        await until("members in view", () => inView(linked.page, "members"));
        await linked.context.close();
      }
    }
  }],

  ["opening sign-ups and skipping sign-in wait for a confirmation", async () => {
    db.run("UPDATE instance_settings SET allow_signup = 0, web_auto_login = 0, signup_email_domains = 'example.com'");
    for (const [field, option, action, box] of [
      ["allow_signup", "Open", "Open sign-ups", /I want people/],
      ["web_auto_login", "Skip web sign-in", "Skip web sign-in", /Only people I trust/],
    ] as const) {
      const safe = field === "allow_signup" ? "Closed" : "Require sign-in";
      for (const size of [DESKTOP, PHONE, SMALL, TABLET]) {
        const { page, context, writes } = await open(size);
        const at = row(page, field);
        const press = (l: Locator) => (size.touch ? l.tap() : l.click());
        const choice = at.locator(`#instance-${field}`);
        await choice.scrollIntoViewIfNeeded();
        await press(choice);
        const confirm = at.getByRole("button", { name: action, exact: true }).last();
        await at.getByRole("checkbox", { name: box }).waitFor();
        assert(await focused(at.getByRole("checkbox")), "the acknowledgement takes focus");
        assert(await confirm.isDisabled(), "cannot confirm before acknowledging");
        assert(await pressed(at, safe), "the stored value stays pressed");
        await noSideways(page, `${field} at ${size.width}`);
        await readable(at.getByText(/^Anyone who can reach this site will/), "the effect");
        if (size.touch) await tappable(at, field);
        await shot(page, `${field}-${size.width}`);

        await press(at.getByRole("button", { name: "Cancel" }));
        await until("focus back on the option after Cancel", () => focused(choice));
        await choice.press("Enter");
        await at.getByRole("checkbox").press("Space");
        assert(await confirm.isEnabled());
        await page.keyboard.press("Escape");
        await until("focus back on the option after Escape", () => focused(choice));
        assert.equal(await at.getByRole("checkbox").count(), 0);
        assert(await pressed(at, safe));
        await page.waitForTimeout(100);
        assert.deepEqual(writes, [], "nothing is sent before confirming");

        await press(choice);
        await press(at.getByRole("checkbox"));
        await press(confirm);
        await until("saved", () => stored()[field] === 1);
        await until("the option is pressed", () => pressed(at, option));
        await until("focus on the chosen option", () => focused(choice));
        assert.equal(writes.length, 1);
        if (field === "allow_signup") {
          const color = await choice.evaluate((el) => getComputedStyle(el).color);
          assert.equal(color, await at.locator("p").first().evaluate((el) => getComputedStyle(el).color), "Open uses the plain text color");
        }
        // The safe side needs no confirmation.
        await press(at.getByRole("button", { name: safe, exact: true }));
        await until("back to the safe value", () => stored()[field] === 0);
        await until("the safe option is pressed", () => pressed(at, safe));
        assert.equal(writes.length, 2);
        await context.close();
      }
    }
  }],

  ["a refused or lost access change is shown beside the control and not as saved", async () => {
    const { page, context, writes } = await open(DESKTOP);
    const at = row(page, "web_auto_login");
    const refusal = "single-user web auto-login cannot be enabled while a public URL is set. Anyone who can reach this instance would get an admin session without a password. Bind to 127.0.0.1 and remove the public URL first.";
    await page.route("**/api/instance/settings", (r) => (r.request().method() === "PATCH" ? r.fulfill({ status: 400, json: { error: refusal } }) : r.continue()));
    await at.locator("#instance-web_auto_login").click();
    await at.getByRole("checkbox").check();
    await at.getByRole("button", { name: "Skip web sign-in" }).last().click();
    await at.getByRole("alert").filter({ hasText: refusal }).waitFor();
    assert(await pressed(at, "Require sign-in"));
    await shot(page, "refused-1440");
    await at.getByRole("button", { name: "Cancel" }).click();
    assert.equal(await at.getByRole("alert").count(), 0);
    assert.equal(writes.length, 1);
    await page.unroute("**/api/instance/settings");

    // A lost request on a text field keeps what was typed, marked unsaved.
    await page.route("**/api/instance/settings", (r) => r.abort());
    const name = page.getByLabel("Name", { exact: true });
    await name.fill("Payments desk");
    await name.press("Enter");
    await row(page, "instance_name").getByRole("alert").filter({ hasText: "Not saved" }).waitFor();
    assert.equal(await name.inputValue(), "Payments desk");
    await page.unroute("**/api/instance/settings");
    await name.press("Enter");
    await row(page, "instance_name").getByText("Saved", { exact: true }).waitFor();
    assert.equal(stored().instance_name, "Payments desk");
    assert.equal(await row(page, "instance_name").getByRole("alert").count(), 0);

    // The server's own refusal of a value, then Escape back to the stored one.
    const days = page.getByLabel("Session lifetime");
    await days.fill("900");
    await days.press("Enter");
    await row(page, "session_lifetime_days").getByRole("alert").filter({ hasText: "between 1 and 365" }).waitFor();
    await days.press("Escape");
    assert.equal(await days.inputValue(), "30");
    assert.equal(await row(page, "session_lifetime_days").getByRole("alert").count(), 0);
    await context.close();
  }],

  ["an old sign-in asks for the password beside the change and then finishes it", async () => {
    for (const size of [DESKTOP, PHONE, SMALL]) {
      db.run("UPDATE instance_settings SET allow_signup = 0, web_auto_login = 0, instance_name = NULL, login_message = NULL");
      const { page, context, writes } = await open(size);
      age();
      const at = row(page, "allow_signup");
      await at.locator("#instance-allow_signup").click();
      await at.getByRole("checkbox").check();
      await at.getByRole("button", { name: "Open sign-ups" }).click();
      const ask = at.locator("[data-reauth]");
      await ask.waitFor();
      assert.equal(await prompt(page).count(), 1, "one prompt");
      const field = ask.getByLabel("Your current password");
      await until("the password field has focus", () => focused(field));
      assert(await pressed(at, "Closed"), "still shows the stored value");
      await noSideways(page, `the prompt at ${size.width}`);
      await readable(ask, "the password prompt");
      if (size.touch) await tappable(ask, "the password prompt");
      await shot(page, `password-${size.width}`);

      await field.fill("not the password");
      await field.press("Enter");
      await ask.getByRole("alert").waitFor();
      assert.equal(await field.inputValue(), "");
      assert.equal(stored().allow_signup, 0, "a wrong password changes nothing");
      await until("ready to retype", () => focused(field));

      // Escape on the first width, the button on the others.
      if (size === DESKTOP) await page.keyboard.press("Escape");
      else await ask.getByRole("button", { name: "Cancel" }).tap();
      await until("focus back on the option", () => focused(at.locator("#instance-allow_signup")));
      assert.equal(await prompt(page).count(), 0);
      const sent = writes.length;

      // Again, this time through, with a text edit joining the same prompt.
      await at.locator("#instance-allow_signup").click();
      await at.getByRole("checkbox").check();
      await at.getByRole("button", { name: "Open sign-ups" }).click();
      await ask.waitFor();
      const message = page.getByLabel("Sign-in message");
      await message.fill("Ask Ada for access");
      await message.blur();
      await row(page, "login_message").getByText("Waiting for your password").waitFor();
      assert.equal(await prompt(page).count(), 1);
      await field.fill(PASSWORD);
      await ask.getByRole("button", { name: "Confirm" }).click();
      await until("both saved", () => stored().allow_signup === 1 && stored().login_message === "Ask Ada for access");
      await until("the option is pressed", () => pressed(at, "Open"));
      assert.equal(await prompt(page).count(), 0);
      await until("focus on the option", () => focused(at.locator("#instance-allow_signup")));
      assert(writes.length > sent);
      await context.close();
    }
  }],

  ["a waiting text field is put back by Cancel, and undoing it drops the prompt", async () => {
    db.run("UPDATE instance_settings SET instance_name = 'Stored name', web_auto_login = 0");
    const { page, context } = await open(DESKTOP);
    age();
    const name = page.getByLabel("Name", { exact: true });
    await name.fill("Typed name");
    // Leaving for the next field must not pull focus back to the prompt.
    await name.press("Tab");
    await row(page, "instance_name").locator("[data-reauth]").waitFor();
    assert(await focused(page.getByLabel("Sign-in message")), "typing elsewhere keeps focus");
    await prompt(page).getByRole("button", { name: "Cancel" }).click();
    assert.equal(await name.inputValue(), "Stored name");

    await name.fill("Typed again");
    await name.press("Enter");
    await prompt(page).waitFor();
    // A sign-in choice brings the prompt to its own row, holding both.
    const at = row(page, "web_auto_login");
    await at.locator("#instance-web_auto_login").click();
    await at.getByRole("checkbox").check();
    await at.getByRole("button", { name: "Skip web sign-in" }).last().click();
    await at.locator("[data-reauth]").filter({ hasText: "single-user mode" }).waitFor();
    assert.equal(await prompt(page).count(), 1);
    // Choosing the stored side withdraws that change and keeps the other.
    await at.getByRole("button", { name: "Require sign-in" }).click();
    await row(page, "instance_name").locator("[data-reauth]").waitFor();
    await name.fill("Stored name");
    await name.press("Enter");
    await until("the prompt closes", async () => (await prompt(page).count()) === 0);
    assert.equal(stored().instance_name, "Stored name");
    assert.equal(stored().web_auto_login, 0);
    await context.close();
    renew();
  }],

  ["a passwordless instance refreshes an old sign-in without asking", async () => {
    db.run("UPDATE instance_settings SET web_auto_login = 1, instance_name = NULL");
    const { page, context } = await open(DESKTOP);
    age();
    const name = page.getByLabel("Name", { exact: true });
    await name.fill("No prompt");
    await name.press("Enter");
    await until("saved", () => stored().instance_name === "No prompt");
    assert.equal(await prompt(page).count(), 0);
    // Turning it off is immediate, and from then on the password is asked for.
    await row(page, "web_auto_login").getByRole("button", { name: "Require sign-in" }).click();
    await until("off", () => stored().web_auto_login === 0);
    await page.waitForTimeout(200);
    age();
    await name.fill("Asks now");
    await name.press("Enter");
    await prompt(page).waitFor();
    assert.equal(await prompt(page).getByText("automatically did not work").count(), 0);
    await context.close();
    renew();
  }],

  ["member actions are labelled, confirm in place and report refusals", async () => {
    db.run("UPDATE users SET display_name = ? WHERE username = 'max'", [LONG]);
    for (const size of [DESKTOP, PHONE, SMALL, TABLET]) {
      const how = size.touch ? "tap" as const : "click" as const;
      const { page, context, writes } = await open(size, "/settings/instance?section=members");
      const max = member(page, "max");
      const trigger = max.getByRole("button", { name: /^Actions for/ });
      assert.equal(await member(page, "ada").getByRole("button").count(), 0, "no actions on your own row");
      await trigger.scrollIntoViewIfNeeded();
      await trigger[how]();
      assert.deepEqual((await page.getByRole("menuitem").allInnerTexts()).map((s) => s.trim()), ["Make admin", "Deactivate account"]);
      await shot(page, `menu-${size.width}`);
      await page.keyboard.press("Escape");
      await until("focus back on the menu button", () => focused(trigger));

      await chooseAction(page, "max", "Make admin", how);
      await max.getByText("read and change every project").waitFor();
      await noSideways(page, `promotion at ${size.width}`);
      await readable(max.getByRole("group"), "the promotion question");
      if (size.touch) await tappable(max, "the promotion question");
      await shot(page, `promote-${size.width}`);
      await page.keyboard.press("Escape");
      await until("closed by Escape", () => focused(trigger));
      await chooseAction(page, "max", "Make admin", how);
      await max.getByRole("button", { name: "Cancel" })[how]();
      await until("closed by Cancel", () => focused(trigger));
      assert.deepEqual(writes, [], "nothing is sent before confirming");

      // Old sign-in: the prompt opens on the row and finishes the promotion.
      age();
      await chooseAction(page, "max", "Make admin", how);
      await max.getByRole("button", { name: "Make admin" })[how]();
      const field = max.locator("[data-reauth]").getByLabel("Your current password");
      await until("password focus", () => focused(field));
      assert.equal(person("max")!.is_admin, 0);
      await shot(page, `promote-password-${size.width}`);
      assert(await page.getByLabel("Name", { exact: true }).isDisabled(), "settings cannot replace this prompt");
      await field.fill(PASSWORD);
      await field.press("Enter");
      await until("promoted", () => person("max")!.is_admin === 1);
      await max.getByText("Admin", { exact: true }).waitFor();
      await until("focus on the menu button", () => focused(trigger));

      // Taking access away never asks for the password.
      age();
      const before = writes.length;
      await chooseAction(page, "max", "Deactivate account", how);
      await max.getByText("signed out everywhere").waitFor();
      await shot(page, `deactivate-${size.width}`);
      assert.equal(writes.length, before);
      await max.getByRole("button", { name: "Deactivate", exact: true })[how]();
      await max.getByText("Deactivated", { exact: true }).waitFor();
      assert.equal(await prompt(page).count(), 0);
      await chooseAction(page, "max", "Restore account", how);
      await max.locator("[data-reauth]").getByLabel("Your current password").fill(PASSWORD);
      await max.locator("[data-reauth]").getByRole("button", { name: "Confirm" })[how]();
      await until("restored", () => person("max")!.is_active === 1);

      // The server's own last-admin refusal, by aiming the request at the
      // only admin left.
      const others = db.query("SELECT id FROM users WHERE is_admin = 1 AND is_bot = 0 AND username <> 'ada'").all() as { id: number }[];
      const ada = person("ada")!.id;
      await page.route("**/api/users/*/demote", async (r) => {
        for (const o of others) db.run("UPDATE users SET is_admin = 0 WHERE id = ?", [o.id]);
        const response = await r.fetch({ url: `${f.base}/api/users/${ada}/demote` });
        for (const o of others) db.run("UPDATE users SET is_admin = 1 WHERE id = ?", [o.id]);
        await r.fulfill({ response });
      });
      await chooseAction(page, "max", "Remove admin", how);
      await max.getByRole("button", { name: "Remove admin" })[how]();
      await max.getByRole("alert").filter({ hasText: "cannot demote the last instance admin" }).waitFor();
      await max.getByText("Admin", { exact: true }).waitFor();
      await shot(page, `last-admin-${size.width}`);
      await page.unroute("**/api/users/*/demote");
      await chooseAction(page, "max", "Remove admin", how);
      await max.getByRole("button", { name: "Remove admin" })[how]();
      await until("demoted", () => person("max")!.is_admin === 0);
      await context.close();
      renew();
    }
  }],

  ["creating an account, with an old sign-in and with a refusal", async () => {
    const { page, context } = await open(DESKTOP);
    age();
    const at = row(page, "create");
    await at.getByLabel("Username").fill("nora");
    await at.getByLabel("Password", { exact: true }).fill("nora-password-123");
    await at.getByLabel("Password", { exact: true }).press("Enter");
    await at.locator("[data-reauth]").filter({ hasText: "create @nora" }).waitFor();
    assert.equal(person("nora"), null);
    await at.getByLabel("Your current password").fill(PASSWORD);
    await at.getByRole("button", { name: "Confirm" }).click();
    await at.getByText("Created @nora").waitFor();
    await member(page, "nora").waitFor();
    await at.getByLabel("Username").fill("nora");
    await at.getByLabel("Password", { exact: true }).fill("nora-password-123");
    await at.getByRole("button", { name: "Create account" }).click();
    await at.getByRole("alert").filter({ hasText: "Not created" }).waitFor();
    assert.equal(await at.getByLabel("Username").inputValue(), "nora", "a refused account keeps the form");
    await context.close();
  }],

  ["the whole confirmation works from the keyboard", async () => {
    db.run("UPDATE instance_settings SET allow_signup = 0");
    const { page, context } = await open(DESKTOP);
    await page.getByLabel("Sign-in message").focus();
    const at = row(page, "allow_signup");
    for (let i = 0; i < 6 && !(await focused(at.locator("#instance-allow_signup"))); i++) await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await until("checkbox focus", () => focused(at.getByRole("checkbox")));
    for (const key of ["Space", "Tab", "Enter"]) await page.keyboard.press(key);
    await until("saved", () => stored().allow_signup === 1);
    const trigger = member(page, "max").getByRole("button", { name: /^Actions for/ });
    // Scrolling closes a menu, so let the jump to the row finish first.
    await trigger.focus();
    await page.waitForTimeout(150);
    await page.keyboard.press("Enter");
    await until("the first item has focus", () => focused(page.getByRole("menuitem", { name: "Make admin" })));
    await page.keyboard.press("ArrowDown");
    await until("the second item has focus", () => focused(page.getByRole("menuitem", { name: "Deactivate account" })));
    await page.keyboard.press("Enter");
    await member(page, "max").getByText("signed out everywhere").waitFor();
    for (const key of ["Tab", "Tab", "Enter"]) await page.keyboard.press(key);
    await until("cancelled", () => focused(trigger));
    assert.equal(person("max")!.is_active, 1);
    await context.close();
  }],

  ["a long roster stays usable and archived projects come back", async () => {
    const insert = db.prepare("INSERT INTO users (username, email, password_hash, display_name) VALUES (?, ?, 'x', ?)");
    db.transaction(() => { for (let i = 0; i < 150; i++) insert.run(`person${i}`, `person${i}@example.test`, i % 10 ? `Person ${i}` : `${LONG} ${i}`); })();
    const map = db.query("SELECT id FROM projects WHERE identifier = 'MAP'").get() as { id: number };
    const archived = await fetch(`${f.base}/api/projects/${map.id}/archive`, { method: "POST", headers: { Authorization: `Bearer ${await login("ada")}` } });
    assert(archived.ok, await archived.text());
    for (const size of [DESKTOP, SMALL]) {
      const { page, context } = await open(size, "/settings/instance?section=archived");
      await page.getByRole("heading", { name: "Recent deliveries" }).waitFor();
      await until("archived in view under a long roster", () => inView(page, "archived"));
      await noSideways(page, `the long roster at ${size.width}`);
      await shot(page, `archived-${size.width}`);
      await chooseAction(page, "person149", "Deactivate account");
      await member(page, "person149").getByRole("button", { name: "Cancel" }).waitFor();
      const box = (await member(page, "person149").getByRole("group").boundingBox())!;
      assert(box.y >= 0 && box.y + box.height <= size.height, "the question is on screen");
      await shot(page, `long-${size.width}`);
      await context.close();
    }
    const { page, context } = await open(DESKTOP, "/settings/instance?section=archived");
    await page.locator("#settings-archived").getByRole("button", { name: "Unarchive" }).click();
    await page.locator("#settings-archived").getByText("No archived projects.").waitFor();
    assert(db.query("SELECT id FROM projects WHERE identifier = 'MAP'").get());
    await context.close();
  }],

  ["a non-admin sees who to ask, and a failed load can be retried", async () => {
    for (const size of [DESKTOP, SMALL]) {
      const { page, context } = await open(size, "/settings/instance", "max");
      await page.getByText("Admins only").waitFor();
      assert.equal(await page.locator("[data-setting], [data-member], [data-settings-nav]").count(), 0);
      await noSideways(page, `the refusal at ${size.width}`);
      await shot(page, `member-${size.width}`);
      await page.getByRole("button", { name: "Back to account" }).click();
      await page.waitForURL(/#\/settings$/);
      await context.close();
    }
    const { page, context } = await open(DESKTOP);
    await page.route("**/api/instance/settings", (r) => r.fulfill({ status: 500, json: { error: "internal error" } }));
    await page.reload();
    await page.getByText("Couldn't load instance settings").waitFor();
    await page.unroute("**/api/instance/settings");
    await page.getByRole("button", { name: "Try again" }).click();
    await page.getByLabel("Name", { exact: true }).waitFor();
    await context.close();
  }],
];

tests.push(
  ["whatever happens while the password is checked, the page and the server agree", async () => {
    // Hold the password check, or the save after it, until released.
    async function gate(page: Page, url: string, method: string) {
      let release!: () => void;
      let arrived = false;
      const open = new Promise<void>((r) => { release = r; });
      await page.route(url, async (r) => {
        if (r.request().method() === method) { arrived = true; await open; }
        await r.continue().catch(() => {});
      });
      return { release, reached: () => until(`${method} ${url}`, () => arrived) };
    }
    const CHECK = "**/api/auth/me/refresh", SAVE = "**/api/instance/settings";
    type Undo = "escape" | "cancel" | "back" | "leave";
    const patches = (writes: string[]) => writes.filter((w) => !w.includes("refresh")).length;
    const nav = async (page: Page, path: string) => page.evaluate((p) => { location.hash = p; }, path);
    const comeBack = async (page: Page) => {
      await nav(page, "/settings/instance");
      await page.getByLabel("Name", { exact: true }).waitFor();
    };

    // Before anything was sent, every way out means nothing is saved.
    for (const field of ["instance_name", "allow_signup", "web_auto_login"] as const) {
      for (const how of ["escape", "cancel", "back", "leave"] as Undo[]) {
        db.run("UPDATE instance_settings SET instance_name = 'Stored', allow_signup = 0, web_auto_login = 0");
        const { page, context, writes } = await open(DESKTOP);
        age();
        const at = row(page, field);
        const name = page.getByLabel("Name", { exact: true });
        if (field === "instance_name") {
          await name.fill("Changed");
          await name.press("Enter");
        } else {
          await at.locator(`#instance-${field}`).click();
          await at.getByRole("checkbox").check();
          await at.getByRole("button", { name: /Open sign-ups|Skip web sign-in/ }).last().click();
        }
        await prompt(page).waitFor();
        const check = await gate(page, CHECK, "POST");
        await prompt(page).getByLabel("Your current password").fill(PASSWORD);
        await prompt(page).getByRole("button", { name: "Confirm" }).click();
        await check.reached();
        const before = patches(writes);
        if (how === "escape") await page.keyboard.press("Escape");
        else if (how === "cancel") await prompt(page).getByRole("button", { name: "Cancel" }).click();
        else if (how === "leave") await nav(page, "/PAY/issues");
        else if (field === "instance_name") { await name.fill("Stored"); await name.press("Enter"); }
        else await at.getByRole("button", { name: /Closed|Require sign-in/ }).click();
        if (how === "leave") await page.getByText("nothing was changed").waitFor();
        else await until(`${field} ${how}: the prompt closes`, async () => (await prompt(page).count()) === 0);
        check.release();
        await page.waitForTimeout(400);
        assert.equal(patches(writes), before, `${field} ${how} sends nothing`);
        if (how === "leave") await comeBack(page);
        const now = stored();
        assert.deepEqual([now.instance_name, now.allow_signup, now.web_auto_login], ["Stored", 0, 0], `${field} ${how}`);
        assert.equal(await name.inputValue(), "Stored");
        assert(await pressed(row(page, "allow_signup"), "Closed"));
        assert(await pressed(row(page, "web_auto_login"), "Require sign-in"));
        // The page still works, on the session that check renewed.
        await name.fill("After");
        await name.press("Enter");
        await until(`${field} ${how}: a later save`, () => stored().instance_name === "After");
        await context.close();
      }
    }

    // Once the save itself is on its way, undoing it saves the old value again.
    for (const field of ["instance_name", "allow_signup", "web_auto_login"] as const) {
      for (const how of ["back", "leave"] as Undo[]) {
        db.run("UPDATE instance_settings SET instance_name = 'Stored', allow_signup = 0, web_auto_login = 0");
        const { page, context } = await open(DESKTOP);
        age();
        const at = row(page, field);
        const name = page.getByLabel("Name", { exact: true });
        if (field === "instance_name") { await name.fill("Changed"); await name.press("Enter"); }
        else {
          await at.locator(`#instance-${field}`).click();
          await at.getByRole("checkbox").check();
          await at.getByRole("button", { name: /Open sign-ups|Skip web sign-in/ }).last().click();
        }
        await prompt(page).waitFor();
        const save = await gate(page, SAVE, "PATCH");
        await prompt(page).getByLabel("Your current password").fill(PASSWORD);
        await prompt(page).getByRole("button", { name: "Confirm" }).click();
        await save.reached();
        assert(await prompt(page).getByRole("button", { name: "Cancel" }).isDisabled(), "a sent change cannot be cancelled");
        if (how === "leave") {
          await nav(page, "/PAY/issues");
          await page.getByText("Retrying a refund after a timeout").first().waitFor();
          await nav(page, "/settings/instance");
          await page.waitForTimeout(200);
        } else if (field === "instance_name") { await name.fill("Stored"); await name.press("Enter"); }
        else await at.getByRole("button", { name: /Closed|Require sign-in/ }).click();
        save.release();
        const landed = how === "leave";
        await name.waitFor();
        await page.waitForTimeout(400);
        const now = stored();
        const want = field === "instance_name" ? (landed ? "Changed" : "Stored") : landed ? 1 : 0;
        assert.equal(now[field], want, `${field} ${how} while saving`);
        assert.equal(await name.inputValue(), now.instance_name);
        assert.equal(await pressed(row(page, "allow_signup"), "Open"), now.allow_signup === 1);
        assert.equal(await pressed(row(page, "web_auto_login"), "Skip web sign-in"), now.web_auto_login === 1);
        assert.equal(await prompt(page).count(), 0);
        await context.close();
      }
    }

    // Members: making an admin, restoring and creating.
    for (const action of ["promote", "restore", "create"] as const) {
      for (const how of ["escape", "cancel", "back", "leave"] as Undo[]) {
        if (how === "back" && action !== "promote") continue;
        db.run("UPDATE users SET is_admin = 0, is_active = ? WHERE username = 'max'", [action === "restore" ? 0 : 1]);
        db.run("UPDATE instance_settings SET web_auto_login = 0");
        const { page, context, writes } = await open(DESKTOP);
        age();
        if (action === "create") {
          await row(page, "create").getByLabel("Username").fill("ghost");
          await row(page, "create").getByLabel("Password", { exact: true }).fill("ghost-password-123");
          await row(page, "create").getByRole("button", { name: "Create account" }).click();
        } else {
          await chooseAction(page, "max", action === "promote" ? "Make admin" : "Restore account");
          if (action === "promote") await member(page, "max").getByRole("button", { name: "Make admin" }).click();
        }
        await prompt(page).waitFor();
        const check = await gate(page, CHECK, "POST");
        await prompt(page).getByLabel("Your current password").fill(PASSWORD);
        await prompt(page).getByRole("button", { name: "Confirm" }).click();
        await check.reached();
        const before = patches(writes);
        if (how === "escape") await page.keyboard.press("Escape");
        else if (how === "cancel") await prompt(page).getByRole("button", { name: "Cancel" }).click();
        else if (how === "leave") await nav(page, "/PAY/issues");
        else {
          await chooseAction(page, "max", "Deactivate account");
          await member(page, "max").getByRole("button", { name: "Deactivate", exact: true }).click();
        }
        await until(`${action} ${how}: the prompt closes`, async () => (await prompt(page).count()) === 0);
        check.release();
        await page.waitForTimeout(400);
        assert.equal(patches(writes), before + (how === "back" ? 1 : 0), `${action} ${how}`);
        if (how === "leave") await comeBack(page);
        assert.equal(person("ghost"), null);
        const active = action === "restore" || how === "back" ? 0 : 1;
        assert.deepEqual([person("max")!.is_admin, person("max")!.is_active], [0, active], `${action} ${how}`);
        assert.equal(await member(page, "max").getByText("Admin", { exact: true }).count(), 0);
        assert.equal(await member(page, "max").getByText("Deactivated", { exact: true }).count(), 1 - active);
        await context.close();
      }
    }

    // Deactivating someone while their promotion is being saved: both land,
    // and the row ends on the last one.
    db.run("UPDATE users SET is_admin = 0, is_active = 1 WHERE username = 'max'");
    const { page, context } = await open(DESKTOP);
    age();
    await chooseAction(page, "max", "Make admin");
    await member(page, "max").getByRole("button", { name: "Make admin" }).click();
    await prompt(page).waitFor();
    const save = await gate(page, "**/api/users/*/promote", "POST");
    await prompt(page).getByLabel("Your current password").fill(PASSWORD);
    await prompt(page).getByRole("button", { name: "Confirm" }).click();
    await save.reached();
    await chooseAction(page, "max", "Deactivate account");
    await member(page, "max").getByRole("button", { name: "Deactivate", exact: true }).click();
    await page.waitForTimeout(200);
    assert.equal(person("max")!.is_active, 1, "waits for the promotion");
    save.release();
    await until("both landed", () => person("max")!.is_admin === 1 && person("max")!.is_active === 0);
    await member(page, "max").getByText("Deactivated", { exact: true }).waitFor();
    await member(page, "max").getByText("Admin", { exact: true }).waitFor();
    await context.close();
    db.run("UPDATE users SET is_admin = 0, is_active = 1 WHERE username = 'max'");
    renew();
  }],

  ["the last admin and your own account are protected", async () => {
    db.run("UPDATE users SET is_admin = 1, is_active = 1 WHERE username = 'max'");
    const others = db.query("SELECT id FROM users WHERE is_admin = 1 AND is_bot = 0 AND username <> 'ada'").all() as { id: number }[];
    const setOthers = (admin: number) => { for (const o of others) db.run("UPDATE users SET is_admin = ? WHERE id = ?", [admin, o.id]); };
    const ada = person("ada")!.id;
    const { page, context } = await open(DESKTOP);
    assert.equal(await member(page, "ada").getByRole("button").count(), 0, "no actions on your own row");
    for (const [path, menu, button, refusal] of [
      ["demote", "Remove admin", "Remove admin", "cannot demote the last instance admin"],
      ["deactivate", "Deactivate account", "Deactivate", "cannot deactivate the last instance admin"],
    ]) {
      // The server's own refusal, by aiming the request at the only admin left.
      await page.route(`**/api/users/*/${path}`, async (r) => {
        setOthers(0);
        const response = await r.fetch({ url: `${f.base}/api/users/${ada}/${path}` });
        setOthers(1);
        await r.fulfill({ response });
      });
      await chooseAction(page, "max", menu);
      await member(page, "max").getByRole("button", { name: button, exact: true }).click();
      await member(page, "max").getByRole("alert").filter({ hasText: refusal }).waitFor();
      await member(page, "max").getByText("Admin", { exact: true }).waitFor();
      assert.equal(await member(page, "max").getByText("Deactivated", { exact: true }).count(), 0);
      assert.deepEqual([person("ada")!.is_admin, person("ada")!.is_active], [1, 1]);
      await page.unroute(`**/api/users/*/${path}`);
    }

    // Someone else took your admin away: the next change is refused and the
    // page stops offering any.
    db.run("UPDATE users SET is_admin = 0 WHERE id = ?", [ada]);
    await chooseAction(page, "max", "Remove admin");
    await member(page, "max").getByRole("button", { name: "Remove admin" }).click();
    await page.getByText("Admins only").waitFor();
    assert.equal(person("max")!.is_admin, 1);
    db.run("UPDATE users SET is_admin = 1 WHERE id = ?", [ada]);
    await context.close();

    // Someone else deactivated you: nothing changes and the page says why.
    const gone = await open(DESKTOP);
    const max = await login("max");
    const res = await fetch(`${f.base}/api/users/${ada}/deactivate`, { method: "POST", headers: { Authorization: `Bearer ${max}` } });
    assert.equal(res.status, 200, await res.text());
    const before = stored().instance_name;
    const name = gone.page.getByLabel("Name", { exact: true });
    await name.fill("From a closed account");
    await name.press("Enter");
    await row(gone.page, "instance_name").getByRole("alert").filter({ hasText: "no longer signed in" }).waitFor();
    assert.equal(stored().instance_name, before);
    await gone.context.close();
    db.run("UPDATE users SET is_active = 1 WHERE id = ?", [ada]);
    db.run("UPDATE users SET is_admin = 0 WHERE username = 'max'");
  }],
);

const only = process.argv[2];
let failed = 0;
for (const [name, run] of tests) {
  if (only && !name.includes(only)) continue;
  try {
    await run();
    console.log(`ok   ${name}`);
  } catch (e) {
    failed++;
    console.error(`FAIL ${name}\n${e instanceof Error ? e.stack : e}`);
    for (const context of browser.contexts()) {
      for (const page of context.pages()) await page.screenshot({ path: join(process.env.E2E_SCREENSHOT_DIR ?? tmpdir(), "instance-settings-failure.png") }).catch(() => {});
      await context.close();
    }
    renew();
  }
}
if (errors.length) { failed++; console.error(`uncaught page errors:\n${errors.join("\n")}`); }
clearTimeout(watchdog);
await browser.close();
db.close();
await f.stop();
rmSync(scratch, { recursive: true, force: true });
console.log(failed ? `instance-settings: ${failed} failed` : "instance-settings: all passed");
process.exit(failed ? 1 : 0);
