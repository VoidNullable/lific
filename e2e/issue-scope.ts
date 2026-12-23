#!/usr/bin/env bun
// Real routes, one disposable server. The issue list is intentionally capped
// at 500; the index, aggregate totals and ranked previews must not be.
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Database } from "bun:sqlite";
import { chromium, type Browser, type Locator, type Page, type Route } from "playwright";

const bin = process.env.LIFIC_BIN ?? resolve(import.meta.dir, "../target/debug/lific");
const scratch = mkdtempSync(join(tmpdir(), "lific-issue-scope-"));
const db = join(scratch, "fixture.db");
const config = join(scratch, "fixture.toml");
const password = "issue-scope-test-only";
const env = { PATH: process.env.PATH, HOME: scratch, TMPDIR: scratch };
const command = [bin, "--config", config, "--db", db];

function cli(...args: string[]) {
  const result = Bun.spawnSync([...command, "--json", ...args], { cwd: scratch, env });
  assert.equal(result.exitCode, 0, result.stderr.toString());
  return result.stdout.toString();
}

async function freePort() {
  return new Promise<number>((resolve, reject) => {
    const server = createServer();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      assert(addr && typeof addr === "object");
      server.close(() => resolve(addr.port));
    });
  });
}

const failRead = (route: Route) => route.fulfill({ status: 503, json: { error: "Fixture read failed" } });
const ids = (list: Locator) => list.locator("[data-identifier]").evaluateAll(
  (rows) => rows.map((row) => row.getAttribute("data-identifier")),
);

async function home(page: Page) {
  const queue = page.getByTestId("agent-queue");
  await queue.getByText("494 more ready after these.").waitFor();
  assert.match(await queue.innerText(), /Agent queue\s+501/);
  assert.deepEqual(await ids(queue.locator("ol")), [
    "POOL-501", "POOL-1", "POOL-2", "POOL-3", "POOL-4", "POOL-5", "POOL-6",
  ]);
  const ages = await page.locator('svg[aria-label^="Open issues by age:"]').getAttribute("aria-label");
  assert.equal([...ages!.matchAll(/(\d+) ready for agents/g)].reduce((n, m) => n + Number(m[1]), 0), 501);
  assert.match(await page.getByTestId("open-by-age").innerText(), /\b502 open across 1 project\b/);
}

// LIF-579: POOL-502 is open Backlog that would outrank everything if it
// counted. It stays in the open total and the attention ranking only.
async function poolOverview(page: Page, base: string) {
  await page.goto(`${base}/POOL/overview`);
  const work = page.getByTestId("overview-work");
  await work.waitFor();
  assert.match(await page.getByTestId("pulse-open").innerText(), /^502\s+open\b/);
  assert.match(await page.getByTestId("pulse-ready").innerText(), /^501\s+ready for agents\b/);
  assert.equal((await ids(work))[0], "POOL-502");
  await work.getByRole("tab", { name: /^Ready for agents/ }).click();
  assert.deepEqual(await ids(work), [
    "POOL-501", "POOL-1", "POOL-2", "POOL-3", "POOL-4", "POOL-5", "POOL-6", "POOL-7",
  ]);
}

