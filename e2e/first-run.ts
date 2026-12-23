#!/usr/bin/env bun
/**
 * The first screens someone meets, and the ones they meet when something is
 * missing: New project, sign in, sign up, the public topbars and the shared
 * error screen. Each says what will happen, and holds together at 320px with
 * large text.
 *
 * Run:   cd e2e && LIFIC_BIN=../target/release/lific bun first-run.ts
 * Env:   LIFIC_BIN        lific binary (default ../target/debug/lific)
 *        FIRST_RUN_SHOTS  folder for screenshots of the states it visits
 */
import { chromium, type Browser, type Page } from "playwright";
import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { EMPTY, POPULATED, startFixture, type Fixture } from "./dock-fixture";

const BIN = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const SHOTS = process.env.FIRST_RUN_SHOTS;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const SIZES = [
  { name: "desktop", width: 1440, height: 900, theme: "light", scale: "md" },
  { name: "tablet", width: 820, height: 600, theme: "dark", scale: "md" },
  { name: "phone", width: 390, height: 844, theme: "dark", scale: "md" },
  { name: "landscape", width: 844, height: 390, theme: "light", scale: "md" },
  { name: "small", width: 320, height: 640, theme: "light", scale: "lg" },
] as const;
type Size = (typeof SIZES)[number];
const [DESKTOP, , , , SMALL] = SIZES;

async function open(browser: Browser, f: Fixture, size: Size, signedIn: boolean) {
  const context = await browser.newContext({
    viewport: { width: size.width, height: size.height },
    isMobile: size.width < 768,
    hasTouch: size.width < 1000,
    reducedMotion: "reduce",
    colorScheme: size.theme,
    serviceWorkers: "block",
  });
  await context.addInitScript(({ theme, scale }) => {
    localStorage.setItem("lific_theme", theme);
    localStorage.setItem("lific_font_scale", scale);
  }, size);
  await context.route("https://fonts.googleapis.com/**", (r) => r.fulfill({ contentType: "text/css", body: "" }));
  if (signedIn) {
    await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
  }
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (e) => { throw e; });
  return page;
}

async function shot(page: Page, name: string, size: Size) {
  if (!SHOTS) return;
  await page.waitForTimeout(600); // the headline and subtitle fade in
  await page.screenshot({ path: join(SHOTS, `${name}-${size.name}.png`), caret: "hide" });
}

const go = (page: Page, route: string) => page.evaluate((r) => { location.hash = r; }, route);
const at = (page: Page, route: string) => page.waitForFunction((r) => location.hash === `#${r}`, route);

