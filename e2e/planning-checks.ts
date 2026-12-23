#!/usr/bin/env bun
/**
 * Milestone acceptance checks (LIF-527), the failed refund pilot and its
 * recovery, against the real server and the real Acceptance section.
 *
 * Spawns the debug binary on a scratch database, seeds a pilot whose Issues
 * are all closed while its replay check failed (an agent recorded the
 * failure with a note, a link and the report attached), and mounts
 * `lib/planning/checks/AcceptanceChecks.svelte` in a Vite fixture that
 * proxies `/api` to that server. It checks that:
 *
 *   - completing the pilot is refused while C1 is failed, naming C1, and a
 *     standalone Issue still closes with no Milestone or check;
 *   - the failed check opens on arrival with its result, verifier, time,
 *     note, link and attached report, and optional vs required reads in words;
 *   - a fresh session (another sign-in) reads the same failure and evidence;
 *   - a deep link opens, focuses and scrolls to its check, Escape collapses
 *     it and keeps focus, and a missing check is reported;
 *   - a viewer sees the evidence without any control to change it;
 *   - an invalid link is refused next to the field before anything is sent;
 *   - recording the pass survives a reply lost on the way back: the retry
 *     reuses the Idempotency-Key and the result is recorded once;
 *   - passing every required check completes nothing: the Milestone stays
 *     active until someone completes it, and then the results are final;
 *   - checks are added, reworded (Escape discards) and deleted in place;
 *   - a check with results keeps its recorded wording: the form shows it
 *     read-only and offers a new check, and the server refuses a reword;
 *   - the section fits a 390px phone.
 *
 * Run:  cd e2e && bun planning-checks.ts
 * Binary: $LIFIC_BIN, else target/debug/lific. No web/dist needed: the
 * fixture is served by Vite from web/src. LIFIC_SHOTS=<dir> saves captures.
 */
import { strict as assert } from "node:assert";
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { createServer as createNetServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { createServer } from "../web/node_modules/vite/dist/node/index.js";

const ROOT = resolve(import.meta.dir, "..");
const WEB = join(ROOT, "web");
const BIN = process.env.LIFIC_BIN ?? join(ROOT, "target", "debug", "lific");
const SHOTS = process.env.LIFIC_SHOTS;
const PASSWORD = "acceptance-checks-password-1";
const BROWSER_UA = "Mozilla/5.0 (X11; Linux x86_64) Chrome/130.0 Safari/537.36";

const fixtureId = WEB + "/src/AcceptanceChecksFixture.svelte";
const fixture = `<script>
  import AcceptanceChecks from './lib/planning/checks/AcceptanceChecks.svelte';
  import { resolveMilestone } from './lib/api';
  const q = new URLSearchParams(location.search);
  if (q.get('theme') === 'dark') document.documentElement.classList.add('dark');
  const editable = q.get('editable') === '1';
  let milestone = $state(null);
  let openCheck = $state(q.get('check') ? Number(q.get('check')) : null);
  let ready = $state(false);
  async function load() {
    const res = await resolveMilestone(q.get('ms'));
    if (res.ok) { milestone = res.data; window.__milestone = res.data; } else window.__error = res.error;
  }
  window.__setOpenCheck = (n) => { openCheck = n; };
  window.__reload = load;
  window.__signIn = async (identity, password) => {
    const res = await fetch('/api/auth/login', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ identity, password }) });
    if (!res.ok) throw new Error('sign in ' + res.status);
    await load();
    ready = true;
  };
</script>
<main style="max-width: 760px; margin: 0 auto; padding: 28px 16px" data-ready={ready}>
  {#if milestone}
    <AcceptanceChecks {milestone} project="PAY" {editable} {openCheck}
      onChange={(m) => { milestone = m; window.__milestone = m; }} />
  {/if}
</main>`;

function cli(config: string, db: string, args: string[]): string {
  return execFileSync(BIN, ["--config", config, "--db", db, ...args], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
}

function freePort(): Promise<number> {
  return new Promise((res, rej) => {
    const srv = createNetServer();
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      if (addr && typeof addr === "object") {
        const port = addr.port;
        srv.close(() => res(port));
      } else srv.close(() => rej(new Error("could not allocate a port")));
    });
  });
}

