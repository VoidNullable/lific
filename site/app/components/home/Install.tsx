"use client";

import { useEffect, useRef, useState } from "react";

const WAYS = [
  { name: "Homebrew", command: "brew install voidnullable/tap/lific" },
  { name: "WinGet", command: "winget install VoidNullable.lific" },
  { name: "Cargo", command: "cargo install lific" },
];

/** Tells Lizzy, wherever she is on the page, that someone copied a command. */
export const COPIED = "lific:copied";

function Copy({ text, name }: { text: string; name: string }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      return; // No clipboard: the command is there to select.
    }
    dispatchEvent(new Event(COPIED));
    setCopied(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(false), 1800);
  }

  return (
    <button type="button" className="install-copy needs-script" onClick={copy} aria-label={copied ? "Copied" : `Copy the ${name} command`}>
      {copied ? "Copied" : "Copy"}
    </button>
  );
}

/** The tabs are radio buttons, so they work before the page's script does, or without it. */
export function Install() {
  const [way, setWay] = useState(0);
  useEffect(() => {
    if (/Windows/.test(navigator.userAgent)) setWay(1);
  }, []);

  return (
    <fieldset className="install" id="install">
      <legend className="sr-only">How to install Lific</legend>
      {WAYS.map(({ name }, i) => (
        <input key={name} type="radio" name="install" id={`install-${i}`} className="sr-only" checked={way === i} onChange={() => setWay(i)} />
      ))}
      <div className="install-tabs">
        {WAYS.map(({ name }, i) => (
          <label key={name} htmlFor={`install-${i}`}>
            {name}
          </label>
        ))}
      </div>
      {WAYS.map(({ name, command }) => (
        <div key={name} className="install-steps">
          <ol>
            <li>
              <code>{command}</code>
            </li>
            <li>
              <code>lific init</code>
            </li>
          </ol>
          <Copy text={command} name={name} />
        </div>
      ))}
    </fieldset>
  );
}
