import { afterAll, afterEach, beforeAll, describe, expect, test } from "bun:test";
import { createServer, type ViteDevServer } from "vite";

Object.assign(globalThis, {
  window: {
    location: { origin: "http://localhost", hash: "", pathname: "/PAY/overview", search: "" },
    addEventListener: () => {},
    removeEventListener: () => {},
  },
  localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
});

type Mod = typeof import("../src/lib/dock/planning.svelte");
type Role = typeof import("../src/lib/projectRole.svelte");

let vite: ViteDevServer;
let mod: Mod;
let role: Role["projectRole"];
const originalFetch = globalThis.fetch;

beforeAll(async () => {
  // Only SSR transforms are needed here. Don't launch a browser dependency
  // build that can outlive the isolated test's Vite server.
  vite = await createServer({
    server: { middlewareMode: true, watch: null, hmr: false },
    appType: "custom",
    optimizeDeps: { noDiscovery: true, exclude: ["svelte"] },
  });
  mod = await vite.ssrLoadModule("/src/lib/dock/planning.svelte.ts") as Mod;
  ({ projectRole: role } = await vite.ssrLoadModule("/src/lib/projectRole.svelte.ts") as Role);
}, 60_000);

afterAll(async () => {
  await vite.close();
});

afterEach(() => {
  globalThis.fetch = originalFetch;
  role.projectId = null;
  role.known = false;
  role.role = null;
  role.isAdmin = false;
});

