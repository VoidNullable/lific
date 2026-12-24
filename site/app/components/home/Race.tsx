"use client";

import { useEffect, useRef, useState } from "react";
import { lizzy, path } from "@/lib/lizzy";
import { Icon } from "./icons";
import { blink, still, useFrames, useOnce } from "./motion";

// One snake, in the units of her own drawing. She's drawn in place and the
// drawing moves, so nothing has to be measured before the page's script runs.
const VIEW = { width: 250, height: 84 };
const SIZE = 14;
const LENGTH = 244;
/** How far from the issue the three that didn't get it stop. */
const GAP = 52;
const line = path([[0, 52], [VIEW.width, 52]], 1, 0, 4);
const shift = (x: number) => `translateX(${((x / VIEW.width) * 100).toFixed(2)}%)`;
/** The wave stays where it is on the ground while she moves through it. */
const snake = (x: number, wave: number, eye = 1) =>
  lizzy(line, { size: SIZE, length: LENGTH, at: VIEW.width - 1, wave, phase: -x / (SIZE * 2.1), eye });

const AGENTS = [1, 2, 3, 4];
/** The replay starts at round 7: agent 1 won the first six, which looks rigged. */
const FIRST = 6;
const REST = 3;
const BACK = 0.6;
const SET = 0.35;

/** How far along agent `i` is when `t` of its time has passed. They swap places on the way. */
const run = (t: number, i: number, round: number) => {
  const u = Math.min(1, t);
  const start = u < 0.2 ? (u * u) / 0.36 : (u - 0.1) / 0.9;
  return start + Math.sin(u * Math.PI * 2 + i * 1.7 + round) * 0.055 * Math.sin(u * Math.PI);
};

const ALL = [true, true, true, true];
const NONE = [false, false, false, false];

