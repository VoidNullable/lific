#!/usr/bin/env bun
/**
 * The screenshots of the web app on lific.dev's landing page, and the Home
 * page at the top of the README. shots/release.ts takes the ones on the
 * release images.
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
 *   Images land in site/public, and the README's Home in promo/public/v4 for
 *   promo/src/brand/Readme.tsx. OUT, when set, receives all of them instead;
 *   RAW also receives each uncropped view as a PNG, for checking a layout
 *   change. Shot names (home, hero, phone, board, activity, issue, plan) limit
 *   the run.
 *
 *   Without OUT it also updates the width and height each site page gives.
 *
 * The two terminal images on the page (agents-session, everyone-agent) are
 * not the web app. They come from the AgentsStill and EveryoneSplit
 * compositions in promo/. shots/all.sh runs this and renders those, for every
 * image in one command.
 */
import type { Browser, Page } from "playwright";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { at, base, bot, bottom, box, type Agent, type Clip, D, H, isAgent, mcp, type Person, play, reader, right, ROOT, scratch, settle, signIn, span, tell, TZ, web } from "./stage";

const OUT = process.env.OUT;
const SITE = OUT ?? join(ROOT, "site", "public");
const PROMO = OUT ?? join(ROOT, "promo", "public", "v4");
const RAW = process.env.RAW;
const ONLY = new Set(process.argv.slice(2));
const want = (n: string) => ONLY.size === 0 || ONLY.has(n);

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

  await tell(evs);

  // The agent's morning: it reads the plan, starts the next step and holds it.
  at(3);
  await mcp("opencode", "update_issue", { identifier: ids.retry, status: "active" });
  await bot("opencode", "POST", `/issues/${nums.retry}/claim`, { minutes: 60 }, { "X-Lific-Worker": "mcp-7f3a" });
  at(0);

  console.log("seeded", Object.values(ids).join(" "));
  return { project, ids, nums, plan };
}

// ── capture ──────────────────────────────────────────────────────────────
/** Write a PNG as name.webp for the site and report its size. */
function publish(png: string, name: string) {
  const out = join(SITE, `${name}.webp`);
  execFileSync("magick", [png, "-quality", "88", "-define", "webp:method=6", out]);
  const [width, height] = execFileSync("magick", ["identify", "-format", "%w %h", out], { encoding: "utf8" }).split(" ").map(Number);
  console.log(`${name}.webp ${width}x${height}`);
  if (!OUT) sizeMarkup(name, width, height);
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
async function shot(page: Page, name: string, clip: Clip) {
  await page.mouse.move(1, 1);
  await settle(page);
  if (RAW) await page.screenshot({ path: join(RAW, `${name}.full.png`) });
  const png = join(RAW ?? scratch, `${name}.png`);
  await page.screenshot({ path: png, clip });
  publish(png, name);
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

  // The same page behind the logo at the top of the README, wide and on a phone.
  if (want("hero")) {
    for (const [name, width, height, scale] of [["home", 1100, 700, 2], ["home-phone", 390, 1100, 3]] as const) {
      const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, colorScheme: "dark", reducedMotion: "reduce", timezoneId: TZ, ...(scale === 3 ? { isMobile: true, hasTouch: true } : {}) });
      const page = await signIn(ctx, "blake");
      await page.goto(`${base}/#/`);
      await settle(page, 900);
      if (scale === 2) await page.getByRole("button", { name: "Collapse sidebar" }).click();
      // Past the greeting, to leave room for the agents' half of the page.
      else await page.getByRole("heading", { name: /^Needs you/ }).evaluate((e) => {
        let at = e.parentElement;
        while (at && at.scrollHeight <= at.clientHeight + 1) at = at.parentElement;
        (at ?? document.scrollingElement!).scrollBy(0, e.getBoundingClientRect().top - 72);
      });
      await page.mouse.move(1, 1);
      await settle(page, 600);
      const file = join(PROMO, `${name}.png`);
      await page.screenshot({ path: file });
      execFileSync("pngquant", ["--force", "--quality", "85-99", "--output", file, file]);
      console.log(`${name}.png shows ${width} x ${height}`);
      await ctx.close();
    }
  }

  // The same morning on a phone: Blake ticks the agent's checklist. The
  // board and the activity come after it in the story, so they run it too.
  if (want("phone") || want("board") || want("activity")) {
    const ctx = await browser.newContext({ viewport: { width: 360, height: 700 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true, colorScheme: "dark", reducedMotion: "reduce", timezoneId: TZ });
    const page = await signIn(ctx, "blake");
    await page.goto(`${base}/#/APP/issues/${s.ids.date}`);
    await settle(page, 1200);
    await page.locator(".cm-content input.cm-md-task").nth(1).tap();
    await page.getByRole("button", { name: /^Activity/ }).tap();
    await page.getByText(/edited the description/).first().waitFor();
    await settle(page, 800);
    const screen = join(RAW ?? scratch, "humans-phone.screen.png");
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
  if (want("board") || want("activity")) {
    await web("blake", "PUT", `/issues/${s.nums.date}`, { status: "done" });
    const { ctx, page, go } = await desktop(1500, 800);
    if (want("board")) {
      await hideColumns(page, ["backlog", "cancelled"]);
      await go("/APP/board");
      const columns = page.locator("div.snap-start");
      if ((await columns.count()) !== 3) throw new Error(`board: expected Todo, Active and Done, found ${await columns.count()} columns`);
      const first = await box(columns.first()), last = await box(columns.last());
      // Same shape as the terminal image it sits beside (703 x 502 next to 1029 x 502).
      await shot(page, "everyone-board", span(first.x, first.y, right(last), first.y + (right(last) - first.x) * 502 / 1029));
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
  if (want("issue")) {
    const { ctx, page, go } = await desktop(1000, 900);
    await go(`/APP/issues/${s.ids.conflict}`);
    const discussion = await box(page.getByRole("region", { name: "Discussion" }));
    await page.getByRole("button", { name: /^Activity/ }).click();
    const history = await box(page.locator(".cmt__history"));
    if (bottom(history) + 12 > discussion.y - 20 + TEAMS_HEIGHT) throw new Error("issue: the history no longer fits TEAMS_HEIGHT");
    await shot(page, "teams-activity", span(discussion.x - 28, discussion.y - 20, right(discussion) + 28, discussion.y - 20 + TEAMS_HEIGHT));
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
  const png = join(RAW ?? scratch, "humans-phone.png");
  await page.locator("#phone").screenshot({ path: png, omitBackground: true });
  publish(png, "humans-phone");
  await ctx.close();
}

// ── main ─────────────────────────────────────────────────────────────────
for (const dir of [SITE, PROMO]) mkdirSync(dir, { recursive: true });
if (RAW) mkdirSync(RAW, { recursive: true });
// The story picks up a project with history: the next issue is APP-39.
process.exit(await play({ project: { name: "App", identifier: "APP", next: 39 }, seed, capture }));
