"use client";

import { useEffect, useRef } from "react";
import { lizzy, path, type Point } from "@/lib/lizzy";
import { COPIED } from "./Install";
import { blink, ease, useFrames } from "./motion";

const WATCHER = { width: 520, height: 704 };

const SIZE = 42;
/** Degrees above the horizon, counted from the right: 180 looks left, at the headline. */
const REST = 192;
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
  const tip: Point = [neck[0] + side * 196, neck[1] - Math.sin(angle) * 196 + dip];
  const track = path(
    [
      [64, 904],
      [222, 700],
      [302 - side * 55 + sway * 4, 482],
      neck,
      tip,
    ],
    138,
    54,
    4,
  );
  // path() extends the last straight segment to a whole step. Let her nose
  // stop at the actual tip, or a tiny sway can move her a whole step at once.
  const end = track.x.length - 1;
  const at = track.length - Math.hypot(track.x[end] - tip[0], track.y[end] - tip[1]);
  return lizzy(track, { size: SIZE, length: at, at, poise: 0.55, eye, uniform: true });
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
    <div className="meadow" aria-hidden="true">
      <svg className="hills" viewBox="0 0 520 640">
        <defs>
          <linearGradient id="far-hill" x2="0" y2="1">
            <stop stopColor="#d7eed1" />
            <stop offset="1" stopColor="#d7eed1" stopOpacity="0" />
          </linearGradient>
          <linearGradient id="near-hill" x2="0" y2="1">
            <stop stopColor="#bde3b9" />
            <stop offset="1" stopColor="#bde3b9" stopOpacity="0" />
          </linearGradient>
        </defs>
        <path fill="url(#far-hill)" d="M-420 696Q-82 607 86 528C286 434 383 505 589 420S1200 364 2100 810V1060H-420Z" />
        <path fill="url(#near-hill)" d="M-280 673C-57 600 92 649 302 553S689 487 2100 850V990H-280Z" />
      </svg>
      <svg ref={svg} className="watcher" viewBox={`0 0 ${WATCHER.width} ${WATCHER.height}`}>
        <g className="rising">
          <path ref={body} d={pose(REST, 0)} fill="var(--lizzy)" suppressHydrationWarning />
        </g>
        <path fill="none" stroke="#879686" strokeLinecap="round" strokeWidth="2.2" strokeDasharray="4 9" d="M106 468C-35 446 102 330 96 405C92 454 -36 419 4 328" />
        <g transform="translate(6 305) rotate(-23)">
          <g className="butterfly">
            <path fill="#9483d8" d="M-1 1C-54 -45 -51 26 -22 13C-47 47 2 38 -1 1Z" />
            <path fill="#b1a3ed" d="M1 3C55 -54 52 24 20 14C46 45 2 42 1 3Z" />
            <path d="M0 19Q-3 -9 11 -12M0 3Q0 -9 -9 -12" fill="none" stroke="#293b31" strokeWidth="3" strokeLinecap="round" />
          </g>
        </g>
      </svg>
      <svg className="sprigs" viewBox="0 0 520 640">
        <linearGradient id="grass" x2="0" y2="1">
          <stop stopColor="#a0d4a8" />
          <stop offset="1" stopColor="#a0d4a8" stopOpacity="0" />
        </linearGradient>
        <path fill="url(#grass)" d="M-72 674C144 603 327 706 563 567S1140 554 2100 830V980H-72Z" />
        <path fill="#52996a" d="M431 657Q352 615 364 561Q412 573 431 657M440 654Q441 576 504 557Q501 607 440 654M498 652Q529 597 570 604Q548 642 498 652" />
        <path fill="#78b881" d="M402 652Q340 653 316 612Q363 599 402 652M462 649Q495 570 547 567Q532 622 462 649M110 650Q54 651 37 612Q88 613 110 650M111 654Q97 608 86 578Q133 598 111 654" />
        <path fill="none" stroke="#44875b" strokeWidth="4" d="M432 667Q432 572 435 516M112 664Q107 608 137 573" />
        <g id="daisy" transform="translate(435 511) rotate(-16)">
          <path fill="#fffef4" d="M0 -8C-26 -53 24 -46 9 -10C52 -39 47 10 13 3C51 32 4 41 4 12C-7 53 -41 24 -10 7C-57 15 -34 -28 0 -8Z" />
          <circle r="10" fill="#f6bb46" />
        </g>
        <use href="#daisy" transform="translate(-138 253) scale(.63)" />
      </svg>
    </div>
  );
}
