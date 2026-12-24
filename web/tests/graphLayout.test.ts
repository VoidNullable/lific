import { describe, expect, test } from "bun:test";
import { layoutGraph, type LayoutLink } from "../src/lib/graph/layout";
import { isClear, portPoint, routeAfterMove, routePoints, type Rect, type Route } from "../src/lib/graph/route";
import { fitted, opened, overlaps, windowOver } from "../src/lib/graph/view";
import { SCENARIOS, type ScenarioLink } from "./graphScenarios";

const OPTS = { nodeWidth: 200, nodeHeight: 58, gapX: 90, gapY: 18, componentGap: 48 };

function lay(scenario: ScenarioLink[]) {
  const ids = [...new Set(scenario.flatMap(([s, t]) => [s, t]))].sort((p, q) => p - q);
  const links: LayoutLink[] = scenario.map(([source, target, type]) => ({
    id: `${source}:${target}:${type}`, source, target, blocks: type === "blocks", arrow: type !== "relates_to",
  }));
  const layout = layoutGraph(ids, links, OPTS);
  const cards = new Map<number, Rect>(
    [...layout.positions].map(([id, p]) => [id, { x: p.x, y: p.y, width: OPTS.nodeWidth, height: OPTS.nodeHeight }]),
  );
  return { links, layout, cards };
}

const endOf = (route: Route) => {
  const last = route.legs[route.legs.length - 1];
  return { x: last.x, y: last.y };
};

describe("dependency graph layout", () => {
  for (const [name, scenario] of Object.entries(SCENARIOS)) {
    test(`${name}: every line runs from card to card and behind none`, () => {
      const { links, layout, cards } = lay(scenario);
      expect(layout.links.size).toBe(links.length);
      for (const link of links) {
        const { route, from, to } = layout.links.get(link.id)!;
        expect(isClear(route, [...cards.values()]), link.id).toBe(true);
        expect(route.start).toEqual(portPoint(cards.get(link.source)!, from));
        const end = portPoint(cards.get(link.target)!, to);
        expect(endOf(route).x).toBeCloseTo(end.x, 6);
        expect(endOf(route).y).toBeCloseTo(end.y, 6);
        if (link.blocks) expect([from.side, to.side]).toEqual(["right", "left"]);
        for (const p of routePoints(route)) {
          expect(p.x).toBeGreaterThanOrEqual(-0.01);
          expect(p.y).toBeGreaterThanOrEqual(-0.01);
          expect(p.x).toBeLessThanOrEqual(layout.width + 0.01);
          expect(p.y).toBeLessThanOrEqual(layout.height + 0.01);
        }
      }
    });

    test(`${name}: cards keep their distance and arrowheads their own spot`, () => {
      const { links, layout, cards } = lay(scenario);
      const rects = [...cards.values()];
      rects.forEach((p, i) => rects.slice(i + 1).forEach((q) => {
        const apart = p.x + p.width <= q.x || q.x + q.width <= p.x ||
          p.y + p.height + OPTS.gapY <= q.y + 0.01 || q.y + q.height + OPTS.gapY <= p.y + 0.01;
        expect(apart).toBe(true);
      }));
      const spots = links.map((l) => {
        const { x, y } = endOf(layout.links.get(l.id)!.route);
        return `${l.target}@${Math.round(x)},${Math.round(y * 2) / 2}`;
      });
      expect(new Set(spots).size).toBe(spots.length);
    });
  }

  test("a blocking link points right unless it closes a cycle", () => {
    const { layout, cards } = lay(SCENARIOS.cycle);
    const back = [...layout.links.keys()].filter((id) => {
      const [s, t] = id.split(":").map(Number);
      return cards.get(s)!.x >= cards.get(t)!.x;
    });
    expect(back).toHaveLength(2);
  });

  test("a chain stays on one line", () => {
    const { cards } = lay(SCENARIOS.chain);
    expect(new Set([...cards.values()].map((c) => Math.round(c.y))).size).toBe(1);
  });

  test("60 linked issues lay out within a frame or two, and 300 without a stall", () => {
    const time = (scenario: ScenarioLink[]) => {
      lay(scenario);
      const started = performance.now();
      lay(scenario);
      return performance.now() - started;
    };
    const five = Array.from({ length: 5 }, (_, k) =>
      SCENARIOS.busy.map(([s, t, type]): ScenarioLink => [s + 60 * k, t + 60 * k, type]),
    ).flat();
    // One connected graph of 300, the hard case.
    for (let k = 0; k < 4; k++) five.push([40 + 60 * k, 65 + 60 * k, "blocks"]);
    const small = time(SCENARIOS.busy), large = time(five);
    console.log(`layout: 60 issues ${small.toFixed(1)} ms, 300 issues ${large.toFixed(1)} ms`);
    expect(small).toBeLessThan(150);
    expect(large).toBeLessThan(1500);
  });
});

