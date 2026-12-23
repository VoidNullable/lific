#!/usr/bin/env bun
// Account and project settings: the section index they share, and the
// project settings that ask before they act. Binary: $LIFIC_BIN, else
// target/debug/lific. Set SETTINGS_SHOTS to a folder to keep screenshots.
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type Page } from "playwright";
import { PASSWORD, startFixture, type Fixture } from "./dock-fixture";

const bin = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const shots = process.env.SETTINGS_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const scratch = mkdtempSync(join(tmpdir(), "settings-"));
const PROJECT = ["general", "labels", "members", "sharing", "webhooks", "data", "danger"];
const ACCOUNT = ["profile", "appearance", "agents", "security"];

let f: Fixture | undefined;
let browser: Browser | undefined;
let max = 0;
const errors: string[] = [];

interface Options { width?: number; height?: number; scale?: string; theme?: "light" | "dark"; reduced?: boolean; token?: string }
async function open(path: string, o: Options = {}, before?: (page: Page) => Promise<void>) {
  const width = o.width ?? 390;
  const context = await browser!.newContext({
    viewport: { width, height: o.height ?? 844 },
    isMobile: width < 768, hasTouch: width < 1000,
    reducedMotion: o.reduced ? "reduce" : "no-preference",
    colorScheme: o.theme ?? "light", serviceWorkers: "block",
  });
  await context.addInitScript(({ scale, theme }) => {
    localStorage.setItem("lific_font_scale", scale);
    localStorage.setItem("lific_theme", theme);
  }, { scale: o.scale ?? "md", theme: o.theme ?? "light" });
  await context.addCookies([{ name: "lific_token", value: o.token ?? f!.token, url: f!.base, httpOnly: true, sameSite: "Lax" }]);
  await context.route(/fonts\.(googleapis|gstatic)\.com/, (r) => r.fulfill({ contentType: "text/css", body: "" }));
  const page = await context.newPage();
  page.setDefaultTimeout(15_000);
  page.on("pageerror", (e) => errors.push(`${path}: ${e.message}`));
  await before?.(page);
  await page.goto(`${f!.base}/#${path}`, { waitUntil: "networkidle" });
  await page.locator("[data-settings-nav]").waitFor();
  return page;
}

const shot = async (page: Page, name: string) => { if (shots) await page.screenshot({ path: join(shots, `${name}.png`), caret: "hide" }); };
const picker = (page: Page) => page.getByLabel("Go to section");
const rail = (page: Page) => page.locator("[data-settings-nav] ul");

/** What the index says is current, in whichever form is on show. */
const current = (page: Page) => page.evaluate(() => {
  const nav = document.querySelector("[data-settings-nav]")!;
  const select = nav.querySelector("select")!;
  if (select.getClientRects().length) return select.value;
  const on = [...nav.querySelectorAll("button")].findIndex((b) => b.hasAttribute("aria-current"));
  return select.options[on]?.value;
});

const place = (page: Page, id: string) => page.evaluate((id) => {
  const nav = document.querySelector<HTMLElement>("[data-settings-nav]")!;
  const root = nav.closest<HTMLElement>(".overflow-y-auto")!;
  const box = root.getBoundingClientRect();
  const heading = document.getElementById(`settings-${id}-heading`)!.getBoundingClientRect();
  const bar = getComputedStyle(nav).position === "sticky" ? nav.getBoundingClientRect() : null;
  return {
    heading: heading.top, headingEnd: heading.bottom, bottom: box.bottom, top: box.top,
    bar: bar && { top: bar.top, bottom: bar.bottom, left: bar.left, right: bar.right },
    left: box.left, right: box.left + root.clientWidth, scrollTop: root.scrollTop, end: root.scrollHeight - root.clientHeight,
    sideways: root.scrollWidth > root.clientWidth || document.documentElement.scrollWidth > innerWidth,
  };
}, id);

async function still(page: Page) {
  await page.evaluate(() => new Promise<void>((done) => {
    const root = document.querySelector("[data-settings-nav]")!.closest(".overflow-y-auto")!;
    let last = -1, same = 0;
    const tick = () => { same = root.scrollTop === last ? same + 1 : 0; last = root.scrollTop; if (same > 20) done(); else requestAnimationFrame(tick); };
    tick();
  }));
}

