#!/usr/bin/env bun
// Exercise the shipped preview and role derivation with bounded synthetic HTTP responses.
import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { chromium, type Browser } from "playwright";
import { createServer } from "../web/node_modules/vite/dist/node/index.js";

const root = resolve(import.meta.dir, "../web");
const fixtureId = root + "/src/PeekPermissionsFixture.svelte";
const fixture = `<script>
  import PeekPanel from './lib/issues/PeekPanel.svelte';
  import { openPeek } from './lib/issues/peek.svelte';
  import { projectRole } from './lib/projectRole.svelte';
  import { cacheProjects, getProjectModel } from './lib/sync/readModel.svelte';
  // The route behind the preview belongs to a different, editable project.
  projectRole.projectId = 1;
  projectRole.role = 'maintainer';
  projectRole.known = true;
  projectRole.loaded = true;
  window.openPreview = openPeek;
  // The list behind the preview, as if its project had been opened.
  window.openList = (rows) => {
    cacheProjects([{ id: 2, identifier: 'VIEW' }]);
    const model = getProjectModel(2);
    model.issues = new Map(rows.map((row) => [row.id, { ...row, kind: 'issue', seq: 1, preview: '' }]));
    model.status = 'ready';
  };
</script>
<button onclick={() => openPeek('VIEW-1')}>Preview issue</button>
<PeekPanel navigate={() => {}} />`;

const base = {
  project_id: 2, description: "", status: "todo", priority: "none", module_id: null, labels: [], blocks: [], blocked_by: [], relates_to: [], duplicates: [],
  created_at: "2026-09-18 10:00:00", updated_at: "2026-09-18 10:00:00",
};
type Row = typeof base & { id: number; identifier: string; title: string; [field: string]: unknown };

function seedIssues() {
  const issues = new Map<string, Row>();
  const add = (n: number, title: string, fields: object = {}) =>
    issues.set(`VIEW-${n}`, { ...base, id: 100 + n, identifier: `VIEW-${n}`, title, ...fields });
  add(1, "Held issue", {
    description: "Long text. ".repeat(200),
    blocked_by: ["VIEW-2", "VIEW-3", "VIEW-4"], blocks: ["VIEW-9"], relates_to: ["VIEW-2"],
    needs_human: true, assignees: [{ user_id: 5, username: "max" }, { user_id: 6, username: "ada", display_name: "Ada L" }],
    target_date: "2020-01-02",
    waits: [
      { id: 1, issue_id: 101, kind: "user", username: "max", note: "Pick the stores", state: "holding" },
      { id: 2, issue_id: 101, kind: "date", earliest: "2090-01-02", latest: "2090-01-02", state: "holding" },
    ],
  });
  add(2, "Finished blocker", { status: "done" });
  add(3, "Cancelled blocker", { status: "cancelled" });
  add(4, "Open blocker", { blocks: ["VIEW-1"] });
  add(5, "Free issue");
  add(6, "Held out of sight", { hidden_blocker: true });
  add(7, "Held by many", { blocked_by: ["VIEW-3", "VIEW-4", "VIEW-5", "VIEW-9", "VIEW-10"] });
  add(8, "Only finished blockers", { blocked_by: ["VIEW-2"] });
  add(9, "Another open issue");
  add(10, "One more open issue");
  add(11, "Short and settled", { description: "One line.", labels: ["bug"], module_id: 3, blocked_by: ["VIEW-2"], relates_to: ["VIEW-5"], commented: true });
  return issues;
}