const project = { id: 7, identifier: "PAY" };
const counts = (n: Partial<Record<"plans" | "modules" | "features" | "milestones", number>> = {}) => ({
  plans: 0, modules: 0, features: 0, milestones: 0, ...n,
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

function harness() {
  const reads: ReturnType<typeof deferred<any>>[] = [];
  let refresh: (() => Promise<void>) | null = null;
  let audience: (() => void) | null = null;
  let session = "session:1";
  const created: string[] = [];
  const deps = {
    readCounts: () => {
      const d = deferred<any>();
      reads.push(d);
      return d.promise;
    },
    watch: (_id: number, r: () => Promise<void>) => {
      refresh = r;
      return () => (refresh = null);
    },
    onAudienceChange: (l: () => void) => {
      audience = l;
      return () => (audience = null);
    },
    session: () => session,
    signedOutNow: () => false,
    createRecord: async (_p: unknown, slug: string, name: string) => {
      created.push(`${slug}:${name}`);
      return { ok: true as const, path: `/PAY/${slug}/1` };
    },
  };
  return {
    deps,
    reads,
    created,
    refresh: () => refresh?.(),
    swapAccount: () => {
      session = "session:2";
      audience?.();
    },
  };
}

const tick = () => new Promise((r) => setTimeout(r, 0));

function editor() {
  role.projectId = 7;
  role.known = true;
  role.role = "maintainer";
}

describe("counts", () => {
  test("stay unknown until a read succeeds, then fill in", async () => {
    const h = harness();
    const p = new mod.DockPlanning(project, false, h.deps);
    const stop = p.connect();
    expect(p.counts).toBeNull();
    expect(p.loading).toBe(true);
    h.reads[0].resolve({ ok: true, data: counts({ plans: 2 }) });
    await tick();
    expect(p.counts).toEqual(counts({ plans: 2 }));
    expect(p.loading).toBe(false);
    stop();
  });

  test("a failed first read stays unknown with an error, and retry recovers", async () => {
    const h = harness();
    const p = new mod.DockPlanning(project, false, h.deps);
    const stop = p.connect();
    h.reads[0].resolve({ ok: false, error: "offline", status: null });
    await tick();
    expect(p.counts).toBeNull();
    expect(p.error).toBe("offline");
    p.retry();
    h.reads[1].resolve({ ok: true, data: counts({ features: 1 }) });
    await tick();
    expect(p.counts?.features).toBe(1);
    expect(p.error).toBe("");
    stop();
  });

  test("an answer arriving after disconnect is dropped, and retry does nothing", async () => {
    const h = harness();
    const p = new mod.DockPlanning(project, false, h.deps);
    const stop = p.connect();
    stop();
    h.reads[0].resolve({ ok: true, data: counts({ plans: 9 }) });
    await tick();
    expect(p.counts).toBeNull();
    p.retry();
    expect(h.reads.length).toBe(1);
  });

  test("a realtime refresh lights a row, and an older answer cannot overwrite it", async () => {
    const h = harness();
    const p = new mod.DockPlanning(project, false, h.deps);
    const stop = p.connect();
    void h.refresh();
    h.reads[1].resolve({ ok: true, data: counts({ milestones: 1 }) });
    await tick();
    h.reads[0].resolve({ ok: true, data: counts() });
    await tick();
    expect(p.counts?.milestones).toBe(1);
    stop();
  });

  test("another account clears the counts and drops the old account's answer", async () => {
    const h = harness();
    const p = new mod.DockPlanning(project, false, h.deps);
    const stop = p.connect();
    h.reads[0].resolve({ ok: true, data: counts({ plans: 3 }) });
    await tick();
    h.swapAccount();
    expect(p.counts).toBeNull();
    h.reads[1].resolve({ ok: true, data: counts() });
    await tick();
    expect(p.counts).toEqual(counts());
    stop();
  });

  test("losing access forgets numbers already shown", async () => {
    const h = harness();
    const p = new mod.DockPlanning(project, false, h.deps);
    const stop = p.connect();
    h.reads[0].resolve({ ok: true, data: counts({ plans: 3 }) });
    await tick();
    void h.refresh();
    h.reads[1].resolve({ ok: false, error: "Forbidden", status: 403 });
    await tick();
    expect(p.counts).toBeNull();
    stop();
  });
});

describe("create", () => {
  test("needs a confirmed editor role on this very project", () => {
    const h = harness();
    const p = new mod.DockPlanning(project, false, h.deps);
    expect(p.canCreate).toBe(false); // role unknown
    role.projectId = 7;
    role.known = false; // fail-open elsewhere, closed here
    expect(p.canCreate).toBe(false);
    editor();
    expect(p.canCreate).toBe(true);
    role.projectId = 8;
    expect(p.canCreate).toBe(false);
    editor();
    role.role = "viewer";
    expect(p.canCreate).toBe(false);
    role.role = null; // signed in, not a member of a published project
    expect(p.canCreate).toBe(false);
    editor();
    expect(new mod.DockPlanning(project, true, h.deps).canCreate).toBe(false);
  });

  test("refuses without writing when not allowed or unnamed", async () => {
    const h = harness();
    const p = new mod.DockPlanning(project, false, h.deps);
    expect((await p.create("plans", "Refunds")).ok).toBe(false);
    editor();
    expect((await p.create("plans", "   ")).ok).toBe(false);
    expect(h.created).toEqual([]);
  });

  test("creates, counts it at once and returns the record's path", async () => {
    const h = harness();
    editor();
    const p = new mod.DockPlanning(project, false, h.deps);
    const stop = p.connect();
    h.reads[0].resolve({ ok: true, data: counts() });
    await tick();
    const res = await p.create("modules", "  Billing ");
    expect(res).toEqual({ ok: true, path: "/PAY/modules/1" });
    expect(h.created).toEqual(["modules:Billing"]);
    expect(p.counts?.modules).toBe(1);
    expect(h.reads.length).toBe(2);
    stop();
  });

  test("default writers hit each kind's endpoint and build its route", async () => {
    editor();
    const calls: string[] = [];
    globalThis.fetch = (async (url: string, init?: RequestInit) => {
      calls.push(`${init?.method ?? "GET"} ${url} ${init?.body ?? ""}`);
      const body = url.endsWith("/plans") ? { id: 41 }
        : url.endsWith("/modules") ? { id: 5 }
        : url.endsWith("/features") ? { identifier: "PAY-FEAT-2" }
        : { identifier: "PAY-MS-3" };
      return new Response(JSON.stringify(body), { status: 200 });
    }) as typeof fetch;
    const p = new mod.DockPlanning(project, false, { signedOutNow: () => false });
    expect(await p.create("plans", "Launch")).toEqual({ ok: true, path: "/PAY/plans/41" });
    expect(await p.create("modules", "Billing")).toEqual({ ok: true, path: "/PAY/modules/5" });
    expect(await p.create("features", "Refunds")).toEqual({ ok: true, path: "/PAY/features/PAY-FEAT-2" });
    expect(await p.create("milestones", "Pilot")).toEqual({ ok: true, path: "/PAY/milestones/PAY-MS-3" });
    expect(calls[1]).toContain('"status":"active"');
  });
});

test("only this project's updates and global resyncs refresh", () => {
  expect(mod.planningEventMatters({ type: "project.updated", project_id: 7 }, 7)).toBe(true);
  expect(mod.planningEventMatters({ type: "sync_required", project_id: 7 }, 7)).toBe(true);
  expect(mod.planningEventMatters({ type: "resync.required" }, 7)).toBe(true);
  expect(mod.planningEventMatters({ type: "project.updated", project_id: 8 }, 7)).toBe(false);
  expect(mod.planningEventMatters({ type: "issue.created", project_id: 7, issue_id: 1 }, 7)).toBe(false);
});

test("incomplete count answers are not treated as zero", () => {
  expect(mod.normalizeCounts({ plans: 1, modules: 0, features: 2 })).toBeNull();
  expect(mod.normalizeCounts({ plans: 1, modules: 0, features: 2, milestones: 0 })).toEqual(counts({ plans: 1, features: 2 }));
});