async function visibleSection(page: Page, id: string, note: string) {
  const p = await place(page, id);
  assert.equal(await current(page), id, `${note}: ${id} is current`);
  const clear = p.bar ? p.bar.bottom : p.top;
  assert.ok(p.heading >= clear + 8, `${note}: ${id} heading at ${p.heading} clears ${clear}`);
  assert.ok(p.headingEnd <= p.bottom, `${note}: ${id} heading is on screen`);
  if (p.scrollTop < p.end - 2) assert.ok(p.heading - clear <= 60, `${note}: ${id} sits at the top, ${p.heading - clear}px down`);
  if (p.bar) {
    assert.ok(Math.abs(p.bar.top - p.top) <= 1 || p.scrollTop === 0, `${note}: the bar is pinned`);
    assert.ok(p.bar.left <= p.left + 1 && p.bar.right >= p.right - 1, `${note}: the bar spans the page`);
  }
  assert.equal(p.sideways, false, `${note}: nothing scrolls sideways`);
}

/** A smooth scroll takes its time on a busy machine. It has arrived once the
 *  section is in place, and must then stay there. */
async function arrives(page: Page, id: string, note: string) {
  for (const end = Date.now() + 5000; ; await page.waitForTimeout(50)) {
    const ok = await visibleSection(page, id, note).then(() => true, () => false);
    if (ok || Date.now() > end) break;
  }
  await still(page);
  await visibleSection(page, id, note);
}

async function narrow(path: string, ids: string[], o: Options, note: string) {
  const page = await open(path, o);
  const select = picker(page);
  assert.deepEqual(await select.locator("option").evaluateAll((all) => all.map((x) => (x as HTMLOptionElement).value)), ids, `${note}: every section is offered`);
  const box = (await select.boundingBox())!;
  assert.ok(box.height >= 44, `${note}: the picker is ${box.height}px tall`);
  // From every section to every other one.
  for (const from of ids) for (const to of ids) {
    if (from === to) continue;
    await select.selectOption(from);
    await still(page);
    await select.selectOption(to);
    await arrives(page, to, `${note} from ${from}`);
  }
  await page.context().close();
}

/** Scrolling by hand visits every section, in order, and only forwards. */
async function readThrough(path: string, ids: string[], o: Options, note: string) {
  const page = await open(path, o);
  const seen = await page.evaluate(async () => {
    const nav = document.querySelector("[data-settings-nav]")!;
    const root = nav.closest(".overflow-y-auto")!;
    const select = nav.querySelector("select")!;
    const out: string[] = [];
    for (let y = 0; ; y += 40) {
      root.scrollTop = y;
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const on = [...nav.querySelectorAll("button")].findIndex((b) => b.hasAttribute("aria-current"));
      const id = select.options[on].value;
      if (select.value !== id) throw new Error(`picker says ${select.value}, column says ${id}`);
      if (out.at(-1) !== id) out.push(id);
      if (y > root.scrollHeight) return out;
    }
  });
  assert.deepEqual(seen, ids, `${note}: scrolling visits each section once`);
  await page.context().close();
}

async function motion() {
  for (const reduced of [false, true]) {
    const page = await open("/PAY/settings", { reduced });
    const trace = await page.evaluate(async () => {
      const nav = document.querySelector("[data-settings-nav]")!;
      const root = nav.closest(".overflow-y-auto")!;
      const select = nav.querySelector("select")!;
      const label = nav.querySelector("[data-current]")!;
      select.value = "danger";
      select.dispatchEvent(new Event("change", { bubbles: true }));
      const labels: string[] = [], tops: number[] = [];
      const start = performance.now();
      while (performance.now() - start < 1500) {
        await new Promise(requestAnimationFrame);
        labels.push(label.textContent!); tops.push(Math.round(root.scrollTop));
      }
      return { labels: [...new Set(labels.slice(1))], stops: new Set(tops).size };
    });
    assert.deepEqual(trace.labels, ["Danger zone"], "no other section flashes past");
    if (reduced) assert.ok(trace.stops <= 2, `reduced motion jumps (${trace.stops} positions)`);
    else assert.ok(trace.stops > 5, `the scroll is smooth (${trace.stops} positions)`);
    await page.context().close();
  }
  // Taking over mid-jump hands the index back to the reader.
  const page = await open("/PAY/settings", { width: 1440, height: 900 });
  await rail(page).getByRole("button", { name: "Danger zone" }).click();
  await page.mouse.move(900, 500);
  await page.mouse.wheel(0, -20_000);
  await still(page);
  await page.waitForTimeout(200);
  await page.mouse.wheel(0, -20_000);
  await still(page);
  await page.waitForTimeout(200);
  assert.equal((await place(page, "general")).scrollTop, 0, "the wheel wins over the jump");
  assert.equal(await current(page), "general");
  await page.context().close();
  console.log("ok  one label through a jump, reduced motion, interrupted jump");
}

