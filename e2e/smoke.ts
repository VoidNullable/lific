#!/usr/bin/env bun
/**
 * Browser smoke test (LIF-429).
 *
 * svelte-check reported 0 errors on the code that broke every issue page in
 * v2.7.0 (LIF-428): the crash was a runtime reactive-effect loop, so only
 * actually running the app finds that class of bug. This script:
 *
 *   1. spawns the lific binary against a scratch config + DB on a free port,
 *   2. seeds a user, project, issue, comment, and page via the CLI,
 *   3. signs in through the real /login page (the session cookie it sets is
 *      also what authenticates the realtime WebSocket; injecting an API key
 *      into localStorage would leave the socket handshake failing 403),
 *   4. drives headless Chromium through the main SPA routes,
 *   5. fails if any route renders the <svelte:boundary> fallback, logs a
 *      console error, throws an uncaught exception, or is missing content
 *      the seed guarantees should be visible.
 *
 * Run locally:   devenv --profile e2e tasks run lific:e2e
 * Binary picked: $LIFIC_BIN, else target/debug/lific (debug rust-embed reads
 * web/dist from disk at runtime; the task graph builds it first).
 *
 * Everything is owned by this process and torn down in `finally`; nothing
 * outlives the script.
 */
import { chromium, type Browser, type BrowserContext } from "playwright";
import { strict as assert } from "node:assert";
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import { mkdtempSync, rmSync, existsSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { checkDiscordFeedback } from "./discord-feedback";
import { checkPaletteSearch } from "./palette-search";
import { checkDuplicateRelations } from "./duplicate-relations";
import { checkRelationEditing } from "./relation-editing";
import { checkIssueWaits } from "./issue-waits";
import { checkDecisionComments } from "./decision-comments";
import { checkLoginRedirect } from "./login-redirect";
import { checkIdentifierWidth } from "./identifier-width";
import { Database } from "bun:sqlite";

const ROOT = resolve(import.meta.dir, "..");
const BIN = process.env.LIFIC_BIN ?? join(ROOT, "target", "debug", "lific");
const PASSWORD = "smoke-password-123";

/** Routes to drive. `expect` are substrings the fully rendered page must
 * contain — content the seed data guarantees. Routes without `expect` still
 * get the boundary/console/pageerror assertions. */
const ROUTES: { path: string; expect?: string[] }[] = [
  { path: "/", expect: ["Demo"] },
  { path: "/DEMO/overview", expect: ["Demo"] },
  { path: "/DEMO/settings", expect: ["Danger zone"] },
  { path: "/DEMO/issues", expect: ["Smoke issue"] },
  // Issue detail and page detail carry the comment-window logic that broke
  // in LIF-428; the comment body must actually render.
  { path: "/DEMO/issues/DEMO-1", expect: ["Smoke issue", "First smoke comment"] },
  // The page detail route; its id comes from the seed below, since the
  // project's conventions page is created first.
  { path: "/DEMO/pages/:smoke-page", expect: ["Smoke page"] },
  { path: "/DEMO/board", expect: ["Smoke issue"] },
  { path: "/DEMO/graph" },
  { path: "/DEMO/files" },
  { path: "/settings", expect: ["Settings"] },
];

function cli(config: string, db: string, args: string[]): string {
  return execFileSync(BIN, ["--config", config, "--db", db, ...args], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
}

function freePort(): Promise<number> {
  return new Promise((res, rej) => {
    const srv = createServer();
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      if (addr && typeof addr === "object") {
        const port = addr.port;
        srv.close(() => res(port));
      } else {
        srv.close(() => rej(new Error("could not allocate a port")));
      }
    });
  });
}

async function waitForServer(url: string, timeoutMs: number): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const r = await fetch(url);
      if (r.ok) return;
    } catch {
      // not up yet
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`server did not answer at ${url} within ${timeoutMs}ms`);
}

/** A board read has no entity. It should still be linked, even on page two. */
async function checkAgentHistory(context: BrowserContext, base: string) {
  const page = await context.newPage();
  try {
    await page.goto(`${base}/agents?window=all&feed=reads&agent=demo-bot`);
    const feed = page.getByTestId("agent-recent");
    await feed.getByText("checked the issue list", { exact: false }).first().waitFor();
    await feed.getByRole("button", { name: "Older activity" }).click();
    const board = feed.locator('a[href="#/DEMO/board"]');
    await board.click();
    await page.waitForURL("**/#/DEMO/board");
    await page.goBack();
    await board.waitFor();
    await feed.getByRole("button", { name: "Changes", exact: true }).click();
    await feed.getByText("No matching activity", { exact: false }).waitFor();
    await feed.getByRole("button", { name: "Reads", exact: true }).click();
    await feed.getByRole("button", { name: "Older activity" }).waitFor();
    console.log("ok   agent history keeps the page on Back and resets it on filter changes");
  } finally {
    await page.close();
  }
}

