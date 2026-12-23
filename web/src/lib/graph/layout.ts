/*
 * LIF-363: layered DAG layout for the dependency graph view.
 *
 * Small hand-rolled Sugiyama layout: longest-path layering, ordering sweeps,
 * then coordinates. Deliberately not a library: dagre and elk are each an
 * order of magnitude more code than this view needs, and the graphs here are
 * small (a project's open blocking structure, tens of nodes, not thousands).
 *
 * Direction convention: a blocking link source→target means "source blocks
 * target", and layers flow left-to-right, so blockers sit left of the work
 * they hold up. Cycles are technically creatable via link_issues; layering
 * ignores the links that close one, and they are drawn looping back.
 *
 * Lines never pass behind a card they don't connect:
 *   - A link that skips layers gets a lane, a slim item of its own, in each
 *     layer it crosses. Lanes are ordered and spaced along with the cards.
 *   - A link that closes a cycle leaves right, turns back along lanes in every
 *     layer from its source to its target, and arrives left like any other.
 *   - A link between two cards of one layer is a bracket beside the column.
 * Everything else happens in the gaps between layers, where no card stands.
 */

import { portPoint, boundsOf, type Leg, type PlannedLink, type Port, type Rect, type Side } from "./route";

export interface LayoutLink {
  id: string;
  source: number;
  target: number;
  /** Blocking links drive the layering. The others (relates to, duplicate)
   *  only keep their two issues near each other. */
  blocks: boolean;
  /** Whether the line ends in an arrowhead. */
  arrow: boolean;
}

interface LayoutEdge {
  source: number;
  target: number;
}

export interface PlacedNode {
  id: number;
  x: number;
  y: number;
}

export interface GraphLayout {
  /** Node id → top-left coordinates. */
  positions: Map<number, PlacedNode>;
  width: number;
  height: number;
}

export interface LinkedLayout extends GraphLayout {
  /** Link id → its line and where it meets the cards. */
  links: Map<string, PlannedLink>;
}

export interface LayoutOptions {
  nodeWidth: number;
  nodeHeight: number;
  /** Smallest horizontal gap between layers; busy gaps grow. */
  gapX: number;
  /** Vertical gap between nodes in a layer. */
  gapY: number;
  /** Vertical gap between disconnected components. */
  componentGap: number;
}

interface Component {
  nodes: number[];
  links: LayoutLink[];
}

/** Split the graph into connected components (undirected reachability). */
function components(nodeIds: number[], links: LayoutLink[]): Component[] {
  const neighbors = new Map<number, number[]>();
  for (const id of nodeIds) neighbors.set(id, []);
  for (const l of links) {
    neighbors.get(l.source)?.push(l.target);
    neighbors.get(l.target)?.push(l.source);
  }
  const seen = new Set<number>();
  const out: Component[] = [];
  for (const start of nodeIds) {
    if (seen.has(start)) continue;
    const members = new Set<number>();
    const stack = [start];
    seen.add(start);
    while (stack.length) {
      const n = stack.pop()!;
      members.add(n);
      for (const next of neighbors.get(n) ?? []) {
        if (!seen.has(next)) {
          seen.add(next);
          stack.push(next);
        }
      }
    }
    out.push({
      nodes: [...members],
      links: links.filter((l) => members.has(l.source)),
    });
  }
  // Biggest chains first — the interesting structure lands at the top.
  out.sort((a, b) => b.nodes.length - a.nodes.length);
  return out;
}