async function deepLinks() {
  for (const [width, height, scale] of [[390, 844, "md"], [320, 640, "lg"], [1440, 900, "md"]] as const)
    for (const id of ["labels", "webhooks", "danger"]) {
      const page = await open(`/PAY/settings?section=${id}`, { width, height, scale });
      await page.waitForTimeout(400);
      await visibleSection(page, id, `?section=${id} at ${width}`);
      await page.context().close();
    }
  // Sections above that load late must not push the asked-for one away.
  const page = await open("/PAY/settings?section=webhooks", {}, async (page) => {
    await page.route(/\/api\/(labels|projects\/\d+\/(index|members))/, async (r) => { await Bun.sleep(900); await r.continue().catch(() => {}); });
  });
  await page.waitForTimeout(1200);
  await visibleSection(page, "webhooks", "late labels and members");
  await page.context().close();
  console.log("ok  ?section= opens at the section");
}

async function wide() {
  const page = await open("/PAY/settings", { width: 1440, height: 900 });
  assert.equal(await picker(page).isVisible(), false);
  for (const [i, name] of ["General", "Labels", "Members", "Public access", "Webhooks", "Import and export", "Danger zone"].entries()) {
    await rail(page).getByRole("button", { name }).click();
    await arrives(page, PROJECT[i], "column");
    assert.ok(await rail(page).getByRole("button", { name: "General" }).isVisible());
    assert.equal(await page.evaluate(() => document.activeElement?.id), `settings-${PROJECT[i]}`, "focus follows");
  }
  // A short window scrolls the column instead of losing its end.
  await page.setViewportSize({ width: 1440, height: 260 });
  await rail(page).getByRole("button", { name: "Danger zone" }).scrollIntoViewIfNeeded();
  await rail(page).getByRole("button", { name: "Danger zone" }).click();
  await page.context().close();
  console.log("ok  sticky column: jumps, focus, short window");
}

async function keyboard() {
  const page = await open("/PAY/settings");
  const select = picker(page);
  await select.focus();
  await select.selectOption("labels");
  await still(page);
  assert.equal(await page.evaluate(() => document.activeElement?.tagName), "SELECT", "the picker keeps focus while choosing");
  await page.keyboard.press("Tab");
  assert.ok(await page.evaluate(() => !!document.activeElement?.closest("#settings-labels")), "Tab goes into the section on show");
  // Going back up through the controls never hides one behind the bar.
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press("Shift+Tab");
    const covered = await page.evaluate(() => {
      const el = document.activeElement!, nav = document.querySelector("[data-settings-nav]")!;
      if (nav.contains(el) || !el.closest("[id^=settings-]") || el.id.startsWith("settings-")) return "";
      return el.getBoundingClientRect().top < nav.getBoundingClientRect().bottom - 1 ? el.outerHTML.slice(0, 80) : "";
    });
    assert.equal(covered, "", "focused control is clear of the bar");
  }
  // The icon menu opens over the bar.
  await select.selectOption("general");
  await still(page);
  const icon = page.locator("#settings-general button").first();
  await icon.click();
  const panel = page.locator(".icon-panel");
  await panel.waitFor();
  await page.waitForTimeout(300);
  assert.ok(await panel.evaluate((el) => {
    const r = el.getBoundingClientRect();
    return [r.top + 8, r.top + r.height / 2, r.bottom - 8].every((y) => el.contains(document.elementFromPoint(r.left + r.width / 2, y)));
  }), "the icon menu is on top");
  await shot(page, "icon-menu-phone");
  await page.context().close();
  console.log("ok  keyboard through the picker, nothing under the bar, menus above it");
}

