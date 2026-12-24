"use client";

import { useEffect, useRef } from "react";
import { lizzy, path, type Point } from "@/lib/lizzy";
import { LETTERS, WORD } from "@/lib/logo";
import { blink, still, useFrames, useOnce } from "./motion";

const SIZE = 50;
// From the stem of the L, so it lines up with the text above.
const BOX = { left: 66, top: WORD.top - 6, width: 2264, height: 790 };

// Behind the L, over the i, behind the f, over the i, into the c and out over its open side.
const UNDER = [1, 3, 4];
const line: Point[] = [[-1500, -300], [-420, -300], [-40, -190], [330, -300], [660, -205], [980, -300], [1290, -210], [1560, -262], [1960, -256], [2330, -290]];
const track = path(line, 460, 120, 8);
const END = track.length - 60;
const LENGTH = 3300;

const pose = (at: number, seconds: number, eye = 1) =>
  lizzy(track, { size: SIZE, length: LENGTH, at, wave: 5, phase: seconds * 1.1, eye });
/** Her outline without the eye. */
const outline = (d: string) => d.slice(0, d.lastIndexOf("M"));

/** The name in full, with Lizzy making her way through it. */
export function Weave() {
  const svg = useRef<SVGSVGElement>(null);
  const gap = useRef<SVGPathElement>(null);
  const body = useRef<SVGPathElement>(null);
  const t = useRef(1);
  const go = useRef(false);

  function draw(d: string) {
    gap.current?.setAttribute("d", outline(d));
    body.current?.setAttribute("d", d);
  }
  useEffect(() => {
    if (still()) return;
    t.current = 0;
    draw("");
  }, []);
  useOnce(svg, 0.5, () => (go.current = true));
  useFrames(svg, (seconds, step) => {
    if (go.current) t.current = Math.min(1, t.current + step / 3.2);
    const k = 1 - (1 - t.current) ** 2.6;
    draw(pose(200 + (END - 200) * k, seconds, blink(seconds, 4.6)));
  });

  return (
    <svg ref={svg} className="weave" viewBox={`${BOX.left} ${BOX.top} ${BOX.width} ${BOX.height}`} role="img" aria-label="Lific">
      {/* The gap ends a little before the ink does, so there's no seam. */}
      <clipPath id="weave-gap">
        <rect x={1380} y={WORD.top} width={280} height={800} />
      </clipPath>
      <clipPath id="weave-ink">
        <rect x={1380} y={WORD.top} width={300} height={800} />
      </clipPath>
      <g fill="var(--ink)">
        {UNDER.map((i) => (
          <path key={i} d={LETTERS[i]} />
        ))}
      </g>
      <path ref={gap} d={outline(pose(END, 0))} fill="var(--field)" stroke="var(--field)" strokeWidth={22} suppressHydrationWarning />
      <path ref={body} d={pose(END, 0)} fill="var(--lizzy)" suppressHydrationWarning />
      <g fill="var(--ink)" stroke="var(--field)" strokeWidth={22} paintOrder="stroke">
        <path d={LETTERS[0]} />
        <path d={LETTERS[2]} />
        <path d={LETTERS[4]} fill="none" clipPath="url(#weave-gap)" />
        <path d={LETTERS[4]} stroke="none" clipPath="url(#weave-ink)" />
      </g>
    </svg>
  );
}
