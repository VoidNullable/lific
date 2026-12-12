import { describe, expect, it } from "bun:test";
import { setReadModelAccount } from "../src/lib/sync/account";
import {
  buildWebhookPut,
  clearedBySave,
  draftFromConfig,
  generateWebhookSecret,
  isDirty,
  secretProblem,
  secretRequired,
  storeDraft,
  storedDraft,
  type WebhookConfig,
  type WebhookScope,
} from "../src/lib/webhookDraft";

const instance: WebhookScope = { kind: "instance" };
const project: WebhookScope = { kind: "project", projectId: 7 };
const SECRET = "a".repeat(32);

function config(patch: Partial<WebhookConfig> = {}): WebhookConfig {
  return {
    mode: "off",
    url: null,
    events: null,
    available_events: ["issue.created", "issue.updated", "comment.created"],
    enabled: false,
    has_secret: false,
    deliveries: [],
    ...patch,
  };
}

describe("secrets", () => {
  it("accepts 32 to 128 printable ASCII characters without spaces", () => {
    expect(secretProblem(SECRET)).toBeNull();
    expect(secretProblem("~".repeat(128))).toBeNull();
    expect(secretProblem("a".repeat(31))).not.toBeNull();
    expect(secretProblem("a".repeat(129))).not.toBeNull();
    expect(secretProblem(`${"a".repeat(31)} `)).not.toBeNull();
    expect(secretProblem(`${"a".repeat(31)}é`)).not.toBeNull();
  });

  it("generates distinct secrets the server accepts", () => {
    const a = generateWebhookSecret();
    const b = generateWebhookSecret();
    expect(secretProblem(a)).toBeNull();
    expect(a.length).toBe(43);
    expect(a).not.toBe(b);
  });
});

describe("instance", () => {
  it("requires a URL and a secret when turning on", () => {
    const saved = config();
    const draft = { ...draftFromConfig(instance, saved), mode: "custom" as const };
    const result = buildWebhookPut(instance, draft, saved);
    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.errors.url).toBeDefined();
      expect(result.errors.secret).toBeDefined();
    }
    draft.url = " https://hooks.example/lific ";
    draft.secret = SECRET;
    expect(buildWebhookPut(instance, draft, saved)).toEqual({
      ok: true,
      body: { mode: "custom", url: "https://hooks.example/lific", events: null, secret: SECRET },
    });
  });

  it("keeps the saved secret for an unchanged URL and needs a new one for a changed URL", () => {
    const saved = config({ mode: "custom", url: "https://a.example/h", has_secret: true, enabled: true });
    const draft = draftFromConfig(instance, saved);
    expect(secretRequired(instance, draft, saved)).toBe(false);
    draft.eventsSource = "pick";
    draft.events = ["issue.updated", "issue.created"];
    expect(buildWebhookPut(instance, draft, saved)).toEqual({
      ok: true,
      body: { mode: "custom", url: "https://a.example/h", events: ["issue.created", "issue.updated"] },
    });
    draft.url = "https://b.example/h";
    expect(secretRequired(instance, draft, saved)).toBe(true);
    expect(buildWebhookPut(instance, draft, saved).ok).toBe(false);
  });

  it("refuses an empty event pick", () => {
    const saved = config({ mode: "custom", url: "https://a.example/h", has_secret: true });
    const draft = { ...draftFromConfig(instance, saved), eventsSource: "pick" as const, events: [] };
    const result = buildWebhookPut(instance, draft, saved);
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.errors.events).toBeDefined();
  });

  it("turning off sends nothing of its own and names what is deleted", () => {
    const saved = config({ mode: "custom", url: "https://a.example/h", events: ["issue.created"], has_secret: true });
    const draft = { ...draftFromConfig(instance, saved), mode: "off" as const, secret: SECRET };
    expect(buildWebhookPut(instance, draft, saved)).toEqual({ ok: true, body: { mode: "off", url: null, events: null } });
    expect(clearedBySave(instance, draft, saved)).toEqual(["URL", "signing secret", "event list"]);
  });
});

describe("project", () => {
  it("can inherit the URL and events inside custom, with no secret of its own", () => {
    const saved = config({ mode: "inherit" });
    const draft = { ...draftFromConfig(project, saved), mode: "custom" as const, secret: SECRET };
    expect(draft.urlSource).toBe("inherit");
    expect(draft.eventsSource).toBe("inherit");
    expect(buildWebhookPut(project, draft, saved)).toEqual({
      ok: true,
      body: { mode: "custom", url: null, events: null },
    });
  });

  it("moving to the instance URL deletes its own URL and secret", () => {
    const saved = config({ mode: "custom", url: "https://p.example/h", has_secret: true });
    const draft = { ...draftFromConfig(project, saved), urlSource: "inherit" as const };
    expect(isDirty(project, draft, saved)).toBe(true);
    expect(clearedBySave(project, draft, saved)).toEqual(["URL", "signing secret"]);
  });

  it("inherit sends only the mode", () => {
    const saved = config({ mode: "custom", url: "https://p.example/h", has_secret: true });
    const draft = { ...draftFromConfig(project, saved), mode: "inherit" as const };
    expect(buildWebhookPut(project, draft, saved)).toEqual({ ok: true, body: { mode: "inherit", url: null, events: null } });
  });
});

describe("drafts", () => {
  it("forgets unsaved signing secrets when the account changes", () => {
    setReadModelAccount(7);
    storeDraft(instance, { ...draftFromConfig(instance, config()), secret: SECRET });
    setReadModelAccount(8);
    expect(storedDraft(instance)).toBeNull();
    setReadModelAccount(undefined);
  });

  it("is clean when nothing would change", () => {
    const saved = config({ mode: "custom", url: "https://a.example/h", has_secret: true });
    const draft = draftFromConfig(instance, saved);
    expect(isDirty(instance, draft, saved)).toBe(false);
    draft.secret = SECRET;
    expect(isDirty(instance, draft, saved)).toBe(true);
  });

  it("keeps a separate draft per project", () => {
    const a: WebhookScope = { kind: "project", projectId: 1 };
    const b: WebhookScope = { kind: "project", projectId: 2 };
    const draft = { ...draftFromConfig(a, config()), mode: "custom" as const, url: "https://a.example" };
    storeDraft(a, draft);
    expect(storedDraft(b)).toBeNull();
    expect(storedDraft(a)?.url).toBe("https://a.example");
    storeDraft(a, null);
    expect(storedDraft(a)).toBeNull();
  });
});
