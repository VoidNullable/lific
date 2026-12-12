import { onReadModelAccountChange } from "./sync/account";

// Webhook settings: the editable draft and the rules for turning it into the
// one PUT the server takes. Kept free of Svelte and of the network so the
// rules can be tested on their own (tests/webhooks.test.ts).
//
// The server stores the whole configuration in one write: mode, URL, events
// and, when the URL is new, a signing secret. A saved secret never comes back;
// `has_secret` is all a client learns about it.

export type WebhookScope = { kind: "instance" } | { kind: "project"; projectId: number };

export type WebhookMode = "off" | "inherit" | "custom";

export type DeliveryStatus = "pending" | "delivered" | "failed" | "cancelled";

export interface WebhookDelivery {
  id: number;
  event: string;
  status: DeliveryStatus;
  attempts: number;
  http_status: number | null;
  error: string | null;
  created_at: string;
}

export interface WebhookConfig {
  mode: WebhookMode;
  /** This scope's own URL. A project never sees the instance's URL. */
  url: string | null;
  /** This scope's own event list. Null means "all" for the instance and
   *  "same as the instance" for a project. */
  events: string[] | null;
  available_events: string[];
  /** Whether deliveries actually go out for this scope right now. */
  enabled: boolean;
  /** Whether this scope has its own saved signing secret. */
  has_secret: boolean;
  deliveries: WebhookDelivery[];
}

export interface WebhookPut {
  mode: WebhookMode;
  url: string | null;
  events: string[] | null;
  secret?: string;
}

export interface WebhookDraft {
  mode: WebhookMode;
  /** Project only: post to its own URL or to the instance's. The instance
   *  always uses its own. */
  urlSource: "own" | "inherit";
  url: string;
  /** "all" is the instance's null, "inherit" the project's null. */
  eventsSource: "all" | "inherit" | "pick";
  events: string[];
  /** A new secret typed or generated here. Empty keeps the saved one. */
  secret: string;
}

export const SECRET_MIN = 32;
export const SECRET_MAX = 128;
export const URL_MAX = 2048;

export function scopeKey(scope: WebhookScope): string {
  return scope.kind === "instance" ? "instance" : `project:${scope.projectId}`;
}

export function webhookPath(scope: WebhookScope): string {
  return scope.kind === "instance" ? "/instance/webhook" : `/projects/${scope.projectId}/webhook`;
}

/** The modes a scope may pick, in display order. */
export function modesFor(scope: WebhookScope): WebhookMode[] {
  return scope.kind === "instance" ? ["off", "custom"] : ["off", "inherit", "custom"];
}

export function draftFromConfig(scope: WebhookScope, config: WebhookConfig): WebhookDraft {
  const project = scope.kind === "project";
  return {
    mode: config.mode,
    // A project that has no URL of its own posts to the instance's.
    urlSource: project && config.url == null ? "inherit" : "own",
    url: config.url ?? "",
    eventsSource: config.events == null ? (project ? "inherit" : "all") : "pick",
    events: config.events ? [...config.events] : [],
    secret: "",
  };
}

/** Printable ASCII without spaces, 32 to 128 characters. */
export function secretProblem(secret: string): string | null {
  if (secret.length < SECRET_MIN || secret.length > SECRET_MAX) {
    return `Use ${SECRET_MIN} to ${SECRET_MAX} characters.`;
  }
  if (!/^[\x21-\x7E]+$/.test(secret)) {
    return "Use printable ASCII characters only, with no spaces.";
  }
  return null;
}

export function urlProblem(url: string): string | null {
  const value = url.trim();
  if (!value) return "Enter the URL Lific should post to.";
  if (value.length > URL_MAX) return `Keep the URL under ${URL_MAX} characters.`;
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    return "Enter a full URL, starting with https:// or http://.";
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return "The URL must start with https:// or http://.";
  }
  return null;
}

/** A 256-bit secret from the browser's CSPRNG, as base64url: 43 characters,
 *  all printable ASCII with no spaces. */
