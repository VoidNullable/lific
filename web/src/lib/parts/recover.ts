// When a part of the app can't be loaded. A browser remembers that a script
// failed for as long as the page lives and never asks for it again, so a fresh
// page is the only way to get it. That happens when the network blinked, and
// after every server upgrade: an open tab outlives it, and the new server no
// longer has the old build's files.
//
// Reloading is only safe when nobody has typed something that isn't saved.
// Otherwise the reader chooses when.

import { toast } from "../toast/toast.svelte";

/** The hashed entry script names the build. */
const ENTRY = /\/assets\/[^"'\s]+\.js/;
const RELOADED_AT = "lific_reloaded_at";

/** The entry script of the build the server has now, or null when the server
 *  can't be reached. */
async function servedEntry(): Promise<string | null> {
  try {
    const res = await fetch("/index.html", { cache: "no-store" });
    return res.ok ? ((await res.text()).match(ENTRY)?.[0] ?? null) : null;
  } catch {
    return null;
  }
}

function isThisBuild(entry: string): boolean {
  const own = document.querySelector<HTMLScriptElement>('script[type="module"][src]')?.getAttribute("src");
  return !own || own.includes(entry);
}

/** At most one automatic reload a minute, so a file that keeps failing can't
 *  put the tab in a loop. */
function reloadOnce(): boolean {
  try {
    if (Date.now() - Number(sessionStorage.getItem(RELOADED_AT)) < 60_000) return false;
    sessionStorage.setItem(RELOADED_AT, String(Date.now()));
  } catch {
    return false;
  }
  location.reload();
  return true;
}

/** Whether the page would object to closing now. Asking also makes a body
 *  that is waiting to save send its text at once. */
function objectsToLeaving(): boolean {
  const ask = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(ask);
  return ask.defaultPrevented;
}

const TEXT_INPUTS = new Set(["text", "search", "email", "url", "password", "number", "tel"]);

function hasUnsavedText(): boolean {
  if (objectsToLeaving()) return true;
  return [...document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("textarea, input")].some(
    (field) => field.value.trim() !== "" && (field.tagName === "TEXTAREA" || TEXT_INPUTS.has(field.type)),
  );
}

/** Open the page the address already names by loading it afresh, once the one
 *  being left has saved. False when the server can't be reached. */
export async function openAfresh(): Promise<boolean> {
  if (!(await servedEntry())) return false;
  for (let waited = 0; waited < 5000 && objectsToLeaving(); waited += 200) {
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  location.reload();
  return true;
}

/** The first page of this tab can't be loaded. Only a newer build is worth
 *  reloading for by itself. */
export async function reloadForNewBuild(): Promise<boolean> {
  const entry = await servedEntry();
  return entry !== null && !isThisBuild(entry) && reloadOnce();
}

let offered = false;

/** Something on this page needs a part that didn't load: reload for it when
 *  nothing would be lost, or say what to do. */
export async function recoverPage(): Promise<void> {
  const entry = await servedEntry();
  if (offered || (entry && !hasUnsavedText() && reloadOnce())) return;
  offered = true;
  const message = !entry
    ? "Part of this page didn't load. Check your connection, then reload."
    : isThisBuild(entry)
      ? "Part of this page didn't load. Save what you're writing, then reload."
      : "Lific was updated. Save what you're writing, then reload.";
  toast(message, {
    duration: 0,
    action: { label: "Reload", fn: () => location.reload() },
    onClose: () => (offered = false),
  });
}
