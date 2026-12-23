/*
 * Lines of the dependency graph. A route is a start point and a list of legs;
 * layout.ts plans one per link through space it reserved between the cards.
 * Once somebody drags a card, `routeAfterMove` keeps the plan where it still
 * works and otherwise finds a way around the cards as they now stand.
 */

export interface Point {
  x: number;
  y: number;
}

export interface Rect extends Point {
  width: number;
  height: number;
}

export type Side = "left" | "right";

/** Where a line meets a card: a side, and how far from its middle. */
export interface Port {
  side: Side;
  offset: number;
}

export type Leg =
  /** Straight on. */
  | { kind: "line"; x: number; y: number }
  /** An S that leaves and arrives level. */
  | { kind: "curve"; x: number; y: number }
  /** Out to the column `at`, along it, and back the way it came. */
  | { kind: "turn"; at: number; x: number; y: number };

export interface Route {
  start: Point;
  legs: Leg[];
}

/** Radius of a card's connection dot (IssueNode). */
export const DOT = 5;
const CORNER = 9;

/** The point where a line touches its card: the dot's rim in the middle, the
 *  card's edge above and below it. */
export function portPoint(card: Rect, port: Port): Point {
  const dot = Math.abs(port.offset) < DOT ? Math.sqrt(DOT * DOT - port.offset * port.offset) : 0;
  return {
    x: port.side === "left" ? card.x - dot : card.x + card.width + dot,
    y: card.y + card.height / 2 + port.offset,
  };
}

type Stroke = Point | { c1: Point; c2: Point; x: number; y: number };

/** Straight strokes through `points`, with the corners rounded off. */
function rounded(from: Point, points: Point[]): Stroke[] {
  const out: Stroke[] = [];
  let prev = from;
  points.forEach((p, i) => {
    const next = points[i + 1];
    if (!next) {
      out.push(p);
      return;
    }
    const before = Math.hypot(p.x - prev.x, p.y - prev.y);
    const after = Math.hypot(next.x - p.x, next.y - p.y);
    const r = Math.min(CORNER, before / 2, after / 2);
    prev = p;
    if (r < 0.5) {
      out.push(p);
      return;
    }
    const toward = (q: Point, length: number, by: number) => ({
      x: p.x + ((q.x - p.x) / length) * by,
      y: p.y + ((q.y - p.y) / length) * by,
    });
    const last = out[out.length - 1] ?? from;
    const enter = toward(last, Math.hypot(last.x - p.x, last.y - p.y) || 1, r);
    const leave = toward(next, after, r);
    out.push(enter, {
      c1: { x: (enter.x + p.x) / 2, y: (enter.y + p.y) / 2 },
      c2: { x: (leave.x + p.x) / 2, y: (leave.y + p.y) / 2 },
      ...leave,
    });
  });
  return out;
}

function strokes(route: Route): Stroke[] {
  const out: Stroke[] = [];
  let at = route.start;
  for (let i = 0; i < route.legs.length; i++) {
    const leg = route.legs[i];
    if (leg.kind === "curve") {
      const dx = leg.x - at.x;
      if (Math.abs(leg.y - at.y) < 0.5) {
        out.push({ x: leg.x, y: leg.y });
      } else {
        // The straight ends keep an arrowhead in line with its own line.
        const lead = Math.sign(dx) * Math.min(8, Math.abs(dx) / 5);
        const mid = (at.x + leg.x) / 2;
        out.push(
          { x: at.x + lead, y: at.y },
          { c1: { x: mid, y: at.y }, c2: { x: mid, y: leg.y }, x: leg.x - lead, y: leg.y },
          { x: leg.x, y: leg.y },
        );
      }
    } else if (leg.kind === "turn") {
      out.push(...rounded(at, [{ x: leg.at, y: at.y }, { x: leg.at, y: leg.y }, leg]));
    } else {
      // Consecutive lines round their shared corners.
      const run: Point[] = [leg];
      while (route.legs[i + 1]?.kind === "line") run.push(route.legs[++i]);
      out.push(...rounded(at, run));
    }
    const end = route.legs[i];
    at = { x: end.x, y: end.y };
  }
  return out;
}

const n = (v: number) => String(Math.round(v * 100) / 100);

