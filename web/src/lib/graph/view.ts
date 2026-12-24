/* Where the graph canvas looks: a viewport maps graph point p to p * zoom + (x, y). */
import type { Rect } from "./route";

export interface Pane {
  width: number;
  height: number;
  /** Covered by floating controls from the top. */
  top: number;
}

export interface View {
  x: number;
  y: number;
  zoom: number;
}

const EDGE = 16;

/** Everything, centered. */
export function fitted(bounds: Rect, pane: Pane, minZoom: number, maxZoom: number): View {
  const side = Math.max(EDGE, pane.width * 0.065);
  const end = Math.max(EDGE, pane.height * 0.065);
  const top = Math.max(end, pane.top + EDGE);
  const zoom = Math.max(
    minZoom,
    Math.min(maxZoom, (pane.width - 2 * side) / (bounds.width || 1), (pane.height - top - end) / (bounds.height || 1)),
  );
  // The middle of the pane, unless that puts the top under the controls.
  const y = Math.max((pane.height - bounds.height * zoom) / 2, top);
  return {
    x: (pane.width - bounds.width * zoom) / 2 - bounds.x * zoom,
    y: y - bounds.y * zoom,
    zoom,
  };
}

/** Like `fitted`, but never below a readable zoom: a graph too large for that
 *  starts at its left edge, and at its top. */
export function opened(bounds: Rect, pane: Pane, readable: number, maxZoom: number): View {
  const all = fitted(bounds, pane, readable, maxZoom);
  const x = Math.max((pane.width - bounds.width * all.zoom) / 2, EDGE);
  return { ...all, x: x - bounds.x * all.zoom };
}

export function overlaps(a: Rect, b: Rect): boolean {
  return a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y;
}

const AHEAD = 0.3;

/** The part of a large graph worth drawing: what the pane shows and a margin
 *  ahead of it. Keeps `before` while that still does, so small moves draw
 *  nothing new. */
export function windowOver(at: View, pane: Pane, before?: Rect): Rect {
  const width = pane.width / at.zoom, height = pane.height / at.zoom;
  const x = -at.x / at.zoom, y = -at.y / at.zoom;
  if (
    before &&
    before.x <= x && before.y <= y &&
    before.x + before.width >= x + width && before.y + before.height >= y + height &&
    before.width <= width * 3
  ) return before;
  return {
    x: x - width * AHEAD,
    y: y - height * AHEAD,
    width: width * (1 + 2 * AHEAD),
    height: height * (1 + 2 * AHEAD),
  };
}
