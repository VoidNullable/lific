// One password prompt for the whole Instance settings page.
//
// The server refuses anything that hands out lasting access unless this
// browser signed in within the last 15 minutes. The refused change is held
// here with the place it was made, so the prompt opens beside that change and
// confirming it finishes exactly that change.
import { tick } from "svelte";
import type { RequestResult } from "../../api";
import {
  RECENT_AUTH_ERROR,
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

export class RecentAuth {
  held = $state.raw<HeldChange | null>(null);
  password = $state("");
  busy = $state(false);
  error = $state("");
  /** Why the automatic sign-in did not work, when one was attempted. */
  note = $state("");
  /** Effective passwordless sign-in: `web_auto_login`, or a server running
   *  with `[auth] required = false`. */
  passwordless = $state(false);

  constructor(private userId: number) {}

  /** Send a change. A passwordless instance refreshes the session without
   *  asking; anywhere else, and if that fails, the staleness refusal comes
   *  back for the caller to hold. `last` marks the one retry that follows an
   *  accepted password. */
  attempt<T>(request: () => Promise<RequestResult<T>>, last = false): Promise<RequestResult<T>> {
    return retryOnceAfterReauth(request, async () => {
      if (last || !this.passwordless) {
        return { ok: false as const, error: RECENT_AUTH_ERROR, recoverable: true };
      }
      const auto = await reauthenticateWithoutPassword(this.userId);
      if (!auto.ok) this.note = auto.error;
      return auto;
    });
  }

  hold(change: HeldChange) {
    this.held = change;
  }

  async confirm() {
    if (!this.held || this.busy || !this.password) return;
    this.busy = true;
    this.error = "";
    const refreshed = await reauthenticateWithPassword(this.password, this.userId);
    this.password = "";
    if (!refreshed.ok) {
      this.error = refreshed.error;
      this.busy = false;
      return;
    }
    this.note = "";
    // Read `held` again: a settings edit made while the password was being
    // checked has been merged into it.
    const change = this.held;
    const outcome = await change.resume();
    this.busy = false;
    if (outcome === "stale") {
      this.error = "That still was not accepted. Sign out and sign back in, then try again.";
      return;
    }
    await this.close(change.returnTo);
  }

  async cancel() {
    if (!this.held || this.busy) return;
    const change = this.held;
    change.abandon?.();
    await this.close(change.returnTo);
  }

  private async close(returnTo: string) {
    this.held = null;
    this.password = this.error = this.note = "";
    await tick();
    refocus(returnTo);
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