// ── New project ───────────────────────────────────────────────────────────
async function newProject(browser: Browser, f: Fixture) {
  const page = await open(browser, f, DESKTOP, true);
  const name = page.locator("#project-name");
  const id = page.locator("#project-id");
  const create = page.getByRole("button", { name: "Create project" });
  const lead = page.getByRole("button", { name: /^Lead:/ });

  await page.goto(`${f.base}/#/projects/new`);
  await name.waitFor();
  assert.ok(await page.locator("label[for=project-name]").evaluate((el) => el.getBoundingClientRect().height > 10), "Name has a visible label");
  assert.match((await name.getAttribute("placeholder")) ?? "", /^e\.g\. /, "the example reads as an example");
  await page.getByText("A project needs a name and an identifier.").waitFor();
  await id.fill("ZED");
  assert.ok(await create.isDisabled(), "an identifier alone is not enough");
  await name.fill("Zed");
  assert.ok(await create.isEnabled(), "a name and an identifier are");

  await page.getByRole("button", { name: "Lead: ada (you)" }).waitFor();
  assert.equal(await page.getByText("No lead").count(), 0, "a project always has a lead");
  await lead.click();
  assert.equal(await page.getByText("ada", { exact: true }).count(), 0, "the creator is offered once");
  await page.keyboard.press("Escape");

  // Opened directly: Back is Home, and the draft is there on return.
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await at(page, "/");
  await go(page, `/${POPULATED}/issues`);
  await go(page, "/projects/new");
  await name.waitFor();
  assert.equal(await name.inputValue(), "Zed", "Back kept the name");
  assert.equal(await id.inputValue(), "ZED", "and the typed identifier");

  // The import page is a detour, not where the person came from.
  await page.getByRole("button", { name: /Import a project archive/ }).click();
  await at(page, "/projects/import");
  await page.getByRole("button", { name: "New project", exact: true }).first().click();
  await name.waitFor();
  assert.equal(await name.inputValue(), "Zed");
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await at(page, `/${POPULATED}/issues`);

  // Cancel ends the draft and says so; Undo reopens it.
  await go(page, "/projects/new");
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await at(page, `/${POPULATED}/issues`);
  await page.getByText("Draft discarded").waitFor();
  await go(page, "/projects/new");
  await name.waitFor();
  assert.equal(await name.inputValue(), "", "Cancel ended the draft");
  await page.getByRole("button", { name: "Undo", exact: true }).click();
  await page.waitForFunction(() => (document.querySelector("#project-name") as HTMLInputElement).value === "Zed");
  assert.equal(await id.inputValue(), "ZED");

  await create.click();
  await at(page, "/ZED/overview");
  const [made, ada] = await page.evaluate(async () => {
    const projects = await (await fetch("/api/projects")).json();
    const user = await (await fetch("/api/auth/me")).json();
    return [projects.find((p: { identifier: string }) => p.identifier === "ZED"), user];
  });
  assert.equal(made.lead_user_id, ada.id, "the lead shown is the lead saved");
  await go(page, "/projects/new");
  await name.waitFor();
  assert.equal(await name.inputValue(), "", "a created project leaves no draft");
  await page.context().close();
  console.log("ok   New project states its rule, its lead and where Back goes");
}

// ── A create that outlives its form ───────────────────────────────────────
async function slowCreate(browser: Browser, f: Fixture) {
  const page = await open(browser, f, DESKTOP, true);
  const name = page.locator("#project-name");
  const back = page.getByRole("button", { name: "Back", exact: true });
  const field = () => name.inputValue();
  let release!: () => void;
  let refuse: { status: number; error: string } | null = null;
  await page.route("**/api/projects", async (r) => {
    if (r.request().method() !== "POST") return r.fallback();
    const fail = refuse;
    await new Promise<void>((done) => { release = done; });
    return fail ? r.fulfill({ status: fail.status, json: { error: fail.error } }) : r.continue();
  });
  await page.goto(`${f.base}/#/${POPULATED}/issues`);
  await page.locator("[data-new-issue]").waitFor();
  /** Submit a project from a page, then leave while the server holds it. */
  const submitAndLeave = async (title: string) => {
    await go(page, `/${POPULATED}/issues`);
    await go(page, "/projects/new");
    await name.fill(title);
    const sent = page.waitForRequest((r) => r.method() === "POST" && r.url().endsWith("/api/projects"));
    await page.getByRole("button", { name: "Create project" }).click();
    await sent;
    await back.click();
    await at(page, `/${POPULATED}/issues`);
  };

  // Typing elsewhere is left alone; the toast opens the project.
  await submitAndLeave("Yonder");
  await go(page, `/${POPULATED}/issues/new`);
  await page.getByLabel("Issue title").fill("Still typing");
  release();
  await page.getByText("Yonder was created").waitFor();
  assert.ok(page.url().endsWith(`#/${POPULATED}/issues/new`), "a finished create does not move the person");
  assert.equal(await page.getByLabel("Issue title").inputValue(), "Still typing");
  await page.getByRole("button", { name: "Open", exact: true }).click();
  await at(page, "/YONDE/overview");
  await go(page, "/projects/new");
  await name.waitFor();
  assert.equal(await field(), "", "the submitted draft is cleared");

  // A new draft in the reopened form survives the first create.
  await submitAndLeave("Quarry");
  await go(page, "/projects/new");
  await name.fill("Second idea");
  release();
  await page.getByText("Quarry was created").waitFor();
  assert.ok(page.url().endsWith("#/projects/new"));
  assert.equal(await field(), "Second idea");
  await back.click();
  await go(page, "/projects/new");
  await name.waitFor();
  assert.equal(await field(), "Second idea", "only the submitted draft was cleared");

  // Reopened and untouched, the form starts over: that draft is a project.
  await submitAndLeave("Walnut");
  await go(page, "/projects/new");
  await name.waitFor();
  assert.equal(await field(), "Walnut");
  release();
  await page.waitForFunction(() => (document.querySelector("#project-name") as HTMLInputElement).value === "");

  // A failure is told where the person is, and the draft is still there.
  for (const [title, refusal, text] of [
    ["Marble", { status: 503, error: "the server is busy" }, "Couldn't create Marble: the server is busy"],
    ["Granite", { status: 403, error: "recent authentication required" }, "Couldn't create Granite: create it again from the form"],
  ] as const) {
    refuse = refusal;
    await submitAndLeave(title);
    release();
    await page.getByText(text).waitFor();
    assert.ok(page.url().endsWith(`#/${POPULATED}/issues`), "a failed create does not move the person");
    await page.getByRole("button", { name: "Open draft", exact: true }).last().click();
    await name.waitFor();
    assert.equal(await field(), title, "the failed draft is kept");
  }
  await page.context().close();
  console.log("ok   a create that outlives its form reports by toast and spares newer drafts");
}

