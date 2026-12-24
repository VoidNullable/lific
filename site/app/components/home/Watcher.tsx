"use client";

import { useEffect, useRef } from "react";
import { lizzy, path, type Point } from "@/lib/lizzy";
import { COPIED } from "./Install";
import { blink, ease, useFrames } from "./motion";

export const WATCHER = { width: 520, height: 640 };

const SIZE = 42;
/** Degrees above the horizon, counted from the right: 180 looks left, at the headline. */
const REST = 184;
const NECK: Point = [300, 236];

// Below her neck, the two downward limits used to meet at a single pixel.
// Hold the last direction until the pointer has moved past her neck.
function aim(x: number, y: number, previous: number) {
  if (Math.abs(x) < SIZE * 1.5 && y < SIZE) return previous;
  const tilt = (Math.atan2(y, Math.abs(x)) * 180) / Math.PI;
  const angle = Math.max(-18, tilt);
  return x < 0 ? 180 - angle : angle;
}

/** Lizzy rising from behind the window below her, looking towards `turn`. */
function pose(turn: number, seconds: number, dip = 0, eye = 1) {
  const angle = (turn * Math.PI) / 180;
  const side = Math.cos(angle);
  const sway = Math.sin(seconds * 0.9);
  const neck: Point = [NECK[0] - side * 18 + sway * 6, NECK[1] + dip * 0.5];
  const track = path(
    [
      [300, 960],
      [300 - side * 74 + sway * 4, 590],
      neck,
      [neck[0] + Math.cos(angle) * 196, neck[1] - Math.sin(angle) * 196 + dip],
    ],
    138,
    54,
    4,
  );
  return lizzy(track, { size: SIZE, length: track.length, at: track.length, poise: 0.55, eye });
}

/** She follows the pointer, and nods when someone copies the install command. */
export function Watcher() {
  const svg = useRef<SVGSVGElement>(null);
  const body = useRef<SVGPathElement>(null);
  const state = useRef({ turn: REST, aim: REST, nod: 9 });

  useEffect(() => {
    const look = ({ clientX, clientY, pointerType }: PointerEvent) => {
      const box = svg.current?.getBoundingClientRect();
      if (!box || pointerType === "touch") return;
      const scale = box.width / WATCHER.width;
      if (!scale) return;
      const x = (clientX - box.left) / scale - NECK[0];
      const y = NECK[1] - (clientY - box.top) / scale;
      state.current.aim = aim(x, y, state.current.aim);
    };
    const away = () => (state.current.aim = REST);
    const nod = () => (state.current.nod = 0);
    addEventListener("pointermove", look, { passive: true });
    document.documentElement.addEventListener("pointerleave", away);
    addEventListener(COPIED, nod);
    return () => {
      removeEventListener("pointermove", look);
      document.documentElement.removeEventListener("pointerleave", away);
      removeEventListener(COPIED, nod);
    };
  }, []);

  useFrames(svg, (seconds, step) => {
    const s = state.current;
    s.turn = ease(s.turn, s.aim, 5, step);
    s.nod += step;
    const dip = s.nod < 0.9 ? Math.sin((s.nod / 0.9) * Math.PI * 4) * 22 * (1 - s.nod / 0.9) : 0;
    body.current?.setAttribute("d", pose(s.turn, seconds, dip, blink(seconds, 5.3)));
  });

  return (
    <svg ref={svg} className="watcher" viewBox={`0 0 ${WATCHER.width} ${WATCHER.height}`} aria-hidden="true">
      <path ref={body} d={pose(REST, 0)} fill="var(--lizzy)" suppressHydrationWarning />
    </svg>
  );
}