/** What still holds an issue, who has it, and following a relation and back. */
async function holdsAndRelations(reader: string) {
  const issues = seedIssues();
  const context = await browser!.newContext({ viewport: { width: 390, height: 700 }, hasTouch: true, isMobile: true, reducedMotion: "reduce", locale: "en-US" });
  const page = await context.newPage();
  page.setDefaultTimeout(8_000);
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  // Reads of anything but the previewed issue wait here while it is set.
  let gate: Promise<void> | null = null;
  let previewed = "VIEW-1";
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    const id = path.split("/issues/resolve/")[1];
    if (id) {
      if (id !== previewed) await gate;
      const found = issues.get(id);
      return route.fulfill(found ? { json: found } : { status: 404, json: { error: "Not found" } });
    }
    if (path.endsWith("/my-role")) return route.fulfill({ json: { role: reader === "signed-out" ? null : reader, is_admin: false } });
    if (path === "/api/clock") return route.fulfill({ json: { utc_offset_minutes: 0, now_ms: Date.now() } });
    return route.fulfill({ json: [] });
  });
  const preview = (id: string) => page.getByRole("dialog", { name: `${id} preview`, exact: true });
  const open = async (id: string) => {
    previewed = id;
    await page.evaluate((next) => (window as unknown as { openPreview(id: string): void }).openPreview(next), id);
    await preview(id).waitFor();
  };
  const close = async () => {
    await page.keyboard.press("Escape");
    await page.getByRole("dialog").waitFor({ state: "hidden" });
  };
  // This project's list was never opened, so each blocker starts unknown and
  // keeps its row. The ones said to hold:
  const holding = "[data-peek-blockers] [data-peek-relation]:not(:has([data-peek-finished], [data-peek-checking]))";
  const blockers = () => page.locator(holding).evaluateAll((all) => all.map((el) => el.getAttribute("data-peek-relation")));
  const holdingCount = (n: number) => page.waitForFunction(([css, n]) => document.querySelectorAll(css as string).length === n, [holding, n]);
  const checking = page.locator("[data-peek-checking]");
  const changed = (issue_id: number) => page.evaluate((id) => {
    window.dispatchEvent(new CustomEvent("lific:realtime", { detail: { type: "issue.updated", project_id: 2, issue_id: id } }));
  }, issue_id);

  await page.goto(server.resolvedUrls!.local[0]);
  let release!: () => void;
  gate = new Promise<void>((done) => (release = done));
  await open("VIEW-1");
  const panel = page.getByRole("dialog");
  await panel.getByText("max, Ada L", { exact: true }).waitFor();
  await panel.getByText(/Overdue, Jan 2/).waitFor();
  await panel.getByText("Waiting on @max", { exact: true }).waitFor();
  await panel.getByText("Pick the stores", { exact: true }).waitFor();
  await panel.getByText(/Waiting until Jan 2/).waitFor();
  // The preview is up while the statuses are not: no false blocker, no all-clear.
  await checking.first().waitFor();
  assert.deepEqual(await blockers(), []);
  release();
  await checking.first().waitFor({ state: "hidden" });
  assert.deepEqual(await blockers(), ["VIEW-3", "VIEW-4"], "done clears a blocker, cancelled does not");
  assert.doesNotMatch(await panel.innerText(), /⛔|→/);

  // Live: another blocker finishes, then a new one is linked.
  issues.get("VIEW-3")!.status = "done";
  await changed(103);
  await holdingCount(1);
  assert.deepEqual(await blockers(), ["VIEW-4"]);
  issues.get("VIEW-1")!.blocked_by = ["VIEW-3", "VIEW-4", "VIEW-9"];
  await changed(101);
  await holdingCount(2);
  assert.deepEqual(await blockers(), ["VIEW-4", "VIEW-9"]);

  // Follow a relation by touch and by keyboard. Back restores the place.
  await panel.getByRole("button", { name: "Show more", exact: true }).tap();
  await panel.getByRole("button", { name: "Show less", exact: true }).waitFor();
  const body = page.locator("[data-peek-body]");
  const back = page.getByRole("button", { name: "Back to VIEW-1", exact: true });
  for (const input of ["touch", "keyboard"]) {
    const link = page.locator('[data-peek-blockers] [data-peek-relation="VIEW-4"]');
    assert.equal(await link.getAttribute("href"), "#/VIEW/issues/VIEW-4");
    await link.scrollIntoViewIfNeeded();
    const before = await body.evaluate((el) => el.scrollTop);
    assert(before > 100, `the link sits below the fold, scrolled ${before}`);
    previewed = "VIEW-4";
    if (input === "touch") await link.tap();
    else {
      await link.focus();
      await page.keyboard.press("Enter");
    }
    await preview("VIEW-4").getByText("Open blocker", { exact: true }).waitFor();
    await page.waitForFunction(() => document.activeElement?.hasAttribute("data-peek-back"));
    assert.equal(await body.evaluate((el) => el.scrollTop), 0);
    previewed = "VIEW-1";
    if (input === "touch") await back.tap();
    else await page.keyboard.press("Enter");
    await preview("VIEW-1").waitFor();
    await page.waitForFunction(() => document.activeElement?.getAttribute("data-peek-relation") === "VIEW-4");
    assert(Math.abs((await body.evaluate((el) => el.scrollTop)) - before) <= 1, `${input}: back restores the scroll position`);
    assert.equal(await back.count(), 0);
  }
  for (const link of await page.locator("[data-peek-relation]").all()) {
    const box = (await link.boundingBox())!;
    assert(box.width >= 44 && box.height >= 44, `touch target ${box.width}x${box.height}`);
  }
  await close();

  // Reopening starts from the issue alone, and never from an old status.
  issues.get("VIEW-4")!.status = "done";
  gate = new Promise<void>((done) => (release = done));
  await open("VIEW-1");
  await checking.first().waitFor();
  assert.deepEqual(await blockers(), []);
  release();
  await checking.first().waitFor({ state: "hidden" });
  assert.deepEqual(await blockers(), ["VIEW-9"]);
  await close();
  issues.get("VIEW-3")!.status = issues.get("VIEW-4")!.status = "todo";

  await open("VIEW-8");
  await page.locator("[data-peek-finished]").waitFor();
  assert.match(await page.locator("[data-peek-blockers]").innerText(), /VIEW-2\s+Done$/);
  await close();
  await page.evaluate((rows) => (window as unknown as { openList(rows: unknown[]): void }).openList(rows), [...issues.values()]);
  for (const id of ["VIEW-5", "VIEW-8"]) {
    await open(id);
    await panel.locator("[data-peek-property]").first().waitFor();
    for (const part of ["[data-peek-blockers]", "[data-peek-relations]", "[data-peek-wait]"]) assert.equal(await page.locator(part).count(), 0, `${id} ${part}`);
    assert.equal(await panel.getByText(/^(Assigned to|Due)$/).count(), 0);
    await close();
  }

  await open("VIEW-6");
  assert.match(await page.locator("[data-peek-blockers]").innerText(), /^Blocked by\s+An issue you can't see$/);
  assert.deepEqual(await blockers(), []);
  await close();

  await open("VIEW-7");
  await panel.getByRole("button", { name: "2 more", exact: true }).tap();
  assert.deepEqual(await blockers(), ["VIEW-3", "VIEW-4", "VIEW-5", "VIEW-9", "VIEW-10"]);
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("data-peek-relation")), "VIEW-9");
  assert.equal(await body.evaluate((el) => el.scrollWidth - el.clientWidth), 0);
  await close();

  assert.deepEqual(errors, []);
  await context.close();
  console.log(`PASS ${reader}: the preview shows only what still holds, and relations lead back`);
}

