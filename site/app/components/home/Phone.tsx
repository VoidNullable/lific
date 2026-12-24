"use client";

import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { lizzy, path } from "@/lib/lizzy";
import { Icon } from "./icons";
import { blink, ease, still, useFrames, useOnce } from "./motion";

/**
 * A person's answer, touch by touch: two ticks, open Details, clear the wait,
 * close Details. Each number is the second the finger lands, counted from when
 * the phone comes into view.
 */
const TOUCHES = [0.8, 1.6, 2.7, 3.9, 5];
/** What a touch does follows this much later. */
const PRESS = 0.3;
/** Every finger landing, and what it did, in order. */
const BEATS = TOUCHES.flatMap((at) => [at, at + PRESS]);
const TICKED = [1, 2];
const OPENED = 3;
const CLEARED = 4;
const CLOSED = 5;

const LIMITS = ["Give up after 8 attempts (about 4 minutes)", "Tell the person after the third failure"];

/** Home's Agent queue once APP-44 is back in it. */
const QUEUE = [
  { id: "APP-49", title: "Crash when the queue file is corrupt", priority: "high", heat: 54 },
  { id: "APP-47", title: "Compress op payloads over 4 KB", priority: "medium", heat: 33 },
  { id: "APP-44", title: "Approve retry limits", priority: "medium", heat: 33 },
  { id: "APP-50", title: "Explain offline edits on the help site", priority: "low", heat: 14 },
] as const;

/** Her drawing around a phone 328 wide, whose top left corner is at 96, 110. */
const HOLDER = { width: 520, height: 780 };

/** Lizzy has the phone: she goes up behind it and looks down along its top. */
function hold(seconds: number, dip: number, eye = 1) {
  const sway = Math.sin(seconds * 0.8);
  const track = path(
    [
      [-40, 690],
      [120, 690],
      [250, 560],
      [452 + sway * 2, 430],
      [446 + sway * 2, 210],
      [330 + sway * 3, 40 + dip * 0.3],
      [212 + sway * 3, 34 + dip * 0.6],
      [140 + sway * 3, 62 + dip],
    ],
    92,
    44,
    4,
  );
  return lizzy(track, { size: 25, length: track.length - 60, at: track.length, poise: 0.4, eye });
}