export function routePath(route: Route): string {
  let d = `M${n(route.start.x)},${n(route.start.y)}`;
  for (const s of strokes(route)) {
    d += "c1" in s
      ? `C${n(s.c1.x)},${n(s.c1.y)} ${n(s.c2.x)},${n(s.c2.y)} ${n(s.x)},${n(s.y)}`
      : `L${n(s.x)},${n(s.y)}`;
  }
  return d;
}

/** Points along the drawn line, at most `step` apart. */
export function routePoints(route: Route, step = 6): Point[] {
  const out: Point[] = [route.start];
  let at = route.start;
  for (const s of strokes(route)) {
    const from = at;
    if ("c1" in s) {
      const { c1, c2 } = s;
      const length =
        Math.hypot(c1.x - from.x, c1.y - from.y) +
        Math.hypot(c2.x - c1.x, c2.y - c1.y) +
        Math.hypot(s.x - c2.x, s.y - c2.y);
      const count = Math.max(4, Math.ceil(length / step));
      for (let i = 1; i <= count; i++) {
        const t = i / count, u = 1 - t;
        const a = u * u * u, b = 3 * u * u * t, c = 3 * u * t * t, d = t * t * t;
        out.push({
          x: a * from.x + b * c1.x + c * c2.x + d * s.x,
          y: a * from.y + b * c1.y + c * c2.y + d * s.y,
        });
      }
    } else {
      const count = Math.max(1, Math.ceil(Math.hypot(s.x - from.x, s.y - from.y) / step));
      for (let i = 1; i <= count; i++) {
        out.push({ x: from.x + ((s.x - from.x) * i) / count, y: from.y + ((s.y - from.y) * i) / count });
      }
    }
    at = { x: s.x, y: s.y };
  }
  return out;
}

/** Whether the drawn line keeps out of every card. Lines end on a card's
 *  edge, so its own two cards count like any other. */
export function isClear(route: Route, cards: Rect[], margin = 0): boolean {
  const points = routePoints(route);
  return !cards.some((c) =>
    points.some(
      (p) =>
        p.x > c.x - margin + 0.5 &&
        p.x < c.x + c.width + margin - 0.5 &&
        p.y > c.y - margin + 0.5 &&
        p.y < c.y + c.height + margin - 0.5,
    ),
  );
}

export function boundsOf(rects: Iterable<Rect>, routes: Iterable<Route>): Rect {
  let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
  const add = (x: number, y: number) => {
    left = Math.min(left, x);
    top = Math.min(top, y);
    right = Math.max(right, x);
    bottom = Math.max(bottom, y);
  };
  for (const r of rects) {
    add(r.x, r.y);
    add(r.x + r.width, r.y + r.height);
  }
  for (const route of routes) for (const p of routePoints(route, 40)) add(p.x, p.y);
  return left === Infinity
    ? { x: 0, y: 0, width: 0, height: 0 }
    : { x: left, y: top, width: right - left, height: bottom - top };
}

// ── After a card moves ──────────────────────────────────────

export interface PlannedLink {
  from: Port;
  to: Port;
  /** A blocking link always leaves right and arrives left. The others have no
   *  such direction and may use whichever sides face each other. */
  directed: boolean;
  route: Route;
}

/** The same legs between moved ends, or null once that would fold a curve
 *  back on itself or pull a turn inside out. */
function stretch(plan: Route, start: Point, end: Point): Route | null {
  const legs = plan.legs.map((l) => ({ ...l }));
  Object.assign(legs[legs.length - 1], { x: end.x, y: end.y });
  let before = plan.start;
  let at = start;
  for (let i = 0; i < legs.length; i++) {
    const leg = legs[i];
    const old = plan.legs[i];
    if (leg.kind === "turn" && old.kind === "turn") {
      const out = Math.sign(old.at - before.x);
      if ((leg.at - at.x) * out < 12 || (leg.at - leg.x) * out < 12) return null;
    } else {
      if ((leg.x - at.x) * Math.sign(old.x - before.x) < 36) return null;
      if (leg.kind === "line" && leg.y !== at.y) return null;
    }
    before = old;
    at = leg;
  }
  return { start, legs };
}

/** How far a detour stays off the cards, and how far it first runs straight
 *  out of a port. The tighter ones are for cards dropped close together. */
const ROOM = [
  { gap: 9, stub: 18 },
  { gap: 9, stub: 9 },
  { gap: 6, stub: 6 },
  { gap: 4, stub: 4 },
];