/** A comment response must not trigger another request in the reading pane. */
async function checkInbox(context: BrowserContext, base: string) {
  const page = await context.newPage();
  try {
    const projects = await (await context.request.get(`${base}/api/projects`)).json();
    const demo = projects.find((p: { identifier: string }) => p.identifier === "DEMO");
    const headers = { Origin: base };
    const created = await context.request.post(`${base}/api/issues`, {
      headers,
      data: { project_id: demo.id, title: "Read in the Inbox", status: "active", assignees: ["human"] },
    });
    assert.ok(created.ok(), `Inbox issue: ${created.status()}`);
    const issue = await created.json();
    const comments = `${base}/api/issues/${issue.id}/comments`;
    let reads = 0;
    page.on("request", (req) => {
      if (req.method() === "GET" && req.url().split("?")[0] === comments) reads++;
    });
    await page.goto(`${base}/inbox`);
    const row = page.getByRole("option").filter({ hasText: issue.title });
    await row.getByRole("link").first().click();
    const pane = page.getByTestId("inbox-pane");
    await pane.getByText("No comments yet.").waitFor();
    await page.waitForTimeout(400);
    assert.equal(reads, 1, "an empty thread must settle after one read");

    const posted = await context.request.post(comments, { headers, data: { content: "Inbox realtime reply" } });
    assert.ok(posted.ok(), `Inbox reply: ${posted.status()}`);
    await pane.getByText("Inbox realtime reply").waitFor({ timeout: 10_000 });
    await page.waitForTimeout(400);
    assert.equal(reads, 2, "the reply should cause just one refresh");
    console.log("ok   Inbox stops requesting comments while idle and refreshes for a reply");
  } finally {
    await page.close();
  }
}

