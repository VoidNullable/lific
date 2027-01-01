import { afterAll, afterEach, beforeAll, describe, expect, test } from "bun:test";
import { createServer, type ViteDevServer } from "vite";
import type { Issue } from "../src/lib/api";
import type { ChangesPage, IndexSnapshot, IssueRow } from "../src/lib/sync/types";

type ReadModelMod = typeof import("../src/lib/sync/readModel.svelte");
type AccountMod = typeof import("../src/lib/sync/account");
type AdaptMod = typeof import("../src/lib/sync/adapt");
type PersistenceMod = typeof import("../src/lib/sync/persistence");
type SeenMod = typeof import("../src/lib/seenStore");

let vite: ViteDevServer | undefined;
let readModel: ReadModelMod;
let account: AccountMod;
let adapt: AdaptMod;
let persistence: PersistenceMod;
let seenStore: SeenMod;

const originalFetch = globalThis.fetch;
let originalWindow: PropertyDescriptor | undefined;
let originalDocument: PropertyDescriptor | undefined;
let originalLocalStorage: PropertyDescriptor | undefined;
let globalsStubbed = false;

function restoreGlobal(
  key: "window" | "document" | "localStorage",
  descriptor: PropertyDescriptor | undefined,
) {
  if (descriptor) Object.defineProperty(globalThis, key, descriptor);
  else Reflect.deleteProperty(globalThis, key);
}

beforeAll(async () => {
  originalWindow = Object.getOwnPropertyDescriptor(globalThis, "window");
  originalDocument = Object.getOwnPropertyDescriptor(globalThis, "document");
  originalLocalStorage = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  globalsStubbed = true;

  Object.defineProperty(globalThis, "window", {
    configurable: true,
    writable: true,
    value: {
      location: { origin: "http://localhost", hash: "", pathname: "/LIFIC/issues", search: "" },
      addEventListener: () => {},
      removeEventListener: () => {},
    },
  });
  Object.defineProperty(globalThis, "document", {
    configurable: true,
    writable: true,
    value: {
      hidden: false,
      addEventListener: () => {},
      removeEventListener: () => {},
    },
  });
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    writable: true,
    value: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
  });

  vite = await createServer({
    server: { middlewareMode: true, watch: null, hmr: false },
    appType: "custom",
    optimizeDeps: { noDiscovery: true, exclude: ["svelte"] },
  });
  readModel = (await vite.ssrLoadModule("/src/lib/sync/readModel.svelte.ts")) as ReadModelMod;
  account = (await vite.ssrLoadModule("/src/lib/sync/account.ts")) as AccountMod;
  adapt = (await vite.ssrLoadModule("/src/lib/sync/adapt.ts")) as AdaptMod;
  persistence = (await vite.ssrLoadModule("/src/lib/sync/persistence.ts")) as PersistenceMod;
  seenStore = (await vite.ssrLoadModule("/src/lib/seenStore.ts")) as SeenMod;
}, 60_000);

afterAll(async () => {
  try {
    await vite?.close();
  } finally {
    if (globalsStubbed) {
      restoreGlobal("window", originalWindow);
      restoreGlobal("document", originalDocument);
      restoreGlobal("localStorage", originalLocalStorage);
      globalsStubbed = false;
    }
  }
});

afterEach(() => {
  globalThis.fetch = originalFetch;
  // Reset account to dispose all cached models between tests.
  account.setReadModelAccount(undefined);
  account.setReadModelAccount(1);
});

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function makeRow(overrides: Partial<IssueRow> = {}): IssueRow {
  return {
    kind: "issue",
    seq: 10,
    deleted: false,
    id: 1,
    identifier: "LIFIC-1",
    title: "Existing issue",
    status: "backlog",
    priority: "none",
    module_id: null,
    sort_order: 0,
    start_date: null,
    target_date: null,
    created_at: "2026-12-30 01:00:00",
    updated_at: "2026-12-30 01:00:00",
    preview: "",
    labels: [],
    needs_human: false,
    ...overrides,
  };
}

function makeIssue(overrides: Partial<Issue> = {}): Issue {
  return {
    id: 2,
    project_id: 7,
    sequence: 2,
    identifier: "LIFIC-2",
    title: "Created via Create & Open",
    description: "\n  First non-empty line\nSecond line",
    status: "todo",
    priority: "high",
    module_id: 3,
    sort_order: 0,
    start_date: null,
    target_date: null,
    created_at: "2026-12-30 02:00:00",
    updated_at: "2026-12-30 02:00:00",
    labels: ["bug"],
    needs_human: false,
    seq: 12,
    ...overrides,
  };
}

