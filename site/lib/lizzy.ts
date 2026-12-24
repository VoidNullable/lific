/*
 * Lizzy along any line. Her proportions were measured on the logo (LIZZY_FOUR
 * in promo/src/brand/shapes.ts): a body of one width that narrows towards the
 * tail, a level chin, a brow that slopes to the snout, and a neck that lifts
 * and then levels out.
 *
 * Lengths below are in units of half her body's width, so a `size` of 20 draws
 * her 40 px thick. It runs at build time for the still page and in the browser
 * when she moves.
 */

export type Point = readonly [number, number];

/** A line cut into even steps. */
export interface Track {
  x: number[];
  y: number[];
  step: number;
  length: number;
}

/** `line` again, in steps of `step`. The last one ends at its end or just past it. */
function even(line: readonly Point[], step: number): Track {
  const x: number[] = [];
  const y: number[] = [];
  let next = 0;
  let walked = 0;
  for (let i = 1; i < line.length; i++) {
    const [a, b] = [line[i - 1], line[i]];
    const d = Math.hypot(b[0] - a[0], b[1] - a[1]);
    for (; d > 0 && next <= walked + d; next += step) {
      const k = (next - walked) / d;
      x.push(a[0] + (b[0] - a[0]) * k);
      y.push(a[1] + (b[1] - a[1]) * k);
    }
    walked += d;
  }
  const [end, before] = [line[line.length - 1], line[line.length - 2]];
  const d = Math.hypot(end[0] - before[0], end[1] - before[1]) || 1;
  const over = next - walked;
  x.push(end[0] + ((end[0] - before[0]) / d) * over);
  y.push(end[1] + ((end[1] - before[1]) / d) * over);
  return { x, y, step, length: (x.length - 1) * step };
}

/**
 * Straight runs between `points` with every corner rounded to `radius`. A
 * snake eases into a bend: `ease` px either side of a point are averaged, so
 * nothing starts turning at once.
 */
export function path(points: readonly Point[], radius: number, ease = 0, step = 2): Track {
  const line: Point[] = [points[0]];
  for (let i = 1; i < points.length - 1; i++) {
    const [a, b, c] = [points[i - 1], points[i], points[i + 1]];
    const into = Math.hypot(b[0] - a[0], b[1] - a[1]);
    const out = Math.hypot(c[0] - b[0], c[1] - b[1]);
    const u: Point = [(b[0] - a[0]) / into, (b[1] - a[1]) / into];
    const v: Point = [(c[0] - b[0]) / out, (c[1] - b[1]) / out];
    const turn = Math.atan2(u[0] * v[1] - u[1] * v[0], u[0] * v[0] + u[1] * v[1]);
    if (Math.abs(turn) < 1e-3) continue;
    const half = Math.tan(Math.abs(turn) / 2);
    const r = Math.min(radius, Math.min(into, out) / 2 / half);
    const from: Point = [b[0] - u[0] * r * half, b[1] - u[1] * r * half];
    // The centre of the bend lies to the side the line turns to.
    const side = Math.sign(turn);
    const centre: Point = [from[0] - u[1] * r * side, from[1] + u[0] * r * side];
    const start = Math.atan2(from[1] - centre[1], from[0] - centre[0]);
    const pieces = Math.max(2, Math.ceil((r * Math.abs(turn)) / step));
    for (let k = 0; k <= pieces; k++) {
      const angle = start + (turn * k) / pieces;
      line.push([centre[0] + r * Math.cos(angle), centre[1] + r * Math.sin(angle)]);
    }
  }
  line.push(points[points.length - 1]);

  let track = even(line, step);
  const reach = Math.round(ease / step);
  for (let pass = 0; pass < 2 && reach > 0; pass++) {
    const { x, y } = track;
    const n = x.length;
    const eased = x.map((_, i): Point => {
      // Both ends stay where they are.
      const r = Math.min(reach, i, n - 1 - i);
      let [sx, sy] = [0, 0];
      for (let k = i - r; k <= i + r; k++) {
        sx += x[k];
        sy += y[k];
      }
      return [sx / (2 * r + 1), sy / (2 * r + 1)];
    });
    track = even(eased, step);
  }
  return track;
}