// ── Back from the import page ─────────────────────────────────────────────
async function importReturn(browser: Browser, f: Fixture) {
  const page = await open(browser, f, DESKTOP, true);
  const form = page.getByRole("button", { name: "New project", exact: true });
  const back = page.getByRole("button", { name: "Back", exact: true });
  await page.goto(`${f.base}/#/projects/import`);
  await page.locator("#project-archive").waitFor();
  await form.first().click();
  await back.click();
  await at(page, "/");

  // Round trips do not trap anyone between the two pages, and the browser's
  // own Back button agrees.
  await go(page, `/${POPULATED}/plans`);
  await go(page, "/projects/new");
  for (let i = 0; i < 2; i++) {
    await page.getByRole("button", { name: /Import a project archive/ }).click();
    await page.locator("#project-archive").waitFor();
    if (i) await page.goBack();
    else await form.first().click();
    await page.locator("#project-name").waitFor();
  }
  await back.click();
  await at(page, `/${POPULATED}/plans`);

  // After an import whose result was lost, the list to check is on Home.
  const me = await page.evaluate(async () => (await (await fetch("/api/auth/me")).json()).id);
  await page.evaluate((id) => sessionStorage.setItem(`lific:archive-import-pending:${id}`, "1"), me);
  await page.goto(`${f.base}/#/projects/import`);
  await page.reload();
  await page.getByRole("button", { name: "Check project list" }).click();
  await at(page, "/");
  await page.context().close();
  console.log("ok   Back from the import page leads out of New project");
}