type Sample = { t: number; parts: Record<string, number[]> };

/** Sample every frame from opening to settled: whatever is drawn must stay
 *  where it first appeared, and nothing may be taken away again. */
async function steadyFrames(delay: number, listOpen: boolean, phone: boolean, role: string) {
  const name = `${phone ? "phone" : "desktop"}, ${delay} ms, list ${listOpen ? "open" : "unknown"}, ${role}`;
  const issues = seedIssues();
  const context = await browser!.newContext({
    viewport: phone ? { width: 390, height: 844 } : { width: 1280, height: 900 }, hasTouch: phone, isMobile: phone, locale: "en-US",
  });
  const page = await context.newPage();
  page.setDefaultTimeout(8_000);
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route("**/api/**", async (route) => {
    if (delay) await Bun.sleep(delay);
    const url = new URL(route.request().url());
    const id = url.pathname.split("/issues/resolve/")[1];
    let json: unknown = [];
    if (id) json = issues.get(id);
    else if (url.pathname.endsWith("/my-role")) json = { role, is_admin: false };
    else if (url.pathname === "/api/clock") json = { utc_offset_minutes: 0, now_ms: Date.now() };
    else if (url.pathname === "/api/modules") json = [{ id: 3, project_id: 2, name: "Tracking", emoji: null }];
    else if (url.pathname.includes("/111/comments")) json = [{ id: 1, content: "Seen" }, { id: 2, content: "Twice" }];
    await route.fulfill({ json }).catch(() => {});
  });
  await page.goto(server.resolvedUrls!.local[0]);
  await page.evaluate(() => document.fonts.ready);
  if (listOpen) await page.evaluate((rows) => (window as any).openList(rows), [...issues.values()]);

  const track = async (step: string, act: () => Promise<unknown>, last: string) => {
    await page.evaluate(() => {
      const w = window as any;
      const samples: any[] = (w.samples = []);
      w.sampling = true;
      const frame = () => {
        const sheet = document.querySelector<HTMLElement>("[role=dialog]");
        if (sheet) {
          const at = sheet.getBoundingClientRect();
          const parts: Record<string, number[]> = { sheet: [sheet.offsetTop, sheet.offsetHeight] };
          const label = sheet.getAttribute("aria-label")!.split(" ")[0];
          const add = (key: string, el: Element | null | undefined, text = false) => {
            if (!el) return;
            let box = el.getBoundingClientRect();
            if (text) {
              const range = document.createRange();
              range.selectNodeContents(el);
              box = range.getBoundingClientRect();
            }
            parts[key] = [box.top - at.top, box.left - at.left, ...(text ? [box.height] : [])].map((n) => Math.round(n * 2) / 2);
          };
          add("close", sheet.querySelector("[aria-label='Close preview']"));
          add(`${label} title`, sheet.querySelector(".peek-title > :is(h1, button)"), true);
          add(`${label} copy`, sheet.querySelector(`[aria-label*="${label}"]:not([data-peek-back])`));
          add(`${label} description`, sheet.querySelector("[data-peek-description]"), false);
          for (const el of sheet.querySelectorAll("button")) if (/^(Show|Open|\d+ more)/.test(el.textContent!.trim())) add(`${label} ${el.textContent!.trim()}`, el);
          for (const el of sheet.querySelectorAll("[data-peek-property]")) {
            const field = `${label} ${el.getAttribute("data-peek-property")}`;
            add(field, el);
            add(`${field} value`, el.querySelector("span.font-medium"));
          }
          sheet.querySelectorAll("[data-peek-wait]").forEach((el, i) => add(`${label} wait ${i}`, el));
          for (const el of sheet.querySelectorAll("[data-peek-blockers], [data-peek-relations]")) add(`${label} ${el.getAttribute("data-peek-relations") ?? "blockers"}`, el);
          for (const el of sheet.querySelectorAll("[data-peek-relation]")) add(`${label} link ${el.parentElement!.closest("[data-peek-relations]")?.getAttribute("data-peek-relations") ?? "blocker"} ${el.getAttribute("data-peek-relation")}`, el);
          for (const el of sheet.querySelectorAll("p")) if (/^Updated/.test(el.textContent!.trim())) add(`${label} updated`, el);
          samples.push({ t: performance.now(), parts, checking: !!sheet.querySelector("[data-peek-checking]"), loading: !!sheet.querySelector("[data-peek-skeleton]") });
        }
        if (w.sampling) requestAnimationFrame(frame);
      };
      requestAnimationFrame(frame);
    });
    await act();
    await preview(last).waitFor();
    // However long loading takes, then a while longer to see that nothing moves.
    await page.waitForFunction((last) => {
      const now = (window as any).samples.at(-1);
      return now && !now.loading && !now.checking && now.parts[`${last} updated`];
    }, last);
    await page.waitForTimeout(3 * delay + 450);
    const samples: (Sample & { checking: boolean; loading: boolean })[] = await page.evaluate(() => {
      (window as any).sampling = false;
      return (window as any).samples;
    });
    const end = samples.at(-1)!;
    assert(!end.loading && !end.checking && end.parts[`${last} updated`], `${name}, ${step}: did not settle`);
    if (listOpen) assert(!samples.some((s) => s.checking), `${name}, ${step}: asked for a status the list already has`);
    const first = new Map<string, number[]>();
    for (const { t, parts } of samples) {
      const now = `${name}, ${step}, ${Math.round(t - samples[0].t)} ms`;
      for (const [key, box] of Object.entries(parts)) {
        const was = first.get(key);
        if (!was) first.set(key, box);
        else assert(was.every((n, i) => Math.abs(n - box[i]) <= 0.5), `${now}: ${key} moved from ${was} to ${box}`);
      }
      const showing = Object.keys(parts).some((key) => key.startsWith(`${last} `));
      if (showing) for (const key of first.keys()) assert(key in parts || !key.startsWith(`${last} `), `${now}: ${key} was taken away`);
    }
    return samples;
  };
  const preview = (id: string) => page.getByRole("dialog", { name: `${id} preview`, exact: true });
  const open = (id: string) => track(`open ${id}`, () => page.evaluate((id) => (window as any).openPreview(id), id), id);
  const close = async () => {
    await page.keyboard.press("Escape");
    await page.getByRole("dialog").waitFor({ state: "hidden" });
  };
  const heights = new Set<number>();
  const keep = (samples: Sample[]) => samples.forEach((s) => heights.add(s.parts.sheet[1]));

  keep(await open("VIEW-1"));
  const finished = page.locator('[data-peek-blockers] [data-peek-relation="VIEW-2"]');
  assert.equal(await finished.count(), listOpen ? 0 : 1);
  await page.locator('[data-peek-blockers] [data-peek-relation="VIEW-4"]').scrollIntoViewIfNeeded();
  const follow = (id: string) => () => page.locator(`[data-peek-relation="${id}"]`).first().click();
  keep(await track("follow", follow("VIEW-4"), "VIEW-4"));
  keep(await track("back", () => page.locator("[data-peek-back]").click(), "VIEW-1"));
  await close();
  for (const id of ["VIEW-7", "VIEW-5", "VIEW-11", "VIEW-6"]) {
    keep(await open(id));
    await close();
  }
  assert.equal(heights.size, 1, `${name}: sheet heights ${[...heights]}`);
  assert.deepEqual(errors, []);
  await context.close();
  console.log(`PASS ${name}: nothing moves from the first frame to the settled preview`);
}

