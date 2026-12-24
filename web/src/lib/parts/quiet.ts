// Fetching ahead must not compete with the data the page is waiting for.

const QUIET_MS = 400;
let requests = 0;
let lastBusy = performance.now();

/** Count a request until its promise settles. */
export function whileBusy<T>(request: Promise<T>): Promise<T> {
  requests++;
  return request.finally(() => {
    requests--;
    lastBusy = performance.now();
  });
}

/** Fetch something ahead of time: once the page has had nothing in flight for
 *  a moment and the browser has time to spare. Never on a connection whose
 *  owner asked to save data. */
export function whenQuiet(run: () => void) {
  if ((navigator as { connection?: { saveData?: boolean } }).connection?.saveData) return;
  const check = () => {
    const rest = requests > 0 ? QUIET_MS : lastBusy + QUIET_MS - performance.now();
    if (rest > 0) setTimeout(check, rest);
    else if ("requestIdleCallback" in window) requestIdleCallback(run, { timeout: 2000 });
    else run();
  };
  check();
}
