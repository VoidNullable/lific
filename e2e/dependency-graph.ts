// The dependency graph in a real browser: a link's line never runs behind a
// card, whatever the links look like, before and after dragging a card. Also
// the opening view on phones, Fit, and linking, selecting and managing links.
//
//   bun dependency-graph.ts (set LIFIC_BIN to test another build)
//
// GRAPH_OUT=<folder> keeps a screenshot of every scenario at every size.
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page } from "playwright";
import { startFixture } from "./dock-fixture";
import { SCENARIOS, type ScenarioLink } from "../web/tests/graphScenarios";

const bin = process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific");
const out = process.env.GRAPH_OUT;
if (out) mkdirSync(out, { recursive: true });

const SIZES = [
  { name: "desktop", width: 1440, height: 900, theme: "light", scale: "md" },
  { name: "phone", width: 390, height: 844, theme: "dark", scale: "md" },
  { name: "small", width: 320, height: 640, theme: "light", scale: "lg" },
  { name: "tablet", width: 820, height: 600, theme: "dark", scale: "md" },
] as const;

const TITLES = [
  "Save the request ID before calling the provider", "Reuse it after a timeout", "Check the ledger for double credits",
  "Rotate the webhook keys", "Show refunds on the receipt", "Retry bounced emails", "Load store settings once",
];

const scratch = mkdtempSync(join(tmpdir(), "graph-"));
const f = await startFixture(bin, scratch);
const browser = await chromium.launch();
const errors: string[] = [];