/** `winners` has who got the claim in each recorded round, from 1 to 4. */
export function Race({ winners }: { winners: number[] }) {
  const root = useRef<HTMLDivElement>(null);
  const lanes = useRef<(SVGSVGElement | null)[]>([]);
  const [round, setRound] = useState(FIRST);
  const [arrived, setArrived] = useState(ALL);
  const [running, setRunning] = useState(false);
  const winner = winners[round];
  const claimed = arrived[winner - 1];
  const race = useRef({
    // Waiting to be seen, at rest, going back, on the start line, or off.
    phase: "rest" as "wait" | "rest" | "back" | "set" | "run",
    since: 0,
    round: FIRST,
    arrived: ALL,
    x: AGENTS.map((agent) => (agent === winners[FIRST] ? 0 : -GAP)),
    from: [0, 0, 0, 0],
  });

  function put(i: number, x: number, wave: number, eye = 1) {
    const svg = lanes.current[i];
    if (!svg) return;
    race.current.x[i] = x;
    svg.style.transform = shift(x);
    svg.firstElementChild?.setAttribute("d", snake(x, wave, eye));
  }
  /** Where the start line is. */
  function home() {
    const first = lanes.current[0]!;
    const lane = (first.parentElement!.clientWidth / first.clientWidth) * VIEW.width;
    return -(lane - Math.min(LENGTH, lane * 0.45));
  }
  function clear() {
    race.current.arrived = NONE;
    setArrived(NONE);
  }

  // Off the screen, they line up for the first round.
  useEffect(() => {
    if (still()) return;
    const x = home();
    AGENTS.forEach((_, i) => put(i, x, REST));
    race.current.phase = "wait";
    clear();
  }, []);
  function begin() {
    if (race.current.phase !== "wait") return;
    Object.assign(race.current, { phase: "set", since: 0 });
    setRunning(true);
  }
  useOnce(root, 0.5, begin);

  function again() {
    const r = race.current;
    if (r.phase === "wait") return begin();
    if (r.phase !== "rest") return;
    r.round = (r.round + 1) % winners.length;
    setRound(r.round);
    if (still()) {
      AGENTS.forEach((agent, i) => put(i, agent === winners[r.round] ? 0 : -GAP, REST));
      return;
    }
    Object.assign(r, { phase: "back", since: 0, from: [...r.x] });
    clear();
    setRunning(true);
  }

  useFrames(root, (seconds, step) => {
    const r = race.current;
    const won = winners[r.round];
    if (r.phase === "wait") return;
    if (r.phase === "rest") {
      // Whoever has it looks pleased enough to blink.
      put(won - 1, r.x[won - 1], REST, blink(seconds, 3.7));
      return;
    }
    r.since += step;
    if (r.phase === "set") {
      if (r.since >= SET) Object.assign(r, { phase: "run", since: 0 });
      return;
    }
    const start = home();
    if (r.phase === "back") {
      const t = Math.min(1, r.since / BACK);
      const k = t * t * (3 - 2 * t);
      AGENTS.forEach((_, i) => put(i, r.from[i] + (start - r.from[i]) * k, REST + 4 * Math.sin(t * Math.PI)));
      if (t === 1) Object.assign(r, { phase: "set", since: 0 });
      return;
    }
    let resting = 0;
    AGENTS.forEach((agent, i) => {
      const time = agent === won ? 1.5 : 1.62 + ((i * 7 + r.round * 3) % 5) * 0.09;
      const over = r.since - time;
      if (over < 0) {
        const reach = agent === won ? 0 : -10;
        put(i, start + (reach - start) * run(r.since / time, i, r.round), REST + 5);
        return;
      }
      if (!r.arrived[i]) {
        r.arrived = r.arrived.map((there, k) => there || k === i);
        setArrived(r.arrived);
      }
      const calm = REST + 5 * Math.exp(-over * 5);
      // The others bounce off.
      put(i, agent === won ? 0 : -GAP + (GAP - 10) * Math.exp(-over * 6), calm);
      if (over > 0.8) resting++;
    });
    if (resting === AGENTS.length) {
      r.phase = "rest";
      setRunning(false);
    }
  });

  return (
    <div className="race" ref={root}>
      <div className="race-track" aria-hidden="true">
        <div className="race-lanes">
          {AGENTS.map((agent, i) => (
            <div key={agent} className="race-lane">
              <p>
                <strong>Agent {agent}</strong>
                <span data-shown={arrived[i] || undefined}>{agent === winner ? "got it" : "refused"}</span>
              </p>
              <div>
                <svg
                  ref={(svg) => {
                    lanes.current[i] = svg;
                  }}
                  viewBox={`0 0 ${VIEW.width} ${VIEW.height}`}
                  style={{ transform: shift(agent === winners[FIRST] ? 0 : -GAP) }}
                  suppressHydrationWarning
                >
                  <path d={snake(agent === winners[FIRST] ? 0 : -GAP, REST)} fill="var(--lizzy)" suppressHydrationWarning />
                </svg>
              </div>
            </div>
          ))}
        </div>
        <div className="race-issue app" data-claimed={claimed || undefined}>
          <p className="race-id">
            APP-49 <Icon name="high" size={16} className="text-[#fb923c]" />
          </p>
          <p className="race-title">Crash when the queue file is corrupt</p>
          <p className="race-labels">
            <span>bug</span> <span>sync</span>
          </p>
          <p className="race-status">
            <Icon name={claimed ? "active" : "todo"} size={15} /> {claimed ? "Active" : "Todo"}
          </p>
          <p className="race-claim">
            <Icon name="lock" size={13} /> Agent {winner} <span>15m left</span>
          </p>
        </div>
      </div>
      <div className="race-foot">
        <button type="button" className="button needs-script" onClick={again} aria-disabled={running}>
          Race them again
        </button>
        <p aria-live="polite">
          Round {round + 1} of {winners.length}.{" "}
          {claimed && (
            <>
              <strong>Agent {winner} got APP-49</strong>, the other three were refused.
            </>
          )}
        </p>
      </div>
    </div>
  );
}
