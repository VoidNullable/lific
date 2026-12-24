"use client";

import { useEffect, useRef, useState } from "react";
import { lizzy, path } from "@/lib/lizzy";
import { Icon } from "./icons";
import { blink, still, useFrames } from "./motion";

type State = "failed" | "refused" | "replaying" | "passed" | "complete";

const VERDICT: Record<State, { title: string; detail: string }> = {
  failed: { title: "Not ready to complete", detail: "All 5 Issues are closed. Check C1 failed on Dec 23." },
  refused: { title: "Not ready to complete", detail: "All 5 Issues are closed. Check C1 failed on Dec 23." },
  replaying: { title: "Not ready to complete", detail: "All 5 Issues are closed. Check C1 has no result yet." },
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

export function Milestone() {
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

  function complete() {
    if (state === "replaying" || state === "complete") return;
    if (state === "passed") {
      mood.current.yes = 0;
      setState("complete");
    } else {
      mood.current.no = 0;
      // Out and in again, so a second try is announced and shown like the first.
      setState("failed");
      requestAnimationFrame(() => requestAnimationFrame(() => setState("refused")));
    }
  }

  function fix() {
    if (state === "replaying") return;
    setState("replaying");
    setReplay(0);
    const pass = () => {
      clearInterval(timer.current);
      mood.current.yes = 0;
      setState("passed");
    };
    if (still()) {
      pass();
      return;
    }
    let done = 0;
    timer.current = setInterval(() => {
      done += 2;
      setReplay(done);
      if (done >= REPLAYS) pass();
    }, 28);
  }

  const passed = state === "passed" || state === "complete";
  const { title, detail } = VERDICT[state];

  return (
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
              <li data-result={passed ? "passed" : state === "replaying" ? "pending" : "failed"}>
                <span>{passed ? <Icon name="check" size={20} /> : state === "replaying" ? null : <Icon name="cross" size={20} />}</span>
                C1<span className="sr-only">{passed ? " passed" : state === "replaying" ? " has no result" : " failed"}</span>
              </li>
              {["C2", "C3"].map((name) => (
                <li key={name} data-result="passed">
                  <span>
                    <Icon name="check" size={20} />
                  </span>
                  {name}
                  <span className="sr-only"> passed</span>
                </li>
              ))}
            </ul>
          </div>
        </div>
        <div className="gate-actions needs-script">
          {state === "complete" ? (
            <button type="button" className="app-button" onClick={() => setState("failed")}>
              Start over
            </button>
          ) : (
            <>
              <button type="button" className="app-button" data-ready={passed || undefined} onClick={complete} aria-disabled={state === "replaying"}>
                <Icon name={passed ? "circle-check" : "lock"} size={15} /> Complete milestone
              </button>
              {!passed && (
                <button type="button" className="app-button" onClick={fix} aria-disabled={state === "replaying"}>
                  Fix the bug and run C1 again
                </button>
              )}
            </>
          )}
        </div>
        <p className="gate-reply" aria-live="polite">
          {state === "failed" && <>C1 failed on replay 63 of 100: store 7 got two credits.</>}
          {state === "refused" && <em>PAY-MS-1 stays open until every required check passes: PAY-MS-1-C1 (failed)</em>}
          {state === "replaying" && <>Replaying refunds: {replay} of 100</>}
          {state === "passed" && <>100 replays, one credit each time.</>}
          {state === "complete" && <>PAY-MS-1 completed. C1, C2 and C3 passed.</>}
        </p>
      </div>
    </div>
  );
}
