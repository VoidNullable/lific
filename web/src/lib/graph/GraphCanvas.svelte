<script lang="ts">
  /*
   * LIF-363 — one Svelte Flow canvas instance. Exists as its own component
   * so the route can remount it via {#key} with the node/edge arrays ready
   * SYNCHRONOUSLY at init: SvelteFlow's nodes/edges are $bindable state it
   * measures and fits during initialization, and populating them after
   * mount (route-level $effect) left every node stuck in the pre-measure
   * `visibility: hidden` state. Fresh mount, fresh arrays, fresh auto-fit —
   * which is also exactly the "positions are never persisted" behavior the
   * view wants.
   */
  import { onDestroy, onMount, setContext, tick, untrack } from "svelte";
  import { SvelteFlow, Background, type Node, type Edge, type Connection, type Viewport } from "@xyflow/svelte";
  import IssueNode from "./IssueNode.svelte";
  import RoutedEdge, { ROUTES } from "./RoutedEdge.svelte";
  import GraphControls from "./GraphControls.svelte";
  import type { LinkedLayout } from "./layout";
  import { boundsOf, isClear, routeAfterMove, type Rect, type Route } from "./route";
  import { fitted, opened, overlaps, windowOver } from "./view";
  import { motionReduced } from "../theme";

  const nodeTypes = { issue: IssueNode };
  const edgeTypes = { routed: RoutedEdge };
  const MIN_ZOOM = 0.1, MAX_ZOOM = 2;
  /** Up to this many linked cards, drawing them all pans more smoothly than
   *  adding and removing them along the way. */
  const DRAW_ALL = 100;

  let {
    initialNodes,
    initialEdges,
    links,
    topInset,
    editable,
    onconnect,
    onconnectend,
    onedgeclick,
    onnodeopen,
    onpaneclick,
    onnodepointerenter,
    onnodepointerleave,
  }: {
    initialNodes: Node[];
    initialEdges: Edge[];
    /** The planned line of each edge, by edge id. */
    links: LinkedLayout["links"];
    /** Height of the controls floating over the top of the canvas. */
    topInset: () => number;
    editable: boolean;
    onconnect: (conn: Connection) => void;
    onconnectend: (event: MouseEvent | TouchEvent, state?: { fromNode?: { id: string } | null }) => void;
    onedgeclick: (args: { edge: Edge; event: MouseEvent | TouchEvent }) => void;
    onnodeopen: (node: Node) => void;
    onpaneclick: () => void;
    onnodepointerenter: (args: { node: Node; event: PointerEvent }) => void;
    onnodepointerleave: (args: { node: Node; event: PointerEvent }) => void;
  } = $props();

  // Capturing only the initial prop value is the point (see doc comment):
  // data changes arrive as a fresh mount via the route's {#key}, never as a
  // prop update to a live canvas.
  // svelte-ignore state_referenced_locally
  let nodes = $state.raw<Node[]>(initialNodes);
  // svelte-ignore state_referenced_locally
  let edges = $state.raw<Edge[]>(initialEdges);

  // ── Lines ───────────────────────────────────────────────
  // Edges ask for their line by id. The plan holds until a card moves; then
  // only the lines that touch a moved card, or that one now covers, reroute.
  const rectOf = (n: Node): Rect => ({ ...n.position, width: n.width ?? 0, height: n.height ?? 0 });
  // svelte-ignore state_referenced_locally
  const planned = new Map(initialNodes.map((n) => [n.id, n.position]));
  const routes = $derived.by(() => {
    const out = new Map<string, Route>();
    const moved = nodes.filter((n) => n.position.x !== planned.get(n.id)?.x || n.position.y !== planned.get(n.id)?.y);
    if (moved.length === 0) {
      for (const [id, link] of links) out.set(id, link.route);
      return out;
    }
    const rects = new Map(nodes.map((n) => [n.id, rectOf(n)]));
    const movedIds = new Set(moved.map((n) => n.id));
    const movedRects = moved.map(rectOf);
    const loose: Edge[] = [];
    for (const edge of edges) {
      const link = links.get(edge.id);
      if (!link) continue;
      if (movedIds.has(edge.source) || movedIds.has(edge.target) || !isClear(link.route, movedRects, 2)) loose.push(edge);
      else out.set(edge.id, link.route);
    }
    const cards = [...rects.values()];
    for (const edge of loose) {
      const source = rects.get(edge.source)!, target = rects.get(edge.target)!;
      out.set(edge.id, routeAfterMove(links.get(edge.id)!, source, target, cards, [...out.values()]));
    }
    return out;
  });
  setContext(ROUTES, (id: string) => routes.get(id));

  // ── View ────────────────────────────────────────────────
  let el = $state<HTMLDivElement>();
  let viewport = $state.raw<Viewport>();
  const bounds = () => boundsOf(nodes.map(rectOf), routes.values());
  const pane = () => ({ width: el!.clientWidth, height: el!.clientHeight, top: topInset() });

  // On a phone, fitting a wide graph shrinks cards to unreadable specks with
  // dots too small to drag from. Open no smaller than a readable zoom there,
  // from the first blockers on; the Fit button still shows it all.
  onMount(async () => {
    await tick(); // the route's controls exist from here on
    if (!el) return;
    const phone = window.matchMedia("(max-width: 639px), (pointer: coarse)").matches;
    const opening = phone ? opened(bounds(), pane(), 0.6, MAX_ZOOM) : fitted(bounds(), pane(), MIN_ZOOM, MAX_ZOOM);
    size = pane();
    draw(opening);
    viewport = opening;
    const observer = new ResizeObserver(() => (size = pane()));
    observer.observe(el);
    stop = () => observer.disconnect();
  });
  let stop: (() => void) | undefined;
  onDestroy(() => stop?.());

  // ── A large graph draws only what is near the view ──────
  // The canvas can do this itself, but it judges a line by its two cards and
  // drops one that passes through the view while both are outside it. Here a
  // line counts by where it runs, and its cards don't have to be drawn.
  // svelte-ignore state_referenced_locally
  const windowed = initialEdges.length > 0 && initialNodes.length > DRAW_ALL;
  let size = $state.raw({ width: 0, height: 0, top: 0 });
  let near: Rect | undefined;
  const reach = new WeakMap<Route, Rect>();
  function reachOf(route: Route): Rect {
    let rect = reach.get(route);
    if (!rect) reach.set(route, (rect = boundsOf([], [route])));
    return rect;
  }
  let drawn: typeof routes | undefined;

  function draw(at: Viewport) {
    if (!windowed) return;
    const next = windowOver(at, size, near);
    if (next === near && drawn === routes) return;
    near = next;
    drawn = routes;
    // Whatever is unchanged keeps its identity, so the canvas skips it.
    const only = <T extends Node | Edge>(items: T[], shown: (item: T) => boolean): T[] => {
      let changed = false;
      const out = items.map((item) => {
        const hidden = !shown(item);
        if (hidden === !!item.hidden) return item;
        changed = true;
        return { ...item, hidden };
      });
      return changed ? out : items;
    };
    nodes = only(nodes, (n) => !!n.selected || !!n.dragging || overlaps(rectOf(n), next));
    edges = only(edges, (e) => {
      const route = routes.get(e.id);
      return !!e.selected || (!!route && overlaps(reachOf(route), next));
    });
  }
  $effect(() => {
    void size;
    void routes;
    const at = viewport;
    if (at) untrack(() => draw(at));
  });

  // ── Motion ──────────────────────────────────────────────
  // The canvas animates its double-click zoom and offers no way to turn that
  // off, so with reduced motion the same zoom happens here, at once.
  let still = $state(motionReduced());
  function zoomAt(event: MouseEvent) {
    if (!still || !viewport || !(event.target as Element).closest(".svelte-flow__pane")) return;
    const box = el!.getBoundingClientRect();
    const x = event.clientX - box.left, y = event.clientY - box.top;
    const zoom = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, viewport.zoom * (event.shiftKey ? 0.5 : 2)));
    const by = zoom / viewport.zoom;
    viewport = { x: x - (x - viewport.x) * by, y: y - (y - viewport.y) * by, zoom };
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  bind:this={el}
  class="size-full"
  onpointerdowncapture={() => (still = motionReduced())}
  ondblclick={zoomAt}
>
  {#if viewport}
    <SvelteFlow
      bind:nodes
      bind:edges
      {nodeTypes}
      {edgeTypes}
      bind:viewport
      zoomOnDoubleClick={!still}
      onlyRenderVisibleElements={initialEdges.length === 0}
      minZoom={MIN_ZOOM}
      maxZoom={MAX_ZOOM}
      deleteKey={null}
      nodesConnectable={editable}
      connectionRadius={36}
      connectionLineStyle="stroke: var(--accent); stroke-width: 2;"
      onnodeclick={({ node }) => onnodeopen(node)}
      onbeforeconnect={(conn) => {
        // The relation menu decides what the link is, and the canvas remounts
        // once the server has it. Returning false stops xyflow drawing an edge
        // of its own, which stayed on screen after Cancel or Escape.
        onconnect(conn);
        return false;
      }}
      {onconnectend}
      {onedgeclick}
      {onnodepointerenter}
      {onnodepointerleave}
      onpaneclick={() => onpaneclick()}
    >
      <Background gap={24} patternColor="var(--border)" bgColor="var(--bg)" />
      <GraphControls view={() => fitted(bounds(), pane(), MIN_ZOOM, MAX_ZOOM)} />
    </SvelteFlow>
  {/if}
</div>
