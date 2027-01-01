// Open issue totals per project, for the chip beside a project's name.
//
// Every list of projects shows the same chip, so they all read this one
// store. Layout refreshes it on navigation and on live issue events.

import { listProjectOpenCounts, onSessionChange, type ProjectOpenCount } from "./api";

let counts = $state.raw<ReadonlyMap<number, ProjectOpenCount>>(new Map());
let loaded = $state(false);
let request = 0;
let loadedAt = 0;

/** The project's open work, or null when it has none or isn't known yet. */
export function openCountOf(projectId: number): ProjectOpenCount | null {
  return counts.get(projectId) ?? null;
}

/** Whether at least one read has succeeded for the current session. */
export function openCountsLoaded(): boolean {
  return loaded;
}

/** Read the totals again. A failed read keeps the last good ones. */
export async function refreshOpenCounts(force = false): Promise<void> {
  if (!force && Date.now() - loadedAt < 15_000) return;
  loadedAt = Date.now();
  const id = ++request;
  const res = await listProjectOpenCounts();
  if (id !== request) return;
  if (res.ok) {
    counts = new Map(res.data.map((row) => [row.project_id, row]));
    loaded = true;
  } else {
    loadedAt = 0;
  }
}

/** Forget another account's totals, and any answer still on its way. */
export function resetOpenCounts(): void {
  request++;
  loadedAt = 0;
  loaded = false;
  counts = new Map();
}

if (typeof window !== "undefined") onSessionChange(resetOpenCounts);