// ── Sign in on one line ───────────────────────────────────────────────────
async function signInButton(browser: Browser, f: Fixture) {
  const P = POPULATED;
  const page = await open(browser, f, SMALL, false);
  await page.goto(`${f.base}/#/${P}/issues`);
  for (const route of [
    "/", `/${P}/overview`, `/${P}/issues`, `/${P}/board`, `/${P}/graph`, `/${P}/pages`, `/${P}/conventions`,
    `/${P}/pages/${f.ids.pages.runbook}`, `/${P}/features`, `/${P}/milestones`,
    `/${P}/milestones/${f.ids.milestones.pilot}`, `/${P}/plans/${f.ids.plans.retries}`,
    `/${P}/issues/${f.ids.issues.retry.identifier}`,
  ]) {
    await go(page, route);
    await page.waitForLoadState("networkidle");
    const button = page.locator("[data-dock-content] [data-sign-in]:visible").first();
    await button.waitFor();
    const measure = () => button.evaluate((el) => {
      // A page's bar is drawn again once its record has loaded.
      if (!el.isConnected) return "replaced";
      const box = el.getBoundingClientRect();
      const range = document.createRange();
      range.selectNodeContents(el);
      const text = [...el.childNodes].filter((n) => n.nodeType === 3 && n.textContent!.trim());
      const lines = new Set(text.flatMap((n) => { range.selectNodeContents(n); return [...range.getClientRects()].filter((r) => r.width > 1).map((r) => Math.round(r.top)); }));
      if (lines.size !== 1) return `wraps to ${lines.size} lines`;
      const r = range.getBoundingClientRect();
      if (r.left < box.left || r.right > box.right || r.top < box.top - 1 || r.bottom > box.bottom + 1) return "text leaves the button";
      if (box.right > innerWidth || box.left < 0) return "leaves the screen";
      const others = [...document.querySelectorAll("[data-dock-content] :is(h1, button, a)")].filter((o) => o !== el && !el.contains(o));
      const hit = others.find((o) => {
        const b = o.getBoundingClientRect();
        return b.width > 2 && b.height > 2 && b.left < box.right - 1 && b.right > box.left + 1 && b.top < box.bottom - 1 && b.bottom > box.top + 1;
      });
      return hit ? `overlaps ${hit.textContent?.trim() || hit.getAttribute("aria-label")}` : null;
    });
    let problem = await measure();
    for (let i = 0; problem === "replaced" && i < 5; i++) problem = await measure();
    assert.equal(problem, null, `Sign in on ${route}: ${problem}`);
    if (route === "/" || route.endsWith("/issues")) await shot(page, route === "/" ? "directory" : "public-issues", SMALL);
  }
  await page.context().close();
  console.log("ok   Sign in stays on one line in every public topbar");
}

// ── The error screen ──────────────────────────────────────────────────────
/** The mascot's box (tilt included) against every line of copy and control. */
async function mascotClear(page: Page, where: string) {
  await page.locator("[data-error-mascot]").first().waitFor();
  const problem = await page.evaluate(() => {
    const frame = document.querySelector("[data-error-state]")!;
    const holder = frame.querySelector("[data-error-mascot]")!;
    const her = holder.getBoundingClientRect();
    const f = frame.getBoundingClientRect();
    if (her.width < 100 || her.top < f.top - 1 || her.bottom > f.bottom + 1) return "she is cut off above or below";
    // She may only be cut by the edge of the page itself.
    const pane = frame.closest("main")!;
    const edge = pane.getBoundingClientRect().left + pane.clientWidth;
    if (f.right < edge - 1 && her.right > f.right) return "her tail is cut in the middle of the page";
    if (her.left < f.left) return "she leaves the frame on the left";
    for (const el of frame.querySelectorAll("p, button, a")) {
      const range = document.createRange();
      range.selectNodeContents(el);
      const r = el.matches("p") ? range.getBoundingClientRect() : el.getBoundingClientRect();
      if (r.left < f.left || r.right > f.right + 1 || r.top < f.top || r.bottom > f.bottom + 1) return `"${el.textContent?.trim()}" is cut off`;
      if (r.left < her.right && r.right > her.left && r.top < her.bottom && r.bottom > her.top) return `she covers "${el.textContent?.trim()}"`;
    }
    // Whatever is taller than its room must scroll into view.
    for (const el of [holder, ...frame.querySelectorAll("button, a")]) {
      el.scrollIntoView({ block: "nearest" });
      const r = el.getBoundingClientRect();
      if (r.top < -1 || r.bottom > innerHeight + 1) return "part of the screen cannot be reached";
    }
    return null;
  });
  assert.equal(problem, null, `${where}: ${problem}`);
}

