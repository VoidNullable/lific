#!/usr/bin/env bun
/**
 * Every published screenshot of the web app: the lific.dev landing page's,
 * the README's, and the board behind the link preview.
 *
 * Self-terminating: spawns the debug binary on a free port with a scratch
 * config and DB, seeds the page's story (project APP, a two-person team and
 * their two agents shipping offline sync), spreads the seeded timestamps
 * over the past week, captures the images and tears everything down.
 *
 * Agent actions go through /mcp and people's through a web session, so the
 * history in the shots reads "via mcp" and "via web" because it is.
 *
 * Run:  cd e2e && bun run shots:landing [shot ...]
 *   Needs target/debug/lific (or $LIFIC_BIN), web/dist and magick.
 *   Images land in site/public, docs/assets and promo/public. OUT, when set,
 *   receives all of them instead; RAW also receives each uncropped view as a
 *   PNG, for checking a layout change. Shot names (home, phone, board, cards,
 *   activity, issue, evidence, plan, hero) limit the run.
 *
 *   Without OUT it also updates the width and height each site page gives.
 *
 * The hero shot is the backdrop of promo/'s Hero composition. shots/all.sh
 * runs this and then renders that, for every image in one command.
 *
 * The two terminal images on the page (agents-session, everyone-agent) are
 * not the web app; all.sh renders them, too. They come from the AgentsStill and EveryoneSplit
 * compositions in promo/.
 */
import { chromium, type Browser, type Locator, type Page } from "playwright";
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Database } from "bun:sqlite";

const ROOT = resolve(import.meta.dir, "..", "..");
const BIN = process.env.LIFIC_BIN ?? join(ROOT, "target", "debug", "lific");
const OUT = process.env.OUT;
const SITE = OUT ?? join(ROOT, "site", "public");
const README = OUT ?? join(ROOT, "docs", "assets");
const PROMO = OUT ?? join(ROOT, "promo", "public");
const RAW = process.env.RAW;
const ONLY = new Set(process.argv.slice(2));
const want = (n: string) => ONLY.size === 0 || ONLY.has(n);
const PW = "landing-shots-password-2026";
// A zone where it is morning now, so Home greets the way the page's story does.
const TZ = process.env.TZ_SHOTS ?? (() => {
  const zones = ["America/Chicago", "America/Los_Angeles", "Pacific/Honolulu", "Pacific/Auckland", "Asia/Tokyo", "Asia/Singapore", "Asia/Kolkata", "Europe/Berlin", "Europe/London", "America/Sao_Paulo", "America/New_York"];
  const hour = (z: string) => Number(new Intl.DateTimeFormat("en-US", { hour: "numeric", hour12: false, timeZone: z }).format(new Date()));
  return zones.find((z) => hour(z) >= 8 && hour(z) <= 11) ?? "UTC";
})();

// ── plumbing ─────────────────────────────────────────────────────────────
function cli(config: string, db: string, args: string[]): string {
  return execFileSync(BIN, ["--config", config, "--db", db, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
}
function freePort(): Promise<number> {
  return new Promise((res, rej) => {
    const srv = createServer();
    srv.listen(0, "127.0.0.1", () => {
      const a = srv.address();
      if (a && typeof a === "object") { const p = a.port; srv.close(() => res(p)); }
      else srv.close(() => rej(new Error("no port")));
    });
  });
}
async function waitForServer(url: string, ms: number) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    try { if ((await fetch(url)).ok) return; } catch {}
    await Bun.sleep(150);
  }
  throw new Error(`server did not answer at ${url}`);
}

let base = "";
let serverLog = "";
function startServer(config: string, db: string, port: number): ChildProcess {
  const s = spawn(BIN, ["--config", config, "--db", db, "start", "--port", String(port), "--host", "127.0.0.1"], { stdio: ["ignore", "pipe", "pipe"] });
  s.stdout?.on("data", (d: Buffer) => (serverLog += d.toString()));
  s.stderr?.on("data", (d: Buffer) => (serverLog += d.toString()));
  return s;
}
function stopServer(s: ChildProcess): Promise<void> {
  return new Promise((res) => {
    if (s.exitCode !== null) return res();
    const t = setTimeout(() => { s.kill("SIGKILL"); }, 8000);
    s.once("exit", () => { clearTimeout(t); res(); });
    s.kill("SIGTERM");
  });
}

type Person = "blake" | "ada";
type Agent = "opencode" | "cursor";
// API keys for the agents, web session cookies for the people.
const keys: Record<string, string> = {};
const BROWSER = "Mozilla/5.0 (X11; Linux x86_64) Chrome/130.0 Safari/537.36";