/** Plays once on its own. Before that, and without motion, it shows how it ends. */
export function Phone({ children }: { children: ReactNode }) {
  const holder = useRef<HTMLDivElement>(null);
  const svg = useRef<SVGSVGElement>(null);
  const [beat, setBeat] = useState(BEATS.length);
  const play = useRef({ on: false, clock: 0, beat: 0 });
  const nod = useRef({ clock: 9, dip: 0 });

  useEffect(() => {
    if (!still()) setBeat(0);
  }, []);
  useOnce(holder, 0.45, () => (play.current.on = !still()));

  useFrames(svg, (seconds, step) => {
    const p = play.current;
    if (p.on) {
      p.clock += step;
      while (p.clock >= BEATS[p.beat]) {
        p.beat++;
        setBeat(p.beat);
        if (p.beat === 2 * CLEARED) nod.current.clock = 0;
      }
      p.on = p.beat < BEATS.length;
    }
    const n = nod.current;
    n.clock += step;
    const t = n.clock / 0.9;
    n.dip = ease(n.dip, t < 1 ? Math.sin(t * Math.PI * 4) * 16 * (1 - t) : 0, 24, step);
    svg.current?.firstElementChild?.setAttribute("d", hold(seconds, n.dip, blink(seconds + 2, 4.9)));
  });

  /** How many touches have done their thing. */
  const done = Math.floor(beat / 2);
  const finger = (n: number) => Math.ceil(beat / 2) === n && <i className="touch" />;
  const waiting = done < CLEARED;
  const open = done >= OPENED && done < CLOSED;

  return (
    <>
      <div
        ref={holder}
        className="holder"
        role="img"
        aria-label="Lific on a phone. APP-44, Approve retry limits, waits on Blake. He ticks both limits, opens the issue’s details and clears the wait."
      >
        <div className="phone" aria-hidden="true">
          <svg ref={svg} className="phone-lizzy" viewBox={`0 0 ${HOLDER.width} ${HOLDER.height}`}>
            <path d={hold(0, 0)} fill="var(--lizzy)" suppressHydrationWarning />
          </svg>
          <div className="phone-screen app">
            <div className="phone-status">
              <span>9:06</span>
              <i />
              <b />
            </div>
            <div className="phone-bar">
              <span className="phone-project">AP</span>
              <strong>App</strong>
              <Icon name="down" size={15} />
              <span className="grow" />
              <Icon name="search" size={18} />
              <Icon name="inbox" size={18} />
              <Icon name="settings" size={18} />
            </div>
            <div className="phone-crumb">
              <span className="grow">APP-44</span>
              <Icon name="details" size={14} /> Details <Icon name="more" size={15} />
            </div>
            <div className="phone-body">
              <strong className="phone-title">Approve retry limits</strong>
              <p className="phone-meta">
                <Icon name="todo" size={13} /> Todo <Icon name="down" size={12} /> <em>Sync</em> · Updated{" "}
                {done ? "just now" : "1h ago"}
              </p>
              {waiting && (
                <p className="phone-wait">
                  <b>
                    <Icon name="hourglass" size={13} /> Waiting on Blake (@blake)
                  </b>
                  Two numbers only a person can pick
                  {finger(OPENED)}
                </p>
              )}
              <p className="phone-question">The backoff needs two numbers that are product decisions, not engineering ones:</p>
              <ul className="phone-limits">
                {LIMITS.map((limit, i) => (
                  <li key={limit} data-ticked={done >= TICKED[i] || undefined}>
                    <span className="box">
                      <Icon name="check" size={12} />
                      {finger(TICKED[i])}
                    </span>
                    {limit}
                  </li>
                ))}
              </ul>
              <p className="phone-tabs">
                <b>Comments</b> Activity <small>{3 + [...TICKED, CLEARED].filter((n) => done >= n).length}</small>
              </p>
              <div className="phone-comment">
                <span>Write a comment…</span>
                <p>
                  <span>
                    <Icon name="attach" size={13} /> Attach
                  </span>
                  <b>Comment</b>
                </p>
              </div>
            </div>
            <div className="phone-nav">
              {(["projects", "overview", "issues", "planning", "library"] as const).map((name) => (
                <span key={name} data-current={name === "issues" || undefined}>
                  <Icon name={name} size={19} />
                  {name}
                </span>
              ))}
            </div>
            <div className="phone-dim" data-on={open || undefined} />
            <div className="phone-sheet" data-open={open || undefined}>
              <p className="sheet-head">
                <strong>Details</strong>
                <span>
                  <Icon name="cross" size={17} />
                  {finger(CLOSED)}
                </span>
              </p>
              <div className="sheet-rows">
                <p>
                  Status <span><Icon name="todo" size={13} /> Todo</span>
                </p>
                <p>
                  Module <strong>Sync <Icon name="out" size={12} /></strong>
                </p>
                <p>
                  Assignee <span><Icon name="bot" size={14} /> Any agent</span>
                </p>
              </div>
              <div className="sheet-rows">
                <p>
                  Priority <em><Icon name="medium" size={13} /> Medium</em>
                </p>
                <p>
                  Labels <span className="sheet-label">sync</span>
                </p>
              </div>
              <div className="sheet-rows">
                <p>Waiting on</p>
                <div className="sheet-wait" data-gone={!waiting || undefined}>
                  <p>
                    <Icon name="hourglass" size={13} />
                    <span>
                      <b>Waiting on Blake (@blake)</b>
                      Two numbers only a person can pick
                    </span>
                    <Icon name="cross" size={14} />
                  </p>
                </div>
                <p>
                  <span className="grow" />
                  <span><Icon name="plus" size={13} /> Add blocker</span>
                </p>
              </div>
              {finger(CLEARED)}
            </div>
          </div>
        </div>
      </div>
      <div>
        <div className="queue app">
          <h3>
            Agent queue <span>{waiting ? QUEUE.length - 1 : QUEUE.length}</span>
          </h3>
          <ol>
            {QUEUE.map(({ id, title, priority, heat }, i) => (
              <li key={id} data-answered={id === "APP-44" || undefined} data-out={(id === "APP-44" && waiting) || undefined}>
                <p>
                  <small>{waiting && i === QUEUE.length - 1 ? i : i + 1}</small>
                  <i aria-hidden="true" style={{ "--heat": `${heat}%` } as CSSProperties} />
                  <code>{id}</code>
                  <span>{title}</span>
                  <Icon name={priority} size={15} className={priority} />
                </p>
              </li>
            ))}
          </ol>
        </div>
        {children}
      </div>
    </>
  );
}
