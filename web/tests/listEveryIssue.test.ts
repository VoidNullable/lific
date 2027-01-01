import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import type { Issue } from "../src/lib/api";

function makeIssue(id: number): Issue {
  return {
    id,
    project_id: 1,
    sequence: id,
    identifier: `P-${id}`,
    title: `Issue ${id}`,
    description: "",
    status: "todo",
    priority: "medium",
    module_id: null,
    sort_order: 0,
    start_date: null,
    target_date: null,
    created_at: "2026-01-01 00:00:00",
    updated_at: "2026-01-01 00:00:00",
    labels: [],
  };
}

let urls: string[] = [];
let pages: Array<{ status: number; body: unknown }> = [];
let restore: () => void;

beforeEach(() => {
  const fetch = globalThis.fetch;
  const window = globalThis.window;
  const storage = globalThis.localStorage;
  const values = new Map<string, string>();
  Object.assign(globalThis, {
    window: Object.assign(new EventTarget(), { location: { origin: "http://localhost" } }),
    localStorage: {
      getItem: (key: string) => values.get(key) ?? null,
      setItem: (key: string, value: string) => values.set(key, value),
      removeItem: (key: string) => values.delete(key),
    },
  });
  urls = [];
  pages = [];
  globalThis.fetch = (async (url: string) => {
    urls.push(url);
    const next = pages.shift() ?? { status: 200, body: [] };
    return new Response(JSON.stringify(next.body), {
      status: next.status,
      headers: { "Content-Type": "application/json" },
    });
  }) as typeof fetch;
  restore = () => Object.assign(globalThis, { fetch, window, localStorage: storage });
});

afterEach(() => restore());

const api = () => import("../src/lib/api");

describe("listEveryIssue", () => {
  test("reads full pages until a short page and deduplicates by id", async () => {
    const { listEveryIssue } = await api();
    const firstPage = Array.from({ length: 500 }, (_, i) => makeIssue(i + 1));
    const secondPage = [makeIssue(500), makeIssue(501), makeIssue(502)];
    pages = [
      { status: 200, body: firstPage },
      { status: 200, body: secondPage },
    ];

    const res = await listEveryIssue({ status: "todo" });
    expect(res.ok).toBe(true);
    if (res.ok) {
      expect(res.data).toHaveLength(502);
      expect(res.data[0].id).toBe(1);
      expect(res.data[501].id).toBe(502);
    }
    expect(urls).toEqual([
      "/api/issues?status=todo&order_by=created&order=asc&limit=500&offset=0",
      "/api/issues?status=todo&order_by=created&order=asc&limit=500&offset=500",
    ]);
  });

  test("stops after an empty page on an exact multiple of 500", async () => {
    const { listEveryIssue } = await api();
    const firstPage = Array.from({ length: 500 }, (_, i) => makeIssue(i + 1));
    pages = [
      { status: 200, body: firstPage },
      { status: 200, body: [] },
    ];

    const res = await listEveryIssue({ status: "active" });
    expect(res.ok).toBe(true);
    if (res.ok) expect(res.data).toHaveLength(500);
    expect(urls).toHaveLength(2);
  });

  test("propagates an error returned on a subsequent page", async () => {
    const { listEveryIssue } = await api();
    const firstPage = Array.from({ length: 500 }, (_, i) => makeIssue(i + 1));
    pages = [
      { status: 200, body: firstPage },
      { status: 500, body: { error: "database busy" } },
    ];

    const res = await listEveryIssue({ status: "backlog" });
    expect(res.ok).toBe(false);
    if (!res.ok) expect(res.error).toContain("database busy");
  });
});