async function identifier() {
  const id = await projectId("MAP");
  for (const [width, scale] of [[1440, "md"], [320, "lg"]] as const) {
    const page = await open("/MAP/settings?section=danger", { width, height: width > 1000 ? 900 : 640, scale });
    const writes: string[] = [];
    page.on("request", (r) => { if (r.method() !== "GET" && r.url().includes("/api/projects/")) writes.push(`${r.method()} ${r.postData()}`); });
    const input = page.getByLabel("New identifier");
    const ask = page.getByRole("alertdialog", { name: "Change MAP to ATLAS?" });
    await input.fill("doc");
    await input.press("Enter");
    await page.getByText("DOC is reserved").waitFor();
    assert.equal(await page.getByRole("alertdialog").count(), 0, "an identifier the server refuses is not asked about");
    await input.fill("atlas");
    await input.press("Enter");
    await ask.waitFor();
    assert.match(await ask.innerText(), /MAP-1 becomes ATLAS-1[\s\S]*stop resolving/);
    assert.equal(await page.evaluate(() => document.activeElement?.textContent?.trim()), "Cancel", "a second Enter cannot confirm");
    await shot(page, `identifier-ask-${width}`);
    await page.keyboard.press("Escape");
    await ask.waitFor({ state: "detached" });
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("aria-label")), "New identifier", "focus returns");
    assert.equal(await input.inputValue(), "ATLAS");
    await page.getByRole("button", { name: "Change identifier" }).click();
    await ask.getByRole("button", { name: "Cancel" }).click();
    await ask.waitFor({ state: "detached" });
    await page.waitForTimeout(200);
    assert.deepEqual(writes, [], "asking, Escape and Cancel send nothing");
    assert.equal((await api(f!.token, "GET", `/projects/${id}`)).identifier, "MAP");
    if (width === 1440) {
      // A refusal stays with the question.
      await input.fill("pay");
      await page.getByRole("button", { name: "Change identifier" }).click();
      await page.getByRole("button", { name: "Change to PAY" }).click();
      await page.locator("#identifier-error").waitFor();
      await page.getByRole("button", { name: "Cancel" }).click();
      writes.length = 0;
      await input.fill("atlas");
      await input.press("Enter");
      await ask.getByRole("button", { name: "Change to ATLAS" }).click();
      await page.waitForURL("**/ATLAS/settings");
      assert.deepEqual(writes, [`PUT {"identifier":"ATLAS"}`]);
      assert.equal((await api(f!.token, "GET", `/projects/${id}`)).identifier, "ATLAS");
      await api(f!.token, "PUT", `/projects/${id}`, { identifier: "MAP" });
    }
    await page.context().close();
  }
  console.log("ok  identifier change asks first, Cancel and Escape send nothing");
}

async function webhooks(lead: string) {
  const badge = (page: Page) => page.locator("#settings-webhooks").getByText(/^(Enabled|Disabled)$/);
  const id = await projectId("MAP");
  let page = await open("/MAP/settings?section=webhooks", { width: 1440, height: 900 });
  const box = page.locator("#settings-webhooks");
  await box.getByText("Instance webhook is off").waitFor();
  assert.equal(await badge(page).count(), 0, "no bare Disabled badge");
  await shot(page, "webhook-off-desktop");
  await box.getByRole("link", { name: "Open instance settings" }).click();
  await page.waitForURL("**/settings/instance");
  await page.context().close();

  page = await open("/MAP/settings?section=webhooks", { token: lead });
  await page.locator("#settings-webhooks").getByText("An instance admin can turn it on.").waitFor();
  assert.equal(await page.getByRole("link", { name: "Open instance settings" }).count(), 0, "a lead cannot open instance settings");
  await shot(page, "webhook-off-lead-phone");
  await page.context().close();

  await api(f!.token, "PUT", `/projects/${id}/webhook`, { mode: "off", url: null, events: null });
  page = await open("/MAP/settings?section=webhooks");
  await badge(page).waitFor();
  assert.equal(await badge(page).innerText().then((t) => t.toLowerCase()), "disabled");
  assert.equal(await page.getByText("Instance webhook is off").count(), 0, "turned off here, whatever the instance does");
  await page.context().close();
  console.log("ok  webhook state names the instance webhook, for an admin and a lead");
}