describe("sync adapt toIssueRow & previewOf", () => {
  test("extracts first non-empty trimmed line capped at 200 code points", () => {
    expect(adapt.previewOf("")).toBe("");
    expect(adapt.previewOf("   \n\t\r\n  Hello world  \nNext")).toBe("Hello world");
    const emojis = "🎉".repeat(250);
    const preview = adapt.previewOf(emojis);
    expect(Array.from(preview).length).toBe(200);
  });

  test("builds a validSnapshot-compatible provisional IssueRow with seq 0", () => {
    const issue = makeIssue({
      assignees: [{ user_id: 5, username: "dave" }],
      waits: [{
        id: 9,
        issue_id: 2,
        kind: "date",
        earliest: "2026-12-31",
        latest: "2026-12-31",
        note: "",
        state: "holding",
        created_at: "2026-12-30 02:00:00",
      }],
    });
    const row = adapt.toIssueRow(issue);
    expect(row.seq).toBe(0);
    expect(row.preview).toBe("First non-empty line");
    expect(row.labels).toEqual(["bug"]);
    expect(row.assignees).toEqual([{ user_id: 5, username: "dave" }]);
    expect(row.waits?.length).toBe(1);

    const snapshot = {
      version: 1,
      database_id: "db-1",
      cursor: 10,
      issues: [row],
      pages: [],
    };
    expect(persistence.validSnapshot(snapshot)).toBe(true);
  });
});

