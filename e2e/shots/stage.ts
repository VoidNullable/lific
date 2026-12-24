/**
 * What the screenshot scripts share: a throwaway server with two people and
 * an agent each, a clock that can be set back while the story is told, and
 * helpers for framing a picture.
 *
 * Agent actions go through /mcp and people's through a web session, so the
 * history in the shots reads "via mcp" and "via web" because it is.
 */
import { chromium, type Browser, type BrowserContext, type Locator, type Page } from "playwright";
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Database } from "bun:sqlite";

export const ROOT = resolve(import.meta.dir, "..", "..");
const BIN = process.env.LIFIC_BIN ?? join(ROOT, "target", "debug", "lific");
const PW = "landing-shots-password-2026";
// A zone where it is morning now, so Home greets the way the page's story does.
export const TZ = process.env.TZ_SHOTS ?? (() => {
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

export let base = "";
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

export type Person = "blake" | "ada";
export type Agent = "opencode" | "cursor";
export const isAgent = (who: Person | Agent): who is Agent => who === "opencode" || who === "cursor";
// API keys for the agents, web session cookies for the people.
const keys: Record<string, string> = {};
const BROWSER = "Mozilla/5.0 (X11; Linux x86_64) Chrome/130.0 Safari/537.36";

/** A person acting in the web app: the session cookie makes it "via web". */
export async function web(who: Person, method: string, path: string, body?: unknown): Promise<any> {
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
export async function mcp(who: Agent, tool: string, args: Record<string, unknown>): Promise<string> {
  const res = await fetch(`${base}/mcp`, {
    method: "POST",
    headers: { Authorization: `Bearer ${keys[who]}`, "Content-Type": "application/json", Accept: "application/json, text/event-stream" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: tool, arguments: args } }),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${who} ${tool}: ${res.status} ${text}`);
  const reply = JSON.parse(text.startsWith("{") ? text : text.split("\n").find((l) => l.startsWith("data:"))!.slice(5));
  const out = (reply.result?.content ?? []).map((c: any) => c.text ?? "").join("\n");
  if (reply.error || reply.result?.isError) throw new Error(`${who} ${tool}: ${reply.error ? JSON.stringify(reply.error) : out}`);
  return out;
}

/** An agent's REST call, for the few things a story needs that have no tool. */
export async function bot(who: Agent, method: string, path: string, body?: unknown, extra: Record<string, string> = {}): Promise<any> {
  const res = await fetch(`${base}/api${path}`, {
    method,
    headers: { Authorization: `Bearer ${keys[who]}`, "Content-Type": "application/json", ...extra },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${who} ${method} ${path}: ${res.status} ${text}`);
  return text ? JSON.parse(text) : null;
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
export const NOW = Date.now();
export const D = 24 * 60, H = 60;
export const stamp = (minsAgo: number) => new Date(NOW - minsAgo * 60_000).toISOString().slice(0, 19).replace("T", " ");
const TABLES: [string, string[]][] = [
  ["audit_log", ["ts"]],
  ["comments", ["created_at", "updated_at"]],
  ["status_transitions", ["created_at"]],
  ["issue_waits", ["created_at"]],
  ["plans", ["created_at", "updated_at"]],
  ["plan_steps", ["created_at"]],
  ["modules", ["created_at", "updated_at"]],
  ["features", ["created_at", "updated_at"]],
  ["milestones", ["created_at", "updated_at"]],
  ["milestone_checks", ["created_at", "updated_at"]],
  ["milestone_check_results", ["recorded_at"]],
];
/** The seeded database, read-only, while the server runs. */
export let reader: Database;
const marks: { minsAgo: number; max: Record<string, number> }[] = [];
function maxIds(db: Database): Record<string, number> {
  const out: Record<string, number> = {};
  for (const [t] of TABLES) out[t] = (db.query(`SELECT COALESCE(MAX(id),0) AS m FROM ${t}`).get() as any).m;
  return out;
}
/** What is written from here on happened this many minutes ago. */
export function at(minsAgo: number) { marks.push({ minsAgo, max: maxIds(reader) }); }

function rewriteTimes(dbPath: string, amend?: (db: Database) => void) {
  const db = new Database(dbPath);
  const finalMax = maxIds(db);
  db.exec("BEGIN");
  // Update triggers would stamp "now" and write audit rows for these
  // rewrites; set them aside for the duration.
  const touched = [...TABLES.map(([t]) => t), "issues", "pages", "issue_assignees", "projects", "users", "milestone_issues"];
  const triggers = db.query(`SELECT name, sql FROM sqlite_master WHERE type='trigger' AND tbl_name IN (${touched.map(() => "?").join(",")})`).all(...touched) as { name: string; sql: string }[];
  for (const t of triggers) db.exec(`DROP TRIGGER "${t.name}"`);
  // Rows written before the first mark (CLI setup) belong to day one.
  const start = stamp(Math.max(30 * D, marks[0].minsAgo));
  for (const [t, cols] of TABLES) {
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
      db.query(`UPDATE ${t} SET ${set} WHERE id > ? AND id <= ?`).run(...cols.map(() => stamp(marks[i].minsAgo)), lo, hi);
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
  amend?.(db);
  for (const t of triggers) db.exec(t.sql);
  db.exec("COMMIT");
  db.close();
}

/** Run events in the order they happened, each at its own time. */
export async function tell(events: { t: number; run: () => Promise<unknown> }[]) {
  for (const e of events.sort((a, b) => b.t - a.t)) { at(e.t); await e.run(); }
}

// ── framing ──────────────────────────────────────────────────────────────
export async function signIn(ctx: BrowserContext, who: Person): Promise<Page> {
  const page = await ctx.newPage();
  await page.goto(`${base}/login`, { waitUntil: "load" });
  await page.fill("#login-identity", who);
  await page.fill("#login-password", PW);
  await page.click("button[type=submit]");
  await page.waitForURL((u: URL) => !u.href.includes("login"), { timeout: 15_000 });
  return page;
}
export async function settle(page: Page, extra = 600) {
  await page.evaluate(async () => { await (document as any).fonts.ready; });
  await page.waitForLoadState("networkidle").catch(() => {});
  await page.waitForTimeout(extra);
}
export type Clip = { x: number; y: number; width: number; height: number };
export async function box(loc: Locator): Promise<Clip> {
  const b = await loc.first().boundingBox();
  if (!b) throw new Error(`not on screen: ${loc}`);
  return b;
}
export const bottom = (b: Clip) => b.y + b.height;
export const right = (b: Clip) => b.x + b.width;
export function span(left: number, top: number, rightEdge: number, bottomEdge: number): Clip {
  return { x: Math.round(left), y: Math.round(top), width: Math.round(rightEdge - left), height: Math.round(bottomEdge - top) };
}

// ── the home page's pictures ─────────────────────────────────────────────
export interface HomeView {
  /** site/public/home/<name>.webp, and <name>-phone.webp. */
  name: string;
  path: string;
  /** Width and height on a computer. */
  wide?: [number, number];
  prepare?: (page: Page, phone: boolean) => Promise<void>;
}

/** Take each view twice, on a computer and on a phone, for lific.dev's home page. */
export async function homeViews(browser: Browser, views: HomeView[]) {
  const out = process.env.OUT ?? join(ROOT, "site", "public", "home");
  mkdirSync(out, { recursive: true });
  for (const { name, path, wide = [960, 600], prepare } of views) {
    for (const phone of [false, true]) {
      const [width, height] = phone ? [390, 600] : wide;
      const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: phone ? 2.5 : 2, colorScheme: "dark", reducedMotion: "reduce", timezoneId: TZ, ...(phone ? { isMobile: true, hasTouch: true } : {}) });
      const page = await signIn(ctx, "blake");
      page.setDefaultTimeout(15_000);
      await page.goto(`${base}/#${path}`);
      await settle(page, 900);
      if (!phone) await page.getByRole("button", { name: "Collapse sidebar" }).click();
      await prepare?.(page, phone);
      await page.mouse.move(1, 1);
      await settle(page, 600);
      const png = join(scratch, `${name}.png`);
      const webp = `${name}${phone ? "-phone" : ""}.webp`;
      await page.screenshot({ path: png });
      execFileSync("magick", [png, "-quality", "82", "-define", "webp:method=6", join(out, webp)]);
      console.log(`home/${webp} shows ${width} x ${height}`);
      await ctx.close();
    }
  }
}

// ── the run ──────────────────────────────────────────────────────────────
/** A folder for this run's own files. */
export let scratch = "";

export interface Play<S> {
  /** `next` is the number its next issue gets, for a project with a past. */
  project: { name: string; identifier: string; next?: number };
  /** Tell the story. Gets the project's ID. */
  seed: (project: number) => Promise<S>;
  /** Last touches to the database, after its times are rewritten. */
  amend?: (db: Database, seeded: S) => void;
  capture: (browser: Browser, seeded: S) => Promise<void>;
}

/** Start a server, tell the story, capture it, and tear everything down. */
export async function play<S>(p: Play<S>): Promise<number> {
  for (const f of [BIN, join(ROOT, "web", "dist", "index.html")]) if (!existsSync(f)) { console.error(`missing ${f}`); return 1; }
  scratch = mkdtempSync(join(tmpdir(), "lific-shots-"));
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "lific.db");
  let server: ChildProcess | null = null;
  let browser: Browser | null = null;
  const deadline = setTimeout(() => { console.error("deadline exceeded"); server?.kill("SIGKILL"); process.exit(1); }, 300_000);

  try {
    const { name, identifier, next } = p.project;
    cli(config, db, ["init", "--no-service", "--json", "--name", "Blake", "--auth-mode", "passwords", "--password", PW]);
    cli(config, db, ["user", "create", "--username", "ada", "--email", "ada@app.example", "--password", PW]);
    cli(config, db, ["instance", "set", "--stale-active-reset-days", "0"]);
    cli(config, db, ["project", "create", "--name", name, "--identifier", identifier, "--json"]);
    cli(config, db, ["member", "add", "--project", identifier, "--user", "ada", "--role", "maintainer"]);
    if (next) {
      const w = new Database(db);
      w.query("INSERT INTO project_number_sequences (project_id, issues) SELECT id, ? FROM projects WHERE identifier = ? ON CONFLICT(project_id) DO UPDATE SET issues = excluded.issues").run(next - 1, identifier);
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
    const project = (await web("blake", "GET", "/projects")).find((q: any) => q.identifier === identifier).id;

    const seeded = await p.seed(project);
    await stopServer(server);
    server = null;
    reader.close();
    rewriteTimes(db, p.amend && ((w) => p.amend!(w, seeded)));

    server = startServer(config, db, port);
    await waitForServer(`${base}/`, 30_000);
    await p.capture(browser, seeded);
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