/** Shortest right-angled way between two points that keeps off the cards,
 *  preferring few corners and columns no line in `taken` already uses. */
function around(
  start: Point,
  startDir: number,
  end: Point,
  endDir: number,
  cards: Rect[],
  taken: Route[],
  { gap, stub }: (typeof ROOM)[number],
): Route | null {
  const a = { x: start.x + startDir * stub, y: start.y };
  const b = { x: end.x + endDir * stub, y: end.y };
  const lines = (values: number[]) =>
    [...new Set(values.map((v) => Math.round(v * 10) / 10))].sort((p, q) => p - q);
  const xs = lines([a.x, b.x, ...cards.flatMap((c) => [c.x - 2 * gap, c.x - gap, c.x + c.width + gap, c.x + c.width + 2 * gap])]);
  const ys = lines([a.y, b.y, ...cards.flatMap((c) => [c.y - 2 * gap, c.y - gap, c.y + c.height + gap, c.y + c.height + 2 * gap])]);
  const nx = xs.length, ny = ys.length;
  const nearest = (list: number[], v: number) =>
    list.reduce((best, w, i) => (Math.abs(w - v) < Math.abs(list[best] - v) ? i : best), 0);

  // Grid steps that would cross a card, and steps another line already takes.
  const blockedX = new Uint8Array(nx * ny); // step from (i,j) to (i+1,j)
  const blockedY = new Uint8Array(nx * ny); // step from (i,j) to (i,j+1)
  const m = gap - 1;
  const boxedIn = (p: Point) =>
    cards.some((c) => p.x > c.x - m && p.x < c.x + c.width + m && p.y > c.y - m && p.y < c.y + c.height + m);
  if (boxedIn(a) || boxedIn(b)) return null;
  for (const c of cards) {
    const l = c.x - m, r = c.x + c.width + m, t = c.y - m, u = c.y + c.height + m;
    for (let j = 0; j < ny; j++) {
      const inY = ys[j] > t && ys[j] < u;
      const stepY = j + 1 < ny && ys[j] < u && ys[j + 1] > t;
      if (!inY && !stepY) continue;
      for (let i = 0; i < nx; i++) {
        if (inY && i + 1 < nx && xs[i] < r && xs[i + 1] > l) blockedX[j * nx + i] = 1;
        if (stepY && xs[i] > l && xs[i] < r) blockedY[j * nx + i] = 1;
      }
    }
  }
  const busy = new Set<number>();
  for (const route of taken) {
    for (const p of routePoints(route, 12)) {
      const i = nearest(xs, p.x), j = nearest(ys, p.y);
      if (Math.abs(xs[i] - p.x) < 5 && Math.abs(ys[j] - p.y) < 40) busy.add((j * nx + i) * 2 + 1);
      if (Math.abs(ys[j] - p.y) < 5 && Math.abs(xs[i] - p.x) < 40) busy.add((j * nx + i) * 2);
    }
  }

  // Dijkstra over (cell, heading): 0 right, 1 left, 2 down, 3 up.
  const cost = new Float64Array(nx * ny * 4).fill(Infinity);
  const came = new Int32Array(nx * ny * 4).fill(-1);
  const heap: [number, number][] = [];
  const push = (c: number, s: number) => {
    let i = heap.push([c, s]) - 1;
    while (i > 0) {
      const up = (i - 1) >> 1;
      if (heap[up][0] <= heap[i][0]) break;
      [heap[up], heap[i]] = [heap[i], heap[up]];
      i = up;
    }
  };
  const pop = () => {
    const top = heap[0];
    const last = heap.pop()!;
    if (heap.length) {
      heap[0] = last;
      for (let i = 0; ; ) {
        let low = i;
        for (const k of [2 * i + 1, 2 * i + 2]) if (k < heap.length && heap[k][0] < heap[low][0]) low = k;
        if (low === i) break;
        [heap[low], heap[i]] = [heap[i], heap[low]];
        i = low;
      }
    }
    return top;
  };
  const first = (nearest(ys, a.y) * nx + nearest(xs, a.x)) * 4 + (startDir > 0 ? 0 : 1);
  const goal = nearest(ys, b.y) * nx + nearest(xs, b.x);
  // The last stretch runs from the goal into the card, against `endDir`.
  const arriving = endDir > 0 ? 1 : 0;
  cost[first] = 0;
  push(0, first);
  const estimate = (cell: number) =>
    Math.abs(xs[cell % nx] - b.x) + Math.abs(ys[(cell / nx) | 0] - b.y);
  let found = -1;
  while (heap.length) {
    const [, s] = pop();
    const cell = s >> 2, heading = s & 3;
    if (cell === goal && heading === arriving) {
      found = s;
      break;
    }
    const i = cell % nx, j = (cell / nx) | 0;
    const base = cost[s];
    const go = (next: number, h: number, length: number, blocked: number, used: number) => {
      if (blocked || (h ^ 1) === heading) return;
      const c = base + length * (busy.has(used) ? 2 : 1) + (h === heading ? 0 : 30);
      const t = next * 4 + h;
      if (c < cost[t]) {
        cost[t] = c;
        came[t] = s;
        push(c + estimate(next), t);
      }
    };
    if (cell === goal && (arriving ^ 1) !== heading) go(cell, arriving, 0, 0, -1);
    if (i + 1 < nx) go(cell + 1, 0, xs[i + 1] - xs[i], blockedX[cell], cell * 2);
    if (i > 0) go(cell - 1, 1, xs[i] - xs[i - 1], blockedX[cell - 1], (cell - 1) * 2);
    if (j + 1 < ny) go(cell + nx, 2, ys[j + 1] - ys[j], blockedY[cell], cell * 2 + 1);
    if (j > 0) go(cell - nx, 3, ys[j] - ys[j - 1], blockedY[cell - nx], (cell - nx) * 2 + 1);
  }
  if (found < 0) return null;
  const path: Point[] = [];
  for (let s = found; s >= 0; s = came[s]) {
    const cell = s >> 2;
    path.push({ x: xs[cell % nx], y: ys[(cell / nx) | 0] });
  }
  path.reverse();
  path[0] = a;
  path[path.length - 1] = b;
  // Only the corners matter.
  const all = [start, ...path, end];
  const legs: Leg[] = [];
  for (let i = 1; i < all.length; i++) {
    const p = all[i - 1], q = all[i], r = all[i + 1];
    const level = (u: Point, v: Point) => Math.abs(u.y - v.y) < 0.1;
    const plumb = (u: Point, v: Point) => Math.abs(u.x - v.x) < 0.1;
    if (r && ((level(p, q) && level(q, r)) || (plumb(p, q) && plumb(q, r)))) {
      all.splice(i, 1);
      i--;
      continue;
    }
    legs.push({ kind: "line", x: q.x, y: q.y });
  }
  return { start, legs };
}