async function checkProject(page: Page, base: string, sql: Database, pid: number) {
  const moduleId = Number(sql.run("INSERT INTO modules(project_id,name) VALUES(?,'Boundary')", [pid]).lastInsertRowid);
  const other = Number(sql.run("INSERT INTO modules(project_id,name) VALUES(?,'Other')", [pid]).lastInsertRowid);
  sql.run(`WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<502)
    INSERT INTO issues(project_id,sequence,sort_order,title,module_id,status)
    SELECT ?,i,i,'Item '||i,?,CASE WHEN i BETWEEN 3 AND 500 THEN 'done' ELSE 'todo' END FROM n`, [pid, moduleId]);
  const id = (sequence: number) => (sql.query("SELECT id FROM issues WHERE project_id=? AND sequence=?")
    .get(pid, sequence) as { id: number }).id;
  sql.run("INSERT INTO issue_relations VALUES(?,?,'blocks')", [id(501), id(1)]);
  sql.run("INSERT INTO issue_assignees(issue_id) VALUES(?)", [id(502)]);
  const label = (name: string) => Number(sql.run("INSERT INTO labels(project_id,name) VALUES(?,?)", [pid, name]).lastInsertRowid);
  const beyond = label("beyond");
  sql.run("INSERT INTO issue_labels(issue_id,label_id) VALUES(?,?),(?,?)", [id(501), beyond, id(502), beyond]);
  const shared = label("shared");
  sql.run("INSERT INTO issue_labels(issue_id,label_id) VALUES(?,?)", [id(500), shared]);
  const doc = sql.run(`INSERT INTO pages(project_id,title,sequence)
    SELECT ?1,'Page',COALESCE(MAX(sequence),0)+1 FROM pages WHERE project_id=?1`, [pid]);
  sql.run("INSERT INTO page_labels(page_id,label_id) VALUES(?,?)", [doc.lastInsertRowid, shared]);

  const bot = await page.request.post(`${base}/api/auth/bots`, { headers: { Origin: base }, data: { tool: "scope-test" } });
  assert(bot.ok(), `create bot: ${bot.status()}`);
  const { key } = await bot.json();
  async function mcp(worker: string, name: string, args: object) {
    const response = await fetch(`${base}/mcp`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${key}`, "X-Lific-Worker": worker,
        "Content-Type": "application/json", Accept: "application/json, text/event-stream",
      },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
    });
    const { result } = await response.json();
    assert(!result.isError, result.content[0].text);
    return result;
  }
  const claim = (value: boolean) => mcp("worker-a", "update_issue", {
    identifier: "CAP-2", claim: value, ...(value ? { status: "todo" } : {}),
  });
  await claim(true);
  const filters = { project: "CAP", workable: true };
  const identifiers = (rows: { identifier: string }[]) => rows.map((i) => i.identifier).sort();
  for (const [worker, expected] of [
    ["worker-a", ["CAP-2", "CAP-501", "CAP-502"]],
    ["worker-b", ["CAP-501", "CAP-502"]],
  ] as const) {
    const rows = await mcp(worker, "list_issues", filters);
    const summary = await mcp(worker, "list_resources", { project: "CAP", resource_type: "project" });
    assert.deepEqual(identifiers(rows.structuredContent.issues), expected);
    assert.match(summary.content[0].text, new RegExp(`\\b${expected.length} workable\\b`));
  }
  const free = await mcp("worker-b", "list_issues", { ...filters, assignee: "none", status: "todo" });
  assert.deepEqual(identifiers(free.structuredContent.issues), ["CAP-501"]);
  const rest = await fetch(`${base}/api/issues?project_id=${pid}&workable=true&assignee=none&status=todo`,
    { headers: { Authorization: `Bearer ${key}`, "X-Lific-Worker": "worker-b" } });
  assert.deepEqual(identifiers(await rest.json()), ["CAP-501"]);
  assert.deepEqual(identifiers(JSON.parse(cli("issue", "list", "--project", "CAP", "--status", "todo", "--assignee", "none", "--workable"))), ["CAP-501"]);

  const project = `${base}/CAP`;
  const work = page.getByTestId("overview-work");
  const tab = async (name: string, expected: string[]) => {
    await work.getByRole("tab", { name: new RegExp(`^${name}`) }).click();
    assert.deepEqual(await ids(work), expected);
  };
  await page.goto(`${project}/overview`);
  for (let pass = 0; pass < 2; pass++) {
    if (pass) await page.reload();
    await work.waitFor();
    assert.match(await page.getByTestId("pulse-open").innerText(), /^4\s+open\b/);
    assert.deepEqual(await ids(page.getByTestId("overview-person")), ["CAP-502"]);
    await tab("Needs attention", ["CAP-1", "CAP-2", "CAP-501", "CAP-502"]);
    await tab("Blocked", ["CAP-1"]);
    assert.match(await work.innerText(), /Blocked by CAP-501/);
    await tab("For a person", ["CAP-502"]);
    await tab("Ready for agents", ["CAP-501"]);
    const modules = page.getByTestId("overview-modules");
    assert.match(await modules.innerText(), /Boundary\s+99%\s+4 open\s+Other/);
    assert.match(await page.getByTestId("overview-labels").innerText(), /beyond\s+2\s+shared\s+0/);
  }
  await claim(false);
  await work.locator('[data-identifier="CAP-2"]').waitFor();
  assert.deepEqual(await ids(work), ["CAP-2", "CAP-501"]);
  await claim(true);
  await work.locator('[data-identifier="CAP-2"]').waitFor({ state: "detached" });
  // A lease can expire with the tab still open, without a write or event.
  sql.run("UPDATE issue_claims SET expires_at=datetime('now','+4 seconds') WHERE issue_id=?", [id(2)]);
  sql.run("UPDATE issues SET status='active' WHERE id=?", [id(501)]);
  await page.reload();
  await tab("In progress", ["CAP-501"]);
  await tab("Ready for agents", []);
  await work.locator('[data-identifier="CAP-2"]').waitFor();
  assert.deepEqual(await ids(work), ["CAP-2"]);
  await page.route("**/index?view=overview", failRead);
  // A failed refresh keeps the last answer; a failed first load says so.
  const refresh = page.waitForResponse((r) => r.url().includes("/index?view=overview"));
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await refresh;
  await page.waitForTimeout(300);
  assert.deepEqual(await ids(work), ["CAP-2"]);
  await page.reload();
  await page.getByText("Fixture read failed").waitFor();
  assert.equal(await work.count(), 0);
  await page.unroute("**/index?view=overview");

  await page.goto(`${project}/graph`);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const edge = (from: number, to: number) => page.locator(`.svelte-flow__edge[data-id="${id(from)}:${id(to)}:blocks"] .svelte-flow__edge-path`);
  await button("Linked 2").waitFor();
  await button("Unlinked 2").waitFor();
  await edge(501, 1).waitFor({ state: "attached" });
  const graphIds = async () => (await page.locator(".svelte-flow__node .font-mono").allTextContents()).map((s) => s.trim()).sort();
  assert.deepEqual(await graphIds(), ["CAP-1", "CAP-501"]);
  await button("Unlinked 2").click();
  await page.locator(".svelte-flow__node").getByText("CAP-502", { exact: true }).waitFor();
  assert.deepEqual(await graphIds(), ["CAP-2", "CAP-502"]);
  await button("Linked 2").click();
  // A horizontal SVG path has zero bounding-box height. Click the actual
  // stroke rather than asking Playwright for a point inside that box.
  const [x, y] = await (await page.waitForFunction(() => {
    const node = document.querySelector<SVGPathElement>(".svelte-flow__edge-path");
    if (!node || !node.getScreenCTM()) return null;
    const point = node.getPointAtLength(node.getTotalLength() / 2).matrixTransform(node.getScreenCTM()!);
    if (!document.elementFromPoint(point.x, point.y)?.closest(".svelte-flow__edge")) return null;
    return [point.x, point.y];
  })).jsonValue() as number[];
  await page.mouse.click(x, y);
  await page.getByRole("menuitem", { name: "Reverse direction", exact: true }).click();
  await edge(1, 501).waitFor({ state: "attached" });
  sql.run("INSERT INTO issue_relations VALUES(?,?,'blocks')", [id(3), id(2)]);
  await page.reload();
  await edge(1, 501).waitFor({ state: "attached" });
  assert.equal(await edge(3, 2).count(), 0);
  await button("Closed issues").click();
  await edge(3, 2).waitFor({ state: "attached" });
  await button("Linked 4").waitFor();
  await button("Unlinked 498").waitFor();

  sql.run("INSERT INTO issues(project_id,sequence,module_id,title) VALUES(?,503,?,'Other module')", [pid, other]);
  await page.goto(`${project}/modules`);
  await page.getByText(/^498\/502 done/).first().waitFor();
  await page.goto(`${project}/modules/${moduleId}`);
  await page.getByText(/^498\/502 done/).waitFor();
  await page.getByRole("button", { name: /^Closed/ }).click();
  await page.getByText("CAP-502", { exact: true }).waitFor();
  const members = await page.locator("main button span.font-mono").allTextContents();
  assert.deepEqual(members.map((s) => s.trim()).sort(), Array.from({ length: 502 }, (_, n) => `CAP-${n+1}`).sort());
  await button("More actions").first().click();
  await page.getByRole("menuitem", { name: /Delete module/ }).click();
  await page.getByText(/502 issues will be unassigned/).waitFor();
  await page.route(`**/projects/${pid}/index`, failRead);
  await page.reload();
  await page.getByText("Couldn't load this module").waitFor();
  assert.equal(await button("More actions").count(), 0);
  await page.unroute(`**/projects/${pid}/index`);

  await page.goto(`${project}/settings`);
  const labels = page.locator("#settings-labels");
  await labels.getByTitle("View beyond issues").getByText("2 issues").waitFor();
  assert.match(await labels.getByTitle("View shared issues").innerText(), /1 issue · 1 page/);
  await labels.getByTitle("Rename").filter({ hasText: "shared" }).click();
  const edit = labels.locator('input[maxlength="40"]:focus');
  await edit.fill("renamed");
  await edit.press("Enter");
  await labels.getByTitle("View renamed issues").waitFor();
  assert.match(await labels.innerText(), /1 issue · 1 page/);
  await page.reload();
  await labels.getByTitle("View beyond issues").waitFor();
  await page.route(`**/projects/${pid}/index`, failRead);
  const usage = page.waitForResponse((r) => r.url().endsWith(`/projects/${pid}/index`));
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await usage;
  await page.waitForTimeout(300);
  assert.ok(await labels.getByTitle("View beyond issues").isVisible());
  await page.reload();
  await labels.getByText(/Couldn't load label usage/).waitFor();
  assert.doesNotMatch(await labels.innerText(), /unused/);
  await page.unroute(`**/projects/${pid}/index`);
  await labels.getByText("Try again").click();
  await labels.getByTitle("View renamed issues").waitFor();

  // Opening confirmations must read the count again, independently of
  // Settings load. Neither destructive action is submitted.
  await page.route("**/issue-counts", failRead);
  for (const [n, action] of ["Archive", "Delete"].entries()) {
    await button(`${action} this project`).click();
    await page.getByText(/Couldn't count this project's issues/).nth(n).waitFor();
    assert.equal(await button(action === "Delete" ? "Delete permanently" : "Archive").count(), 0);
  }
  await page.unroute("**/issue-counts");
  sql.run("UPDATE issues SET deleted_at=datetime('now') WHERE id=?", [id(503)]);
  await button("Archive this project").click();
  await page.getByText(/CAP and its 502 issues outside the trash/).waitFor();
  sql.run("UPDATE issues SET deleted_at=NULL WHERE project_id=? AND sequence=503", [pid]);
  await button("Delete this project").click();
  await page.getByText(/Deletes the entire project, including 503 issues outside the trash/).waitFor();
}

let server: ReturnType<typeof Bun.spawn> | undefined;
let browser: Browser | undefined;
let sql: Database | undefined;
try {
  cli("init", "--no-service", "--name", "Scope", "--auth-mode", "passwords", "--password", password);
  for (const project of ["POOL", "CAP"]) cli("project", "create", "--identifier", project, "--name", project);
  sql = new Database(db);
  sql.exec("PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON");
  const pid = (name: string) => (sql!.query("SELECT id FROM projects WHERE identifier=?").get(name) as { id: number }).id;
  sql.run(`WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<500)
    INSERT INTO issues(project_id,sequence,title,status,priority)
    SELECT ?,i,'Fresh '||i,'todo','high' FROM n`, [pid("POOL")]);
  sql.run(`INSERT INTO issues(project_id,sequence,title,status,priority,created_at,updated_at)
    VALUES(?,501,'Older medium','todo','medium',datetime('now','-30 days'),datetime('now','-30 days')),
          (?,502,'Uncommitted urgent','backlog','urgent',datetime('now','-60 days'),datetime('now','-60 days'))`,
    [pid("POOL"), pid("POOL")]);
  const port = await freePort();
  const base = `http://127.0.0.1:${port}`;
  await Bun.write(config, `[server]\nhost="127.0.0.1"\nport=${port}\n[auth]\nrequired=true\n[backup]\nenabled=false\n`);
  server = Bun.spawn([...command, "start"], { cwd: scratch, env, stdout: "ignore", stderr: "inherit" });
  const until = Date.now() + 20_000;
  while (!(await fetch(`${base}/api/health`).catch(() => null))?.ok) {
    assert(Date.now() < until && server.exitCode === null, "server failed to start");
    await Bun.sleep(100);
  }
  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
  const page = await browser.newPage({ viewport: { width: 1520, height: 1050 }, reducedMotion: "reduce" });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(12_000);
  await page.goto(`${base}/login`);
  await page.fill("#login-identity", "scope");
  await page.fill("#login-password", password);
  await page.click("button[type=submit]");
  await home(page);
  await poolOverview(page, base);
  await checkProject(page, base, sql, pid("CAP"));
  assert.deepEqual(errors, []);
  console.log("ok  Complete work, claims, ranking, Backlog kept out of agent work, graph, module, label usage and confirmation totals");
} finally {
  await browser?.close();
  if (server) {
    server.kill();
    await server.exited;
  }
  sql?.close();
  rmSync(scratch, { recursive: true, force: true });
}
