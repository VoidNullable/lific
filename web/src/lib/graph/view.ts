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