/** Iterative DFS marking edges that close a cycle (back edges). */
function findBackEdges<E extends LayoutEdge>(nodes: number[], edges: E[]): Set<E> {
  const out = new Map<number, E[]>();
  for (const n of nodes) out.set(n, []);
  for (const e of edges) out.get(e.source)?.push(e);

  const WHITE = 0, GRAY = 1, BLACK = 2;
  const color = new Map<number, number>(nodes.map((n) => [n, WHITE]));
  const back = new Set<E>();

  for (const root of nodes) {
    if (color.get(root) !== WHITE) continue;
    // Stack frames: [node, next edge index to visit].
    const stack: [number, number][] = [[root, 0]];
    color.set(root, GRAY);
    while (stack.length) {
      const frame = stack[stack.length - 1];
      const [n, i] = frame;
      const outEdges = out.get(n) ?? [];
      if (i >= outEdges.length) {
        color.set(n, BLACK);
        stack.pop();
        continue;
      }
      frame[1] = i + 1;
      const edge = outEdges[i];
      const c = color.get(edge.target);
      if (c === GRAY) {
        back.add(edge);
      } else if (c === WHITE) {
        color.set(edge.target, GRAY);
        stack.push([edge.target, 0]);
      }
    }
  }
  return back;
}

/** Longest-path layering over the acyclic edge subset. */
function assignLayers(nodes: number[], edges: LayoutEdge[]): Map<number, number> {
  const preds = new Map<number, number[]>();
  const succs = new Map<number, number[]>();
  const indegree = new Map<number, number>();
  for (const n of nodes) {
    preds.set(n, []);
    succs.set(n, []);
    indegree.set(n, 0);
  }
  for (const e of edges) {
    succs.get(e.source)!.push(e.target);
    preds.get(e.target)!.push(e.source);
    indegree.set(e.target, (indegree.get(e.target) ?? 0) + 1);
  }

  const layer = new Map<number, number>(nodes.map((n) => [n, 0]));
  const queue = nodes.filter((n) => indegree.get(n) === 0);
  while (queue.length) {
    const n = queue.shift()!;
    for (const next of succs.get(n)!) {
      layer.set(next, Math.max(layer.get(next)!, layer.get(n)! + 1));
      const d = indegree.get(next)! - 1;
      indegree.set(next, d);
      if (d === 0) queue.push(next);
    }
  }
  return layer;
}

/**
 * Cards without a blocking link have no place in the flow, so they join the
 * layer of the card they relate to. Returns each follower's leader.
 */
function followRelated(comp: Component, layerOf: Map<number, number>): Map<number, number> {
  const inFlow = new Set<number>();
  for (const l of comp.links) if (l.blocks) inFlow.add(l.source).add(l.target);
  const related = new Map<number, number[]>(comp.nodes.map((n) => [n, []]));
  for (const l of comp.links) {
    if (l.blocks) continue;
    related.get(l.source)!.push(l.target);
    related.get(l.target)!.push(l.source);
  }
  // Without any flow at all, gather around the best connected card.
  const queue = inFlow.size
    ? comp.nodes.filter((n) => inFlow.has(n))
    : [comp.nodes.reduce((a, b) => (related.get(b)!.length > related.get(a)!.length ? b : a))];
  const placed = new Set(queue);
  const leaderOf = new Map<number, number>();
  for (let i = 0; i < queue.length; i++) {
    for (const n of related.get(queue[i])!) {
      if (placed.has(n)) continue;
      placed.add(n);
      leaderOf.set(n, queue[i]);
      layerOf.set(n, layerOf.get(queue[i])!);
      queue.push(n);
    }
  }
  return leaderOf;
}

/** A card, or a lane reserved for a link that crosses the layer. */
interface Item {
  card?: number;
  layer: number;
  order: number;
  /** Vertical middle. */
  y: number;
  height: number;
  left: Segment[];
  right: Segment[];
  /** For a lane where a cycle turns: the card it turns to, in this layer. */
  turnsTo?: Item;
}

/** One link's stretch between neighbouring layers. */
interface Segment {
  a: Item;
  b: Item;
  /** Where it meets each item, from the middle. */
  aAt: number;
  bAt: number;
  weight: number;
}

/** A vertical run beside a column, between two items of one layer. */
interface Bracket {
  from: Item;
  to: Item;
  fromAt: number;
  toAt: number;
  side: Side;
  track: number;
}