async function main(): Promise<number> {
  if (!existsSync(BIN)) {
    console.error(`no binary at ${BIN} — run \`devenv --profile e2e tasks run lific:e2e\` first (or set LIFIC_BIN)`);
    return 1;
  }
  if (!existsSync(join(ROOT, "web", "dist", "index.html"))) {
    console.error("web/dist/index.html missing — run `devenv --profile e2e tasks run lific:e2e` first");
    return 1;
  }

  const scratch = mkdtempSync(join(tmpdir(), "lific-smoke-"));
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "smoke.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  let serverLog = "";
  const failures: string[] = [];

  try {
    // ---- seed ----------------------------------------------------------
    cli(config, db, [
      "init", "--no-service", "--json",
      "--name", "Smoke Operator",
      "--auth-mode", "passwords",
      "--password", PASSWORD,
    ]);
    cli(config, db, ["project", "create", "--name", "Demo", "--identifier", "DEMO", "--json"]);
    const seedDb = new Database(db);
    seedDb.run("UPDATE projects SET emoji = ? WHERE identifier = 'DEMO'", ["Lucide:Terminal"]);
    seedDb.run(`INSERT INTO users (username, email, password_hash, is_bot)
                VALUES ('demo-bot', 'bot@example.test', '', 1)`);
    seedDb.run(`WITH RECURSIVE seq(n) AS (SELECT 0 UNION ALL SELECT n + 1 FROM seq WHERE n < 30)
                INSERT INTO agent_reads (ts, user_id, tool, project_id)
                SELECT datetime('now', '-1 minute'), u.id,
                       CASE WHEN n = 0 THEN 'get_board' ELSE 'list_issues' END, p.id
                FROM seq, users u, projects p
                WHERE u.username = 'demo-bot' AND p.identifier = 'DEMO' ORDER BY n`);
    seedDb.close();
    cli(config, db, [
      "issue", "create", "--project", "DEMO",
      "--title", "Smoke issue",
      "--description", "Seeded by the smoke test",
      "--json",
    ]);
    cli(config, db, ["issue", "update", "DEMO-1", "--status", "active", "--json"]);
    cli(config, db, ["issue", "create", "--project", "DEMO", "--title", "Second smoke issue", "--status", "active", "--json"]);
    cli(config, db, ["issue", "create", "--project", "DEMO", "--title", "Excluded smoke issue", "--status", "backlog", "--json"]);
    cli(config, db, ["comment", "add", "DEMO-1", "--content", "First smoke comment", "--json"]);
    const pageOut = JSON.parse(
      cli(config, db, [
        "page", "create", "--project", "DEMO",
        "--title", "Smoke page",
        "--content", "# Smoke page\n\nSeeded body with a [link](https://example.com).",
        "--json",
      ]),
    );
    if (!Number.isInteger(pageOut.id)) throw new Error(`seeded page has no id: ${JSON.stringify(pageOut)}`);
    // ACME's identifiers run from one digit to four (ACME-1, ACME-312,
    // ACME-1234) for the identifier-width check; moving the project's issue
    // number sequence on is cheaper than creating 1,234 issues.
    cli(config, db, ["project", "create", "--name", "Acme", "--identifier", "ACME", "--json"]);
    const acmeSequence = new Database(db);
    const skipTo = (n: number) =>
      acmeSequence.run(
        "UPDATE project_number_sequences SET issues = ? WHERE project_id = (SELECT id FROM projects WHERE identifier = 'ACME')",
        [n],
      );
    // ACME-312 is for a person, so only its row carries an assignee marker.
    for (const [title, next, extra] of [
      ["One-digit id", 1, []],
      ["Three-digit id", 312, ["--assign", "human"]],
      ["Four-digit id", 1234, []],
    ] as const) {
      if (next > 1) skipTo(next - 1);
      cli(config, db, ["issue", "create", "--project", "ACME", "--title", title, "--status", "active", ...extra, "--json"]);
    }
    acmeSequence.close();
    for (const route of ROUTES) route.path = route.path.replace(":smoke-page", String(pageOut.id));

    // ---- server --------------------------------------------------------
    const port = await freePort();
    const base = `http://127.0.0.1:${port}`;
    server = spawn(BIN, ["--config", config, "--db", db, "start", "--port", String(port), "--host", "127.0.0.1"], {
      stdio: ["ignore", "pipe", "pipe"],
    });
    server.stdout?.on("data", (d: Buffer) => (serverLog += d.toString()));
    server.stderr?.on("data", (d: Buffer) => (serverLog += d.toString()));
    await waitForServer(`${base}/`, 30_000);

    // ---- browser -------------------------------------------------------
    browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
    const context = await browser.newContext();

    // Sign in the way a person does. The login flow sets the HttpOnly
    // `lific_token` session cookie, the web app's only credential, which the
    // realtime WebSocket accepts too.
    {
      const page = await context.newPage();
      const loginErrors: string[] = [];
      page.on("pageerror", (err) => loginErrors.push(String(err)));
      await page.goto(`${base}/login`, { waitUntil: "load", timeout: 15_000 });
      await page.fill("#login-identity", "smoke-operator");
      await page.fill("#login-password", PASSWORD);
      await page.click("button[type=submit]");
      await page.waitForURL(`${base}/`, { timeout: 15_000 }).catch(() => {});
      if (!page.url().endsWith("/") || page.url().includes("/login")) {
        const body = await page.locator("body").innerText().catch(() => "");
        throw new Error(
          `login did not land on the app (still at ${page.url()}). ` +
            `Page said: ${body.slice(0, 300)}${loginErrors.length ? ` | errors: ${loginErrors.join("; ")}` : ""}`,
        );
      }
      await page.close();
    }

    for (const route of ROUTES) {
      const page = await context.newPage();
      const consoleErrors: string[] = [];
      const pageErrors: string[] = [];
      page.on("console", (msg) => {
        if (msg.type() === "error") consoleErrors.push(msg.text());
      });
      page.on("pageerror", (err) => pageErrors.push(String(err)));

      try {
        await page.goto(`${base}${route.path}`, { waitUntil: "load", timeout: 15_000 });
        // Let the SPA fetch and render; fall through on busy pages rather
        // than failing the route for a slow network-idle.
        await page.waitForLoadState("networkidle", { timeout: 10_000 }).catch(() => {});

        // IndexedDB hydration can still be pending after the network goes idle.
        // Assert the rendered result, not the absence of in-flight HTTP calls.
        for (const expected of route.expect ?? []) {
          await page.waitForFunction(text => document.body.innerText.includes(text), expected, {
            timeout: 10_000,
          }).catch(() => {});
        }
        const bodyText = (await page.locator("body").innerText()) ?? "";

        // The <svelte:boundary> fallback in App.svelte (LIF-193). Its
        // presence means a route component threw during render.
        if (bodyText.includes("Something went wrong")) {
          failures.push(`${route.path}: rendered the error boundary fallback`);
        }
        if (bodyText.trim().length === 0) {
          failures.push(`${route.path}: page rendered no visible text at all`);
        }
        for (const expected of route.expect ?? []) {
          if (!bodyText.includes(expected)) {
            failures.push(`${route.path}: expected visible text ${JSON.stringify(expected)} not found`);
          }
        }
        // The boundary's onerror logs "[lific] route render failed:" — but
        // any console error on a fresh page load is a bug worth failing on.
        for (const err of consoleErrors) {
          failures.push(`${route.path}: console error: ${err}`);
        }
        for (const err of pageErrors) {
          failures.push(`${route.path}: uncaught page error: ${err}`);
        }
      } catch (e) {
        failures.push(`${route.path}: navigation failed: ${e}`);
      } finally {
        await page.close();
      }
      console.log(`${failures.some((f) => f.startsWith(`${route.path}:`)) ? "FAIL" : "ok  "} ${route.path}`);
    }

    await checkAgentHistory(context, base);
    await checkIdentifierWidth(context, base);
    await checkDiscordFeedback(context, base);

    // LIF-445: seeds its own PAL project, so it must run after the DEMO
    // assertions above.
    await checkPaletteSearch(context, base);
    await checkDuplicateRelations(context, base);
    await checkRelationEditing(context, base);
    await checkIssueWaits(context, base, "smoke-operator");
    await checkDecisionComments(context, base);
    await checkInbox(context, base);
    await checkLoginRedirect(browser, base, "smoke-operator", PASSWORD);

    // ---- deep-link back synthesis (LIF-434) ----------------------------
    // A detail view opened as the app's entry point gets a synthesized
    // parent-list history entry at boot, so the system back button goes
    // "up" to the list instead of leaving the app. Fresh page = fresh
    // history, which is exactly the deep-link case.
    {
      const scenario = "deep-link back";
      const page = await context.newPage();
      try {
        await page.goto(`${base}/DEMO/issues/DEMO-1`, { waitUntil: "load", timeout: 15_000 });
        await page.waitForLoadState("networkidle", { timeout: 10_000 }).catch(() => {});
        // goBack() resolves null for same-document (hash) navigations, so
        // the URL, not the response, is the assertion. The parent is the
        // issue list or the board, whichever layout localStorage last saw
        // (the board route above persisted "board" for this context).
        await page.goBack({ timeout: 5_000 }).catch(() => null);
        await page.waitForURL(/#\/DEMO\/(issues|board)$/, { timeout: 5_000 }).catch(() => {});
        if (!/#\/DEMO\/(issues|board)$/.test(page.url())) {
          failures.push(
            `${scenario}: back from deep-linked issue landed on ${page.url()}, ` +
              `not the issue list; parent entry was not synthesized`,
          );
        } else {
          // The list still has to fetch after the hash flips; wait for the
          // seeded issue to actually render rather than sampling the body.
          const rendered = await page
            .waitForFunction(() => document.body.innerText.includes("Smoke issue"), undefined, {
              timeout: 10_000,
            })
            .then(() => true)
            .catch(() => false);
          if (!rendered) {
            failures.push(`${scenario}: issue list after back did not render the seeded issue`);
          }
        }
      } catch (e) {
        failures.push(`${scenario}: ${e}`);
      } finally {
        await page.close();
      }
      console.log(`${failures.some((f) => f.startsWith(`${scenario}:`)) ? "FAIL" : "ok  "} ${scenario} (LIF-434)`);
    }
  } catch (e) {
    failures.push(`harness error: ${e instanceof Error ? (e.stack ?? e.message) : e}`);
  } finally {
    if (browser) await browser.close().catch(() => {});
    if (server && !server.killed) {
      server.kill("SIGTERM");
      // Give it a moment to exit cleanly, then make sure.
      await new Promise((r) => setTimeout(r, 500));
      if (server.exitCode === null) server.kill("SIGKILL");
    }
    rmSync(scratch, { recursive: true, force: true });
  }

  if (failures.length > 0) {
    console.error(`\nsmoke test FAILED (${failures.length} problem${failures.length === 1 ? "" : "s"}):`);
    for (const f of failures) console.error(`  - ${f}`);
    if (serverLog.trim()) {
      console.error("\nlast server output:");
      console.error(serverLog.split("\n").slice(-25).join("\n"));
    }
    return 1;
  }
  console.log(`\nsmoke test passed: ${ROUTES.length} routes clean`);
  return 0;
}

process.exit(await main());
