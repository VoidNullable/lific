import React from "react";
import { Easing, interpolate, useCurrentFrame } from "remotion";
import { Field, INK, Outline } from "./parts";
import { LIZZY_GREEN, Meadow, MOONLIGHT } from "./Meadow";
import { FOUR_CROSSING, FOUR_LINE, WORDMARK, LIZZY_FOUR } from "./shapes";

/*
 * The release loop: Lizzy leaves the 4, comes back in from below and ties
 * herself into it again. Her body is the logo's: a round tube whose width
 * depends only on the distance from the snout and from the tail, laid along
 * a line. It starts and ends on the finished lockup, so the first frame is
 * the poster and the loop has no seam.
 */

export const SLITHER_FPS = 60;
export const SLITHER_FRAMES = 6 * SLITHER_FPS;

type P = [number, number];

const BODY = 62.6;
const GAP = 12;
// Half her width by distance from the snout.
const HEAD: P[] = [
  [0, 35], [16, 40], [34, 46.5], [54, 54.5], [76, 63], [100, 68.6],
  [128, 70.4], [165, 69], [210, 65.6], [260, 63.2], [320, BODY],
];
const TAIL = 48;
const TAPER = 430;
/** How far back from the snout her head stays straight. */
const SKULL = 130;

const lerp = (table: P[], x: number) => {
  for (let i = 1; i < table.length; i++) {
    const [x0, y0] = table[i - 1];
    const [x1, y1] = table[i];
    if (x <= x1) return y0 + ((y1 - y0) * (x - x0)) / (x1 - x0);
  }
  return table[table.length - 1][1];
};

// The whole track: up from below, through the 4, and off to the right.
const four: P[] = [];
for (let i = 0; i < FOUR_LINE.length; i += 2) four.push([FOUR_LINE[i], FOUR_LINE[i + 1]]);

const STEP = 9;
const LEAD = 2700;
const track: P[] = [];
for (let y = LEAD; y >= STEP; y -= STEP) {
  // A gentle S that straightens out before the stem.
  const sway = Math.sin(y / 230) * 34 * Math.min(1, y / 500);
  track.push([four[0][0] + sway, four[0][1] + y]);
}
const start = track.length * STEP;
track.push(...four);
{
  const [x, y] = four[four.length - 1];
  for (let d = STEP; d <= 3400; d += STEP) {
    track.push([x + d, y + Math.sin(d / 230) * 30 * Math.min(1, d / 300) - 0.02 * d]);
  }
}
const lengths: number[] = [0];
for (let i = 1; i < track.length; i++) {
  lengths.push(lengths[i - 1] + Math.hypot(track[i][0] - track[i - 1][0], track[i][1] - track[i - 1][1]));
}
const fourStart = lengths[track.length - four.length - Math.floor(3400 / STEP)] ?? start;
const bodyLength = lengths[track.length - 1 - Math.floor(3400 / STEP)] - fourStart;
const crossing = fourStart + FOUR_CROSSING;

const at = (s: number): { p: P; t: P } => {
  let lo = 0;
  let hi = track.length - 1;
  const v = Math.max(0, Math.min(lengths[hi] - 0.01, s));
  while (hi - lo > 1) {
    const m = (lo + hi) >> 1;
    if (lengths[m] <= v) lo = m;
    else hi = m;
  }
  const k = (v - lengths[lo]) / (lengths[hi] - lengths[lo]);
  const [x0, y0] = track[lo];
  const [x1, y1] = track[hi];
  const a = track[Math.max(0, lo - 2)];
  const b = track[Math.min(track.length - 1, hi + 2)];
  const n = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
  return { p: [x0 + (x1 - x0) * k, y0 + (y1 - y0) * k], t: [(b[0] - a[0]) / n, (b[1] - a[1]) / n] };
};

type Dot = { s: number; x: number; y: number; r: number };

/** Her body with the snout `shift` past its place in the finished 4. */
const pose = (shift: number, sway: number, phase: number) => {
  const snout = fourStart + bodyLength + shift;
  const dots: Dot[] = [];
  let eye: P = [0, 0];
  // A skull doesn't bend: through a turn, the front of her head points along
  // the turn's chord instead of following it.
  const nape = at(snout - SKULL).p;
  const nose = at(snout).p;
  const reach = Math.hypot(nose[0] - nape[0], nose[1] - nape[1]) || 1;
  const aim: P = [(nose[0] - nape[0]) / reach, (nose[1] - nape[1]) / reach];
  for (let d = bodyLength; d >= 0; d -= 4) {
    const s = snout - d;
    const { p, t } = at(s);
    if (d < SKULL + 60) {
      const w = Math.min(1, (SKULL + 60 - d) / 90);
      // At rest she lies on the line, exactly as drawn.
      const k = w * w * (3 - 2 * w) * Math.min(1, Math.abs(shift) / 260);
      const along = SKULL - d;
      p[0] += (nape[0] + aim[0] * along - p[0]) * k;
      p[1] += (nape[1] + aim[1] * along - p[1]) * k;
      const tx = t[0] + (aim[0] - t[0]) * k;
      const ty = t[1] + (aim[1] - t[1]) * k;
      const n = Math.hypot(tx, ty) || 1;
      t[0] = tx / n;
      t[1] = ty / n;
    }
    const fromTail = Math.min(1, (bodyLength - d) / TAPER);
    const r = Math.min(lerp(HEAD, d), TAIL + (BODY - TAIL) * fromTail * fromTail * (3 - 2 * fromTail));
    // The head grows on its upper side only, so the chin stays level.
    const up = d < 380 ? (r - BODY) * Math.min(1, (380 - d) / 60) : 0;
    const wave = sway * Math.sin(s / 130 - phase) * Math.min(1, d / 240);
    const side = up + wave;
    dots.push({ s, x: p[0] + t[1] * side, y: p[1] - t[0] * side, r });
    if (Math.abs(d - 70) <= 2) {
      const e = side + 11;
      eye = [p[0] + t[1] * e, p[1] - t[0] * e];
    }
  }
  return { dots, eye };
};