interface Track {
  link: LayoutLink;
  kind: "forward" | "cycle" | "peer";
  /** Left to right: the link's cards and the lanes between them. */
  chain: Item[];
  segments: Segment[];
  brackets: Bracket[];
}

const LANE = 2;
const LANE_GAP = 13;
const PORT_GAP = 11;
/** Furthest port from a card's middle that is still on its straight edge. */
const PORT_REACH = 21;
const BRACKET_OUT = 20;
const BRACKET_GAP = 9;

/** Pairs of segments that cross between two neighbouring layers. */
function crossings(layer: Item[]): number {
  const ends: number[] = [];
  for (const item of layer) ends.push(...item.right.map((s) => s.b.order).sort((p, q) => p - q));
  let count = 0;
  for (let i = 1; i < ends.length; i++) for (let j = 0; j < i; j++) if (ends[j] > ends[i]) count++;
  return count;
}

/** Order every layer to keep crossings low: barycenter sweeps, then swaps of
 *  neighbours, keeping the best order seen. */
function orderLayers(layers: Item[][], leaderOf: Map<Item, Item>): Item[][] {
  const reindex = (layer: Item[]) => layer.forEach((item, i) => (item.order = i));
  const total = () => layers.reduce((sum, layer) => sum + crossings(layer), 0);

  /** Followers sit around their leader, alternating below and above. */
  const gather = (layer: Item[]) => {
    const followers = new Map<Item, Item[]>();
    for (const item of layer) {
      const leader = leaderOf.get(item);
      if (leader) followers.set(leader, [...(followers.get(leader) ?? []), item]);
    }
    if (!followers.size) return;
    const out: Item[] = [];
    const visit = (item: Item) => {
      const mine = followers.get(item) ?? [];
      const above = mine.filter((_, i) => i % 2 === 1);
      above.reverse().forEach(visit);
      out.push(item);
      mine.filter((_, i) => i % 2 === 0).forEach(visit);
    };
    for (const item of layer) if (!leaderOf.has(item)) visit(item);
    layer.splice(0, layer.length, ...out);
  };

  const sweep = (rightward: boolean) => {
    for (const layer of rightward ? layers : [...layers].reverse()) {
      const at = new Map<Item, number>();
      for (const item of layer) {
        const near = (rightward ? item.left : item.right).map((s) => (rightward ? s.a : s.b).order);
        if (item.turnsTo) near.push(item.turnsTo.order + 0.5);
        at.set(item, near.length ? near.reduce((p, q) => p + q, 0) / near.length : item.order);
      }
      layer.sort((p, q) => at.get(p)! - at.get(q)!);
      gather(layer);
      reindex(layer);
    }
  };

  /** Crossings between two neighbours' segments, as ordered now. */
  const between = (p: Item, q: Item) => {
    let count = 0;
    for (const s of p.right) for (const t of q.right) if (s.b.order > t.b.order) count++;
    for (const s of p.left) for (const t of q.left) if (s.a.order > t.a.order) count++;
    return count;
  };
  const swap = () => {
    for (let improved = true, round = 0; improved && round < 8; round++) {
      improved = false;
      for (const layer of layers) {
        for (let i = 0; i + 1 < layer.length; i++) {
          const p = layer[i], q = layer[i + 1];
          if (between(p, q) <= between(q, p)) continue;
          layer[i] = q;
          layer[i + 1] = p;
          reindex(layer);
          improved = true;
        }
      }
    }
  };

  layers.forEach((layer) => {
    gather(layer);
    reindex(layer);
  });
  let best = layers.map((l) => [...l]);
  let fewest = Infinity;
  for (let i = 0; i < 8 && fewest > 0; i++) {
    sweep(true);
    sweep(false);
    swap();
    const now = total();
    if (now < fewest) {
      fewest = now;
      best = layers.map((l) => [...l]);
    }
  }
  best.forEach(reindex);
  return best;
}

/**
 * Give every line its own spot on the cards it meets, in the order the lines
 * come in, so arrowheads don't pile up. One of them keeps the dot. Lines
 * leaving to the right share the dot: they belong to one blocker.
 */