async function api(method: string, path: string, body?: unknown) {
  const res = await fetch(`${f.base}/api${path}`, {
    method,
    headers: { Authorization: `Bearer ${f.token}`, "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  assert.ok(res.ok, `${method} ${path}: ${res.status}`);
  return res.json();
}

async function open(size: (typeof SIZES)[number], path: string, motion: "none" | "system" | "app" = "system"): Promise<Page> {
  const phone = size.width < 768;
  const context = await browser.newContext({
    viewport: { width: size.width, height: size.height }, deviceScaleFactor: phone ? 2 : 1, isMobile: phone,
    hasTouch: size.width < 1000, reducedMotion: motion === "system" ? "reduce" : "no-preference", colorScheme: size.theme, serviceWorkers: "block",
  });
  await context.addInitScript(({ theme, scale, motion }) => {
    if (motion === "app") localStorage.setItem("lific_motion", "reduced");
    localStorage.setItem("lific_theme", theme);
    localStorage.setItem("lific_font_scale", scale);
  }, { ...size, motion });
  await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
  await context.route(/fonts\.(googleapis|gstatic)\.com/, (r) => r.abort());
  const page = await context.newPage();
  page.on("pageerror", (e) => errors.push(`${size.name} ${path}: ${e.message}`));
  await page.goto(`${f.base}/#${path}`);
  await page.locator(".svelte-flow__node").first().waitFor();
  await page.locator(".svelte-flow__edge-path").first().waitFor({ state: "attached" });
  // The controls re-measure every card shortly after opening.
  await page.waitForTimeout(250);
  return page;
}

/** Every drawn line sampled where it lands on screen, against every card.
 *  Lines end at a card's edge or the rim of its dot, never inside a card. */
function inspect(page: Page) {
  return page.evaluate(() => {
    const cards = [...document.querySelectorAll<HTMLElement>(".svelte-flow__node")].map((el) => {
      const r = el.getBoundingClientRect();
      return { id: el.dataset.id!, left: r.left, right: r.right, top: r.top, bottom: r.bottom };
    });
    const zoom = new DOMMatrix(getComputedStyle(document.querySelector(".svelte-flow__viewport")!).transform).a;
    const behind: string[] = [], loose: string[] = [];
    let lines = 0, points = 0;
    const box = { left: Infinity, right: -Infinity, top: Infinity, bottom: -Infinity };
    const grow = (l: number, r: number, t: number, b: number) => {
      box.left = Math.min(box.left, l); box.right = Math.max(box.right, r);
      box.top = Math.min(box.top, t); box.bottom = Math.max(box.bottom, b);
    };
    for (const c of cards) grow(c.left, c.right, c.top, c.bottom);
    for (const g of document.querySelectorAll<SVGGElement>(".svelte-flow__edge")) {
      const path = g.querySelector<SVGPathElement>(".svelte-flow__edge-path")!;
      const [source, target] = g.dataset.id!.split(":");
      const m = path.getScreenCTM()!;
      const length = path.getTotalLength();
      const at = (d: number) => {
        const p = path.getPointAtLength(d);
        return { x: p.x * m.a + m.e, y: p.y * m.d + m.f };
      };
      lines++;
      const count = Math.max(2, Math.ceil(length / 3));
      const hits = new Set<string>();
      for (let i = 0; i <= count; i++) {
        const p = at((length * i) / count);
        points++;
        grow(p.x, p.x, p.y, p.y);
        // A point on the edge of its own card is where the line should end.
        for (const c of cards) {
          const slack = c.id === source || c.id === target ? 1 : 0;
          if (p.x > c.left + slack && p.x < c.right - slack && p.y > c.top + slack && p.y < c.bottom - slack) hits.add(c.id);
        }
      }
      if (hits.size) behind.push(`${g.dataset.id} behind ${[...hits].join(",")}`);
      for (const [end, id] of [[at(0), source], [at(length), target]] as const) {
        const c = cards.find((k) => k.id === id)!;
        const reach = 6 * zoom + 1;
        const beside = Math.min(Math.abs(end.x - c.left), Math.abs(end.x - c.right)) <= reach;
        if (!beside || end.y < c.top || end.y > c.bottom) loose.push(`${g.dataset.id} at ${id}`);
      }
    }
    const pane = document.querySelector(".svelte-flow")!.getBoundingClientRect();
    const bar = document.querySelector(".graph-toolbar")!.getBoundingClientRect();
    return {
      behind, loose, lines, points, zoom, box,
      pane: { left: pane.left, right: pane.right, top: pane.top, bottom: pane.bottom }, barBottom: bar.bottom,
      arrows: [...document.querySelectorAll(".svelte-flow__edge-path")].filter((p) => p.getAttribute("marker-end")).length,
    };
  });
}

const fit = async (page: Page) => {
  await page.getByRole("button", { name: "Fit graph to view" }).click();
  await page.waitForTimeout(400);
};

try {
  const paths: Record<string, string> = {};
  const issues: Record<string, Map<number, { id: number; identifier: string }>> = {};
  let k = 0;
  // Three busy graphs in a row, and one link from the first issue to the last:
  // enough cards that only those near the view are drawn.
  const large = [0, 60, 120].flatMap((by) => SCENARIOS.busy.map(([s, t, type]): ScenarioLink => [s + by, t + by, type]));
  large.push([40, 85, "blocks"], [100, 145, "blocks"], [1, 180, "blocks"]);
  for (const [name, links] of Object.entries({ ...SCENARIOS, large })) {
    const key = `GR${String.fromCharCode(65 + k++)}`;
    const project = await api("POST", "/projects", { name: `Graph ${name}`, identifier: key });
    const made = new Map<number, { id: number; identifier: string }>();
    for (const n of [...new Set(links.flatMap(([s, t]) => [s, t]))].sort((p, q) => p - q)) {
      made.set(n, await api("POST", "/issues", {
        project_id: project.id, title: TITLES[n % TITLES.length], status: n % 4 ? "todo" : "active",
        priority: ["none", "low", "medium", "high", "urgent"][n % 5],
      }));
    }
    for (const [s, t, relation_type] of links) {
      await api("POST", "/issues/link", { source: made.get(s)!.identifier, target: made.get(t)!.identifier, relation_type });
    }
    paths[name] = `/${key}/graph`;
    issues[name] = made;
  }
  paths.seeded = "/PAY/graph";

  for (const [name, path] of Object.entries(paths)) {
    if (name === "large") continue;
    let drawn = 0;
    for (const size of SIZES) {
      const page = await open(size, path);
      const label = `${name} ${size.name}`;
      const first = await inspect(page);
      if (out) await page.screenshot({ path: join(out, `${name}-${size.name}.png`) });
      if (SCENARIOS[name]) {
        assert.equal(first.lines, SCENARIOS[name].length, `${label}: every link is drawn`);
        assert.equal(first.arrows, SCENARIOS[name].filter(([, , t]) => t !== "relates_to").length, `${label}: arrowheads`);
      }
      assert.deepEqual(first.behind, [], `${label}: lines behind cards`);
      assert.deepEqual(first.loose, [], `${label}: lines that miss their card`);
      if (size.width < 1000) {
        // Coarse pointers: readable, and the first blockers' ids in view.
        assert.ok(first.zoom >= 0.6, `${label}: opens at ${first.zoom}`);
        const slackLeft = first.box.left - first.pane.left, slackRight = first.pane.right - first.box.right;
        assert.ok(slackLeft >= 8, `${label}: the left edge is in view (${slackLeft})`);
        if (slackRight > 20) assert.ok(Math.abs(slackLeft - slackRight) < 3, `${label}: a small graph is centered`);
        const ids = await page.evaluate(() => {
          const nodes = [...document.querySelectorAll<HTMLElement>(".svelte-flow__node")];
          const left = Math.min(...nodes.map((n) => n.getBoundingClientRect().left));
          const column = nodes.filter((n) => n.getBoundingClientRect().left < left + 2)
            .sort((p, q) => p.getBoundingClientRect().top - q.getBoundingClientRect().top);
          const r = column[0].querySelector(".font-mono")!.getBoundingClientRect();
          return { left: r.left, right: r.right, top: r.top, bottom: r.bottom };
        });
        assert.ok(ids.left >= first.pane.left && ids.right <= first.pane.right, `${label}: the first blocker's id is on screen`);
        assert.ok(ids.top >= first.barBottom && ids.bottom <= first.pane.bottom, `${label}: and clear of the controls`);
      }
      await fit(page);
      const all = await inspect(page);
      if (out && size.width < 1000) await page.screenshot({ path: join(out, `${name}-${size.name}-fit.png`) });
      assert.deepEqual(all.behind, [], `${label}: lines behind cards after Fit`);
      if (all.zoom > 0.1) {
        assert.ok(
          all.box.left >= all.pane.left && all.box.right <= all.pane.right &&
          all.box.top >= all.barBottom && all.box.bottom <= all.pane.bottom,
          `${label}: Fit shows everything: ${JSON.stringify(all)}`,
        );
      }
      drawn += first.points + all.points;
      await page.context().close();
    }
    console.log(`ok   ${name}: no line behind a card at four sizes (${drawn} points)`);
  }

  // Dragging: lines follow, stay attached and keep clear, also mid-drag.
  for (const [name, card, by] of [
    ["fixture", 3, { x: 60, y: 190 }], ["crowded", 9, { x: -330, y: -260 }], ["cycle", 3, { x: 20, y: 170 }], ["busy", 24, { x: 10, y: -230 }],
  ] as const) {
    const page = await open(SIZES[0], paths[name]);
    const node = page.locator(`.svelte-flow__node[data-id="${issues[name].get(card)!.id}"]`);
    const r = (await node.boundingBox())!;
    const from = { x: r.x + r.width / 2, y: r.y + r.height / 2 };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    // The canvas spends the first few pixels deciding this is a drag.
    await page.mouse.move(from.x + 3, from.y + 3);
    for (let i = 1; i <= 10; i++) {
      await page.mouse.move(from.x + (by.x * i) / 10, from.y + (by.y * i) / 10);
      const now = await inspect(page);
      assert.deepEqual(now.loose, [], `${name}: lines follow the card at step ${i}`);
    }
    await page.mouse.up();
    await page.waitForTimeout(100);
    const after = (await node.boundingBox())!;
    assert.ok(Math.abs(after.x - r.x - by.x) < 12 && Math.abs(after.y - r.y - by.y) < 12, `${name}: the card moved ${after.x - r.x},${after.y - r.y}`);
    const done = await inspect(page);
    if (out) await page.screenshot({ path: join(out, `${name}-dragged.png`) });
    assert.deepEqual([done.behind, done.loose], [[], []], `${name}: after the drag`);
    await fit(page);
    const all = await inspect(page);
    assert.ok(all.box.left >= all.pane.left && all.box.right <= all.pane.right && all.box.bottom <= all.pane.bottom, `${name}: Fit after a drag`);
    await page.context().close();
  }
  console.log("ok   dragged cards keep their lines, clear of every other card");

  {
    const page = await open(SIZES[0], paths.fixture);
    const get = (n: number) => issues.fixture.get(n)!;
    const link = `${get(1).id}:${get(4).id}:blocks`;
    const edge = page.locator(`.svelte-flow__edge[data-id="${link}"]`);
    const middle = await edge.locator(".svelte-flow__edge-path").evaluate((p: SVGPathElement) => {
      const m = p.getScreenCTM()!, q = p.getPointAtLength(p.getTotalLength() / 2);
      return { x: q.x * m.a + m.e, y: q.y * m.d + m.f };
    });
    // Its lane is its own: a click on it opens that link's menu.
    await page.mouse.click(middle.x, middle.y);
    const menu = page.locator(".relation-menu");
    await menu.getByText(`${get(1).identifier} blocks ${get(4).identifier}`).waitFor();
    assert.ok(await edge.evaluate((g) => g.classList.contains("selected")), "a clicked link is selected");
    await page.keyboard.press("Escape");
    await menu.waitFor({ state: "detached" });
    // Keyboard: links take focus, and Enter selects one.
    const other = page.locator(`.svelte-flow__edge[data-id="${get(2).id}:${get(3).id}:blocks"]`);
    await other.focus();
    await page.keyboard.press("Enter");
    assert.ok(await other.evaluate((g) => g.classList.contains("selected")), "Enter selects the focused link");
    // Hover card.
    const box = async (n: number) => (await page.locator(`.svelte-flow__node[data-id="${get(n).id}"]`).boundingBox())!;
    const two = await box(2);
    await page.mouse.move(two.x + 60, two.y + 30);
    await page.locator('[role="tooltip"], .issue-hover-card').first().waitFor({ timeout: 3000 });
    // Drag from a dot onto another card: the menu asks, and the link is drawn.
    const dot = (await page.locator(`.svelte-flow__node[data-id="${get(5).id}"] .svelte-flow__handle-right`).boundingBox())!;
    const three = await box(3);
    await page.mouse.move(dot.x + dot.width / 2, dot.y + dot.height / 2);
    await page.mouse.down();
    await page.mouse.move(three.x - 30, three.y + 80, { steps: 5 });
    await page.mouse.move(three.x + 60, three.y + 40, { steps: 5 });
    await page.mouse.up();
    await menu.getByRole("menuitem").first().click();
    await page.locator(`.svelte-flow__edge[data-id="${get(5).id}:${get(3).id}:blocks"]`).waitFor({ state: "attached" });
    await page.waitForTimeout(250);
    const now = await inspect(page);
    assert.equal(now.lines, 5);
    assert.deepEqual([now.behind, now.loose], [[], []], "the new link is routed too");
    await page.context().close();
  }
  console.log("ok   select, manage, preview and create links");

  {
    const wide = await open(SIZES[1], paths.crowded);
    // Pan to the crowded column: both ends of the long link are off screen.
    const id = `${issues.crowded.get(1)!.id}:${issues.crowded.get(9)!.id}:blocks`;
    for (let i = 0; i < 2; i++) {
      await wide.getByRole("button", { name: "Zoom in" }).click();
      await wide.waitForTimeout(250);
    }
    const pane = (await wide.locator(".svelte-flow__pane").boundingBox())!;
    await wide.mouse.move(pane.x + pane.width / 2, pane.y + pane.height - 60);
    await wide.mouse.down();
    await wide.mouse.move(pane.x + pane.width / 2 - 170, pane.y + pane.height - 60, { steps: 6 });
    await wide.mouse.up();
    await wide.waitForTimeout(100);
    for (const n of [1, 9]) {
      const box = await wide.locator(`.svelte-flow__node[data-id="${issues.crowded.get(n)!.id}"]`).boundingBox();
      assert.ok(box && (box.x + box.width < 0 || box.x > SIZES[1].width), `card ${n} is out of view`);
    }
    assert.equal(await wide.locator(`.svelte-flow__edge[data-id="${id}"] .svelte-flow__edge-path`).count(), 1);
    await wide.context().close();
  }
  console.log("ok   a long line stays drawn while both its cards are out of view");

  // A large graph draws only what is near the view, and all of that.
  {
    const page = await open(SIZES[0], paths.large);
    /** Every card and line in graph coordinates, by id. */
    const shapes = () => page.evaluate(() => {
      const m = new DOMMatrix(getComputedStyle(document.querySelector(".svelte-flow__viewport")!).transform);
      const cards = [...document.querySelectorAll<HTMLElement>(".svelte-flow__node")].map((n) => {
        const t = new DOMMatrix(getComputedStyle(n).transform);
        return { id: n.dataset.id!, points: [0, 100, 200].flatMap((x) => [0, 58].map((y) => ({ x: t.e + x, y: t.f + y }))) };
      });
      const lines = [...document.querySelectorAll<SVGGElement>(".svelte-flow__edge")].map((g) => {
        const path = g.querySelector<SVGPathElement>(".svelte-flow__edge-path")!, length = path.getTotalLength();
        const points = [];
        for (let d = 0; d <= length; d += 15) { const q = path.getPointAtLength(d); points.push({ x: q.x, y: q.y }); }
        return { id: g.dataset.id!, points };
      });
      const pane = document.querySelector(".svelte-flow")!.getBoundingClientRect();
      return { cards, lines, zoom: m.a, x: m.e, y: m.f, pane: { left: pane.left, top: pane.top, width: pane.width, height: pane.height } };
    });
    const all = await shapes();
    assert.equal(all.cards.length, 180);
    assert.equal(all.lines.length, large.length);
    const ends = [issues.large.get(1)!.id, issues.large.get(180)!.id].map(String);
    const long = all.lines.find((l) => l.id === `${ends.join(":")}:blocks`)!;
    const middle = long.points[long.points.length >> 1];
    const at = { x: middle.x * all.zoom + all.x + all.pane.left, y: middle.y * all.zoom + all.y + all.pane.top };
    // Zooming on the line's middle leaves both its cards far outside.
    await page.mouse.move(at.x, at.y);
    const check = async (label: string) => {
      const now = await shapes();
      const seen = (points: { x: number; y: number }[]) => points.some((q) => {
        const x = q.x * now.zoom + now.x, y = q.y * now.zoom + now.y;
        return x > 0 && y > 0 && x < now.pane.width && y < now.pane.height;
      });
      for (const kind of ["cards", "lines"] as const) {
        const drawn = new Set(now[kind].map((s) => s.id));
        assert.deepEqual(all[kind].filter((s) => seen(s.points) && !drawn.has(s.id)).map((s) => s.id), [], `${label}: missing ${kind}`);
      }
      return now;
    };
    let now = all;
    for (let i = 0; now.zoom < 1 && i < 60; i++) {
      await page.mouse.wheel(0, -40);
      await page.waitForTimeout(30);
      now = await check(`zoom ${i}`);
    }
    assert.ok(now.cards.length < 120, `only cards near the view are drawn (${now.cards.length})`);
    assert.ok(now.lines.some((l) => l.id === long.id), "the long line is drawn");
    assert.ok(!now.cards.some((c) => ends.includes(c.id)), "without its cards");
    await fit(page);
    assert.equal((await check("after Fit")).cards.length, 180);
    await page.context().close();
  }
  console.log("ok   a large graph draws everything in view and little else");

  // Reduced motion, from the system or the app: the view changes at once.
  for (const motion of ["none", "system", "app"] as const) {
    for (const size of [SIZES[0], SIZES[1]]) {
      const page = await open(size, paths.fixture, motion);
      const cdp = await page.context().newCDPSession(page);
      const phone = size.width < 768;
      const press = (name: string) => () => {
        const button = page.getByRole("button", { name, exact: true });
        return phone ? button.tap() : button.click();
      };
      const empty = await page.evaluate(() => {
        for (let y = innerHeight * 0.75; y > 180; y -= 13) for (let x = innerWidth - 40; x > 30; x -= 17) {
          if (document.elementFromPoint(x, y)?.classList.contains("svelte-flow__pane")) return { x, y };
        }
        throw new Error("no empty spot");
      });
      const twice = async () => {
        if (!phone) return page.mouse.dblclick(empty.x, empty.y);
        for (let i = 0; i < 2; i++) {
          await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ ...empty, id: 0 }] });
          await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
          await page.waitForTimeout(60);
        }
      };
      for (const [name, act] of [
        ["Zoom in", press("Zoom in")], ["Zoom out", press("Zoom out")], ["Double click", twice], ["Fit", press("Fit graph to view")],
      ] as const) {
        await page.evaluate(() => {
          const w = window as unknown as { views: Set<string>; watching: boolean };
          w.views = new Set();
          w.watching = true;
          const look = () => {
            w.views.add(getComputedStyle(document.querySelector(".svelte-flow__viewport")!).transform);
            if (w.watching) requestAnimationFrame(look);
          };
          look();
        });
        await act();
        await page.waitForTimeout(450);
        const views = await page.evaluate(() => {
          const w = window as unknown as { views: Set<string>; watching: boolean };
          w.watching = false;
          return w.views.size;
        });
        const label = `${name}, ${size.name}, reduced: ${motion}`;
        if (motion === "none") assert.ok(views > 2, `${label}: animates (${views})`);
        else assert.equal(views, 2, `${label}: one step`);
      }
      await page.context().close();
    }
  }
  console.log("ok   zoom, Fit and double click don't animate with reduced motion");

  // Lifting either finger mid-pinch: no jump, and the other one keeps panning.
  for (const lifted of [0, 1]) {
    const page = await open(SIZES[1], paths.fixture);
    const cdp = await page.context().newCDPSession(page);
    const touch = (type: string, points: { x: number; y: number; id: number }[]) =>
      cdp.send("Input.dispatchTouchEvent", { type: type as "touchStart", touchPoints: points });
    const view = () => page.evaluate(() => {
      const m = new DOMMatrix(getComputedStyle(document.querySelector(".svelte-flow__viewport")!).transform);
      return { x: m.e, y: m.f, zoom: m.a };
    });
    const fingers = (by: number) => [{ x: 165 - by, y: 640, id: 0 }, { x: 225 + by, y: 640, id: 1 }];
    const before = await view();
    await touch("touchStart", fingers(0));
    for (let i = 1; i <= 8; i++) {
      await touch("touchMove", fingers(i * 6));
      await page.waitForTimeout(16);
    }
    const pinched = await view();
    assert.ok(pinched.zoom > before.zoom * 1.5, "the pinch zooms");
    const rest = fingers(48).filter((p) => p.id !== lifted);
    // DevTools takes the points that lift, not the ones that stay.
    await touch("touchEnd", fingers(48).filter((p) => p.id === lifted));
    await page.waitForTimeout(100);
    const after = await view();
    assert.ok(Math.hypot(after.x - pinched.x, after.y - pinched.y) < 1 && after.zoom === pinched.zoom, `lifting finger ${lifted} moves nothing`);
    for (let i = 1; i <= 5; i++) {
      await touch("touchMove", rest.map((p) => ({ ...p, x: p.x + (lifted ? 6 : -6) * i, y: p.y - 8 * i })));
      await page.waitForTimeout(16);
      const now = await view();
      assert.ok(
        Math.abs(now.x - after.x - (lifted ? 6 : -6) * i) < 1.5 && Math.abs(now.y - after.y + 8 * i) < 1.5 && now.zoom === after.zoom,
        `the other finger pans one to one: ${JSON.stringify({ i, after, now })}`,
      );
    }
    await touch("touchEnd", []);
    const end = await view();
    await page.waitForTimeout(200);
    assert.deepEqual(await view(), end, "and the view rests where it was left");
    await page.context().close();
  }
  console.log("ok   lifting one finger mid-pinch goes on as a pan");
  assert.deepEqual(errors, [], "no page errors");
} finally {
  await browser.close();
  await f.stop();
  rmSync(scratch, { recursive: true, force: true });
}