export function generateWebhookSecret(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  let binary = "";
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** Whether the draft posts to a URL of this scope's own. Only then does the
 *  scope hold a secret. */
export function usesOwnUrl(scope: WebhookScope, draft: WebhookDraft): boolean {
  return draft.mode === "custom" && (scope.kind === "instance" || draft.urlSource === "own");
}

/** A new or changed own URL needs a new secret. An unchanged one keeps the
 *  saved secret unless the draft carries a replacement. */
export function secretRequired(scope: WebhookScope, draft: WebhookDraft, saved: WebhookConfig): boolean {
  if (!usesOwnUrl(scope, draft)) return false;
  return draft.url.trim() !== (saved.url ?? "") || !saved.has_secret || saved.mode !== "custom";
}

function orderedEvents(events: string[], available: string[]): string[] {
  const picked = new Set(events);
  const known = available.filter((e) => picked.has(e));
  // Keep anything the server stored that it no longer advertises, rather
  // than dropping it silently on an unrelated save.
  const unknown = events.filter((e) => !available.includes(e));
  return [...known, ...unknown];
}

/** The draft reduced to what would be stored, so two drafts that save the
 *  same thing compare equal. The secret is left out. */
function normalized(scope: WebhookScope, draft: WebhookDraft, available: string[]): string {
  if (draft.mode !== "custom") return JSON.stringify({ mode: draft.mode });
  const own = usesOwnUrl(scope, draft);
  return JSON.stringify({
    mode: draft.mode,
    url: own ? draft.url.trim() : null,
    events: draft.eventsSource === "pick" ? orderedEvents(draft.events, available) : null,
  });
}

export function isDirty(scope: WebhookScope, draft: WebhookDraft, saved: WebhookConfig): boolean {
  const baseline = draftFromConfig(scope, saved);
  if (normalized(scope, draft, saved.available_events) !== normalized(scope, baseline, saved.available_events)) {
    return true;
  }
  return usesOwnUrl(scope, draft) && draft.secret !== "";
}

/** What saving this draft deletes from the scope's own configuration, in
 *  words, so the form can say so before the operator commits. Empty when
 *  nothing saved is lost. */
export function clearedBySave(scope: WebhookScope, draft: WebhookDraft, saved: WebhookConfig): string[] {
  if (saved.mode !== "custom") return [];
  const lost: string[] = [];
  if (usesOwnUrl(scope, draft)) return lost;
  if (saved.url != null) lost.push("URL");
  if (saved.has_secret) lost.push("signing secret");
  // Within a custom project the event list is a choice on screen; leaving
  // custom altogether drops it as well.
  if (draft.mode !== "custom" && saved.events != null) lost.push("event list");
  return lost;
}

export type DraftErrors = { url?: string; events?: string; secret?: string };

export type BuildResult = { ok: true; body: WebhookPut } | { ok: false; errors: DraftErrors };

/** The PUT body for a draft, or the reasons it cannot be saved. */
export function buildWebhookPut(scope: WebhookScope, draft: WebhookDraft, saved: WebhookConfig): BuildResult {
  if (draft.mode !== "custom") {
    // Off and inherit keep nothing of this scope's own, so nothing else is sent.
    return { ok: true, body: { mode: draft.mode, url: null, events: null } };
  }
  const errors: DraftErrors = {};
  const own = usesOwnUrl(scope, draft);

  let url: string | null = null;
  if (own) {
    const problem = urlProblem(draft.url);
    if (problem) errors.url = problem;
    url = draft.url.trim();
  }

  let events: string[] | null = null;
  if (draft.eventsSource === "pick") {
    events = orderedEvents(draft.events, saved.available_events);
    if (events.length === 0) errors.events = "Pick at least one event.";
  }

  let secret: string | undefined;
  if (own) {
    if (draft.secret) {
      const problem = secretProblem(draft.secret);
      if (problem) errors.secret = problem;
      secret = draft.secret;
    } else if (secretRequired(scope, draft, saved)) {
      errors.secret = "A new URL needs a new signing secret. Generate one or paste your own.";
    }
  }

  if (errors.url || errors.events || errors.secret) return { ok: false, errors };
  const body: WebhookPut = { mode: "custom", url, events };
  if (secret !== undefined) body.secret = secret;
  return { ok: true, body };
}

// Unsaved drafts, by scope, for this tab's lifetime only (never written to
// storage: a draft can hold a secret). Moving to another project, another
// settings tab, or through a reload of the settings page keeps them.
const drafts = new Map<string, WebhookDraft>();
onReadModelAccountChange(() => drafts.clear());

export function storedDraft(scope: WebhookScope): WebhookDraft | null {
  const d = drafts.get(scopeKey(scope));
  return d ? { ...d, events: [...d.events] } : null;
}

export function storeDraft(scope: WebhookScope, draft: WebhookDraft | null): void {
  if (draft) drafts.set(scopeKey(scope), { ...draft, events: [...draft.events] });
  else drafts.delete(scopeKey(scope));
}