function assignPorts(tracks: Track[], cards: Iterable<Item>) {
  interface Spot {
    key: number;
    /** A line running straight on to a card has first claim on the dot. */
    claim: number;
    place: (offset: number) => void;
  }
  const spots = new Map<Item, Record<Side, Spot[]>>();
  const shared = new Map<Item, { keys: number[]; places: ((offset: number) => void)[] }>();
  for (const card of cards) {
    spots.set(card, { left: [], right: [] });
    shared.set(card, { keys: [], places: [] });
  }
  for (const { kind, chain, segments, brackets, link } of tracks) {
    if (kind === "forward") {
      const first = segments[0], last = segments[segments.length - 1];
      const leave = (at: number) => (first.aAt = at);
      // An arrow pointing back at the left card needs a spot of its own.
      const arrives = link.arrow && link.source !== chain[0].card;
      if (arrives) spots.get(first.a)!.right.push({ key: first.b.order, claim: 1, place: leave });
      else {
        shared.get(first.a)!.keys.push(first.b.order);
        shared.get(first.a)!.places.push(leave);
      }
      spots.get(last.b)!.left.push({
        key: last.a.order,
        claim: last.a.card === undefined ? 1 : 0,
        place: (at) => (last.bAt = at),
      });
      continue;
    }
    for (const b of brackets) {
      const ends: [Item, Item, (at: number) => void][] = [
        [b.from, b.to, (at) => (b.fromAt = at)],
        [b.to, b.from, (at) => (b.toAt = at)],
      ];
      for (const [item, other, place] of ends) {
        if (item.card === undefined) continue;
        const span = other.order - item.order;
        if (kind === "cycle" && b.side === "right") {
          shared.get(item)!.keys.push(0);
          shared.get(item)!.places.push(place);
        } else {
          // Below everything else when it turns down, above when up; longer
          // brackets run further out, so they stay clear of shorter ones.
          spots.get(item)![b.side].push({ key: span > 0 ? 1e6 - span : -1e6 - span, claim: 2, place });
        }
      }
    }
  }
  for (const [card, sides] of spots) {
    const { keys, places } = shared.get(card)!;
    if (places.length) {
      keys.sort((p, q) => p - q);
      sides.right.push({
        key: keys[keys.length >> 1],
        claim: -Infinity,
        place: (at) => places.forEach((place) => place(at)),
      });
    }
    for (const list of [sides.left, sides.right]) {
      if (!list.length) continue;
      list.sort((p, q) => p.key - q.key);
      const middle = (list.length - 1) / 2;
      let dot = 0;
      list.forEach((spot, i) => {
        const score = (s: Spot, at: number) => Math.abs(at - middle) + s.claim * 0.6;
        if (score(spot, i) < score(list[dot], dot)) dot = i;
      });
      const above = Math.min(PORT_GAP, PORT_REACH / dot);
      const below = Math.min(PORT_GAP, PORT_REACH / (list.length - 1 - dot));
      list.forEach((spot, i) => spot.place(i === dot ? 0 : (i - dot) * (i < dot ? above : below)));
    }
  }
}

/** Vertical positions: each item is drawn towards the ends of its lines, as
 *  far as the order and spacing of its layer allow. */