describe("after a card is dragged", () => {
  for (const [name, scenario] of Object.entries(SCENARIOS)) {
    test(`${name}: lines still end at their cards and go behind none`, () => {
      const { links, layout, cards } = lay(scenario);
      const ids = [...cards.keys()];
      for (const id of ids.slice(0, 12)) {
        const home = cards.get(id)!;
        // A nudge, a drop far below, one far left, and one between two columns.
        for (const [dx, dy] of [[9, -7], [40, layout.height + 60], [-520, -200], [145, 20], [60, 4], [-270, 90]]) {
          const moved = new Map(cards).set(id, { ...home, x: home.x + dx, y: home.y + dy });
          const rects = [...moved.values()];
          const clash = rects.some((c) => c !== moved.get(id) &&
            c.x < home.x + dx + 200 + 12 && c.x + 200 + 12 > home.x + dx && c.y < home.y + dy + 58 && c.y + 58 > home.y + dy);
          const taken: Route[] = [];
          for (const l of links) {
            if (l.source !== id && l.target !== id && isClear(layout.links.get(l.id)!.route, rects, 2)) continue;
            const plan = layout.links.get(l.id)!;
            const route = routeAfterMove(plan, moved.get(l.source)!, moved.get(l.target)!, rects, taken);
            taken.push(route);
            const from = moved.get(l.source)!, to = moved.get(l.target)!;
            const touches = (c: Rect, p: { x: number; y: number }) =>
              p.y > c.y && p.y < c.y + c.height && (Math.abs(p.x - c.x) <= 5 || Math.abs(p.x - c.x - c.width) <= 5);
            expect(touches(from, route.start), l.id).toBe(true);
            expect(touches(to, endOf(route)), l.id).toBe(true);
            // A card dropped on or against another can leave no room at all.
            if (!clash) expect(isClear(route, rects), `${l.id} with ${id} moved by ${dx},${dy}`).toBe(true);
          }
        }
      }
    });
  }
});

test("rerouting a dragged card keeps up with the pointer", () => {
  const { links, layout, cards } = lay(SCENARIOS.busy);
  let worst = 0;
  for (const [id, home] of cards) {
    const moved = new Map(cards).set(id, { ...home, x: home.x + 150, y: home.y + 35 });
    const rects = [...moved.values()];
    const started = performance.now();
    const taken: Route[] = [];
    for (const l of links) {
      const plan = layout.links.get(l.id)!;
      if (l.source !== id && l.target !== id && isClear(plan.route, [moved.get(id)!], 2)) taken.push(plan.route);
      else taken.push(routeAfterMove(plan, moved.get(l.source)!, moved.get(l.target)!, rects, taken));
    }
    worst = Math.max(worst, performance.now() - started);
  }
  console.log(`reroute: worst card of 60 ${worst.toFixed(1)} ms`);
  expect(worst).toBeLessThan(250);
});

describe("the opening view", () => {
  const wide = { x: 0, y: 0, width: 1000, height: 300 };

  test("a wide graph on a phone opens on its left edge, below the controls", () => {
    const v = opened({ ...wide, height: 3000 }, { width: 390, height: 680, top: 52 }, 0.6, 2);
    expect(v.zoom).toBe(0.6);
    expect(v.x).toBe(16);
    expect(v.y).toBe(68);
  });

  test("a small graph stays centered", () => {
    const small = { x: 0, y: 0, width: 200, height: 134 };
    const pane = { width: 390, height: 680, top: 52 };
    const v = opened(small, pane, 0.6, 2);
    expect(v.x + (small.width * v.zoom) / 2).toBeCloseTo(195);
    expect(v.y + (small.height * v.zoom) / 2).toBeCloseTo(340);
  });

  test("fitting shows all of it at any size", () => {
    for (const height of [100, 900, 4000]) {
      const pane = { width: 390, height: 680, top: 52 };
      const v = fitted({ ...wide, height }, pane, 0.1, 2);
      expect(v.x).toBeGreaterThanOrEqual(0);
      expect(v.y).toBeGreaterThanOrEqual(pane.top);
      expect(v.x + wide.width * v.zoom).toBeLessThanOrEqual(pane.width);
      expect(v.y + height * v.zoom).toBeLessThanOrEqual(pane.height);
    }
  });
});

describe("the drawn part of a large graph", () => {
  const pane = { width: 1000, height: 800, top: 52 };

  test("holds through small moves and always covers the view", () => {
    let near = windowOver({ x: 0, y: 0, zoom: 1 }, pane);
    expect(windowOver({ x: -200, y: 100, zoom: 1 }, pane, near)).toBe(near);
    let changes = 0;
    for (let x = 0; x > -5000; x -= 20) {
      const next = windowOver({ x, y: 0, zoom: 1 }, pane, near);
      if (next !== near) changes++;
      near = next;
      expect(near.x <= -x && near.x + near.width >= -x + pane.width).toBe(true);
    }
    expect(changes).toBeLessThan(20);
  });

  test("shrinks again after zooming in", () => {
    const wide = windowOver({ x: 0, y: 0, zoom: 0.1 }, pane);
    expect(windowOver({ x: -500, y: -500, zoom: 1 }, pane, wide).width).toBe(1600);
  });

  test("a thin line counts where it runs", () => {
    expect(overlaps({ x: -500, y: 40, width: 3000, height: 0 }, { x: 0, y: 0, width: 100, height: 100 })).toBe(true);
    expect(overlaps({ x: -500, y: 140, width: 3000, height: 0 }, { x: 0, y: 0, width: 100, height: 100 })).toBe(false);
  });
});
