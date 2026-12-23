// The dependency graph in a real browser: a link's line never runs behind a
// card, whatever the links look like, before and after dragging a card. Also
// the opening view on phones, Fit, and linking, selecting and managing links.
//
//   LIFIC_BIN=... bun dependency-graph.ts
//
// GRAPH_OUT=<folder> keeps a screenshot of every scenario at every size.
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page } from "playwright";
import { startFixture } from "./dock-fixture";
import { SCENARIOS } from "../web/tests/graphScenarios";

const bin = process.env.LIFIC_BIN;
if (!bin) throw new Error("LIFIC_BIN is not set");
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

async function open(size: (typeof SIZES)[number], path: string): Promise<Page> {
  const phone = size.width < 768;
  const context = await browser.newContext({
    viewport: { width: size.width, height: size.height }, deviceScaleFactor: phone ? 2 : 1, isMobile: phone,
    hasTouch: size.width < 1000, reducedMotion: "reduce", colorScheme: size.theme, serviceWorkers: "block",
  });
  await context.addInitScript(({ theme, scale }) => {
    localStorage.setItem("lific_theme", theme);
    localStorage.setItem("lific_font_scale", scale);
  }, size);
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
  for (const [name, links] of Object.entries(SCENARIOS)) {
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
  assert.deepEqual(errors, [], "no page errors");
  console.log("ok   a long line stays drawn while both its cards are out of view");
} finally {
  await browser.close();
  await f.stop();
  rmSync(scratch, { recursive: true, force: true });
}
