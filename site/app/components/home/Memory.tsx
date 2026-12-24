"use client";

import { useEffect, useMemo, useRef } from "react";
import { lizzy, path, type Point, type Track } from "@/lib/lizzy";
import { blink, still, useFrames, useOnce } from "./motion";

export interface Server {
  name: string;
  /** Memory at rest. */
  mebibytes: number;
}

/** One scale for every snake, on every screen: only the rows get shorter. */
const PX_PER_MEBIBYTE = 2.5;
const SIZE = 8.5;
const PITCH = 29;
const EDGE = 13;
const SPEED = 900;
/** The row widths drawn at build time. The stylesheet shows the one that fits. */
const WIDTHS = [320, 640, 1056];

/** Down the page in rows, from the left edge. */
function rows(length: number, width: number): Track {
  const top = EDGE + SIZE * 0.8;
  const turn = PITCH / 2;
  // Where the middle of her body is when she turns.
  const [near, far] = [SIZE + 1, width - SIZE - 1];
  const points: Point[] = [[0, top]];
  let left = length;
  for (let row = 0; left > 0; row++) {
    const y = top + row * PITCH;
    const right = row % 2 === 0;
    if (row > 0) points.push([right ? near : far, y]);
    // The last row runs on past the point where she stops.
    points.push([right ? far : near, y]);
    left -= far - (row === 0 ? turn : near + 2 * turn) + Math.PI * turn * (row === 0 ? 0.5 : 1);
  }
  return path(points, turn, 5);
}

function Snake({ mebibytes, width }: { mebibytes: number; width: number }) {
  const svg = useRef<SVGSVGElement>(null);
  const length = mebibytes * PX_PER_MEBIBYTE;
  const track = useMemo(() => rows(length, width), [length, width]);
  const lines = Math.round((Math.max(...track.y) - Math.min(...track.y)) / PITCH) + 1;
  const pose = (at: number, eye = 1) => lizzy(track, { size: SIZE, length, at, eye });
  // Where her snout is. Everything is in place until she comes into view.
  const at = useRef(length);
  const go = useRef(false);

  useEffect(() => {
    if (still()) return;
    at.current = 0;
    svg.current?.firstElementChild?.setAttribute("d", "");
  }, []);
  useOnce(svg, 0.2, () => (go.current = true));
  useFrames(svg, (seconds, step) => {
    if (go.current) at.current = Math.min(length, at.current + SPEED * step);
    svg.current?.firstElementChild?.setAttribute("d", pose(at.current, blink(seconds + mebibytes, 4.3)));
  });

  const height = lines * PITCH + EDGE;
  return (
    <svg ref={svg} viewBox={`0 0 ${width} ${height}`} data-width={width} aria-hidden="true">
      <path d={pose(length)} suppressHydrationWarning />
    </svg>
  );
}

export function Memory({ servers }: { servers: Server[] }) {
  return (
    <ul className="memory">
      {servers.map(({ name, mebibytes }) => (
        <li key={name} data-name={name.toLowerCase()}>
          <p>
            <strong>{name}</strong> <span>{mebibytes.toLocaleString("en-US")} MiB</span>
          </p>
          <div>
            {WIDTHS.map((width) => (
              <Snake key={width} mebibytes={mebibytes} width={width} />
            ))}
          </div>
        </li>
      ))}
    </ul>
  );
}
