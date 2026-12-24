"use client";

import { useEffect, useRef, useState } from "react";
import { lizzy, path } from "@/lib/lizzy";
import { Icon } from "./icons";
import { refs } from "./refs";
import { blink, ease, useFrames } from "./motion";

const DATES = [
  { day: "Jan 12", why: "after the beta" },
  { day: "Jan 19", why: "gives docs a week" },
  { day: "Feb 2", why: "" },
];

/** What an agent makes of the answer. */
function reply(ticked: string[]) {
  if (ticked.length === 0) return "No date yet, so the submission has to wait. I’ll take APP-47 and look again after that.";
  if (ticked.length === 1) return `Blake picked ${ticked[0]}. I’ll file the store submission for that day and close APP-51.`;
  const last = ticked[ticked.length - 1];
  return `Blake ticked ${ticked.slice(0, -1).join(", ")} and ${last}. I can only file one, so I’ll ask in a comment which he means.`;
}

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

export function Phone() {
  const svg = useRef<SVGSVGElement>(null);
  const [ticked, setTicked] = useState<number[]>([]);
  const [changed, setChanged] = useState(false);
  const nod = useRef(9);
  const dip = useRef(0);

  useEffect(() => {
    if (ticked.length === 1) nod.current = 0;
  }, [ticked]);

  useFrames(svg, (seconds, step) => {
    nod.current += step;
    const t = nod.current / 0.9;
    dip.current = ease(dip.current, t < 1 ? Math.sin(t * Math.PI * 4) * 16 * (1 - t) : 0, 24, step);
    svg.current?.firstElementChild?.setAttribute("d", hold(seconds, dip.current, blink(seconds + 2, 4.9)));
  });

  function tick(i: number) {
    setChanged(true);
    setTicked((now) => (now.includes(i) ? now.filter((n) => n !== i) : [...now, i].sort()));
  }

  return (
    <>
      <div className="holder">
        <div className="phone">
          <svg ref={svg} className="phone-lizzy" viewBox={`0 0 ${HOLDER.width} ${HOLDER.height}`} aria-hidden="true">
            <path d={hold(0, 0)} fill="var(--lizzy)" suppressHydrationWarning />
          </svg>
          <div className="phone-screen app">
            <div className="phone-status" aria-hidden="true">
              <span>9:06</span>
              <i />
              <b />
            </div>
            <div className="phone-bar" aria-hidden="true">
              <span className="phone-project">AP</span>
              <strong>App</strong>
              <Icon name="down" size={15} />
              <span className="grow" />
              <Icon name="search" size={19} />
              <Icon name="inbox" size={19} />
            </div>
            <div className="phone-body">
              <p className="phone-id">APP-51</p>
              <h3>Pick the launch date</h3>
              <p className="phone-meta">
                <Icon name="todo" size={13} /> Todo <span className="face">B</span> Blake{" "}
                <Icon name="high" size={13} className="text-[#fb923c]" /> <em>High</em>
              </p>
              <fieldset>
                <legend>The store listing needs a date before I can file the submission. Tick one:</legend>
                {DATES.map(({ day, why }, i) => (
                  <label key={day}>
                    <input type="checkbox" checked={ticked.includes(i)} onChange={() => tick(i)} />
                    <span className="box">
                      <Icon name="check" size={14} />
                    </span>
                    <span>
                      {day}
                      {why && ` (${why})`}
                    </span>
                  </label>
                ))}
              </fieldset>
              <ol className="phone-log" aria-hidden="true">
                <li data-new={changed || undefined}>
                  <strong>Blake</strong> edited the description <span>just now via web</span>
                </li>
                <li>
                  <strong>blake’s OpenCode</strong> <b>AGENT</b> assigned this to <strong>@blake</strong> <span>2h ago via mcp</span>
                </li>
                <li>
                  <strong>blake’s OpenCode</strong> <b>AGENT</b> opened this issue <span>2h ago via mcp</span>
                </li>
              </ol>
            </div>
            <div className="phone-nav" aria-hidden="true">
              {(["projects", "overview", "issues", "planning", "library"] as const).map((name) => (
                <span key={name} data-current={name === "issues" || undefined}>
                  <Icon name={name} size={19} />
                  {name}
                </span>
              ))}
            </div>
          </div>
        </div>
      </div>
      <div className="terminal phone-agent">
        <p className="call">
          <i>⚙</i> lific_get_issue [identifier=APP-51]
        </p>
        <p aria-live="polite">{refs(reply(ticked.map((i) => DATES[i].day)))}</p>
      </div>
    </>
  );
}
