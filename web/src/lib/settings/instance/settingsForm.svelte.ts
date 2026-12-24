// The instance settings being edited: what is stored, what is typed, and what
// is on its way to the server. Each control saves its own field.
import { updateInstanceSettings, type InstanceSettings, type InstanceSettingsPatch } from "../../api";
import { needsReauth } from "../../reauth";
import { createSaveQueue } from "../../saveQueue";
import { disposePatch, drainStep, mergePendingPatch, takePending } from "../../pendingPatch";
import type { Outcome, RecentAuth } from "./recentAuth.svelte";

export type Field = keyof InstanceSettingsPatch;
export type TextField = "instance_name" | "login_message" | "signup_email_domains" | "session_lifetime_days";
export type AccessField = "allow_signup" | "web_auto_login";

const NAMES: Record<Field, string> = {
  instance_name: "the instance name",
  login_message: "the sign-in message",
  allow_signup: "the sign-ups setting",
  signup_email_domains: "the allowed domains",
  session_lifetime_days: "the session lifetime",
  web_auto_login: "the single-user mode setting",
};

const fieldsOf = (patch: InstanceSettingsPatch) => Object.keys(patch) as Field[];
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

export function parseDomains(text: string): string[] {
  return text.split(/[,\s]+/).filter(Boolean);
}

/** Id of the control a field's prompt gives focus back to. */
export const controlId = (field: Field) => `instance-${field}`;

export class SettingsForm {
  stored = $state.raw<InstanceSettings>(null!);
  text = $state({ instance_name: "", login_message: "", signup_email_domains: "", session_lifetime_days: 30 as number | null });
  errors = $state<Partial<Record<Field, string>>>({});
  /** A request is in flight. */
  sending = $state(false);
  /** Refused for an old sign-in, waiting for the password. */
  parked = $state.raw<InstanceSettingsPatch | null>(null);
  private outgoing = $state.raw<InstanceSettingsPatch>({});
  /** The patch in the current request. */
  private inFlight = $state.raw<InstanceSettingsPatch>({});
  private savedAt = $state<Partial<Record<Field, number>>>({});
  /** True from the accepted password until everything held has been sent. The
   *  slot is emptied before each send, so `parked` cannot answer this. */
  private replaying = $state(false);

  private queue = createSaveQueue<InstanceSettingsPatch>({
    send: async (patch) => (await this.send(patch)) === "done",
    onStateChange: (state) => { this.sending = state === "sending"; },
  });

  constructor(
    settings: InstanceSettings,
    private auth: RecentAuth,
    private onSaved: (patch: InstanceSettingsPatch) => void,
  ) {
    this.stored = settings;
    for (const field of Object.keys(this.text) as TextField[]) this.restore(field);
  }

  get busy() {
    return this.sending || this.replaying;
  }

  status(field: Field): "saving" | "saved" | "waiting" | null {
    if (field in this.outgoing || field in this.inFlight) return "saving";
    if (this.parked && field in this.parked) return this.replaying ? "saving" : "waiting";
    return this.savedAt[field] ? "saved" : null;
  }

  // ── Editing ────────────────────────────────────────────
  private storedValue(field: Field): unknown {
    const value = this.stored[field];
    return field === "instance_name" || field === "login_message" ? (value ?? "") : value;
  }

  private typedValue(field: TextField): unknown {
    if (field === "session_lifetime_days") {
      const days = this.text.session_lifetime_days;
      return typeof days === "number" && Number.isFinite(days) ? Math.round(days) : null;
    }
    if (field === "signup_email_domains") return parseDomains(this.text.signup_email_domains);
    return this.text[field].trim();
  }

  /** Put a text field back to what is stored. */
  restore(field: TextField) {
    if (field === "session_lifetime_days") this.text.session_lifetime_days = this.stored.session_lifetime_days;
    else if (field === "signup_email_domains") this.text.signup_email_domains = this.stored.signup_email_domains.join(", ");
    else this.text[field] = this.stored[field] ?? "";
    this.errors[field] = undefined;
  }

  commitText(field: TextField) {
    const value = this.typedValue(field);
    if (value === null) return this.restore(field);
    this.commit(field, value);
  }

