// Does this project use Features or Milestones at all?
//
// The sidebar, the phone navigation and the Issue and Plan cross-links show
// the new record types only once a project has one, in any status. A
// project that never creates either keeps exactly today's navigation and
// pays two `limit=1` reads per session. Everything else (the command
// palette, the "…" menus, direct links) stays available on demand.
//
// One shared answer per project, loaded on first use, deduplicated, and
// refreshed (debounced) when the server says the project changed. A failed
// read is not remembered: the answer stays unknown, which every consumer
// treats as "not in use", and the next `ensurePresence` asks again.

import { listFeatures, listMilestones, onSessionChange } from "../../api";
import { REALTIME_INVALIDATE_EVENT, type RealtimeEvent } from "../../autoRefresh.svelte";
import { onSignedOutChange } from "../../signedOut";
import type { PlanningKind } from "./routes";

export interface Presence {
  /** null while unknown (not loaded yet, or the read failed). */
  features: boolean | null;
  milestones: boolean | null;
}

const UNKNOWN: Presence = Object.freeze({ features: null, milestones: null });
const REFRESH_DEBOUNCE_MS = 800;

class PresenceState {
  byProject = $state<Record<number, Presence>>({});
}

const state = new PresenceState();
const inFlight = new Map<number, Promise<void>>();
const timers = new Map<number, ReturnType<typeof setTimeout>>();
let generation = 0;
let listening = false;

/** The current answer for a project (reactive). Unknown until loaded. */
export function presenceOf(projectId: number | null | undefined): Presence {
  if (projectId == null) return UNKNOWN;
  return state.byProject[projectId] ?? UNKNOWN;
}

/** True only once a record of this kind is known to exist. */
export function inUse(projectId: number | null | undefined, kind: PlanningKind): boolean {
  const p = presenceOf(projectId);
  return (kind === "feature" ? p.features : p.milestones) === true;
}

/** True once either kind is known to exist. */
export function planningInUse(projectId: number | null | undefined): boolean {
  const p = presenceOf(projectId);
  return p.features === true || p.milestones === true;
}

/** Load the answer once. Safe to call from effects on every render. */
export function ensurePresence(projectId: number): Promise<void> {
  listen();
  if (state.byProject[projectId]) return Promise.resolve();
  return load(projectId);
}

/** Ask again now, for example after deleting the last record. */
export function refreshPresence(projectId: number): Promise<void> {
  listen();
  return load(projectId);
}

/** Record that one now exists, so navigation shows it without a read. */
export function markPresent(projectId: number, kind: PlanningKind): void {
  const current = state.byProject[projectId] ?? { features: null, milestones: null };
  state.byProject[projectId] =
    kind === "feature" ? { ...current, features: true } : { ...current, milestones: true };
}

function load(projectId: number): Promise<void> {
  const pending = inFlight.get(projectId);
  if (pending) return pending;
  const gen = generation;
  const run = (async () => {
    const [features, milestones] = await Promise.all([
      listFeatures({ project_id: projectId, limit: 1 }),
      listMilestones({ project_id: projectId, limit: 1 }),
    ]);
    if (gen !== generation) return;
    const previous = state.byProject[projectId];
    const next: Presence = {
      features: features.ok ? features.data.length > 0 : (previous?.features ?? null),
      milestones: milestones.ok ? milestones.data.length > 0 : (previous?.milestones ?? null),
    };
    if (next.features !== null || next.milestones !== null || previous) {
      state.byProject[projectId] = next;
    }
  })().finally(() => {
    if (inFlight.get(projectId) === run) inFlight.delete(projectId);
  });
  inFlight.set(projectId, run);
  return run;
}

function scheduleRefresh(projectId: number) {
  const existing = timers.get(projectId);
  if (existing) clearTimeout(existing);
  timers.set(
    projectId,
    setTimeout(() => {
      timers.delete(projectId);
      void load(projectId);
    }, REFRESH_DEBOUNCE_MS),
  );
}

function onRealtime(event: Event) {
  const detail = (event as CustomEvent<RealtimeEvent>).detail;
  if (!detail) return;
  if (detail.type === "resync.required") {
    for (const id of Object.keys(state.byProject)) scheduleRefresh(Number(id));
    return;
  }
  // Every Feature and Milestone write sends project.updated for its project.
  if (detail.type === "project.updated" && typeof detail.project_id === "number") {
    if (state.byProject[detail.project_id]) scheduleRefresh(detail.project_id);
  }
}

function listen() {
  if (listening || typeof window === "undefined") return;
  listening = true;
  window.addEventListener(REALTIME_INVALIDATE_EVENT, onRealtime);
}

/** Forget everything: another reader is asking now. */
export function resetPresence(): void {
  generation += 1;
  for (const timer of timers.values()) clearTimeout(timer);
  timers.clear();
  inFlight.clear();
  state.byProject = {};
}

if (typeof window !== "undefined") {
  onSignedOutChange(resetPresence);
  onSessionChange(resetPresence);
}