/** A person acting in the web app: the session cookie makes it "via web". */
async function web(who: Person, method: string, path: string, body?: unknown): Promise<any> {
  const res = await fetch(`${base}/api${path}`, {
    method,
    headers: { Cookie: keys[who], Origin: base, "User-Agent": BROWSER, "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${who} ${method} ${path}: ${res.status} ${text}`);
  return text ? JSON.parse(text) : null;
}

/** An agent calling a tool: the same request its MCP client sends. */
async function mcp(who: Agent, tool: string, args: Record<string, unknown>): Promise<string> {
  const res = await fetch(`${base}/mcp`, {
    method: "POST",
    headers: { Authorization: `Bearer ${keys[who]}`, "Content-Type": "application/json", Accept: "application/json, text/event-stream" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: tool, arguments: args } }),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${who} ${tool}: ${res.status} ${text}`);
  const reply = JSON.parse(text.startsWith("{") ? text : text.split("\n").find((l) => l.startsWith("data:"))!.slice(5));
  const out = (reply.result?.content ?? []).map((c: any) => c.text ?? "").join("\n");
  if (reply.error || reply.result?.isError) throw new Error(`${who} ${tool}: ${JSON.stringify(reply.error ?? out)}`);
  return out;
}

async function login(who: Person): Promise<string> {
  const res = await fetch(`${base}/api/auth/login`, {
    method: "POST",
    headers: { "Content-Type": "application/json", Origin: base, "User-Agent": BROWSER },
    body: JSON.stringify({ identity: who, password: PW }),
  });
  const cookie = res.headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
  if (!res.ok || !cookie) throw new Error(`login ${who}: ${res.status} ${await res.text()}`);
  return cookie;
}

// ── virtual clock ────────────────────────────────────────────────────────
// Each seeded event runs at a "minutes ago" mark. Before an event we note
// the highest row id of every timestamped table; afterwards the rows written
// in that span get the event's time. Events run oldest first, so ids and
// times stay in the same order.
const NOW = Date.now();
const TABLES: [string, string[]][] = [
  ["audit_log", ["ts"]],
  ["comments", ["created_at", "updated_at"]],
  ["status_transitions", ["created_at"]],
  ["issue_waits", ["created_at"]],
  ["plans", ["created_at", "updated_at"]],
  ["plan_steps", ["created_at"]],
  ["modules", ["created_at", "updated_at"]],
];
let reader: Database;
const marks: { minsAgo: number; max: Record<string, number> }[] = [];
function maxIds(): Record<string, number> {
  const out: Record<string, number> = {};
  for (const [t] of TABLES) out[t] = (reader.query(`SELECT COALESCE(MAX(id),0) AS m FROM ${t}`).get() as any).m;
  return out;
}
function at(minsAgo: number) { marks.push({ minsAgo, max: maxIds() }); }
const D = 24 * 60, H = 60;
const fmt = (ms: number) => new Date(ms).toISOString().slice(0, 19).replace("T", " ");

function rewriteTimes(dbPath: string) {
  const db = new Database(dbPath);
  const finalMax: Record<string, number> = {};
  for (const [t] of TABLES) finalMax[t] = (db.query(`SELECT COALESCE(MAX(id),0) AS m FROM ${t}`).get() as any).m;
  db.exec("BEGIN");
  // Update triggers would stamp "now" and write audit rows for these
  // rewrites; set them aside for the duration.
  const touched = ["issues", "pages", "comments", "modules", "plans", "plan_steps", "issue_waits", "status_transitions", "audit_log", "issue_assignees", "projects", "users"];
  const triggers = db.query(`SELECT name, sql FROM sqlite_master WHERE type='trigger' AND tbl_name IN (${touched.map(() => "?").join(",")})`).all(...touched) as { name: string; sql: string }[];
  for (const t of triggers) db.exec(`DROP TRIGGER "${t.name}"`);
  const start = fmt(NOW - 30 * D * 60_000);
  for (const [t, cols] of TABLES) {
    // Rows written before the first mark (CLI setup) belong to day one.
    const first = marks[0].max[t];
    if (first > 0) {
      const set = cols.map((c) => `${c} = datetime(?, '+' || id || ' seconds')`).join(", ");
      db.query(`UPDATE ${t} SET ${set} WHERE id <= ?`).run(...cols.map(() => start), first);
    }
    for (let i = 0; i < marks.length; i++) {
      const lo = marks[i].max[t];
      const hi = i + 1 < marks.length ? marks[i + 1].max[t] : finalMax[t];
      if (hi <= lo) continue;
      const set = cols.map((c) => `${c} = datetime(?, '+' || (id - ${lo}) || ' seconds')`).join(", ");
      db.query(`UPDATE ${t} SET ${set} WHERE id > ? AND id <= ?`).run(...cols.map(() => fmt(NOW - marks[i].minsAgo * 60_000)), lo, hi);
    }
  }
  // Issues take their times from their own history.
  db.exec(`
    UPDATE issues SET
      created_at = COALESCE((SELECT MIN(ts) FROM audit_log a WHERE a.entity_type='issue' AND a.entity_id=issues.id), created_at),
      updated_at = COALESCE((SELECT MAX(ts) FROM audit_log a WHERE (a.entity_type='issue' AND a.entity_id=issues.id) OR a.issue_id=issues.id), updated_at);
    UPDATE issue_assignees SET created_at = (SELECT created_at FROM issues WHERE issues.id = issue_assignees.issue_id);
  `);
  db.query("UPDATE projects SET created_at = ?").run(start);
  db.query("UPDATE users SET created_at = ?").run(start);
  for (const t of triggers) db.exec(t.sql);
  db.exec("COMMIT");
  db.close();
}

// ── the story ────────────────────────────────────────────────────────────
// APP is a mobile app getting offline sync. Blake and Ada each run an agent.
// The numbers match the terminal images and the copy on the page: APP-42
// closed with a test run as evidence, APP-43 is the next plan step and an
// agent holds it, APP-44 waits on Blake, APP-51 asks him to pick a date.
const md = (s: string) => s.replace(/^\n/, "").replace(/^ {4}/gm, "");
interface Seeded { project: number; ids: Record<string, string>; nums: Record<string, number>; plan: number }

async function seed(project: number): Promise<Seeded> {
  const ids: Record<string, string> = {};
  const nums: Record<string, number> = {};
  let plan = 0;

  at(9 * D);
  for (const [name, description] of [["Sync", "The op queue, conflict handling and the server protocol."], ["Launch", "Everything between code complete and the store listing."]]) {
    await web("blake", "POST", "/modules", { project_id: project, name, description, status: "active" });
  }
  for (const [name, color] of [["sync", "#2DD4BF"], ["launch", "#A78BFA"], ["ops", "#FB923C"], ["bug", "#F87171"]]) {
    await web("blake", "POST", "/labels", { project_id: project, name, color });
  }

  type Ev = { t: number; run: () => Promise<unknown> };
  const evs: Ev[] = [];
  const isAgent = (who: Person | Agent): who is Agent => who === "opencode" || who === "cursor";
  // People file in the web app, agents with create_issue; both take the same fields.
  const issue = (t: number, key: string, by: Person | Agent, fields: { title: string; description: string; priority: string; module: string; labels: string[]; status?: string; assignees?: string[] }) =>
    evs.push({ t, run: async () => {
      const reply = isAgent(by)
        ? await mcp(by, "create_issue", { project: "APP", status: "todo", ...fields })
        : (await web(by, "POST", "/issues", { project_id: project, status: "todo", ...fields, module_id: (reader.query("SELECT id FROM modules WHERE name = ?").get(fields.module) as any).id })).identifier;
      const id = /APP-(\d+)/.exec(reply);
      if (!id) throw new Error(`no identifier in: ${reply}`);
      ids[key] = id[0];
      nums[key] = (reader.query("SELECT id FROM issues WHERE project_id = ? AND sequence = ?").get(project, Number(id[1])) as any).id;
    } });
  const status = (t: number, key: string, by: Person | Agent, to: string, evidence?: string) =>
    evs.push({ t, run: () => isAgent(by)
      ? mcp(by, "update_issue", { identifier: ids[key], status: to, ...(evidence ? { evidence } : {}) })
      : web(by, "PUT", `/issues/${nums[key]}`, { status: to }) });

  // APP-39 to APP-52, in filing order.
  issue(8 * D, "schema", "opencode", { title: "Schema migration for pending ops", priority: "high", module: "Sync", labels: ["sync"],
    description: "Add the `pending_ops` table: one row per local change that the server has not acknowledged, with the op, its target row and a monotonic sequence." });
  issue(8 * D - 10, "queue", "opencode", { title: "Write-ahead op queue", priority: "high", module: "Sync", labels: ["sync"],
    description: "Write every local change to `pending_ops` before applying it, and drain the queue in order when the connection returns." });
  issue(8 * D - 20, "restart", "cursor", { title: "Queue survives an app restart", priority: "medium", module: "Sync", labels: ["sync"],
    description: "Killing the app mid-drain must not lose or repeat an op. Resume from the last acknowledged sequence." });
  issue(8 * D - 30, "conflict", "blake", { title: "Conflict resolution", priority: "medium", module: "Sync", labels: ["sync"],
    description: md(`
    Two devices can edit the same row while offline. Decide which write wins when both queues drain.

    - Detect ops that touch a row changed on the server since the op was queued
    - Merge by last write per field`) });
  issue(8 * D - 40, "retry", "blake", { title: "Retry with exponential backoff", priority: "high", module: "Sync", labels: ["sync"],
    description: "A failed drain retries immediately and forever. Back off from 1 s, doubling, with jitter, and stop at the limits approved for the launch." });
  issue(5 * D, "limits", "opencode", { title: "Approve retry limits", priority: "medium", module: "Sync", labels: ["sync"],
    description: md(`
    The backoff needs two numbers that are product decisions, not engineering ones:

    - [ ] Give up after 8 attempts (about 4 minutes)
    - [ ] Tell the person after the third failure`) });
  issue(4 * D, "telemetry", "ada", { title: "Count dropped ops in telemetry", priority: "low", status: "backlog", module: "Sync", labels: ["sync"],
    description: "We cannot tell how often a drain gives up. Count it per app version." });
  issue(4 * D - 40, "ios", "ada", { title: "Background sync on iOS", priority: "medium", status: "backlog", module: "Sync", labels: ["sync"],
    description: "Drain the queue from a background task when the OS gives us a window." });
  issue(3 * D, "compress", "cursor", { title: "Compress op payloads over 4 KB", priority: "medium", module: "Sync", labels: ["sync"],
    description: "Large note bodies make a drain slow on a weak connection. Gzip the payload when it passes 4 KB." });
  issue(2 * D, "header", "ada", { title: "Sync status in the header", priority: "medium", module: "Sync", labels: ["sync"],
    description: "Show Synced, Syncing or Offline with the number of changes waiting, next to the account menu." });
  issue(2 * D - 50, "corrupt", "cursor", { title: "Crash when the queue file is corrupt", priority: "high", module: "Sync", labels: ["sync", "bug"],
    description: "A truncated queue file crashes the app at launch. Move it aside, start a new queue and report it." });
  issue(1 * D, "docs", "blake", { title: "Explain offline edits on the help site", priority: "low", module: "Launch", labels: ["launch"],
    description: "One page: what happens to changes made without a connection, and what a conflict looks like." });
  issue(2 * H, "date", "opencode", { title: "Pick the launch date", priority: "high", module: "Launch", labels: ["launch"], assignees: ["blake"],
    description: md(`
    The store listing needs a date before I can file the submission. Tick one:

    - [ ] Jan 12 (after the beta)
    - [ ] Jan 19 (gives docs a week)
    - [ ] Feb 2`) });
  issue(90, "contract", "ada", { title: "Sign the vendor contract", priority: "low", module: "Launch", labels: ["ops"], assignees: ["human"],
    description: "The push notification vendor sent the renewal. Needs a signature from someone with authority to sign." });

  // An earlier, finished plan, so the offline sync plan is the project's second.
  evs.push({ t: 8 * D + 30, run: () => web("blake", "POST", "/plans", { project_id: project, title: "Beta feedback triage", steps: [{ title: "Read the beta survey", done: true }, { title: "File what is worth fixing", done: true }] }) });
  // Steps that mirror an issue tick themselves when the issue closes, so the
  // plan has to exist before the first of them does.
  evs.push({ t: 8 * D - 60, run: async () => {
    const p = await web("blake", "POST", "/plans", { project_id: project, title: "Ship offline sync", steps: [
      { title: "Schema migration for pending ops", issue_id: nums.schema },
      { title: "Write-ahead op queue", issue_id: nums.queue },
      { title: "Conflict resolution", description: "Two devices, one row: the last write to each field wins.", issue_id: nums.conflict, steps: [{ title: "Detect conflicting ops" }, { title: "Last-write-wins merge" }] },
      { title: "Retry with exponential backoff", issue_id: nums.retry },
      { title: "Feature flag and rollout notes" },
    ] });
    plan = p.sequence;
    if (plan !== 2) throw new Error(`expected APP-PLAN-2, got plan ${JSON.stringify(p).slice(0, 200)}`);
  } });

  status(7 * D, "schema", "opencode", "active");
  status(6 * D - 10, "schema", "opencode", "done", "cargo test: 388 passed, 0 failed. Migration runs forward and back on a copy of the beta database.");
  status(5 * D + 40, "queue", "opencode", "active");
  status(3 * D + 20, "queue", "opencode", "done", "cargo test: 401 passed, 0 failed.");
  status(4 * D, "restart", "cursor", "active");
  status(3 * D - 30, "restart", "cursor", "done", "Killed the app at each of the 6 drain checkpoints: no lost or repeated ops.");

  // APP-42, the issue the page shows: who did what, and through which door.
  status(1 * D, "conflict", "opencode", "active");
  for (const [t, title] of [[14 * H, "Detect conflicting ops"], [6 * H, "Last-write-wins merge"]] as const) {
    evs.push({ t, run: () => mcp("opencode", "update_plan_step", { plan: "APP-PLAN-2", step_id: (reader.query("SELECT id FROM plan_steps WHERE title = ?").get(title) as any).id, done: true }) });
  }
  evs.push({ t: 10 * H, run: () => web("ada", "PUT", `/issues/${nums.conflict}`, { priority: "high" }) });
  evs.push({ t: 9 * H, run: () => mcp("cursor", "update_issue", { identifier: ids.conflict, old_string: "Merge by last write per field", new_string: "Merge by last write per field, using the server's clock" }) });
  status(5 * H, "conflict", "opencode", "done", "cargo test: 412 passed, 0 failed.");

  status(40, "header", "ada", "active");
  evs.push({ t: 2 * H - 5, run: () => mcp("opencode", "link_issues", { target: ids.limits, relation_type: "blocks", user: "blake", note: "Two numbers only a person can pick" }) });

  evs.sort((a, b) => b.t - a.t);
  for (const ev of evs) { at(ev.t); await ev.run(); }

  // The agent's morning: it reads the plan, starts the next step and holds it.
  at(3);
  await mcp("opencode", "update_issue", { identifier: ids.retry, status: "active" });
  await bot("opencode", "POST", `/issues/${nums.retry}/claim`, { minutes: 60 }, { "X-Lific-Worker": "mcp-7f3a" });
  at(0);

  console.log("seeded", Object.values(ids).join(" "));
  return { project, ids, nums, plan };
}

/** An agent's REST call, for the few things the page's story needs that have no tool. */
async function bot(who: Agent, method: string, path: string, body?: unknown, extra: Record<string, string> = {}): Promise<any> {
  const res = await fetch(`${base}/api${path}`, {
    method,
    headers: { Authorization: `Bearer ${keys[who]}`, "Content-Type": "application/json", ...extra },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${who} ${method} ${path}: ${res.status} ${text}`);
  return text ? JSON.parse(text) : null;
}

// ── capture ──────────────────────────────────────────────────────────────
async function signIn(ctx: any, who: Person): Promise<Page> {
  const page = await ctx.newPage();
  await page.goto(`${base}/login`, { waitUntil: "load" });
  await page.fill("#login-identity", who);
  await page.fill("#login-password", PW);
  await page.click("button[type=submit]");
  await page.waitForURL((u: URL) => !u.href.includes("login"), { timeout: 15_000 });
  return page;
}
async function settle(page: Page, extra = 600) {
  await page.evaluate(async () => { await (document as any).fonts.ready; });
  await page.waitForLoadState("networkidle").catch(() => {});
  await page.waitForTimeout(extra);
}
type Clip = { x: number; y: number; width: number; height: number };
async function box(loc: Locator): Promise<Clip> {
  const b = await loc.first().boundingBox();
  if (!b) throw new Error(`not on screen: ${loc}`);
  return b;
}
const bottom = (b: Clip) => b.y + b.height;
const right = (b: Clip) => b.x + b.width;
function span(left: number, top: number, rightEdge: number, bottomEdge: number): Clip {
  return { x: Math.round(left), y: Math.round(top), width: Math.round(rightEdge - left), height: Math.round(bottomEdge - top) };
}

let scratchDir = "";
/** Write a PNG as name.webp in a folder and report its size. */
function publish(png: string, name: string, dir = SITE) {
  const out = join(dir, `${name}.webp`);
  execFileSync("magick", [png, "-quality", "88", "-define", "webp:method=6", out]);
  const [width, height] = execFileSync("magick", ["identify", "-format", "%w %h", out], { encoding: "utf8" }).split(" ").map(Number);
  console.log(`${name}.webp ${width}x${height}`);
  if (!OUT && dir === SITE) sizeMarkup(name, width, height);
}
/** Every page that shows the image names its size, so the page doesn't jump while it loads. */
function sizeMarkup(name: string, width: number, height: number) {
  const tag = new RegExp(`(src="/${name}\\.webp"\\s+width=\\{)\\d+(\\}\\s+height=\\{)\\d+`, "g");
  for (const file of new Bun.Glob("app/**/*.tsx").scanSync({ cwd: join(ROOT, "site"), absolute: true })) {
    const before = readFileSync(file, "utf8");
    const after = before.replace(tag, `$1${width}$2${height}`);
    if (after !== before) writeFileSync(file, after);
  }
  // "For teams" sets two windows side by side, level because their columns share the images' widths.
  published[name] = width;
  const [history, plan] = [published["teams-activity"], published["teams-plan"]];
  if (history && plan) {
    const file = join(ROOT, "site/app/components/sections/ForTeams.tsx");
    writeFileSync(file, readFileSync(file, "utf8").replace(/grid-cols-\[\d+fr_\d+fr\]/, `grid-cols-[${history}fr_${plan}fr]`));
  }
}
const published: Record<string, number> = {};
/** Screenshot a clip of the viewport (all of it when RAW is set, as name.full.png) and publish the clip. */
async function shot(page: Page, name: string, clip: Clip, dir = SITE) {
  await page.mouse.move(1, 1);
  await settle(page);
  if (RAW) await page.screenshot({ path: join(RAW, `${name}.full.png`) });
  const png = join(RAW ?? scratchDir, `${name}.png`);
  await page.screenshot({ path: png, clip });
  publish(png, name, dir);
  return png;
}
/** Lay element screenshots, each `width` CSS pixels wide, out as one rounded panel: the README's strip of board cards. */
async function panel(browser: Browser, name: string, width: number, columns: string[][], stacked: boolean) {
  const ctx = await browser.newContext({ viewport: { width: 1200, height: 900 }, deviceScaleFactor: 2 });
  const page = await ctx.newPage();
  const cells = columns.map((shots) => `<div>${shots.map((png) => `<img src="data:image/png;base64,${png}">`).join("")}</div>`).join("");
  await page.setContent(`<!doctype html><style>
    body { margin: 0; background: transparent }
    #panel { display: grid; grid-auto-flow: ${stacked ? "row" : "column"}; width: max-content; overflow: hidden; border-radius: 12px; background: #0d1110 }
    #panel > div { padding: 6px 8px 8px }
    #panel > div + div { border-${stacked ? "top" : "left"}: 1px solid #39413f }
    img { display: block; width: ${width}px }
  </style><div id="panel">${cells}</div>`);
  await page.evaluate(() => Promise.all([...document.images].map((i) => i.decode())));
  const png = join(RAW ?? scratchDir, `${name}.png`);
  await page.locator("#panel").screenshot({ path: png, omitBackground: true });
  publish(png, name, README);
  await ctx.close();
}

async function capture(browser: Browser, s: Seeded) {
  const errors: string[] = [];
  const desktop = async (width: number, height: number) => {
    const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: 2, colorScheme: "dark", reducedMotion: "reduce", timezoneId: TZ });
    const page = await signIn(ctx, "blake");
    page.setDefaultTimeout(15_000);
    page.on("pageerror", (e: Error) => errors.push(String(e)));
    page.on("console", (m: any) => { if (m.type() === "error") errors.push(`console: ${m.text()}`); });
    return { ctx, page, go: async (hash: string) => { await page.goto(`${base}/#${hash}`); await settle(page, 900); } };
  };

  // Board preferences are kept per account (web/src/lib/issues/persistence.ts).
  const me = (await web("blake", "GET", "/auth/me")).id;
  const hideColumns = (page: Page, statuses: string[]) =>
    page.evaluate(([key, value]) => localStorage.setItem(key, value), [`lific:board:hidden-statuses:private:${me}:APP`, JSON.stringify(statuses)]);

  // Home, without the sidebar: what waits on Blake, what agents can take,
  // what one of them holds right now, and the open work below. The phone
  // on the landing page hangs off this window, so it needs the height.
  if (want("home")) {
    const { ctx, page, go } = await desktop(1280, 1200);
    await go("/");
    const home = await box(page.locator(".home"));
    const rows = await Promise.all(["claimed-now", "open-by-age"].map((id) => box(page.getByTestId(id))));
    await shot(page, "humans-home", span(home.x, home.y, right(home), Math.max(...rows.map(bottom))));
    await ctx.close();
  }

  // The same morning on a phone: Blake ticks the agent's checklist. The
  // board and the activity come after it in the story, so they run it too.
  const board = want("board") || want("cards");
  if (want("phone") || board || want("activity")) {
    const ctx = await browser.newContext({ viewport: { width: 360, height: 700 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true, colorScheme: "dark", reducedMotion: "reduce", timezoneId: TZ });
    const page = await signIn(ctx, "blake");
    await page.goto(`${base}/#/APP/issues/${s.ids.date}`);
    await settle(page, 1200);
    await page.locator(".cm-content input.cm-md-task").nth(1).tap();
    await page.getByRole("button", { name: /^Activity/ }).tap();
    await page.getByText(/edited the description/).first().waitFor();
    await settle(page, 800);
    const screen = join(RAW ?? scratchDir, "humans-phone.screen.png");
    await page.screenshot({ path: screen });
    const chrome = await page.evaluate(() => {
      for (let e: Element | null = document.elementFromPoint(8, 8); e; e = e.parentElement) {
        const c = getComputedStyle(e).backgroundColor;
        if (c && c !== "rgba(0, 0, 0, 0)" && c !== "transparent") return c;
      }
      return "#1c2120";
    });
    await ctx.close();
    if (want("phone")) await framePhone(browser, screen, chrome);
  }

  // Blake closes the issue he just answered, from the web app.
  if (board || want("activity")) {
    await web("blake", "PUT", `/issues/${s.nums.date}`, { status: "done" });
    const { ctx, page, go } = await desktop(1500, 800);
    if (board) {
      await hideColumns(page, ["backlog", "cancelled"]);
      await go("/APP/board");
      const columns = page.locator("div.snap-start");
      if ((await columns.count()) !== 3) throw new Error(`board: expected Todo, Active and Done, found ${await columns.count()} columns`);
      const first = await box(columns.first()), last = await box(columns.last());
      // Same shape as the terminal image it sits beside (703 x 502 next to 1029 x 502).
      if (want("board")) {
        const png = await shot(page, "everyone-board", span(first.x, first.y, right(last), first.y + (right(last) - first.x) * 502 / 1029));
        publish(png, "readme-board", README);
      }
      if (want("cards")) {
        await page.mouse.move(1, 1);
        const cards: string[][] = [];
        let width = 0;
        for (const [i, id] of [s.ids.limits, s.ids.retry, s.ids.conflict].entries()) {
          const column = columns.nth(i);
          const card = column.locator("article", { hasText: id });
          await card.scrollIntoViewIfNeeded();
          const [c, k] = [await box(column), await box(card)];
          // One card stands for its column here, so the heading drops its count and buttons.
          await column.getByText(/^(todo|active|done)$/i).first().evaluate((name) => {
            for (let e = name.nextElementSibling; e; e = e.nextElementSibling) (e as HTMLElement).style.visibility = "hidden";
          });
          width = Math.round(k.width);
          const head = { x: Math.round(k.x), y: Math.round(c.y), width, height: 40 };
          const heading = (await page.screenshot({ clip: head })).toString("base64");
          // Cards rest on fractions of a pixel in their columns. A copy on a
          // whole one keeps the three level with each other in the strip.
          const clip = { x: 0, y: 0, width, height: Math.ceil(k.height) };
          await card.evaluate((e, width) => {
            const copy = document.createElement("div");
            copy.id = "card-copy";
            copy.style.cssText = "position: fixed; inset: 0; z-index: 9999; pointer-events: none; background: #0d1110";
            copy.append(e.cloneNode(true));
            (copy.firstElementChild as HTMLElement).style.cssText = `width: ${width}px; margin: 0`;
            document.body.append(copy);
          }, width);
          cards.push([heading, (await page.screenshot({ clip })).toString("base64")]);
          await page.locator("#card-copy").evaluate((e) => e.remove());
        }
        await panel(browser, "readme-cards", width, cards, false);
        await panel(browser, "readme-cards-mobile", width, cards, true);
      }
    }
    if (want("activity")) {
      await go("/APP/activity");
      const r = await page.evaluate(() => {
        // The nearest ancestor at least this wide: the day heading and each row span the feed.
        const wide = (e: Element, w: number) => { while (e.parentElement && e.getBoundingClientRect().width < w) e = e.parentElement; return e.getBoundingClientRect(); };
        const leaves = [...document.querySelectorAll("*")].filter((e) => e.childElementCount === 0);
        const day = wide(leaves.find((e) => e.textContent!.trim() === "Today")!, 500);
        const rows = leaves.filter((e) => /^APP-\d+$/.test(e.textContent!.trim()) && e.getBoundingClientRect().x > day.x).slice(0, 4).map((e) => wide(e, day.width - 24));
        const actors = [...document.querySelectorAll("aside button[title*='most via']")].slice(0, 3).map((e) => ({ box: e.getBoundingClientRect(), text: (e as HTMLElement).innerText.replace(/\s+/g, " ") }));
        return { top: day.y, left: day.x, right: actors[0].box.right, rows: rows.map((b) => [b.top, b.bottom]), actors: actors.map((a) => [a.box.top, a.box.bottom]), who: actors.map((a) => a.text) };
      });
      // Three rows of the feed and the two busiest actors: Blake and his agent, this morning.
      // The next row and the next actor start with a few pixels of padding, which the cut may take.
      const cut = Math.max(r.rows[2][1], r.actors[1][1]) + 4;
      if (r.rows.length < 4 || r.actors.length < 3 || cut > r.rows[3][0] + 5 || cut > r.actors[2][0] + 7) throw new Error(`activity: three rows and two actors no longer end together: ${JSON.stringify(r)}`);
      if (!r.who.slice(0, 2).some((w) => w.includes("OpenCode")) || !r.who.slice(0, 2).some((w) => w.includes("Blake"))) throw new Error(`activity: expected Blake and OpenCode as the busiest actors, found ${r.who.join(" | ")}`);
      await shot(page, "everyone-activity", span(r.left - 12, r.top - 10, r.right + 12, cut));
    }
    await ctx.close();
  }

  // APP-42's history beside the plan that closing it advanced. The two sit
  // side by side at one height, so both clips are this tall.
  const TEAMS_HEIGHT = 380;
  if (want("issue") || want("evidence")) {
    const { ctx, page, go } = await desktop(1000, 900);
    await go(`/APP/issues/${s.ids.conflict}`);
    const discussion = await box(page.getByRole("region", { name: "Discussion" }));
    if (want("evidence")) {
      // The closed issue from its title down to the agent's test results.
      const title = await box(page.getByRole("button", { name: "Conflict resolution", exact: true }));
      const thread = await box(page.locator(".cmt__thread"));
      await shot(page, "readme-activity", span(discussion.x - 28, title.y - 24, right(discussion) + 28, bottom(thread) + 20), README);
    }
    if (want("issue")) {
      await page.getByRole("button", { name: /^Activity/ }).click();
      const history = await box(page.locator(".cmt__history"));
      if (bottom(history) + 12 > discussion.y - 20 + TEAMS_HEIGHT) throw new Error("issue: the history no longer fits TEAMS_HEIGHT");
      await shot(page, "teams-activity", span(discussion.x - 28, discussion.y - 20, right(discussion) + 28, discussion.y - 20 + TEAMS_HEIGHT));
    }
    await ctx.close();
  }
  if (want("plan")) {
    const { ctx, page, go } = await desktop(1100, 900);
    await go(`/APP/plans/${s.plan}`);
    const title = await box(page.getByRole("button", { name: "Ship offline sync", exact: true }));
    const lastStep = await box(page.getByRole("list", { name: "Steps" }).getByRole("listitem").filter({ hasText: "Feature flag and rollout notes" }));
    if (bottom(lastStep) + 16 > title.y - 18 + TEAMS_HEIGHT) throw new Error("plan: the steps no longer fit TEAMS_HEIGHT");
    await shot(page, "teams-plan", span(lastStep.x - 28, title.y - 18, right(lastStep) + 28, title.y - 18 + TEAMS_HEIGHT));
    await ctx.close();
  }

  // The whole window on the board, behind the logo in the link preview.
  // Two more projects fill the dock, so this runs after every other shot.
  if (want("hero")) {
    await web("blake", "PUT", `/projects/${s.project}`, { emoji: "📱" });
    for (const [name, identifier, emoji] of [["Website", "WEB", "🌐"], ["Infrastructure", "INFRA", "🛠️"]]) await web("blake", "POST", "/projects", { name, identifier, emoji });
    const { ctx, page, go } = await desktop(1600, 1000);
    await hideColumns(page, ["cancelled"]);
    await go("/APP/board");
    await page.mouse.move(1, 1);
    await page.screenshot({ path: join(PROMO, "board.png") });
    console.log("board.png 3200x2000");
    await ctx.close();
  }
  if (errors.length) console.warn("page errors:\n" + errors.join("\n"));
}

/** Put the phone's screenshot in a drawn handset, on a transparent background. */
async function framePhone(browser: Browser, screen: string, chrome: string) {
  const ctx = await browser.newContext({ viewport: { width: 420, height: 900 }, deviceScaleFactor: 2 });
  const page = await ctx.newPage();
  const data = Buffer.from(await Bun.file(screen).arrayBuffer()).toString("base64");
  await page.setContent(`<!doctype html><body style="margin:0;background:transparent">
    <div id="phone" style="width:330px;padding:9px;border-radius:48px;background:#0b0d0c;box-shadow:inset 0 0 0 1.5px #3b4240">
      <div style="border-radius:39px;overflow:hidden;background:${chrome}">
        <div style="position:relative;height:34px;display:flex;align-items:center;justify-content:space-between;padding:0 24px 0 26px;font:600 13px/1 system-ui,sans-serif;color:#e8eae9">
          <span>9:06</span>
          <span style="position:absolute;left:50%;top:11px;width:12px;height:12px;margin-left:-6px;border-radius:50%;background:#050606"></span>
          <span style="display:flex;align-items:center;gap:5px">
            <span style="display:flex;align-items:flex-end;gap:1.5px;height:11px">${[4, 6, 8.5, 11].map((h, i) => `<i style="width:3px;height:${h}px;border-radius:1px;background:#e8eae9;opacity:${i === 3 ? 0.35 : 1}"></i>`).join("")}</span>
            <span style="width:23px;height:11px;border:1px solid #e8eae999;border-radius:3.5px;padding:1px;box-sizing:border-box"><i style="display:block;width:78%;height:100%;border-radius:1.5px;background:#e8eae9"></i></span>
          </span>
        </div>
        <img src="data:image/png;base64,${data}" style="display:block;width:100%">
      </div>
    </div></body>`);
  await page.locator("img").evaluate((img: HTMLImageElement) => img.decode());
  const png = join(RAW ?? scratchDir, "humans-phone.png");
  await page.locator("#phone").screenshot({ path: png, omitBackground: true });
  publish(png, "humans-phone");
  await ctx.close();
}

// ── main ─────────────────────────────────────────────────────────────────
async function main(): Promise<number> {
  for (const p of [BIN, join(ROOT, "web", "dist", "index.html")]) if (!existsSync(p)) { console.error(`missing ${p}`); return 1; }
  for (const dir of [SITE, README, PROMO]) mkdirSync(dir, { recursive: true });
  if (RAW) mkdirSync(RAW, { recursive: true });
  const scratch = mkdtempSync(join(tmpdir(), "lific-landing-shots-"));
  scratchDir = scratch;
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "lific.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  const deadline = setTimeout(() => { console.error("deadline exceeded"); server?.kill("SIGKILL"); process.exit(1); }, 300_000);

  try {
    cli(config, db, ["init", "--no-service", "--json", "--name", "Blake", "--auth-mode", "passwords", "--password", PW]);
    cli(config, db, ["user", "create", "--username", "ada", "--email", "ada@app.example", "--password", PW]);
    cli(config, db, ["instance", "set", "--stale-active-reset-days", "0"]);
    cli(config, db, ["project", "create", "--name", "App", "--identifier", "APP", "--json"]);
    cli(config, db, ["member", "add", "--project", "APP", "--user", "ada", "--role", "maintainer"]);
    // The story picks up a project with history: the next issue is APP-39.
    {
      const w = new Database(db);
      w.exec("INSERT INTO project_number_sequences (project_id, issues) SELECT id, 38 FROM projects WHERE identifier = 'APP' ON CONFLICT(project_id) DO UPDATE SET issues = 38");
      w.close();
    }

    const port = await freePort();
    base = `http://127.0.0.1:${port}`;
    server = startServer(config, db, port);
    await waitForServer(`${base}/`, 30_000);
    reader = new Database(db, { readonly: true });
    browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });

    // Each person connects their agent from a signed-in browser, as a real setup does.
    for (const [owner, tool] of [["blake", "opencode"], ["ada", "cursor"]] as const) {
      const ctx = await browser.newContext();
      const page = await signIn(ctx, owner);
      const r = await page.evaluate(async (tool: string) => {
        const res = await fetch("/api/auth/bots", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ tool }) });
        return { ok: res.ok, body: await res.text() };
      }, tool);
      if (!r.ok) throw new Error(`connect ${tool}: ${r.body}`);
      keys[tool] = JSON.parse(r.body).key;
      await ctx.close();
      keys[owner] = await login(owner);
    }
    await web("ada", "PATCH", "/auth/me", { display_name: "Ada" });
    const project = (await web("blake", "GET", "/projects")).find((p: any) => p.identifier === "APP").id;

    const s = await seed(project);
    await stopServer(server);
    server = null;
    reader.close();
    rewriteTimes(db);

    server = startServer(config, db, port);
    await waitForServer(`${base}/`, 30_000);
    await capture(browser, s);
    return 0;
  } catch (err) {
    console.error(err);
    if (serverLog) console.error("--- server log ---\n" + serverLog.slice(-3000));
    return 1;
  } finally {
    clearTimeout(deadline);
    await browser?.close().catch(() => {});
    if (server) await stopServer(server);
    rmSync(scratch, { recursive: true, force: true });
  }
}

process.exit(await main());
