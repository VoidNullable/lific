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
  const [status, setStatus] = useState("");
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);

  async function copy(button: HTMLButtonElement) {
    try {
      await navigator.clipboard.writeText(text);
      dispatchEvent(new Event(COPIED));
      setStatus("Copied");
    } catch {
      // Clipboard access requires HTTPS. Leave the command selected on HTTP.
      const range = document.createRange();
      range.selectNodeContents(button.parentElement!.querySelector("code")!);
      const selection = window.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
      setStatus("Copy the selected text");
    }
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setStatus(""), 2000);
  }

  return (
    <button
      type="button"
      className="install-copy needs-script"
      onClick={(e) => copy(e.currentTarget)}
      aria-label={status || `Copy the ${name} command`}
      title={status ? undefined : `Copy the ${name} command`}
    >
      <svg aria-hidden="true" viewBox="0 0 24 24" width="17" height="17" strokeWidth="1.8" stroke="currentColor" fill="none" strokeLinecap="round" strokeLinejoin="round">
        {status === "Copied" ? (
          <path d="m4 12 5 5L20 6" />
        ) : (
          <>
            <rect x="8" y="8" width="13" height="13" rx="3" />
            <path d="M15 5a2 2 0 0 0-2-2H6a3 3 0 0 0-3 3v7a2 2 0 0 0 2 2" />
          </>
        )}
      </svg>
      <span role="status" hidden={!status}>{status}</span>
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
              <Copy text={command} name={name} />
            </li>
            <li>
              <code>lific init</code>
              <Copy text="lific init" name="lific init" />
            </li>
          </ol>
        </div>
      ))}
    </fieldset>
  );
}