async function errorScreens(browser: Browser, f: Fixture) {
  const long = "The server took too long to answer after three attempts, so nothing was loaded.";
  for (const size of SIZES) {
    const page = await open(browser, f, size, true);
    await page.goto(`${f.base}/#/nope`);
    await mascotClear(page, `not found at ${size.name}`);
    await shot(page, "not-found", size);
    await go(page, `/${POPULATED}/issues/${POPULATED}-9999`);
    await page.getByText(`Couldn't find ${POPULATED}-9999`).waitFor();
    await mascotClear(page, `missing issue at ${size.name}`);
    await shot(page, "issue-missing", size);

    // Screens inside a padded column or a panel, reached by failing the API.
    await page.route("**/api/**", (r) =>
      /\/api\/(auth|instance|projects(\?|$)|health)/.test(r.request().url())
        ? r.fallback()
        : r.fulfill({ status: 503, json: { error: long } }));
    for (const [route, title] of [
      ["/agents", "Couldn't load agent activity"],
      ["/inbox", "Couldn't load your inbox"],
      ["/NOPE/board", "Couldn't find NOPE"],
      [`/${EMPTY}/board`, "Couldn't load this board"],
      [`/${EMPTY}/issues`, "Couldn't load issues"],
      [`/${EMPTY}/plans`, "Couldn't load plans"],
      [`/${EMPTY}/graph`, "Couldn't load the graph"],
      [`/${EMPTY}/files`, "Couldn't load files"],
    ]) {
      await go(page, route);
      await page.getByText(title).waitFor();
      await mascotClear(page, `${route} at ${size.name}`);
      await shot(page, `error${route.replaceAll("/", "-")}`, size);
    }
    await page.context().close();
  }
  console.log("ok   the error screen keeps its copy and buttons clear of the mascot");
}

// ── Sign in and sign up ───────────────────────────────────────────────────
type Answer = { allow_signup: boolean } | "fail";
/** An auth page whose instance answer is held until `answer` is called, with
 *  every visible mention of creating an account recorded from the start. */
