// A part of the app in a file of its own: a page, or something behind a click.

import { whenQuiet } from "./quiet";
import { recoverPage } from "./recover";

export interface Part<T> {
  /** The part, when it is here. Ask before drawing it. */
  ready(): T | null;
  /** Fetch it. Once this rejects it always will: see recover.ts. */
  load(): Promise<T>;
  /** Fetch it for something on this page, which recovers if it fails. */
  need(): Promise<T>;
}

export function part<T>(fetchPart: () => Promise<T>): Part<T> {
  let value: T | null = null;
  let pending: Promise<T> | undefined;
  const load = () => (pending ??= fetchPart().then((loaded) => (value = loaded)));
  return {
    ready: () => value,
    load,
    need: () =>
      load().catch((error) => {
        void recoverPage();
        throw error;
      }),
  };
}

/** Fetch parts ahead of the click, one at a time so they never crowd out what
 *  the reader is doing. Stops at the first that fails. */
export function warm(parts: Part<unknown>[]) {
  const [next, ...rest] = parts.filter((p) => p.ready() === null);
  if (next) whenQuiet(() => void next.load().then(() => warm(rest), () => {}));
}