describe("ProjectReadModel Create & Open -> Back sync", () => {
  test("immediately surfaces newly created issues on warm models without advancing cursor, then reconciles via no-store /changes", async () => {
    account.setReadModelAccount(1);
    const scope = account.readModelScope();

    const requests: { url: string; cache: RequestCache | undefined }[] = [];
    let changesReply: ChangesPage = {
      database_id: "db-1",
      reset: false,
      changes: [],
      cursor: 10,
      has_more: false,
    };

    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
      requests.push({ url, cache: init?.cache });
      if (url.includes("/api/projects/7/index")) {
        const snap: IndexSnapshot = {
          database_id: "db-1",
          cursor: 10,
          issues: [makeRow({ id: 1, identifier: "LIFIC-1", seq: 10 })],
          pages: [],
        };
        return jsonResponse(snap);
      }
      if (url.includes("/api/projects/7/changes")) {
        return jsonResponse(changesReply);
      }
      throw new Error(`Unexpected fetch: ${url}`);
    }) as typeof fetch;

    // 1. Cold start IssueList for project 7.
    const model = readModel.ensureProjectModel(7);
    await model.bootstrap();
    expect(model.status).toBe("ready");
    expect(model.cursor).toBe(10);
    expect(model.issueList.map((r) => r.identifier)).toEqual(["LIFIC-1"]);

    // Verify /index used cache: "no-store".
    expect(requests[0]).toEqual({ url: "/api/projects/7/index", cache: "no-store" });

    // 2. Simulate "Create & Open": POST /api/issues returned LIFIC-2 (seq 12),
    // while another concurrent write (LIFIC-99, seq 11) also landed on the server.
    const created = makeIssue({ id: 2, identifier: "LIFIC-2", seq: 12 });
    readModel.acknowledgeCreatedIssue(created, scope);

    // Immediately visible in warm model on frame 0 (even before /changes runs),
    // and cursor stays at 10 so concurrent seq 11 cannot be skipped.
    expect(model.issueList.map((r) => r.identifier)).toEqual(["LIFIC-1", "LIFIC-2"]);
    expect(model.issues.get(2)?.seq).toBe(0);
    expect(model.cursor).toBe(10);

    // Unmount pruneSeen keeps the newly created issue's seen mark.
    const seen = seenStore.withSeen({ "1": "2026-12-30 01:00:00" }, created);
    const pruned = seenStore.pruneSeen(seen, model.issueList);
    expect(pruned["2"]).toBe(created.updated_at);

    // 3. Reconcile pull fetches /changes?since=10 with cache: "no-store" and
    // upgrades the provisional row (seq 0 -> seq 12) plus any concurrent writes.
    changesReply = {
      database_id: "db-1",
      reset: false,
      changes: [
        makeRow({ id: 99, identifier: "LIFIC-99", title: "Concurrent", seq: 11 }),
        makeRow({
          id: 2,
          identifier: "LIFIC-2",
          title: "Created via Create & Open",
          status: "todo",
          priority: "high",
          module_id: 3,
          labels: ["bug"],
          preview: "First non-empty line",
          seq: 12,
        }),
      ],
      cursor: 12,
      has_more: false,
    };

    await model.pull();
    const changesReqs = requests.filter((r) => r.url.includes("/changes"));
    expect(changesReqs.length).toBe(1);
    expect(changesReqs[0]).toEqual({
      url: "/api/projects/7/changes?since=10",
      cache: "no-store",
    });
    expect(model.cursor).toBe(12);
    expect(model.issues.get(2)?.seq).toBe(12);
    expect(model.issues.get(99)?.identifier).toBe("LIFIC-99");

    // 4. A second Create & Open right after returning via Back also lands immediately.
    const second = makeIssue({ id: 3, identifier: "LIFIC-3", title: "Second issue", seq: 13 });
    readModel.acknowledgeCreatedIssue(second, scope);
    expect(model.issueList.map((r) => r.identifier)).toEqual(["LIFIC-1", "LIFIC-2", "LIFIC-99", "LIFIC-3"]);
    expect(model.cursor).toBe(12);
  });

  test("does not downgrade a row already synced from /changes, nor populate cold/wrong-scope models", async () => {
    account.setReadModelAccount(1);
    const scope = account.readModelScope();

    // No model exists yet: acknowledgeCreatedIssue must not create a cold model.
    const created = makeIssue({ id: 2, project_id: 8, identifier: "LIFIC-2", seq: 12 });
    readModel.acknowledgeCreatedIssue(created, scope);
    expect(readModel.peekProjectModel(8)).toBeNull();

    // Cold model exists: acknowledgeCreated must keep coldStart true.
    const cold = readModel.getProjectModel(8);
    expect(cold.status).toBe("cold");
    readModel.acknowledgeCreatedIssue(created, scope);
    expect(cold.issues.size).toBe(0);
    expect(cold.coldStart).toBe(true);

    // Bootstrap model so it is ready with LIFIC-2 already at seq 12.
    globalThis.fetch = (async (input: RequestInfo | URL) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
      if (url.includes("/index")) {
        return jsonResponse({
          database_id: "db-1",
          cursor: 12,
          issues: [makeRow({ id: 2, identifier: "LIFIC-2", title: "Authoritative", seq: 12 })],
          pages: [],
        });
      }
      return jsonResponse({ database_id: "db-1", reset: false, changes: [], cursor: 12, has_more: false });
    }) as typeof fetch;

    await cold.bootstrap();
    expect(cold.status).toBe("ready");

    // Late acknowledgeCreatedIssue must not overwrite seq 12 with seq 0.
    readModel.acknowledgeCreatedIssue(
      makeIssue({ id: 2, project_id: 8, identifier: "LIFIC-2", title: "Stale", seq: 12 }),
      scope,
    );
    expect(cold.issues.get(2)?.seq).toBe(12);
    expect(cold.issues.get(2)?.title).toBe("Authoritative");

    // Wrong expectedScope is ignored.
    readModel.acknowledgeCreatedIssue(
      makeIssue({ id: 5, project_id: 8, identifier: "LIFIC-5", seq: 13 }),
      "private:999:",
    );
    expect(cold.issues.has(5)).toBe(false);

    // An issue whose creation seq is already behind the cursor (e.g. synced
    // and deleted or moved before the create response arrived) is not
    // resurrected as a ghost row.
    readModel.acknowledgeCreatedIssue(
      makeIssue({ id: 6, project_id: 8, identifier: "LIFIC-6", seq: 12 }),
      scope,
    );
    expect(cold.issues.has(6)).toBe(false);
  });

  test("immediate pull clears a pending debounced schedulePull timer", async () => {
    account.setReadModelAccount(1);
    let changesCalls = 0;

    globalThis.fetch = (async (input: RequestInfo | URL) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
      if (url.includes("/index")) {
        return jsonResponse({ database_id: "db-1", cursor: 5, issues: [], pages: [] });
      }
      if (url.includes("/changes")) {
        changesCalls++;
        return jsonResponse({ database_id: "db-1", reset: false, changes: [], cursor: 5, has_more: false });
      }
      throw new Error(`Unexpected fetch: ${url}`);
    }) as typeof fetch;

    const model = readModel.ensureProjectModel(9);
    await model.bootstrap();
    // bootstrap() schedules a debounced pull (150ms); calling pull() right away
    // should supersede it so only one /changes request fires.
    await model.pull();
    await new Promise((r) => setTimeout(r, 220));
    expect(changesCalls).toBe(1);
  });
});
