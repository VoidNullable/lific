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
const PX_PER_MEBIBYTE = 1.25;
const SIZE = 5.5;
const PITCH = 18;
const EDGE = 9;
const SPEED = 900;
/** The row widths drawn at build time. The stylesheet shows the one that fits. */
const WIDTHS = [320, 640, 1008];

/** Down the page in rows, from the left edge. */
function rows(length: number, width: number): Track {
  const top = EDGE + SIZE * 0.8;
  const turn = PITCH / 2;
  const bend = Math.PI * turn;
  // Where the middle of her body is at either end of a row.
  const near = SIZE + 1;
  let far = width - near;
  let more: number;
  for (; ; far--) {
    const beyond = length - (far - turn);
    const row = bend + far - near - 2 * turn;
    more = Math.max(0, Math.ceil(beyond / row));
    // Her head has to end up on a straight stretch. If that takes narrower rows, so be it.
    if (more === 0 || beyond - (more - 1) * row >= bend + 6 * SIZE) break;
  }
  const points: Point[] = [[0, top]];
  for (let i = 0; i < more; i++) {
    const x = i % 2 ? near : far;
    points.push([x, top + i * PITCH], [x, top + (i + 1) * PITCH]);
  }
  points.push([more % 2 ? near : far, top + more * PITCH]);
  return path(points, turn);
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
  const drawn = useRef("");

  useEffect(() => {
    if (still()) return;
    at.current = 0;
    svg.current?.firstElementChild?.setAttribute("d", "");
  }, []);
  useOnce(svg, 0.2, () => (go.current = true));
  useFrames(svg, (seconds, step) => {
    if (go.current) at.current = Math.min(length, at.current + SPEED * step);
    const eye = blink(seconds + mebibytes, 4.3);
    // Lying there, she only has to be drawn again to blink.
    const now = `${at.current} ${eye}`;
    if (now === drawn.current) return;
    drawn.current = now;
    svg.current?.firstElementChild?.setAttribute("d", pose(at.current, eye));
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
          <strong>{name}</strong>
          <span>{mebibytes.toLocaleString("en-US")} MiB</span>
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