function assignRows(layers: Item[][], gapY: number) {
  const spacing = (p: Item, q: Item) =>
    (p.height + q.height) / 2 + (p.card === undefined && q.card === undefined ? LANE_GAP : gapY);

  /** The closest positions to `wanted` that keep the spacing (least squares,
   *  by pooling neighbours that would overlap). */
  const settle = (layer: Item[], wanted: number[], weights: number[]) => {
    const blocks: { at: number; weight: number; count: number }[] = [];
    let offset = 0;
    const offsets = layer.map((item, i) => (i ? (offset += spacing(layer[i - 1], item)) : 0));
    layer.forEach((_, i) => {
      let block = { at: wanted[i] - offsets[i], weight: weights[i], count: 1 };
      while (blocks.length && blocks[blocks.length - 1].at > block.at) {
        const last = blocks.pop()!;
        const weight = last.weight + block.weight;
        block = {
          at: (last.at * last.weight + block.at * block.weight) / weight,
          weight,
          count: last.count + block.count,
        };
      }
      blocks.push(block);
    });
    let i = 0;
    for (const block of blocks) for (let k = 0; k < block.count; k++, i++) layer[i].y = block.at + offsets[i];
  };

  for (const layer of layers) settle(layer, layer.map(() => 0), layer.map(() => 1));
  const pass = (list: Item[][], left: boolean, right: boolean) => {
    for (const layer of list) {
      const wanted: number[] = [], weights: number[] = [];
      for (const item of layer) {
        // A light pull to where it is now settles items without lines here.
        let sum = item.y * 0.05, weight = 0.05;
        if (left) for (const s of item.left) {
          sum += (s.a.y + s.aAt - s.bAt) * s.weight;
          weight += s.weight;
        }
        if (right) for (const s of item.right) {
          sum += (s.b.y + s.bAt - s.aAt) * s.weight;
          weight += s.weight;
        }
        wanted.push(sum / weight);
        weights.push(weight);
      }
      settle(layer, wanted, weights);
    }
  };
  const backwards = [...layers].reverse();
  for (let i = 0; i < 6; i++) {
    pass(layers, true, false);
    pass(backwards, false, true);
  }
  for (let i = 0; i < 12; i++) pass(i % 2 ? backwards : layers, true, true);
}

