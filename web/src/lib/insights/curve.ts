// LIF-240 — smooth SVG path helpers for the Insights trend chart. No chart
// library: a monotone cubic Bezier is enough to turn a handful
// of weekly data points into a pleasant curve without external deps.

export interface Point {
  x: number;
  y: number;
}

/** Smooth "M ... C ..." path through every point as a monotone cubic
 *  (Fritsch-Carlson tangents, the same rule as d3's curveMonotoneX). Unlike
 *  a Catmull-Rom spline it never overshoots between points, so a run of
 *  zero weeks stays on the baseline instead of dipping below 0 next to a
 *  spike. Points must be sorted by x. Degrades to "M" for one point. */
export function smoothPath(points: Point[]): string {
  const n = points.length;
  if (n === 0) return "";
  const p = points;
  if (n === 1) return `M ${p[0].x} ${p[0].y}`;
  if (n === 2) return `M ${p[0].x} ${p[0].y} L ${p[1].x} ${p[1].y}`;

  const h: number[] = [];
  const s: number[] = [];
  for (let i = 0; i < n - 1; i++) {
    h.push(p[i + 1].x - p[i].x);
    s.push(h[i] ? (p[i + 1].y - p[i].y) / h[i] : 0);
  }
  const t: number[] = new Array(n).fill(0);
  for (let i = 1; i < n - 1; i++) {
    const a = s[i - 1];
    const b = s[i];
    const blend = (a * h[i] + b * h[i - 1]) / (h[i - 1] + h[i]);
    t[i] = (Math.sign(a) + Math.sign(b)) * Math.min(Math.abs(a), Math.abs(b), 0.5 * Math.abs(blend)) || 0;
  }
  t[0] = (3 * s[0] - t[1]) / 2;
  t[n - 1] = (3 * s[n - 2] - t[n - 2]) / 2;

  let d = `M ${p[0].x} ${p[0].y}`;
  for (let i = 0; i < n - 1; i++) {
    const third = h[i] / 3;
    d += ` C ${p[i].x + third} ${p[i].y + third * t[i]}, ${p[i + 1].x - third} ${p[i + 1].y - third * t[i + 1]}, ${p[i + 1].x} ${p[i + 1].y}`;
  }
  return d;
}

/** Same smooth line, closed down to `baselineY` to form a fillable area. */
export function smoothAreaPath(points: Point[], baselineY: number): string {
  if (points.length === 0) return "";
  if (points.length === 1) {
    const p = points[0];
    return `M ${p.x} ${baselineY} L ${p.x} ${p.y} L ${p.x} ${baselineY} Z`;
  }
  const line = smoothPath(points);
  const first = points[0];
  const last = points[points.length - 1];
  return `${line} L ${last.x} ${baselineY} L ${first.x} ${baselineY} Z`;
}

/** Round `v` up to a "nice" axis maximum (1/2/5/10 × 10^n), so gridlines
 *  land on friendly numbers instead of the raw data max. */
export function niceMax(v: number): number {
  if (v <= 0) return 4;
  const exp = Math.floor(Math.log10(v));
  const base = 10 ** exp;
  const norm = v / base;
  const niceNorm = norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 5 ? 5 : 10;
  return niceNorm * base;
}

/** Evenly spaced integer gridline values from 0 to a nice-rounded max. */
export function niceTicks(max: number): number[] {
  const m = niceMax(max);
  if (m <= 5) return Array.from({ length: m + 1 }, (_, i) => i);
  const step = m / 4;
  return [0, 1, 2, 3, 4].map((i) => Math.round(step * i));
}