/** The line for a link whose cards, or the cards near it, are no longer where
 *  the layout put them. `taken` are the lines already drawn. */
export function routeAfterMove(link: PlannedLink, source: Rect, target: Rect, cards: Rect[], taken: Route[]): Route {
  let { from, to } = link;
  const kept = stretch(link.route, portPoint(source, from), portPoint(target, to));
  if (kept && isClear(kept, cards, 4)) return kept;

  if (!link.directed) {
    const side: [Side, Side] =
      target.x >= source.x + source.width ? ["right", "left"]
      : target.x + target.width <= source.x ? ["left", "right"]
      : [from.side, from.side];
    from = { ...from, side: side[0] };
    to = { ...to, side: side[1] };
  }
  const start = portPoint(source, from), end = portPoint(target, to);
  const out = from.side === "right" ? 1 : -1;
  const back = to.side === "right" ? 1 : -1;
  const direct: Route = { start, legs: [{ kind: "curve", x: end.x, y: end.y }] };
  if (out !== back && (end.x - start.x) * out >= 36 && isClear(direct, cards, 4)) return direct;

  // Look close by first; a detour rarely leaves the neighbourhood.
  for (const room of ROOM) {
    for (const reach of [240, Infinity]) {
      const near = cards.filter(
        (c) =>
          c.x < Math.max(start.x, end.x) + reach && c.x + c.width > Math.min(start.x, end.x) - reach &&
          c.y < Math.max(start.y, end.y) + reach && c.y + c.height > Math.min(start.y, end.y) - reach,
      );
      const found = around(start, out, end, back, near, taken, room);
      if (found && isClear(found, cards)) return found;
      if (near.length === cards.length) break;
    }
  }
  // Cards stacked on top of each other leave no way through.
  return direct;
}
