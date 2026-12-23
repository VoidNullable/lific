import { describe, expect, test } from "bun:test";
import type { Activity } from "../src/lib/api";
import { loadNewer, loadOlder, type FetchPage } from "../src/lib/activityFeed";

const PAGE = 5;
const entry = (id: number) => ({ id }) as Activity;
/** A feed holding entries 1..=newest, newest first. */
const run = (from: number, to: number) => Array.from({ length: from - to + 1 }, (_, i) => entry(from - i));
const ids = (items: Activity[]) => items.map((a) => a.id);

/** Reads whatever the feed holds at the time of the call. */
function server(newest: () => number): FetchPage & { calls: number } {
  const fetchPage = async (offset: number) => {
    fetchPage.calls++;
    const all = run(newest(), 1);
    return { ok: true as const, data: { items: all.slice(offset, offset + PAGE), has_more: all.length > offset + PAGE } };
  };
  fetchPage.calls = 0;
  return fetchPage;
}

describe("paging a growing activity feed", () => {
  test("load more continues from the last entry", async () => {
    expect(await loadOlder(run(20, 16), server(() => 20))).toEqual({ ok: true, items: run(15, 11), hasMore: true });
    expect(await loadOlder(run(8, 4), server(() => 8))).toEqual({ ok: true, items: run(3, 1), hasMore: false });
  });

  test("new entries never repeat or displace older ones", async () => {
    for (const arrived of [1, 3, 5, 12]) {
      const res = await loadOlder(run(20, 16), server(() => 20 + arrived));
      expect(res.ok && res.items[0].id).toBe(15);
      if (res.ok) expect(ids(res.items)).toEqual(ids(run(15, 16 - res.items.length)));
    }
  });

  test("a refresh brings every new entry, however many pages", async () => {
    for (const arrived of [0, 1, 4, 5, 13]) {
      const res = await loadNewer(run(20, 16), server(() => 20 + arrived));
      expect(res).toEqual({ ok: true, items: arrived ? run(20 + arrived, 21) : [] });
    }
  });

  test("entries arriving between two pages of a refresh are not lost", async () => {
    let newest = 27;
    const res = await loadNewer(run(20, 16), server(() => newest++));
    expect(res.ok && ids(res.items)).toEqual(ids(run(27, 21)));
  });

  test("far too many new entries start the feed again without a gap", async () => {
    const fetchPage = server(() => 500);
    const res = await loadNewer(run(20, 16), fetchPage);
    expect(res).toEqual({ ok: true, items: run(500, 471), restart: { hasMore: true } });
    expect(fetchPage.calls).toBe(6);
  });

  test("an empty feed fills from its first page, and a failure changes nothing", async () => {
    expect(await loadNewer([], server(() => 7))).toEqual({ ok: true, items: run(7, 3), restart: { hasMore: true } });
    const down: FetchPage = async () => ({ ok: false, error: "offline" });
    expect(await loadOlder(run(5, 1), down)).toEqual({ ok: false, error: "offline" });
    expect(await loadNewer(run(5, 1), down)).toEqual({ ok: false, error: "offline" });
  });
});
