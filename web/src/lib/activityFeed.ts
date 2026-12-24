// Paging for a newest-first activity feed that grows while it is read.
//
// The server pages by offset, and every new entry pushes the older ones down.
// Both functions keep the loaded entries an unbroken run of the feed: they
// add only entries older than the last one or newer than the first, and keep
// asking until the new page meets what is already loaded.

import type { Activity, ActivityFeed } from "./api";

export type FetchPage = (offset: number) => Promise<{ ok: true; data: ActivityFeed } | { ok: false; error: string }>;

/** A refresh that would need more pages than this starts the feed again. */
const MAX_REFRESH_PAGES = 6;

export type Older = { ok: true; items: Activity[]; hasMore: boolean } | { ok: false; error: string };

/** The next entries older than everything in `items`. */
export async function loadOlder(items: Activity[], fetchPage: FetchPage): Promise<Older> {
  const last = items.at(-1)?.id ?? Infinity;
  let offset = items.length;
  for (;;) {
    const res = await fetchPage(offset);
    if (!res.ok) return res;
    const older = res.data.items.filter((a) => a.id < last);
    if (older.length > 0 || !res.data.has_more || res.data.items.length === 0) {
      return { ok: true, items: older, hasMore: res.data.has_more };
    }
    offset += res.data.items.length;
  }
}

export type Newer =
  /** Entries to put in front of the loaded ones. */
  | { ok: true; items: Activity[]; restart?: undefined }
  /** Too much has happened, or nothing was loaded: show these instead. */
  | { ok: true; items: Activity[]; restart: { hasMore: boolean } }
  | { ok: false; error: string };

/** Everything newer than `items`. */
export async function loadNewer(items: Activity[], fetchPage: FetchPage): Promise<Newer> {
  const first = items[0]?.id;
  const found = new Map<number, Activity>();
  let offset = 0;
  for (let page = 0; ; page++) {
    const res = await fetchPage(offset);
    if (!res.ok) return res;
    for (const a of res.data.items) found.set(a.id, a);
    const all = [...found.values()].sort((a, b) => b.id - a.id);
    if (first === undefined) return { ok: true, items: all, restart: { hasMore: res.data.has_more } };
    if (all.some((a) => a.id <= first) || !res.data.has_more) {
      return { ok: true, items: all.filter((a) => a.id > first) };
    }
    if (page + 1 >= MAX_REFRESH_PAGES) return { ok: true, items: all, restart: { hasMore: true } };
    offset += res.data.items.length;
  }
}
