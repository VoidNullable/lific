// What sits around a document's text (its links, its files, its editor) is
// drawn by components that only exist once the text is on screen. If they ask
// for their data then, each answer pushes the text around as it arrives. So
// the page asks on their behalf, together with the document, and waits a
// moment for the answers before it draws anything.

/** How long the text waits for a straggler once the rest is here. */
const STRAGGLER_MS = 120;

const asked = new Map<string, Promise<unknown>>();

/** Ask now for what a component will want when it mounts. */
export function askAhead<T>(key: string, load: () => Promise<T>): Promise<T> {
  const answer = load();
  asked.set(key, answer);
  return answer;
}

/** The answer asked for ahead, once; after that, a fresh one. */
export function answerFor<T>(key: string, load: () => Promise<T>): Promise<T> {
  const answer = asked.get(key) as Promise<T> | undefined;
  asked.delete(key);
  return answer ?? load();
}

/** Another document is opening: nobody will want the last one's answers. */
export function forgetAhead() {
  asked.clear();
}

/** Wait for these, but not for long, and never fail. */
export async function settledSoon(answers: Promise<unknown>[]): Promise<void> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([
    Promise.allSettled(answers),
    new Promise((resolve) => (timer = setTimeout(resolve, STRAGGLER_MS))),
  ]);
  clearTimeout(timer);
}