const tube = (dots: Dot[], grow = 0) =>
  dots
    .map(({ x, y, r }) => {
      const q = (r + grow).toFixed(2);
      return `M${(x - r - grow).toFixed(2)} ${y.toFixed(2)}a${q} ${q} 0 1 0 ${((r + grow) * 2).toFixed(2)} 0a${q} ${q} 0 1 0 ${(-(r + grow) * 2).toFixed(2)} 0Z`;
    })
    .join("");

const f = SLITHER_FPS;
const LEAVE = [1.15 * f, 2.35 * f];
const ENTER = [2.45 * f, 4.35 * f];

const blink = (frame: number) => {
  let open = 1;
  for (const at of [0.62 * f, 4.72 * f]) {
    open = Math.min(open, interpolate(frame, [at, at + 4, at + 7, at + 13], [1, 0.08, 0.08, 1], { extrapolateLeft: "clamp", extrapolateRight: "clamp" }));
  }
  return open;
};

export const Slither: React.FC<{ width: number; height: number; span: number; night?: boolean }> = ({ width, height, span, night }) => {
  const frame = useCurrentFrame();
  const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

  let shift = 0;
  let sway = 0;
  if (frame >= LEAVE[0] && frame < LEAVE[1]) {
    shift = interpolate(frame, LEAVE, [0, 3300], { ...clamp, easing: Easing.in(Easing.poly(2.6)) });
    sway = interpolate(frame, [LEAVE[0], LEAVE[0] + 24], [0, 9], clamp);
  } else if (frame >= LEAVE[1] && frame < ENTER[0]) {
    shift = 3300;
  } else if (frame >= ENTER[0]) {
    const from = -(bodyLength + 560);
    shift = interpolate(frame, ENTER, [from, 0], { ...clamp, easing: Easing.bezier(0.3, 0.05, 0.18, 1) });
    // A nudge past the mark, then back.
    const after = frame - ENTER[1] + 16;
    if (after > 0) shift += Math.sin((after / 34) * Math.PI) * 15 * Math.max(0, 1 - after / 34);
    sway = interpolate(frame, [ENTER[0], ENTER[1] - 30, ENTER[1]], [11, 6, 0], clamp);
  }

  // Same placement as Lific4 in parts.tsx.
  const SIZE = 460;
  const FOUR = 0.8;
  const word = (WORDMARK.box[2] * SIZE) / 1000;
  const [l, t, r, b] = LIZZY_FOUR.box;
  const k = span / (word + 46 + (r - l) * FOUR);
  const top = (-52 + t * FOUR) * k;
  const bottom = (-52 + b * FOUR) * k;
  const x = (width - span) / 2;
  const base = (height - (bottom - top)) / 2 - top;
  const ox = x + (word + 46 - l * FOUR) * k;
  const oy = base - 52 * k;
  const scale = FOUR * k;

  const { dots, eye } = pose(shift, sway, frame / 5);
  const split = crossing - 700;
  const under = dots.filter((q) => q.s <= split + 6);
  const over = dots.filter((q) => q.s >= split);
  // What passes over the stem leaves the logo's gap on both sides of itself.
  const clear = dots.filter((q) => q.s > crossing - 175 && q.s < crossing + 460);
  const open = blink(frame);
  const color = night ? LIZZY_GREEN : "#fff";

  return (
    <Field tone="green">
      {night && <Meadow />}
      <Outline shape={WORDMARK} x={x} y={base} scale={(SIZE / 1000) * k} color={night ? MOONLIGHT : INK} />
      <svg width={width} height={height} style={{ position: "absolute", inset: 0 }}>
        <defs>
          {/* Rounds the brow the way the drawn logo does. */}
          <filter id="soft" filterUnits="userSpaceOnUse" x={-4000} y={-4000} width={9000} height={9000} colorInterpolationFilters="sRGB">
            <feGaussianBlur stdDeviation={7} />
            <feComponentTransfer>
              <feFuncA type="linear" slope={26} intercept={-12.5} />
            </feComponentTransfer>
          </filter>
          <mask id="gap" maskUnits="userSpaceOnUse" x={-4000} y={-4000} width={9000} height={9000}>
            <rect x={-4000} y={-4000} width={9000} height={9000} fill="#fff" />
            {clear.length > 0 ? <path d={tube(clear, GAP)} fill="#000" /> : null}
          </mask>
          <mask id="eye" maskUnits="userSpaceOnUse" x={-4000} y={-4000} width={9000} height={9000}>
            <rect x={-4000} y={-4000} width={9000} height={9000} fill="#fff" />
            <ellipse cx={eye[0]} cy={eye[1]} rx={26.2} ry={26.2 * open} fill="#000" />
          </mask>
        </defs>
        <g transform={`translate(${ox} ${oy}) scale(${scale})`}>
          <g mask="url(#eye)">
            {under.length > 0 ? (
              <g mask="url(#gap)">
                <path d={tube(under, 0.6)} fill={color} filter="url(#soft)" />
              </g>
            ) : null}
            {over.length > 0 ? <path d={tube(over, 0.6)} fill={color} filter="url(#soft)" /> : null}
          </g>
        </g>
      </svg>
    </Field>
  );
};