async function waitForServer(url: string, timeoutMs: number): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // not up yet
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`server did not answer at ${url} within ${timeoutMs}ms`);
}

let base = "";

async function login(identity: string): Promise<string> {
  const res = await fetch(`${base}/api/auth/login`, {
    method: "POST",
    headers: { "Content-Type": "application/json", Origin: base, "User-Agent": BROWSER_UA },
    body: JSON.stringify({ identity, password: PASSWORD }),
  });
  const cookie = res.headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
  if (!res.ok || !cookie) throw new Error(`login ${identity}: ${res.status} ${await res.text()}`);
  return cookie;
}

/** REST as a person (cookie) or an agent (bearer key). */
async function call(auth: { cookie?: string; key?: string }, method: string, path: string, body?: unknown) {
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  if (auth.cookie) Object.assign(headers, { Cookie: auth.cookie, Origin: base, "User-Agent": BROWSER_UA });
  if (auth.key) headers.Authorization = `Bearer ${auth.key}`;
  const res = await fetch(`${base}/api${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  let parsed: any = text;
  try {
    parsed = JSON.parse(text);
  } catch {
    // plain text
  }
  return { status: res.status, body: parsed };
}

async function ok(auth: { cookie?: string; key?: string }, method: string, path: string, body?: unknown) {
  const res = await call(auth, method, path, body);
  if (res.status >= 300) throw new Error(`${method} ${path}: ${res.status} ${JSON.stringify(res.body)}`);
  return res.body;
}

async function shot(page: Page, name: string) {
  if (SHOTS) await page.screenshot({ path: join(SHOTS, `${name}.png`), fullPage: true });
}

const row = (page: Page, n: number) => page.locator(`[data-check-row="${n}"]`);
const head = (page: Page, n: number) => row(page, n).locator("[data-check-head]");
const focusedRow = (page: Page) =>
  page.evaluate(() => document.activeElement?.closest("[data-check-row]")?.getAttribute("data-check-row") ?? null);
const focusedAction = (page: Page) =>
  page.evaluate(() => document.activeElement?.getAttribute("data-action") ?? document.activeElement?.tagName ?? null);

async function main(): Promise<number> {
  if (!existsSync(BIN)) {
    console.error(`no binary at ${BIN}: run \`mkdir -p web/dist && cargo build\` (or set LIFIC_BIN)`);
    return 1;
  }
  const scratch = mkdtempSync(join(process.env.TMPDIR ?? tmpdir(), "lific-checks-"));
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "checks.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  let vite: Awaited<ReturnType<typeof createServer>> | null = null;
  let serverLog = "";
  const deadline = setTimeout(() => {
    console.error("acceptance checks test deadline exceeded");
    server?.kill("SIGKILL");
    process.exit(1);
  }, 180_000);

  try {
    cli(config, db, ["init", "--no-service", "--json", "--name", "Blake", "--auth-mode", "passwords", "--password", PASSWORD]);
    cli(config, db, ["user", "create", "--username", "vic", "--email", "vic@example.test", "--password", PASSWORD]);
    cli(config, db, ["project", "create", "--name", "Payments", "--identifier", "PAY", "--json"]);
    cli(config, db, ["member", "add", "--project", "PAY", "--user", "vic", "--role", "viewer"]);

    const port = await freePort();
    base = `http://127.0.0.1:${port}`;
    server = spawn(BIN, ["--config", config, "--db", db, "start", "--port", String(port), "--host", "127.0.0.1"], {
      stdio: ["ignore", "pipe", "pipe"],
    });
    server.stdout?.on("data", (d: Buffer) => (serverLog += d.toString()));
    server.stderr?.on("data", (d: Buffer) => (serverLog += d.toString()));
    await waitForServer(`${base}/api/health`, 30_000);

    // ── Seed the pilot ─────────────────────────────────────────────
    const blake = { cookie: await login("blake") };
    const bot = await ok(blake, "POST", "/auth/bots", { tool: "opencode" });
    const agent = { key: bot.key as string };
    const project = (await ok(blake, "GET", "/projects")).find((p: any) => p.identifier === "PAY");
    const issue = (title: string) => ok(blake, "POST", "/issues", { project_id: project.id, title, status: "todo", priority: "high" });
    const work = [
      await issue("Save the refund request ID before calling the provider"),
      await issue("Retrying a refund after a timeout can pay twice"),
      await issue("Simulate a lost provider reply and check the ledger"),
    ];
    let pilot = await ok(blake, "POST", "/milestones", {
      project_id: project.id,
      title: "Refunds pilot",
      goal: "Open refunds to ten pilot stores once retries are safe.",
      issue_ids: work.map((i: any) => i.id),
      checks: [
        { title: "Replay each accepted refund 100 times", description: "For each pilot store, replay the same accepted refund request 100 times after losing its response. One credit per original request." },
        { title: "Retain the replay test report", description: "Keep the replay report with the Milestone." },
        { title: "Support signs off on the refund wording", required: false },
      ],
    });
    pilot = await ok(blake, "POST", `/milestones/${pilot.id}/activate`);
    for (const i of work) await ok(blake, "PUT", `/issues/${i.id}`, { status: "done" });
    const [c1, c2] = pilot.checks;
    const form = new FormData();
    form.append(
      "file",
      new File(
        [Array.from({ length: 40 }, (_, i) => `replay ${i + 1}\tstore 7\t${i === 22 ? "CREDITS=2 rf_7c1e" : "CREDITS=1"}`).join("\n")],
        "pilot-retry-report.txt",
        { type: "text/plain" },
      ),
    );
    const upload = await fetch(`${base}/api/attachments`, { method: "POST", headers: { Authorization: `Bearer ${agent.key}` }, body: form });
    assert.equal(upload.status, 200, `upload: ${upload.status}`);
    const report = await upload.json();
    await ok(agent, "POST", `/milestones/${pilot.id}/checks/${c1.id}/results`, {
      result: "failed",
      note: "Store 7 (Northgate) received two credits on replay 63 of 100.",
      url: "https://ci.example.com/pilot/retry-report/63",
      attachment_id: report.id,
    });
    await ok(blake, "POST", `/milestones/${pilot.id}/checks/${c2.id}/results`, { result: "passed", note: "Report kept." });
    const seeded = await ok(blake, "GET", `/milestones/${pilot.id}`);
    assert.equal(seeded.figures.open, 0, "every pilot Issue is closed");

    const refused = await call(blake, "POST", `/milestones/${pilot.id}/complete`);
    assert.equal(refused.status, 409, "a failed required check keeps the milestone open");
    assert.match(JSON.stringify(refused.body), /PAY-MS-1-C1 \(failed\)/);
    const standalone = await issue("Fix the spelling of Refund on the receipt");
    const closed = await ok(blake, "PUT", `/issues/${standalone.id}`, { status: "done" });
    assert.equal(closed.status, "done");
    console.log("ok   with every Issue closed and C1 failed, completing is refused naming C1; a standalone Issue still closes");

    // ── The fixture, proxied to the server ─────────────────────────
    const originalHtml = await Bun.file(WEB + "/index.html").text();
    const html = originalHtml.replace(
      '<script type="module" src="/src/main.ts"></script>',
      `<script type="module">import {mount} from 'svelte'; import Fixture from '/src/AcceptanceChecksFixture.svelte'; import '/src/app.css'; mount(Fixture,{target:document.getElementById('app')});</script>`,
    );
    vite = await createServer({
      root: WEB,
      logLevel: "error",
      server: {
        host: "127.0.0.1",
        port: 0,
        strictPort: false,
        // The fixture stands in for the server's own pages, so its writes
        // reach the server as same-origin requests.
        proxy: {
          "/api": {
            target: base,
            ws: false,
            changeOrigin: true,
            configure: (proxy: any) => proxy.on("proxyReq", (req: any) => req.setHeader("origin", base)),
          },
        },
      },
      plugins: [
        {
          name: "acceptance-checks-fixture",
          enforce: "pre",
          resolveId(id: string) {
            if (id === "/src/AcceptanceChecksFixture.svelte") return fixtureId;
          },
          load(id: string) {
            if (id === fixtureId) return fixture;
          },
          configureServer(server: any) {
            server.middlewares.use(async (req: any, res: any, next: any) => {
              if (req.url?.split("?")[0] !== "/") return next();
              res.setHeader("Content-Type", "text/html");
              res.end(await server.transformIndexHtml("/", html));
            });
          },
        },
      ],
    });
    await vite.listen();
    const app = vite.resolvedUrls!.local[0].replace(/\/$/, "");

    browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
    const errors: string[] = [];
    async function open(
      context: BrowserContext,
      who: string,
      query: string,
      ms = "PAY-MS-1",
    ): Promise<Page> {
      const page = await context.newPage();
      page.setDefaultTimeout(10_000);
      page.on("pageerror", (err) => errors.push(String(err)));
      await page.goto(`${app}/?ms=${ms}&${query}`);
      await page.waitForFunction(() => typeof (window as any).__signIn === "function");
      await page.evaluate(([w, p]) => (window as any).__signIn(w, p), [who, PASSWORD]);
      await page.locator("main[data-ready=true] [data-acceptance]").waitFor();
      return page;
    }

    // ── Arrival: the failure, its evidence, words not badges ──────
    const desk = await browser.newContext({ viewport: { width: 1100, height: 900 }, reducedMotion: "reduce" });
    const page = await open(desk, "blake", "editable=1");
    assert.equal(await head(page, 1).getAttribute("aria-expanded"), "true", "the failed check is open on arrival");
    assert.equal(await head(page, 2).getAttribute("aria-expanded"), "false");
    assert.equal(await head(page, 3).getAttribute("aria-expanded"), "false");
    const c1Text = (await row(page, 1).innerText()).replace(/\s+/g, " ");
    assert.match(c1Text, /Failed · opencode-blake · \w{3} \d+/, c1Text);
    assert.match(c1Text, /Failed by opencode-blake on \w{3} \d+, \d+:\d\d [AP]M through the API/, c1Text);
    assert.ok(c1Text.includes("received two credits on replay 63"), "the note");
    assert.ok(c1Text.includes("One credit per original request"), "what the check asks");
    assert.equal(
      await row(page, 1).locator('a[href="https://ci.example.com/pilot/retry-report/63"]').count(),
      1,
      "the evidence link",
    );
    await row(page, 1).locator(`[data-attachment-viewer="${report.id}"]`).waitFor();
    assert.ok((await row(page, 1).innerText()).includes("CREDITS=2 rf_7c1e") || (await row(page, 1).innerText()).includes("pilot-retry-report.txt"));
    assert.match((await row(page, 3).innerText()).replace(/\s+/g, " "), /optional.*No result yet/);
    assert.ok(!(await row(page, 2).innerText()).includes("optional"), "required checks carry no qualifier");
    const note = await page.locator("[data-acceptance]").innerText();
    assert.ok(note.includes("The milestone stays open until C1 passes."), note);
    await shot(page, "arrival");
    console.log("ok   the failed check opens on arrival with result, verifier, time, note, link and report");

    // ── A fresh session reads the same failure ─────────────────────
    const fresh = await browser.newContext({ viewport: { width: 1100, height: 900 }, reducedMotion: "reduce" });
    const freshPage = await open(fresh, "blake", "editable=1");
    const freshText = (await row(freshPage, 1).innerText()).replace(/\s+/g, " ");
    assert.ok(freshText.includes("received two credits on replay 63") && freshText.includes("opencode-blake"), freshText);
    await fresh.close();
    console.log("ok   a fresh session reads back the failure, the evidence and the verifier");

    // ── Deep links, Escape, a missing check ────────────────────────
    await page.evaluate(() => (window as any).__setOpenCheck(2));
    await page.waitForFunction(() => document.querySelector('[data-check-row="2"] [data-check-head]')?.getAttribute("aria-expanded") === "true");
    assert.equal(await focusedRow(page), "2", "the deep-linked check has focus");
    const top = await row(page, 2).evaluate((el) => el.getBoundingClientRect().top);
    assert.ok(top >= -1 && top < 900, `the deep-linked check is in view: ${top}`);
    await page.keyboard.press("Escape");
    assert.equal(await head(page, 2).getAttribute("aria-expanded"), "false", "Escape collapses");
    assert.equal(await focusedRow(page), "2", "and keeps focus on the row");
    await page.keyboard.press("Enter");
    assert.equal(await head(page, 2).getAttribute("aria-expanded"), "true", "Enter reopens");
    await page.keyboard.press("Escape");
    await page.evaluate(() => (window as any).__setOpenCheck(9));
    await page.getByText("PAY-MS-1 has no check C9.").waitFor();
    console.log("ok   a deep link opens, focuses and scrolls to its check; Escape collapses it; a missing check is named");

    // ── A viewer reads without controls ────────────────────────────
    const viewerContext = await browser.newContext({ viewport: { width: 1100, height: 900 }, reducedMotion: "reduce" });
    const viewer = await open(viewerContext, "vic", "editable=0&check=1");
    assert.ok((await row(viewer, 1).innerText()).includes("received two credits on replay 63"));
    assert.equal(await viewer.locator('[data-action="record"], [data-action="edit"], [data-add-check]').count(), 0);
    assert.equal(await row(viewer, 1).locator('[data-action="copy"]').count(), 1, "Copy link stays");
    const viewerWrite = await call({ cookie: await login("vic") }, "POST", `/milestones/${pilot.id}/checks/${c1.id}/results`, { result: "passed" });
    assert.equal(viewerWrite.status, 403, "the server refuses a viewer's result");
    await shot(viewer, "viewer");
    await viewerContext.close();
    console.log("ok   a viewer reads the evidence with no control to change it");

    // ── Rewording is reversible; adding and deleting in place ──────
    await head(page, 3).click();
    await row(page, 3).locator('[data-action="edit"]').click();
    const titleInput = row(page, 3).locator('[data-check-form="3"] input:not([type=checkbox])');
    await titleInput.fill("Something else entirely");
    await page.keyboard.press("Escape");
    await row(page, 3).locator('[data-action="edit"]').waitFor();
    assert.equal(await focusedAction(page), "edit", "focus returns to Edit");
    assert.ok((await head(page, 3).innerText()).includes("Support signs off on the refund wording"), "Escape discarded the edit");
    await page.locator("[data-add-check]").click();
    await page.locator('[data-check-form="new"] input:not([type=checkbox])').fill("Refund docs list the retry behavior");
    await page.locator('[data-check-form="new"] button[type=submit]').click();
    await row(page, 4).waitFor();
    await page.waitForFunction(() => document.activeElement?.closest("[data-check-row]")?.getAttribute("data-check-row") === "4");
    await row(page, 4).locator('[data-action="edit"]').click();
    await row(page, 4).getByRole("button", { name: "Delete check" }).click();
    await row(page, 4).getByRole("button", { name: "Delete", exact: true }).click();
    await row(page, 4).waitFor({ state: "detached" });
    const afterDelete = await ok(blake, "GET", `/milestones/${pilot.id}`);
    assert.deepEqual(afterDelete.checks.map((c: any) => c.number), [1, 2, 3]);
    console.log("ok   Escape discards a reworded check; a new check is added, focused and deleted in place");

    // ── A check with results keeps its wording ─────────────────────
    // C2 passed. Rewording it would carry that pass to a different
    // criterion, so the form shows the recorded wording read-only and
    // offers a new check instead.
    await head(page, 2).click();
    await row(page, 2).locator('[data-action="edit"]').click();
    const fixedForm = row(page, 2).locator('[data-check-form="2"]');
    await fixedForm.waitFor();
    await shot(page, "wording-fixed");
    const fixedTitle = fixedForm.locator("input:not([type=checkbox])");
    assert.equal(await fixedTitle.getAttribute("readonly"), "", "the recorded title is read-only");
    assert.equal(await fixedForm.locator("textarea").getAttribute("readonly"), "", "and so is the description");
    assert.equal(await fixedTitle.inputValue(), "Retain the replay test report");
    const fixedText = (await fixedForm.innerText()).replace(/\s+/g, " ");
    assert.ok(fixedText.includes("C2 already has results, so its wording stays as recorded."), fixedText);
    assert.ok(fixedText.includes("It already has results, so it stays required."), fixedText);
    assert.equal(await fixedForm.locator("button[type=submit]").count(), 0, "nothing to save");
    await fixedForm.getByRole("button", { name: "Add a new check" }).click();
    const replacement = page.locator('[data-check-form="new"]');
    await replacement.waitFor();
    assert.equal(await replacement.locator("input:not([type=checkbox])").inputValue(), "Retain the replay test report", "the new check starts from C2's wording");
    assert.equal(await replacement.locator("textarea").inputValue(), "Keep the replay report with the Milestone.");
    await shot(page, "wording-fixed-new-check");
    await page.keyboard.press("Escape");
    await replacement.waitFor({ state: "detached" });
    const rewordC2 = await call(blake, "PUT", `/milestones/${pilot.id}/checks/${c2.id}`, { title: "Retain any report" });
    assert.equal(rewordC2.status, 409, "the server refuses to reword a check with results");
    assert.match(JSON.stringify(rewordC2.body), /add a new check/i);
    await ok(blake, "PUT", `/milestones/${pilot.id}/checks/${c2.id}`, {
      title: "Retain the replay test report",
      description: "Keep the replay report with the Milestone.",
    });
    const keptC2 = (await ok(blake, "GET", `/milestones/${pilot.id}`)).checks.find((c: any) => c.number === 2);
    assert.equal(keptC2.title, "Retain the replay test report");
    assert.equal(keptC2.history.length, 1, "the pass is kept");
    console.log("ok   a check with results keeps its wording; the form offers a new check and the server refuses a reword");

    // ── Recording the pass, through a lost reply ───────────────────
    await head(page, 1).scrollIntoViewIfNeeded();
    await row(page, 1).locator('[data-action="record"]').click();
    const record = page.locator('[data-record-form="1"]');
    await record.locator('[data-result="passed"]').click();
    await record.locator("textarea").fill("Replayed 100 times at all ten stores after the ledger fix: one credit per request.");
    await record.locator('input[type="url"]').fill("ftp://ci.example.com/report");
    await record.locator("button[type=submit]").click();
    await record.getByText("Only https:// and http:// links can be evidence.").first().waitFor();
    await record.locator('input[type="url"]').fill("https://ci.example.com/pilot/retry-report/64");
    await record.locator('input[type="file"]').setInputFiles({
      name: "replay-100.txt",
      mimeType: "text/plain",
      buffer: Buffer.from("100 of 100 replays at ten stores: one credit each\n"),
    });
    await record.getByRole("button", { name: "Remove replay-100.txt" }).waitFor();

    const keys: string[] = [];
    let dropped = false;
    await page.route("**/api/milestones/*/checks/*/results", async (route) => {
      keys.push(route.request().headers()["idempotency-key"] ?? "");
      if (!dropped) {
        dropped = true;
        await route.fetch(); // the server records it...
        return route.abort("connectionreset"); // ...and the reply never arrives
      }
      return route.continue();
    });
    await record.locator("button[type=submit]").click();
    await record.getByRole("alert").waitFor();
    assert.ok((await record.getByRole("alert").innerText()).includes("Couldn't reach the server"));
    assert.equal(
      await record.locator("textarea").inputValue(),
      "Replayed 100 times at all ten stores after the ledger fix: one credit per request.",
      "the draft survives the failure",
    );
    await record.locator("button[type=submit]").click();
    await record.waitFor({ state: "detached" });
    await page.unroute("**/api/milestones/*/checks/*/results");
    assert.equal(keys.length, 2);
    assert.ok(keys[0] && keys[0] === keys[1], `the retry reused the Idempotency-Key: ${keys.join(" / ")}`);
    const recovered = await ok(blake, "GET", `/milestones/${pilot.id}`);
    const c1After = recovered.checks.find((c: any) => c.number === 1);
    assert.equal(c1After.result, "passed");
    assert.equal(c1After.history.length, 2, "recorded once, the failure kept in the history");
    assert.equal(c1After.history[1].result, "failed");
    assert.equal(c1After.history[0].url, "https://ci.example.com/pilot/retry-report/64");
    assert.equal(c1After.history[0].attachment?.filename, "replay-100.txt", "the attached file is the evidence");
    assert.equal(c1After.history[0].verified_by, "blake");
    assert.equal(await focusedRow(page), "1", "focus returns to the check");
    const c1Now = (await row(page, 1).innerText()).replace(/\s+/g, " ");
    assert.match(c1Now, /Passed · blake/);
    assert.match(c1Now, /Earlier results 1/i);
    console.log("ok   a pass with a link and an attached file, sent through a lost reply, is recorded once; the failure stays in the history");

    // ── Passing completes nothing; completing is explicit ──────────
    assert.equal(recovered.status, "active", "the milestone stays active");
    assert.equal(recovered.can_complete, true);
    const passedNote = await page.locator("[data-acceptance]").innerText();
    assert.ok(passedNote.includes("Every required check passed. Completing the milestone is still a separate step."), passedNote);
    assert.equal(await row(page, 3).innerText().then((t) => t.includes("No result yet")), true, "the optional check never blocks");
    await shot(page, "recovered");
    const completed = await ok(blake, "POST", `/milestones/${pilot.id}/complete`);
    assert.equal(completed.status, "completed");
    assert.ok(completed.closed_at, "the actual completion date is recorded");
    await page.evaluate(() => (window as any).__reload());
    await page.getByText(/Results are final: the milestone was completed on/).waitFor();
    assert.equal(await page.locator('[data-action="record"], [data-action="edit"], [data-add-check]').count(), 0);
    console.log("ok   passing every required check leaves the milestone active until it is completed; then results are final");

    // ── Two sessions on the same checks ────────────────────────────
    let race = await ok(blake, "POST", "/milestones", {
      project_id: project.id, title: "Race",
      checks: ["One", "Two", "Three", "Four"].map((title) => ({ title, description: "Steps." })),
    });
    race = await ok(blake, "POST", `/milestones/${race.id}/activate`);
    const at = (n: number) => `/milestones/${race.id}/checks/${race.checks[n - 1].id}`;
    const both = await open(desk, "blake", "editable=1", race.identifier);
    const reload = () => both.evaluate(() => (window as any).__reload());
    const edit = async (n: number) => {
      await head(both, n).click();
      await row(both, n).locator('[data-action="edit"]').click();
      const f = both.locator(`[data-check-form="${n}"]`);
      return { f, title: f.locator("input:not([type=checkbox])"), steps: f.locator("textarea"), save: f.locator("button[type=submit]"), notice: f.locator("[data-edit-notice]") };
    };
    const one = await edit(1);
    await one.title.fill("Mine");
    await ok(agent, "PUT", at(1), { description: "Their steps." });
    await one.save.click();
    await one.f.waitFor({ state: "detached" });
    let read = await ok(blake, "GET", at(1));
    assert.deepEqual([read.title, read.description], ["Mine", "Their steps."], "different fields both stay");
    await row(both, 1).locator('[data-action="edit"]').click();
    await one.steps.fill("My steps.");
    await one.title.fill("Mine again");
    await ok(agent, "PUT", at(1), { title: "Theirs", description: "Their newer steps." });
    await one.save.click();
    await one.notice.getByText("Their newer steps.").waitFor();
    assert.equal(await one.title.inputValue(), "Mine again");
    assert.equal((await ok(blake, "GET", at(1))).title, "Theirs");
    await shot(both, "check-conflict");
    await one.notice.getByRole("button", { name: "Save mine" }).click();
    await one.f.waitFor({ state: "detached" });
    read = await ok(blake, "GET", at(1));
    assert.deepEqual([read.title, read.description], ["Mine again", "My steps."]);
    console.log("ok   a check reworded elsewhere mid-edit is shown before either wording wins; separate fields both stay");

    const two = await edit(2);
    await two.title.fill("Two, stricter");
    await ok(agent, "POST", `${at(2)}/results`, { result: "passed" });
    await two.save.click();
    await two.f.getByText(/got a result while you were editing/).waitFor();
    assert.equal(await two.title.inputValue(), "Two, stricter");
    await two.f.getByRole("button", { name: "Add a new check" }).click();
    const spawned = both.locator('[data-check-form="new"]');
    assert.equal(await spawned.locator("input:not([type=checkbox])").inputValue(), "Two, stricter");
    await spawned.locator("button[type=submit]").dblclick();
    await row(both, 5).waitFor();
    await both.waitForTimeout(400);
    race = await ok(blake, "GET", `/milestones/${race.id}`);
    assert.equal(race.checks.length, 5, "a double click adds one check");
    console.log("ok   a result recorded elsewhere mid-edit keeps the new wording, ready to become a new check");

    await head(both, 3).click();
    await row(both, 3).locator('[data-action="record"]').click();
    const pass = both.locator('[data-record-form="3"]');
    await pass.locator('[data-result="passed"]').click();
    await pass.locator("textarea").fill("Fine here.");
    await ok(agent, "POST", `${at(3)}/results`, { result: "failed", note: "Not here." });
    await pass.locator("button[type=submit]").dblclick();
    await pass.locator("[data-check-changed]").getByText(/another result while you were writing: Failed by opencode-blake/).waitFor();
    await both.waitForTimeout(700);
    assert.equal((await ok(blake, "GET", at(3))).history.length, 1, "an unread failure is not covered by a pass");
    await shot(both, "result-changed");
    await pass.locator("button[type=submit]").dblclick();
    await pass.waitFor({ state: "detached" });
    await both.waitForTimeout(400);
    assert.equal(await both.locator("[data-record-form], [data-check-form]").count(), 0, "the second click opens nothing else");
    assert.equal(await head(both, 4).getAttribute("aria-expanded"), "false", "nor the row that moved up under the pointer");
    assert.equal(await head(both, 3).getAttribute("aria-expanded"), "true");
    await row(both, 3).locator('[data-action="record"]').click();
    await pass.locator('[data-result="failed"]').click();
    await pass.locator("textarea").focus();
    await both.keyboard.press("Control+Enter");
    await both.keyboard.press("Control+Enter");
    await pass.waitFor({ state: "detached" });
    await both.waitForTimeout(400);
    assert.equal((await ok(blake, "GET", at(3))).history.length, 3, "each fast submit records once");
    assert.equal(await head(both, 3).getAttribute("aria-expanded"), "true", "and leaves the result in view");
    console.log("ok   an unread result stops the first submit; double clicks and repeated keys record once");

    await head(both, 4).click();
    await row(both, 4).locator('[data-action="record"]').click();
    await both.locator('[data-record-form="4"] textarea').fill("Half an hour of notes.");
    await row(both, 5).locator('[data-action="edit"]').click();
    await both.locator('[data-check-form="5"] textarea').fill("Reworked steps.");
    await ok(agent, "DELETE", at(4));
    await reload();
    const kept = both.locator("[data-acceptance] > [data-edit-notice]");
    await kept.getByText("C4 was deleted while you were writing.", { exact: false }).waitFor();
    await kept.getByText("Half an hour of notes.").waitFor();
    await ok(blake, "POST", `/milestones/${race.id}/cancel`);
    await reload();
    await kept.filter({ hasText: "The milestone was cancelled" }).getByText("Reworked steps.").waitFor();
    await shot(both, "stranded");
    for (let n = await kept.count(); n > 0; n--) await kept.first().getByRole("button", { name: "Dismiss" }).click();
    assert.equal(await kept.count(), 0);
    await both.close();
    console.log("ok   text typed in a check that is deleted, or a milestone that closes, stays until it is dismissed");

    // ── 390px ──────────────────────────────────────────────────────
    const phoneContext = await browser.newContext({
      viewport: { width: 390, height: 844 },
      isMobile: true,
      hasTouch: true,
      reducedMotion: "reduce",
    });
    const phone = await open(phoneContext, "blake", "editable=1&check=1&theme=dark");
    const overflow = await phone.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    assert.ok(overflow <= 0, `no sideways scroll at 390px: ${overflow}`);
    const nameBox = await head(phone, 1).locator(".name").boundingBox();
    const metaBox = await head(phone, 1).locator(".meta").boundingBox();
    assert.ok(nameBox && metaBox && metaBox.y > nameBox.y, "the result line sits under the name on a phone");
    const headBox = await head(phone, 2).boundingBox();
    assert.ok(headBox && headBox.height >= 44, `a phone row is a comfortable target: ${headBox?.height}`);
    await shot(phone, "phone");
    console.log("ok   the section fits 390px with the result under the name");

    assert.deepEqual(errors, [], "no uncaught page errors");
    console.log("\nacceptance checks test passed");
    return 0;
  } catch (e) {
    console.error(`FAIL ${e instanceof Error ? (e.stack ?? e.message) : e}`);
    if (serverLog.trim()) {
      console.error("\nlast server output:");
      console.error(serverLog.split("\n").slice(-25).join("\n"));
    }
    return 1;
  } finally {
    clearTimeout(deadline);
    if (browser) await browser.close().catch(() => {});
    if (vite) await vite.close().catch(() => {});
    if (server && !server.killed) {
      server.kill("SIGTERM");
      await new Promise((r) => setTimeout(r, 500));
      if (server.exitCode === null) server.kill("SIGKILL");
    }
    rmSync(scratch, { recursive: true, force: true });
  }
}

process.exit(await main());