async function copy() {
  for (const [width, scale] of [[390, "md"], [320, "lg"]] as const) {
    const page = await open("/PAY/settings?section=sharing", { width, height: 844, scale });
    await page.getByRole("heading", { level: 2, name: "Public access", exact: true }).waitFor();
    const off = page.getByRole("button", { name: "Turn off public access" });
    const lines = await off.evaluate((el) => { const r = document.createRange(); r.selectNodeContents(el); return r.getClientRects().length; });
    assert.equal(lines, 1, `Turn off public access stays on one line at ${width}`);
    await shot(page, `public-access-${width}`);
    const data = page.locator("#settings-data");
    await data.getByRole("button", { name: "Download transfer file" }).waitFor();
    assert.equal(await data.getByRole("button", { name: /archive/i }).count(), 0, "only the danger zone archives");
    await picker(page).selectOption("data");
    await still(page);
    await shot(page, `data-${width}`);
    await page.context().close();
  }
  const page = await open("/settings");
  const text = await page.locator("#settings-security").innerText();
  assert.match(text, /leaked key\. Signs out every device, this one included, and revokes every API key and OAuth sign-in on your account, your agents' included\./);
  await page.context().close();
  console.log("ok  Public access, transfer file and Sign out everywhere wording");
}

async function roles(token: string) {
  for (const [name, edits] of [["maintainer", true], ["viewer", false]] as const) {
    await api(f!.token, "PATCH", `/projects/${await projectId("PAY")}/members/${max}`, { role: name });
    await narrow("/PAY/settings", ["general", "labels", "data"], { token }, name);
    const page = await open("/PAY/settings", { token });
    await page.getByText("Only a project lead or an admin can change these settings.").waitFor();
    assert.equal(await page.locator("#project-name").isDisabled(), true);
    assert.equal(await page.getByText("Change it in the danger zone").count(), 0);
    assert.equal(await page.getByRole("button", { name: /transfer file|Turn off public access|Change identifier/ }).count(), 0);
    assert.equal(await page.locator("#settings-labels").getByPlaceholder("New label name").count(), edits ? 1 : 0, `${name} label editing`);
    await shot(page, `role-${name}`);
    await page.context().close();
  }
  console.log("ok  viewers and maintainers get the sections they can use");
}

async function api(token: string, method: string, path: string, body?: unknown) {
  const res = await fetch(`${f!.base}/api${path}`, {
    method, headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  assert.ok(res.ok, `${method} ${path}: ${res.status} ${text}`);
  return text ? JSON.parse(text) : null;
}
const projectId = async (ident: string) => (await api(f!.token, "GET", "/projects")).find((p: { identifier: string }) => p.identifier === ident).id as number;

async function login(identity: string) {
  const res = await fetch(`${f!.base}/api/auth/login`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ identity, password: PASSWORD }) });
  assert.ok(res.ok, `login ${identity}`);
  return res.headers.getSetCookie().map((c) => c.match(/^lific_token=([^;]+)/)?.[1]).find(Boolean)!;
}

try {
  f = await startFixture(bin, scratch);
  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  const users = await api(f.token, "GET", "/users");
  max = users.find((u: { username: string }) => u.username === "max").id as number;
  const maxToken = await login("max");

  await narrow("/PAY/settings", PROJECT, { reduced: true }, "project 390");
  await narrow("/PAY/settings", PROJECT, { width: 320, height: 640, scale: "lg", reduced: true }, "project 320 large");
  await narrow("/PAY/settings", PROJECT, { width: 820, height: 600, reduced: true }, "project 820");
  await narrow("/settings", ACCOUNT, {}, "account 390");
  await narrow("/settings", ACCOUNT, { width: 320, height: 640, scale: "lg", reduced: true }, "account 320 large");
  console.log("ok  every section reachable from every other at 390, 320 with large text and 820");
  for (const [path, ids] of [["/PAY/settings", PROJECT], ["/settings", ACCOUNT]] as const)
    for (const o of [{}, { width: 320, height: 640, scale: "lg" }, { width: 1440, height: 1100 }] as Options[]) await readThrough(path, ids, o, `${path} ${o.width ?? 390}`);
  console.log("ok  the index follows a reader through every section");
  await motion();
  await deepLinks();
  await wide();
  await keyboard();
  await copy();
  await identifier();

  await api(f.token, "POST", `/projects/${await projectId("MAP")}/members`, { user_id: max, role: "lead" });
  await webhooks(maxToken);
  await roles(maxToken);
  assert.deepEqual(errors, []);
  console.log("PASS settings");
} finally {
  await browser?.close();
  await f?.stop();
  rmSync(scratch, { recursive: true, force: true });
}