  /** Save one field. Does nothing when that value is already stored or on its
   *  way. */
  commit(field: Field, value: unknown): Promise<boolean> | void {
    this.errors[field] = undefined;
    const asked = this.parked?.[field] ?? this.outgoing[field] ?? this.inFlight[field] ?? this.storedValue(field);
    if (same(asked, value)) return;
    // Set back to what is stored before anything was sent: nothing to save.
    if (this.parked && !this.replaying && same(value, this.storedValue(field))) {
      return this.park({ ...this.parked, [field]: value });
    }
    const patch = { [field]: value } as InstanceSettingsPatch;
    this.outgoing = { ...this.outgoing, ...patch };
    return this.auth.track(this.queue.push(patch)).then((landed) => {
      if (this.outgoing[field] === value) {
        const { [field]: _, ...rest } = this.outgoing;
        this.outgoing = rest;
      }
      return landed;
    });
  }

  // ── Sending ────────────────────────────────────────────
  private async send(patch: InstanceSettingsPatch, replay = false): Promise<Outcome> {
    // While a change waits for the password, later ones join it instead of
    // going to the network, so one prompt covers everything asked for.
    const disposition = disposePatch(this.parked, patch, { replaying: replay, hold: this.replaying });
    if (disposition.action === "park") {
      this.park(disposition.patch, patch);
      return "stale";
    }
    this.inFlight = patch;
    const res = await this.auth.attempt(() => updateInstanceSettings(patch), replay);
    this.inFlight = {};
    if (res.ok) {
      this.adopt(res.data, patch);
      return "done";
    }
    if (needsReauth(res)) {
      this.park(mergePendingPatch(patch, this.parked ?? {}), patch);
      return "stale";
    }
    for (const field of fieldsOf(patch)) this.errors[field] = res.error;
    this.auth.report(`Instance settings not saved: ${res.error}`);
    return "failed";
  }

  private adopt(settings: InstanceSettings, patch: InstanceSettingsPatch) {
    this.stored = settings;
    const now = Date.now();
    for (const field of fieldsOf(patch)) {
      this.errors[field] = undefined;
      // Show the server's normalized text, unless it has been edited since.
      if (field in this.text && same(this.typedValue(field as TextField), patch[field])) this.restore(field as TextField);
      this.savedAt[field] = now;
      window.setTimeout(() => { if (this.savedAt[field] === now) this.savedAt[field] = undefined; }, 2000);
    }
    this.onSaved(patch);
  }

  private park(wanted: InstanceSettingsPatch, added: InstanceSettingsPatch = {}) {
    // A value that is already stored needs no password, unless a request on
    // its way is about to change it.
    const patch = Object.fromEntries(
      Object.entries(wanted).filter(([field, value]) =>
        field in this.inFlight || !same(value, this.storedValue(field as Field))),
    ) as InstanceSettingsPatch;
    if (!fieldsOf(patch).length) {
      this.parked = null;
      if (this.auth.held?.owner === "settings") void this.auth.cancel();
      return;
    }
    this.parked = patch;
    const held = this.auth.held;
    const moved = fieldsOf(added).find((field) => field === "allow_signup" || field === "web_auto_login");
    // The prompt stays with the change that opened it. Someone clicking into
    // it leaves a text field on the way, and must not have it move from under
    // the pointer. A sign-in choice is a click of its own, so it brings the
    // prompt along.
    const at = moved ?? (held && held.at in patch ? (held.at as Field) : fieldsOf(patch)[0]);
    const names = fieldsOf(patch).map((field) => NAMES[field]);
    this.auth.hold({
      owner: "settings",
      at,
      to: `save ${names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names.at(-1)}` : names[0]}`,
      resume: () => this.replay(),
      abandon: () => this.abandon(),
      returnTo: controlId(at),
    });
  }

  private abandon() {
    for (const field of fieldsOf(this.parked ?? {})) if (field in this.text) this.restore(field as TextField);
    this.parked = null;
  }

  /** Send everything that was held, one snapshot at a time, so an edit made
   *  during a request goes out in the next one. */
  private async replay(): Promise<Outcome> {
    let { taken: patch } = takePending(this.parked);
    if (!patch) return "done";
    this.replaying = true;
    let outcome: Outcome;
    try {
      for (;;) {
        this.parked = null;
        outcome = await this.send(patch, true);
        if (outcome === "stale") return outcome;
        const step = drainStep(outcome === "done", this.parked);
        if (step.next !== "continue") break;
        patch = step.patch;
      }
    } finally {
      this.replaying = false;
    }
    // A failure stops the drain, but an edit made meanwhile was never refused.
    const { taken: later } = takePending<InstanceSettingsPatch>(this.parked);
    this.parked = null;
    if (later) void this.queue.push(later);
    return outcome;
  }
}