async function authPage(browser: Browser, f: Fixture, size: Size, route: string) {
  const page = await open(browser, f, size, false);
  let release!: (a: Answer) => void;
  let current = new Promise<Answer>((r) => { release = r; });
  let asked = 0;
  await page.route("**/api/instance", async (r) => {
    // The app asks once while it starts; the auth page asks for itself.
    if (++asked === 1) return r.fulfill({ json: { allow_signup: false, has_users: true, instance_name: null, login_message: null, web_auto_login: false } });
    const a = await current;
    if (a === "fail") return r.fulfill({ status: 503, json: { error: "server is busy" } });
    return r.fulfill({ json: { allow_signup: a.allow_signup, has_users: true, instance_name: null, login_message: null, web_auto_login: false } });
  });
  await page.addInitScript(() => {
    const w = window as unknown as { seen: string[] };
    w.seen = [];
    const look = () => {
      const text = document.body?.innerText ?? "";
      for (const t of ["Create account", "Create your account", "Signups are closed"]) if (text.includes(t) && !w.seen.includes(t)) w.seen.push(t);
      requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  });
  await page.goto(`${f.base}/#${route}`);
  await page.getByRole("button", { name: /^Cycle theme/ }).filter({ visible: true }).waitFor();
  await page.waitForTimeout(150);
  return {
    page,
    answer: (a: Answer) => { release(a); current = new Promise((r) => { release = r; }); },
    seen: () => page.evaluate(() => (window as unknown as { seen: string[] }).seen),
  };
}

async function auth(browser: Browser, f: Fixture) {
  for (const size of SIZES) {
    const where = `at ${size.name}`;
    const barHeight = (p: Page) => p.locator("main").evaluate((el) => el.getBoundingClientRect().top);
    const tab = (p: Page, name: string) => p.getByRole("button", { name, exact: true, pressed: undefined }).filter({ visible: true });

    {
      const { page, answer, seen } = await authPage(browser, f, size, "/login");
      assert.deepEqual(await seen(), [], `Login offers no account before it knows ${where}`);
      const before = await barHeight(page);
      answer({ allow_signup: false });
      await page.waitForTimeout(150);
      assert.deepEqual(await seen(), [], `closed Login never offers an account ${where}`);
      assert.equal(await barHeight(page), before, `the bar keeps its height ${where}`);
      await page.fill("#login-identity", "ada");
      await shot(page, "login-closed", size);
      await page.context().close();
    }
    {
      const { page, answer } = await authPage(browser, f, size, "/login?next=%2FPAY%2Fsettings");
      const before = await barHeight(page);
      answer({ allow_signup: true });
      await tab(page, "Create account").waitFor();
      assert.equal(await barHeight(page), before, `the bar keeps its height ${where}`);
      await shot(page, "login-open", size);
      await tab(page, "Create account").click();
      await page.waitForFunction(() => location.hash.startsWith("#/signup?next="));
      await page.context().close();
    }
    {
      const { page, answer } = await authPage(browser, f, size, "/login");
      answer("fail");
      await tab(page, "Create account").waitFor();
      assert.ok(await page.locator("#login-identity").isVisible(), "a failed check never blocks signing in");
      await page.context().close();
    }
    {
      const { page, answer, seen } = await authPage(browser, f, size, "/signup");
      assert.deepEqual(await seen(), [], `Signup claims nothing before it knows ${where}`);
      assert.equal(await page.locator("#signup-username").count(), 0);
      await shot(page, "signup-loading", size);
      answer({ allow_signup: false });
      await page.getByRole("heading", { name: "Signups are closed." }).waitFor();
      assert.deepEqual(await seen(), ["Signups are closed"], `closed Signup never invites an account ${where}`);
      await shot(page, "signup-closed", size);
      await page.getByRole("button", { name: "Go to sign in" }).click();
      await page.locator("#login-identity").waitFor();
      await page.context().close();
    }
    {
      const { page, answer } = await authPage(browser, f, size, "/signup");
      answer("fail");
      await page.getByText("Couldn't check this instance. Server is busy.").waitFor();
      assert.equal(await page.locator("#signup-username").count(), 0);
      await shot(page, "signup-failed", size);
      await page.getByRole("button", { name: "Try again" }).click();
      answer({ allow_signup: true });
      const rule = page.locator("#signup-password-reqs li").filter({ hasText: "At least 8 characters" });
      await rule.waitFor();
      assert.equal(await page.locator("#signup-password-reqs li").count(), 1, "only the rule shows before typing");
      await rule.scrollIntoViewIfNeeded();
      await shot(page, "signup-open", size);
      const offset = () => rule.evaluate((el) => el.getBoundingClientRect().top - document.querySelector("#signup-password")!.getBoundingClientRect().top);
      const top = await offset();
      await page.fill("#signup-password", "abc");
      assert.equal(await page.locator("#signup-password-reqs li").count(), 3);
      assert.equal(await offset(), top, "the rule does not move when typing starts");
      await shot(page, "signup-typing", size);
      await page.context().close();
    }
  }
  console.log("ok   sign in and sign up follow what the instance allows, without a flash");
}

const scratch = mkdtempSync(join(tmpdir(), "first-run-"));
let failed = 0;
const fixture = await startFixture(BIN, scratch);
const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
try {
  // The empty project is published too, so `/` lists projects.
  const projects = await (await fetch(`${fixture.base}/api/projects`, { headers: { Authorization: `Bearer ${fixture.token}` } })).json();
  const id = projects.find((p: { identifier: string }) => p.identifier === EMPTY).id;
  await fetch(`${fixture.base}/api/projects/${id}`, {
    method: "PUT",
    headers: { Authorization: `Bearer ${fixture.token}`, "Content-Type": "application/json" },
    body: JSON.stringify({ is_public: true }),
  });
  for (const check of [newProject, slowCreate, importReturn, signInButton, errorScreens, auth]) {
    try {
      await check(browser, fixture);
    } catch (e) {
      failed++;
      console.error(`FAIL ${check.name}: ${e instanceof Error ? e.message : e}`);
    }
  }
} finally {
  await browser.close();
  await fixture.stop();
  rmSync(scratch, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
