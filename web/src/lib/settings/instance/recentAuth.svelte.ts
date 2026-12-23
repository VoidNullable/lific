// One password prompt for the whole Instance settings page.
//
// The server refuses anything that hands out lasting access unless this
// browser signed in within the last 15 minutes. The refused change is held
// here with the place it was made, so the prompt opens beside that change and
// confirming it finishes exactly that change.
import { tick } from "svelte";
import type { RequestResult } from "../../api";
import { toast } from "../../toast/toast.svelte";
import {
  RECENT_AUTH_ERROR,
  needsReauth,
  reauthenticateWithoutPassword,
  reauthenticateWithPassword,
  retryOnceAfterReauth,
} from "../../reauth";

/** How a held change ended after the password was accepted. `stale` means the
 *  server still wants a newer sign-in; `failed` was refused for another
 *  reason, which the owner of the change shows. */
export type Outcome = "done" | "failed" | "stale";

export interface HeldChange {
  owner: "settings" | "members";
  /** Where the prompt appears: a settings field, "create" or a user's row. */
  at: string;
  /** Completes "Enter your password to ...". */
  to: string;
  resume: () => Promise<Outcome>;
  abandon?: () => void;
  /** Element id that takes focus once the prompt closes. */
  returnTo: string;
}

// Requests still on their way, kept outside the page so that leaving and
// coming straight back cannot read settings from before the last save.
const underway = new Set<Promise<unknown>>();

function track<T>(work: Promise<T>): Promise<T> {
  underway.add(work);
  void work.finally(() => underway.delete(work));
  return work;
}

/** Wait for this page's earlier changes. A request that hangs does not hold
 *  the page back for more than ten seconds. */
export async function changesSettled() {
  const deadline = new Promise<"late">((resolve) => window.setTimeout(() => resolve("late"), 10_000));
  while (underway.size) if ((await Promise.race([Promise.allSettled(underway), deadline])) === "late") return;
}

export class RecentAuth {
  held = $state.raw<HeldChange | null>(null);
  password = $state("");
  /** `checking` the password can still be called off: nothing has been sent.
   *  Once the change is `sending` it can only be followed by another one. */
  step = $state<"checking" | "sending" | null>(null);
  error = $state("");
  /** Why the automatic sign-in did not work, when one was attempted. */
  note = $state("");
  /** Effective passwordless sign-in: `web_auto_login`, or a server running
   *  with `[auth] required = false`. */
  passwordless = $state(false);
  /** Counts prompts, so a password check knows its change was called off. */
  private round = 0;
  private refreshing: Promise<unknown> | null = null;
  private left = false;

  constructor(
    private userId: number,
    /** The server said this account may not do that. */
    private onDenied: () => void,
  ) {}

  track = track;

  /** Send a change. A passwordless instance refreshes the session without
   *  asking; anywhere else, and if that fails, the staleness refusal comes
   *  back for the caller to hold. `last` marks the one retry that follows an
   *  accepted password. */
  attempt<T>(request: () => Promise<RequestResult<T>>, last = false): Promise<RequestResult<T>> {
    return track(this.send(request, last));
  }

  private async send<T>(request: () => Promise<RequestResult<T>>, last: boolean): Promise<RequestResult<T>> {
    // The session is replaced while a password is checked. A request sent in
    // between could carry the one that has just ended.
    if (!last) await this.refreshing;
    const res = await retryOnceAfterReauth(request, async () => {
      if (last || !this.passwordless) {
        return { ok: false as const, error: RECENT_AUTH_ERROR, recoverable: true };
      }
      const auto = await reauthenticateWithoutPassword(this.userId);
      if (!auto.ok) this.note = auto.error;
      return auto;
    });
    if (!res.ok && res.status === 401) return { ...res, error: "You are no longer signed in. Reload the page to sign in again." };
    if (!res.ok && res.status === 403 && !needsReauth(res)) this.onDenied();
    return res;
  }

  hold(change: HeldChange) {
    if (this.left) this.report("That change needed your password, so it was not saved.");
    else this.held = change;
  }

  /** Tell someone who has left the page about a change that did not land. */
  report(message: string) {
    if (this.left) toast(message, { kind: "error" });
  }

  confirm(): Promise<void> {
    return track(this.check());
  }

  private async check() {
    if (!this.held || this.step || !this.password) return;
    const round = this.round;
    this.step = "checking";
    this.error = "";
    const refresh = reauthenticateWithPassword(this.password, this.userId);
    this.refreshing = refresh;
    const refreshed = await refresh;
    if (this.refreshing === refresh) this.refreshing = null;
    if (round !== this.round) return;
    this.password = "";
    if (!refreshed.ok) {
      this.error = refreshed.error;
      this.step = null;
      return;
    }
    this.note = "";
    // Read `held` again: a settings edit made while the password was being
    // checked has been merged into it.
    const change = this.held;
    this.step = "sending";
    const outcome = await change.resume();
    this.step = null;
    if (outcome === "stale") {
      this.error = "That still was not accepted. Sign out and sign back in, then try again.";
      return;
    }
    await this.close(change.returnTo);
  }

  /** Call the held change off, unless it has already been sent. */
  async cancel() {
    if (!this.held || this.step === "sending") return;
    const change = this.held;
    change.abandon?.();
    await this.close(change.returnTo);
  }

  /** The page is going away, and an unsent change goes with it. */
  leave() {
    this.left = true;
    if (this.step === "sending") return;
    if (this.step === "checking") this.report("You left before your password was checked, so nothing was changed.");
    this.round++;
    this.held = null;
  }

  private async close(returnTo: string) {
    this.round++;
    this.held = this.step = null;
    this.password = this.error = this.note = "";
    await tick();
    if (!this.left) refocus(returnTo);
  }
}

/** Give focus to an element, unless the reader has already moved on. */
export function refocus(id: string) {
  const active = document.activeElement;
  if (active && active !== document.body) return;
  document.getElementById(id)?.focus({ preventScroll: true });
}

/** Show the `panel` that just opened and focus `node` in it, unless focus is
 *  already in another row. Someone who has moved on to the next field keeps
 *  their place. */
export function focusOpened(node: HTMLElement, panel: HTMLElement) {
  const active = document.activeElement;
  if (active && active !== document.body && !node.closest("[data-setting]")?.contains(active)) return;
  node.focus({ preventScroll: true });
  panel.scrollIntoView({ block: "nearest" });
}