const server = await createServer({
  root,
  logLevel: "error",
  server: { host: "127.0.0.1", port: 0, strictPort: false },
  plugins: [{
    name: "peek-permissions-fixture", enforce: "pre",
    resolveId(id) { if (id === "/src/PeekPermissionsFixture.svelte") return fixtureId; },
    load(id) { if (id === fixtureId) return fixture; },
    configureServer(vite) {
      vite.middlewares.use(async (req, res, next) => {
        if (req.url?.split("?")[0] !== "/") return next();
        res.setHeader("Content-Type", "text/html");
        res.end(await vite.transformIndexHtml("/", `<!doctype html><meta name="viewport" content="width=device-width"><div id="app"></div><script type="module">import {mount} from 'svelte'; import Fixture from '/src/PeekPermissionsFixture.svelte'; import '/src/app.css'; mount(Fixture,{target:document.getElementById('app')});</script>`));
      });
    },
  }],
});
const deadline = setTimeout(() => { console.error("Peek permission test deadline exceeded"); process.exit(1); }, 240_000);
let browser: Browser | undefined;
try {
  await server.listen();
  const executablePath = process.env.PLAYWRIGHT_EXECUTABLE_PATH;
  browser = await chromium.launch(
    executablePath
      ? { headless: true, executablePath }
      : { headless: true, channel: "chromium" },
  );
  const cases = [
    { name: "viewer", role: "viewer", is_admin: false, editable: false },
    { name: "maintainer", role: "maintainer", is_admin: false, editable: true },
    { name: "admin", role: null, is_admin: true, editable: true },
    { name: "unavailable", role: null, is_admin: false, editable: false },
  ];
  for (const policy of cases) {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, reducedMotion: "reduce" });
    const page = await context.newPage();
    page.setDefaultTimeout(8_000);
    const errors: string[] = [];
    const writes: unknown[] = [];
    const roleProjects: string[] = [];
    let saveGate = Promise.resolve();
    let release!: () => void;
    const gate = new Promise<void>(resolve => release = resolve);
    const issue = { id: 22, project_id: 2, identifier: "VIEW-1", title: "Viewer preview fixture", description: "Synthetic issue", status: "todo", priority: "high", module_id: 3, labels: [], blocks: [], blocked_by: [], relates_to: [], duplicates: [], created_at: "2026-09-18 10:00:00", updated_at: "2026-09-18 10:00:00" };
    page.on("pageerror", error => errors.push(error.message));
    await page.route("**/api/**", async route => {
      const request = route.request();
      const path = new URL(request.url()).pathname;
      if (request.method() !== "GET") {
        writes.push(request.postDataJSON());
        await saveGate;
        Object.assign(issue, request.postDataJSON());
        return route.fulfill({ json: issue });
      }
      if (path.endsWith("/my-role")) {
        roleProjects.push(path);
        await gate;
        return route.fulfill(policy.name === "unavailable" ? { status: 503, json: { error: "Unavailable" } } : { json: policy });
      }
      if (path.includes("/issues/resolve/")) return route.fulfill({ json: issue });
      if (path === "/api/modules") return route.fulfill({ json: [{ id: 3, project_id: 2, name: "Tracking", emoji: null }] });
      return route.fulfill({ json: [] });
    });
    await page.goto(server.resolvedUrls!.local[0]);
    await page.getByRole("button", { name: "Preview issue", exact: true }).click();
    const panel = page.getByRole("dialog", { name: "VIEW-1 preview" });
    await panel.waitFor();
    // Role resolution is deliberately held. An unrelated maintainer role must
    // not leak editing affordances into a viewer preview during that interval.
    assert.equal(await panel.getByRole("button", { name: issue.title, exact: true }).count(), 0, `${policy.name}: title editable before issue-project permissions resolve`);
    const fields = ["Status: Todo", "Priority: High", "Module: Tracking"];
    assert.equal(await panel.locator("[data-peek-property] button").count(), 0);
    assert.equal(await panel.locator("[data-peek-select]").count(), 0);
    release();
    if (policy.editable) {
      await panel.getByRole("button", { name: issue.title, exact: true }).waitFor();
      for (const name of fields) await panel.getByRole("button", { name, exact: true }).waitFor();
      await panel.getByRole("button", { name: issue.title, exact: true }).click();
      await panel.getByRole("textbox").fill("Changed by an editor");
      await panel.getByRole("textbox").press("Tab");
      await panel.getByRole("button", { name: "Changed by an editor", exact: true }).waitFor();
      assert.deepEqual(writes, [{ title: "Changed by an editor" }]);
      if (policy.name === "maintainer") {
        let finishSave!: () => void;
        saveGate = new Promise<void>(resolve => finishSave = resolve);
        await panel.getByRole("button", { name: issue.title, exact: true }).click();
        await panel.getByRole("textbox").fill("Saved with Enter");
        const requested = page.waitForRequest(request => request.method() === "PUT");
        await panel.getByRole("textbox").press("Enter");
        await requested;
        await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
        const pendingWrites = writes.length;
        finishSave();
        assert.equal(pendingWrites, 2, "Enter and blur must share one delayed save");
        await panel.getByRole("button", { name: "Saved with Enter", exact: true }).waitFor();
        await panel.getByRole("button", { name: "Saved with Enter", exact: true }).click();
        await panel.getByRole("textbox").fill("Cancelled draft");
        await panel.getByRole("textbox").press("Escape");
        await panel.waitFor({ state: "hidden" });
        await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
        assert.equal(writes.length, 2, "Escape must not commit through blur");
        await page.getByRole("button", { name: "Preview issue", exact: true }).click();
        await panel.getByRole("button", { name: "Saved with Enter", exact: true }).click();
        await panel.getByRole("textbox").fill("Saved with shortcut");
        await panel.getByRole("textbox").press("Control+s");
        await panel.getByRole("button", { name: "Saved with shortcut", exact: true }).waitFor();
        assert.deepEqual(writes, [{ title: "Changed by an editor" }, { title: "Saved with Enter" }, { title: "Saved with shortcut" }]);
      }
    } else {
      await panel.getByText(policy.name === "unavailable" ? "Editing permissions could not be checked." : "Read-only access", { exact: true }).waitFor();
      await panel.getByRole("heading", { name: issue.title, exact: true }).waitFor();
      assert.equal(await panel.locator("[data-peek-property] button").count(), 0);
      assert.equal(await panel.locator("[data-peek-select]").count(), 0);
      assert.equal(await panel.getByRole("textbox").count(), 0);
      for (const text of ["Todo", "High", "Tracking"]) await panel.getByText(text, { exact: true }).waitFor();
      assert.deepEqual(writes, []);
    }
    assert.deepEqual(roleProjects, ["/api/projects/2/my-role"]);
    assert.deepEqual(errors, []);
    await context.close();
    console.log(`PASS ${policy.name}: issue-project permissions govern peek`);
  }
  for (const reader of ["maintainer", "viewer", "signed-out"]) await holdsAndRelations(reader);
  for (const delay of [0, 60, 400]) {
    await Promise.all([true, false].flatMap((listOpen) => [true, false].map((phone) => steadyFrames(delay, listOpen, phone, "maintainer"))));
  }
  await Promise.all([true, false].map((phone) => steadyFrames(60, true, phone, "viewer")));
} finally {
  await browser?.close();
  await server.close();
  clearTimeout(deadline);
}