/** Lay out one component; coordinates are component-local from (0,0). */
function layoutComponent(comp: Component, opts: LayoutOptions): LinkedLayout {
  const blocking = comp.links.filter((l) => l.blocks);
  const back = findBackEdges(comp.nodes, blocking);
  const layerOf = assignLayers(comp.nodes, blocking.filter((l) => !back.has(l)));
  const leaders = followRelated(comp, layerOf);

  let layers: Item[][] = [];
  const add = (layer: number, card?: number): Item => {
    const item: Item = {
      card, layer, order: 0, y: 0, height: card === undefined ? LANE : opts.nodeHeight, left: [], right: [],
    };
    (layers[layer] ??= []).push(item);
    return item;
  };
  const cards = new Map(comp.nodes.map((n) => [n, add(layerOf.get(n)!, n)]));

  const tracks: Track[] = [];
  for (const link of comp.links) {
    const source = cards.get(link.source)!, target = cards.get(link.target)!;
    if (source === target) continue;
    const track: Track = { link, kind: "forward", chain: [], segments: [], brackets: [] };
    tracks.push(track);
    const bracket = (from: Item, to: Item, side: Side) =>
      track.brackets.push({ from, to, fromAt: 0, toAt: 0, side, track: 0 });
    if (source.layer === target.layer) {
      track.kind = "peer";
      // The first column's left side is free; elsewhere the last column's
      // right side is. In between, lines arrive left and leave right.
      const flowsOn = blocking.some((l) => cards.get(l.source)!.layer === source.layer);
      bracket(source, target, source.layer === 0 && flowsOn ? "left" : "right");
      continue;
    }
    const [left, right] = source.layer < target.layer ? [source, target] : [target, source];
    if (back.has(link)) {
      track.kind = "cycle";
      for (let l = left.layer; l <= right.layer; l++) track.chain.push(add(l));
      track.chain[0].turnsTo = target;
      track.chain[track.chain.length - 1].turnsTo = source;
      bracket(source, track.chain[track.chain.length - 1], "right");
      bracket(track.chain[0], target, "left");
    } else {
      track.chain.push(left);
      for (let l = left.layer + 1; l < right.layer; l++) track.chain.push(add(l));
      track.chain.push(right);
    }
    for (let i = 0; i + 1 < track.chain.length; i++) {
      const a = track.chain[i], b = track.chain[i + 1];
      const lanes = (a.card === undefined ? 1 : 0) + (b.card === undefined ? 1 : 0);
      const segment = { a, b, aAt: 0, bAt: 0, weight: [1, 2, 30][lanes] * (link.blocks ? 1 : 0.5) };
      a.right.push(segment);
      b.left.push(segment);
      track.segments.push(segment);
    }
  }

  layers = orderLayers(layers, new Map([...leaders].map(([n, l]) => [cards.get(n)!, cards.get(l)!])));
  assignPorts(tracks, cards.values());
  assignRows(layers, opts.gapY);

  // Brackets beside one column nest: a longer one runs further out.
  const beside = layers.map(() => ({ left: [] as Bracket[], right: [] as Bracket[] }));
  for (const t of tracks) for (const b of t.brackets) beside[b.from.layer][b.side].push(b);
  const span = (b: Bracket): [number, number] => {
    const p = b.from.y + b.fromAt, q = b.to.y + b.toAt;
    return p < q ? [p, q] : [q, p];
  };
  const used = (list: Bracket[]) => list.reduce((most, b) => Math.max(most, b.track + 1), 0);
  for (const sides of beside) {
    for (const list of [sides.left, sides.right]) {
      const size = (b: Bracket) => span(b)[1] - span(b)[0];
      list.sort((p, q) => size(p) - size(q));
      list.forEach((b, i) => {
        const [top, bottom] = span(b);
        const inner = list.slice(0, i).filter((o) => span(o)[0] < bottom + 6 && span(o)[1] > top - 6);
        b.track = used(inner);
      });
    }
  }

  // Gaps grow to hold their brackets, and to keep long climbs from bunching.
  const columnX: number[] = [];
  let x = 0;
  layers.forEach((layer, l) => {
    columnX.push(x);
    const right = used(beside[l].right), left = used(beside[l + 1]?.left ?? []);
    const climb = Math.max(0, ...layer.flatMap((i) => i.right.map((s) => Math.abs(s.a.y + s.aAt - s.b.y - s.bAt))));
    x += opts.nodeWidth + Math.max(
      opts.gapX,
      Math.min(opts.gapX * 2, opts.gapX * 0.6 + climb * 0.25),
      (right ? BRACKET_OUT + right * BRACKET_GAP : 0) + (left ? BRACKET_OUT + left * BRACKET_GAP : 0) + 40,
    );
  });

  const rect = (item: Item): Rect => ({
    x: columnX[item.layer], y: item.y - item.height / 2, width: opts.nodeWidth, height: item.height,
  });
  const links = new Map<string, PlannedLink>();
  for (const { link, kind, chain, segments, brackets } of tracks) {
    let from: Port, to: Port;
    const legs: Leg[] = [];
    const turn = (b: Bracket, end: { x: number; y: number }) => {
      const out = BRACKET_OUT + b.track * BRACKET_GAP;
      const edge = columnX[b.from.layer];
      legs.push({ kind: "turn", at: b.side === "right" ? edge + opts.nodeWidth + out : edge - out, ...end });
    };
    if (kind === "forward") {
      const first = segments[0], last = segments[segments.length - 1];
      from = { side: "right", offset: first.aAt };
      to = { side: "left", offset: last.bAt };
      const stops = chain.slice(1, -1).map(rect);
      const forward = link.source === chain[0].card;
      if (!forward) {
        [from, to] = [to, from];
        stops.reverse();
      }
      for (const lane of stops) {
        const y = lane.y + lane.height / 2;
        const [enter, leave] = forward ? [lane.x, lane.x + lane.width] : [lane.x + lane.width, lane.x];
        legs.push({ kind: "curve", x: enter, y }, { kind: "line", x: leave, y });
      }
      legs.push({ kind: "curve", ...portPoint(rect(cards.get(link.target)!), to) });
    } else if (kind === "peer") {
      const [b] = brackets;
      from = { side: b.side, offset: b.fromAt };
      to = { side: b.side, offset: b.toAt };
      turn(b, portPoint(rect(b.to), to));
    } else {
      const [away, home] = brackets;
      from = { side: "right", offset: away.fromAt };
      to = { side: "left", offset: home.toAt };
      const lanes = [...chain].reverse().map(rect);
      lanes.forEach((lane, i) => {
        const y = lane.y + lane.height / 2;
        const enter = { x: lane.x + lane.width, y };
        if (i === 0) turn(away, enter);
        else legs.push({ kind: "curve", ...enter });
        legs.push({ kind: "line", x: lane.x, y });
      });
      turn(home, portPoint(rect(home.to), to));
    }
    links.set(link.id, {
      from, to, directed: link.blocks,
      route: { start: portPoint(rect(cards.get(link.source)!), from), legs },
    });
  }

  const positions = new Map<number, PlacedNode>();
  for (const [id, item] of cards) positions.set(id, { id, x: rect(item).x, y: rect(item).y });
  const bounds = boundsOf([...cards.values()].map(rect), [...links.values()].map((l) => l.route));
  shift(positions, links, -bounds.x, -bounds.y);
  return { positions, links, width: bounds.width, height: bounds.height };
}