// Her head is the logo's, measured along the line it lies on. The line ends
// where the snout begins, and she faces right.
/** The snout: how far past the end of the line, and how high above it, from the jaw up. */
const SNOUT: readonly Point[] = [
  [0.176, -0.96], [0.328, -0.874], [0.449, -0.738], [0.517, -0.586], [0.538, -0.428], [0.506, -0.247], [0.429, -0.103], [0.327, 0.005], [0.213, 0.093], [0.1, 0.176],
];
const NOSE = 0.538;
/** The top of her head, by distance from there. Her chin is level. */
const BROW: readonly Point[] = [
  [0, 0.259], [0.16, 0.401], [0.32, 0.548], [0.479, 0.687], [0.639, 0.808], [0.799, 0.901], [0.958, 0.958], [1.118, 0.992], [1.278, 1],
];
/** How far her neck lifts the head off the line. */
const NECK: readonly Point[] = [
  [0, 0.64], [0.8, 0.676], [1.6, 0.607], [2.4, 0.43], [3.2, 0.22], [4, 0.08], [4.8, 0.016], [5.6, 0],
];
const EYE = { back: 1.118, up: 0.153, r: 0.4185 };
const TAIL = 0.767;
const TAPER = 6.87;

const smooth = (t: number) => {
  const k = Math.max(0, Math.min(1, t));
  return k * k * (3 - 2 * k);
};
const read = (table: readonly Point[], at: number) => {
  for (let i = 1; i < table.length; i++) {
    const [x1, y1] = table[i];
    if (at <= x1) {
      const [x0, y0] = table[i - 1];
      return y0 + ((y1 - y0) * (at - x0)) / (x1 - x0);
    }
  }
  return table[table.length - 1][1];
};

export interface Pose {
  size: number;
  /** From the tip of her snout to the tip of her tail, in px. */
  length: number;
  /** How far along the track the tip of her snout is, in px. */
  at: number;
  /** How far her body swings from side to side, in px, and where in the swing it is. */
  wave?: number;
  phase?: number;
  /** 1 lifts her neck as the logo does, 0 keeps her head on the line. */
  poise?: number;
  /** 1 is open, 0 shut. */
  eye?: number;
  /** Keep the same spacing when a moving bend becomes a straight line. */
  uniform?: boolean;
}

