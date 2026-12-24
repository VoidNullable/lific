"use client";

import { useEffect, useRef, useState, type ReactNode } from "react";
import { lizzy, path } from "@/lib/lizzy";
import { Icon } from "./icons";
import { blink, still, useFrames } from "./motion";

type State = "failed" | "refused" | "replaying" | "passed" | "complete";

// C1 stays failed while an agent works on it: Lific only knows what gets recorded.
const NOT_READY = { title: "Not ready to complete", detail: "All 5 Issues are closed. Check C1 failed on Dec 23." };
const VERDICT: Record<State, { title: string; detail: string }> = {
  failed: NOT_READY,
  refused: NOT_READY,
  replaying: NOT_READY,
  passed: { title: "Ready to complete", detail: "All 5 Issues are closed. Every required check passed." },
  complete: { title: "Completed on Dec 24", detail: "5 of 5 delivered." },
};

const REPLAYS = 100;

const VIEW = { width: 440, height: 470 };

/** Lizzy looks over the edge of the panel, whose top is the bottom of this drawing. */
function look(seconds: number, shake: number, dip: number, eye = 1) {
  const sway = Math.sin(seconds * 0.85) * 4;
  const track = path(
    [
      [288, 700],
      [318 + sway * 0.6, 420],
      [256 + sway + shake, 176 + dip * 0.4],
      [74 + shake * 1.5, 206 + dip],
    ],
    124,
    50,
    4,
  );
  return lizzy(track, { size: 38, length: track.length, at: track.length, poise: 0.5, eye });
}

export function Milestone({ children }: { children: ReactNode }) {
  const svg = useRef<SVGSVGElement>(null);
  const [state, setState] = useState<State>("failed");
  const [replay, setReplay] = useState(0);
  const mood = useRef({ no: 9, yes: 9 });
  const timer = useRef<ReturnType<typeof setInterval>>(undefined);
  useEffect(() => () => clearInterval(timer.current), []);

  useFrames(svg, (seconds, step) => {
    const m = mood.current;
    m.no += step;
    m.yes += step;
    const no = m.no < 1 ? Math.sin(m.no * Math.PI * 6) * 26 * (1 - m.no) : 0;
    const yes = m.yes < 1 ? Math.sin(m.yes * Math.PI * 4) * 24 * (1 - m.yes) : 0;
    svg.current?.firstElementChild?.setAttribute("d", look(seconds, no, yes, blink(seconds + 1, 5.7)));
  });

  const passed = state === "passed" || state === "complete";
  const { title, detail } = VERDICT[state];

  function complete() {
    if (state === "complete") return;
    if (state === "passed") {
      mood.current.yes = 0;
      setState("complete");
      return;
    }
    mood.current.no = 0;
    if (state === "replaying") return;
    // Out and in again, so a second try is announced and shown like the first.
    setState("failed");
    requestAnimationFrame(() => requestAnimationFrame(() => setState("refused")));
  }

  function skip() {
    if (state === "replaying") return;
    if (passed) {
      setState("failed");
      return;
    }
    if (still()) {
      setState("passed");
      return;
    }
    let done = 0;
    setState("replaying");
    setReplay(done);
    timer.current = setInterval(() => {
      done += 2;
      setReplay(done);
      if (done < REPLAYS) return;
      clearInterval(timer.current);
      setState("passed");
    }, 28);
  }

  return (
    <>
      <div className="gate" data-state={state}>
        <svg ref={svg} className="gate-lizzy" viewBox={`0 0 ${VIEW.width} ${VIEW.height}`} aria-hidden="true">
          <path d={look(0, 0, 0)} fill="var(--lizzy)" suppressHydrationWarning />
        </svg>
        <div className="gate-panel app">
          <div className="gate-verdict">
            <Icon name={passed ? "circle-check" : "circle-cross"} size={30} />
            <div>
              <h3>{title}</h3>
              <p>{detail}</p>
            </div>
          </div>
          <div className="gate-work">
            <div>
              <h4>Work</h4>
              <div className="gate-bar" aria-hidden="true">
                <i /> <i /> <i /> <i /> <i />
              </div>
              <p>
                <strong>5 of 5</strong> delivered
              </p>
            </div>
            <div>
              <h4>Acceptance</h4>
              <ul className="gate-checks">
                {["C1", "C2", "C3"].map((name) => {
                  const result = name === "C1" && !passed ? "failed" : "passed";
                  return (
                    <li key={name} data-result={result}>
                      <span>
                        <Icon name={result === "passed" ? "check" : "cross"} size={20} />
                      </span>
                      {name}
                      <span className="sr-only"> {result}</span>
                    </li>
                  );
                })}
              </ul>
            </div>
          </div>
          <button
            type="button"
            className="app-button needs-script"
            data-ready={state === "passed" || undefined}
            onClick={complete}
            aria-disabled={state === "complete"}
          >
            <Icon name={passed ? "circle-check" : "lock"} size={15} />
            {state === "complete" ? "Completed" : "Complete milestone"}
          </button>
          <p className="gate-reply" aria-live="polite">
            {state === "failed" && "OpenCode recorded C1 as failed: on replay 63, store 7 got two credits."}
            {state === "refused" && <em>PAY-MS-1 stays open until every required check passes: PAY-MS-1-C1 (failed)</em>}
            {state === "replaying" && (
              <>
                OpenCode fixed the bug and is replaying the refunds
                <span aria-hidden="true">
                  : {replay} of {REPLAYS}
                </span>
              </>
            )}
            {state === "passed" && `OpenCode recorded C1 as passed: ${REPLAYS} replays, one credit each.`}
            {state === "complete" && "Completed PAY-MS-1; its figures are final."}
          </p>
        </div>
      </div>
      <div className="gate-foot">
        <button type="button" className="button needs-script" onClick={skip} aria-disabled={state === "replaying"}>
          {passed ? "Start over" : "Skip to the fix"}
        </button>
        {children}
      </div>
    </>
  );
}