function shift(positions: Map<number, PlacedNode>, links: Map<string, PlannedLink>, dx: number, dy: number) {
  for (const p of positions.values()) {
    p.x += dx;
    p.y += dy;
  }
  for (const { route } of links.values()) {
    route.start = { x: route.start.x + dx, y: route.start.y + dy };
    for (const leg of route.legs) {
      leg.x += dx;
      leg.y += dy;
      if (leg.kind === "turn") leg.at += dx;
    }
  }
}

/**
 * Lay out the full graph: components stacked vertically, largest first.
 * `nodeIds` should already be filtered to the nodes the caller wants drawn.
 */
export function layoutGraph(nodeIds: number[], links: LayoutLink[], opts: LayoutOptions): LinkedLayout {
  const all: LinkedLayout = { positions: new Map(), links: new Map(), width: 0, height: 0 };
  const parts = components(nodeIds, links).map((comp) => layoutComponent(comp, opts));
  // Line up the first columns, past whatever loops around any of them.
  const firstColumn = (part: LinkedLayout) => Math.min(...[...part.positions.values()].map((p) => p.x));
  const indent = Math.max(0, ...parts.map(firstColumn));
  let y = 0;
  for (const laid of parts) {
    const dx = indent - firstColumn(laid);
    shift(laid.positions, laid.links, dx, y);
    for (const [id, p] of laid.positions) all.positions.set(id, p);
    for (const [id, l] of laid.links) all.links.set(id, l);
    all.width = Math.max(all.width, laid.width + dx);
    all.height = y + laid.height;
    y = all.height + opts.componentGap;
  }
  return all;
}

/**
 * Simple grid for the Unlinked canvas: no edges to respect, so pack the
 * nodes into rows roughly square-ish (slightly wide, matching landscape
 * viewports). Order is the caller's (issue list order).
 */
export function layoutGrid(
  nodeIds: number[],
  opts: Pick<LayoutOptions, "nodeWidth" | "nodeHeight" | "gapX" | "gapY">,
): GraphLayout {
  if (nodeIds.length === 0) {
    return { positions: new Map(), width: 0, height: 0 };
  }
  const cols = Math.max(1, Math.ceil(Math.sqrt(nodeIds.length * 1.6)));
  const positions = new Map<number, PlacedNode>();
  nodeIds.forEach((id, i) => {
    const col = i % cols;
    const row = Math.floor(i / cols);
    positions.set(id, {
      id,
      x: col * (opts.nodeWidth + opts.gapX),
      y: row * (opts.nodeHeight + opts.gapY),
    });
  });
  const rows = Math.ceil(nodeIds.length / cols);
  return {
    positions,
    width: Math.min(nodeIds.length, cols) * (opts.nodeWidth + opts.gapX) - opts.gapX,
    height: rows * (opts.nodeHeight + opts.gapY) - opts.gapY,
  };
}