/** The `d` of a path: her outline, with her eye cut out of it. */
export function lizzy(track: Track, { size, length, at, wave = 0, phase = 0, poise = 1, eye = 1, uniform = false }: Pose): string {
  const last = track.x.length - 1;
  // Past either end the line goes straight on.
  const point = (s: number): Point => {
    const i = Math.max(0, Math.min(last - 1, Math.floor(s / track.step)));
    const k = s / track.step - i;
    return [track.x[i] + (track.x[i + 1] - track.x[i]) * k, track.y[i] + (track.y[i + 1] - track.y[i]) * k];
  };
  const reach = Math.max(track.step, size * 0.3);
  const heading = (s: number): Point => {
    const [a, b] = [point(s - reach), point(s + reach)];
    const d = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
    return [(b[0] - a[0]) / d, (b[1] - a[1]) / d];
  };

  const snout = at - NOSE * size;
  const spine = Math.max(size, length - (NOSE + TAIL) * size);
  /** A cut across her, `d` px behind the snout: where it is and how far she reaches to either side. */
  const cut = (d: number) => {
    const s = snout - d;
    const [px, py] = point(s);
    const [tx, ty] = heading(s);
    const u = d / size;
    // Which side her brow is on. Going straight up or down she has none, and
    // both sides slope alike.
    const up = Math.max(-1, Math.min(1, tx * 2.2));
    const width = TAIL + (1 - TAIL) * smooth((spine - d) / size / TAPER);
    const brow = Math.min(width, read(BROW, u));
    const side = poise * read(NECK, u) * up * size + wave * Math.sin(s / (size * 2.1) - phase) * smooth((u - 1) / 6);
    const centre: Point = [px + ty * side, py - tx * side];
    const left = ((brow + width + (brow - width) * up) / 2) * size;
    const right = ((brow + width - (brow - width) * up) / 2) * size;
    return { centre, tx, ty, left, right, up };
  };
  const bends = (s: number) => {
    const [a, b] = [heading(s - size), heading(s + size)];
    return a[0] * b[0] + a[1] * b[1] < 0.9998;
  };

  const lefts: Point[] = [];
  const rights: Point[] = [];
  for (let d = 0; ; ) {
    const { centre: [x, y], tx, ty, left, right } = cut(d);
    lefts.push([x + ty * left, y - tx * left]);
    rights.push([x - ty * right, y + tx * right]);
    if (d >= spine) break;
    // Short steps where she bends or changes shape. Where she's straight they
    // add nothing, and a snake as long as the page stays a short path.
    let next = d < 1.4 * size ? 0.2 * size : 0.7 * size;
    if (!uniform && wave < 0.2 && d > 6 * size) {
      for (let more = size; more <= 40 * size && d + more < spine - TAPER * size && !bends(snout - d - more); more += size) next = more;
      if (bends(snout - d)) next = Math.min(next, 0.7 * size);
    }
    d = Math.min(spine, d + next);
  }

  // From her right side around the snout to her left. Looking the other way
  // she's a mirror image, and straight up or down she's halfway between them.
  const head = cut(0);
  const nose = SNOUT.map(([past, high], i): Point => {
    const [mirrored, low] = SNOUT[SNOUT.length - 1 - i];
    const along = ((past + mirrored + (past - mirrored) * head.up) / 2) * size;
    const across = ((high - low + (high + low) * head.up) / 2) * size;
    const [x, y] = head.centre;
    return [x + head.tx * along + head.ty * across, y + head.ty * along - head.tx * across];
  });
  const end = cut(spine);
  const tail = [67.5, 45, 22.5, 0, -22.5, -45, -67.5].map((degrees): Point => {
    const angle = (degrees * Math.PI) / 180;
    const [along, across] = [-Math.cos(angle) * end.left, Math.sin(angle) * end.left];
    const [x, y] = end.centre;
    return [x + end.tx * along + end.ty * across, y + end.ty * along - end.tx * across];
  });

  // A small snake shows a tenth of a pixel.
  const grain = size < 20 ? 100 : 10;
  const f = (v: number) => String(Math.round(v * grain) / grain);
  const outline = [...nose, ...lefts, ...tail, ...rights.reverse()];
  const n = outline.length;
  // Curves that meet between the points, with the points as their handles, cut
  // every bend a little short. Handles this much further out make up for it.
  const handles = outline.map((p, i): Point => {
    const [a, b] = [outline[(i + n - 1) % n], outline[(i + 1) % n]];
    const [before, after] = [Math.hypot(p[0] - a[0], p[1] - a[1]), Math.hypot(p[0] - b[0], p[1] - b[1])];
    if (before > 2 * after || after > 2 * before) return p;
    return [p[0] * 1.25 - (a[0] + b[0]) / 8, p[1] * 1.25 - (a[1] + b[1]) / 8];
  });
  const between = (i: number) => {
    const [a, b] = [handles[i % n], handles[(i + 1) % n]];
    return `${f((a[0] + b[0]) / 2)} ${f((a[1] + b[1]) / 2)}`;
  };
  // A T mirrors the handle before it, which is the next point. That's half the
  // text of a Q, but rounding adds up, so there's a Q every so often.
  let d = `M${between(n - 1)}`;
  handles.forEach(([x, y], i) => {
    d += i % 8 ? `T${between(i)}` : `Q${f(x)} ${f(y)} ${between(i)}`;
  });
  const { centre: [x, y], tx, ty, up } = cut(Math.min(EYE.back * size, spine / 2));
  const lift = EYE.up * size * up;
  const r = Math.round(EYE.r * size * grain) / grain;
  const lid = r * Math.max(0.1, eye);
  // Drawn the other way round, so it's a hole.
  return `${d}ZM${f(x + ty * lift - r)} ${f(y - tx * lift)}a${f(r)} ${f(lid)} 0 1 1 ${f(2 * r)} 0a${f(r)} ${f(lid)} 0 1 1 ${f(-2 * r)} 0Z`;
}
