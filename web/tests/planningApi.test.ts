import { afterEach, beforeEach, describe, expect, test } from "bun:test";

// The typed client must say exactly what the server routes expect: paths,
// methods, bodies and the Idempotency-Key header on the writes the server
// replays. Each call is checked against a recording fetch.

type Call = { url: string; method: string; body: unknown; key: string | null };
let calls: Call[] = [];
let reply: unknown = {};
let status = 200;
let restore: () => void;

beforeEach(() => {
  const fetch = globalThis.fetch, window = globalThis.window, storage = globalThis.localStorage;
  const values = new Map<string, string>();
  Object.assign(globalThis, {
    window: Object.assign(new EventTarget(), { location: { origin: "http://localhost" } }),
    localStorage: {
      getItem: (key: string) => values.get(key) ?? null,
      setItem: (key: string, value: string) => values.set(key, value),
      removeItem: (key: string) => values.delete(key),
    },
  });
  calls = [];
  reply = {};
  status = 200;
  globalThis.fetch = (async (url: string, options: RequestInit = {}) => {
    calls.push({
      url,
      method: options.method ?? "GET",
      body: options.body ? JSON.parse(String(options.body)) : undefined,
      key: new Headers(options.headers).get("Idempotency-Key"),
    });
    return new Response(JSON.stringify(reply), { status, headers: { "Content-Type": "application/json" } });
  }) as typeof fetch;
  restore = () => Object.assign(globalThis, { fetch, window, localStorage: storage });
});
afterEach(() => restore());

const api = () => import("../src/lib/api");

describe("features client", () => {
  test("lists with only the filters given", async () => {
    const { listFeatures } = await api();
    reply = [];
    await listFeatures();
    await listFeatures({ project_id: 4, issue_id: 9, limit: 1 });
    expect(calls.map((c) => c.url)).toEqual(["/api/features", "/api/features?project_id=4&issue_id=9&limit=1"]);
  });

  test("reads, writes and links on the feature routes", async () => {
    const a = await api();
    await a.resolveFeature("PAY-FEAT-3");
    await a.createFeature({ project_id: 1, title: "Refunds", issue_ids: [5] }, { idempotencyKey: "k1" });
    await a.updateFeature(3, { module_id: null });
    await a.linkFeatureIssue(3, 5);
    await a.unlinkFeatureIssue(3, 5);
    await a.linkFeaturePlan(3, 2);
    await a.unlinkFeaturePlan(3, 2);
    await a.deleteFeature(3);
    await a.listFeatureActivity(3, 20);
    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      "GET /api/features/resolve/PAY-FEAT-3",
      "POST /api/features",
      "PUT /api/features/3",
      "POST /api/features/3/issues",
      "DELETE /api/features/3/issues/5",
      "POST /api/features/3/plans",
      "DELETE /api/features/3/plans/2",
      "DELETE /api/features/3",
      "GET /api/features/3/activity?limit=20",
    ]);
    expect(calls[1]).toMatchObject({ body: { project_id: 1, title: "Refunds", issue_ids: [5] }, key: "k1" });
    // null is sent, so the server clears the home Module.
    expect(calls[2].body).toEqual({ module_id: null });
    expect(calls[3].body).toEqual({ issue_id: 5 });
    expect(calls[5].body).toEqual({ plan_id: 2 });
  });
});

describe("milestones client", () => {
  test("scope writes", async () => {
    const a = await api();
    await a.listMilestones({ project_id: 1, status: "active" });
    await a.addMilestoneIssue(1, 11);
    await a.removeMilestoneIssue(1, 6);
    await a.previewMilestonePlan(1, 2);
    await a.addMilestonePlan(1, 2);
    await a.addMilestonePlan(1, 2, [1, 3]);
    await a.removeMilestonePlan(1, 2);
    await a.addMilestoneFeature(1, 4);
    await a.removeMilestoneFeature(1, 4);
    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      "GET /api/milestones?project_id=1&status=active",
      "POST /api/milestones/1/issues",
      "DELETE /api/milestones/1/issues/6",
      "GET /api/milestones/1/plans/2/preview",
      "POST /api/milestones/1/plans",
      "POST /api/milestones/1/plans",
      "DELETE /api/milestones/1/plans/2",
      "POST /api/milestones/1/features",
      "DELETE /api/milestones/1/features/4",
    ]);
    // Without issue_ids the server takes every eligible step Issue; with
    // them, only those. The client must not blur the two.
    expect(calls[4].body).toEqual({ plan_id: 2 });
    expect(calls[5].body).toEqual({ plan_id: 2, issue_ids: [1, 3] });
    // A Feature link never pulls in its backlog unless Issues are named.
    expect(calls[7].body).toEqual({ feature_id: 4, issue_ids: [] });
  });

  test("status moves and results carry the idempotency key", async () => {
    const a = await api();
    await a.activateMilestone(1, { idempotencyKey: "act" });
    await a.completeMilestone(1, { idempotencyKey: "done" });
    await a.cancelMilestone(1);
    await a.recordMilestoneCheckResult(1, 7, { result: "failed", note: "Two credits", url: "https://ci.example/run/63" }, { idempotencyKey: "r1" });
    await a.createMilestoneCheck(1, { title: "Replay 100 times" });
    await a.updateMilestoneCheck(1, 7, { required: false });
    await a.getMilestoneCheck(1, 7);
    await a.deleteMilestoneCheck(1, 7);
    await a.updateMilestone(1, { target_date: null });
    expect(calls.map((c) => `${c.method} ${c.url} ${c.key ?? "-"}`)).toEqual([
      "POST /api/milestones/1/activate act",
      "POST /api/milestones/1/complete done",
      "POST /api/milestones/1/cancel -",
      "POST /api/milestones/1/checks/7/results r1",
      "POST /api/milestones/1/checks -",
      "PUT /api/milestones/1/checks/7 -",
      "GET /api/milestones/1/checks/7 -",
      "DELETE /api/milestones/1/checks/7 -",
      "PUT /api/milestones/1 -",
    ]);
    expect(calls[0].body).toBeUndefined();
    expect(calls[3].body).toEqual({ result: "failed", note: "Two credits", url: "https://ci.example/run/63" });
    expect(calls[8].body).toEqual({ target_date: null });
  });

  test("a refused completion surfaces the server's reason", async () => {
    const { completeMilestone } = await api();
    status = 409;
    reply = { error: "required checks block completion: PAY-MS-1-C1 (failed)" };
    const res = await completeMilestone(1);
    expect(res.ok).toBe(false);
    if (!res.ok) {
      expect(res.status).toBe(409);
      expect(res.error).toContain("PAY-MS-1-C1 (failed)");
    }
  });

  test("fresh idempotency keys differ", async () => {
    const { newIdempotencyKey } = await api();
    expect(newIdempotencyKey()).not.toBe(newIdempotencyKey());
  });
});
