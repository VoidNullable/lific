// The Planning flyout's data: how many Plans, Modules, Features and
// Milestones a project has, and whether this reader may make the first one.
//
// One instance per open flyout (the flyout is keyed per section and
// project). `connect()` starts reading and watching and returns its cleanup,
// so the flyout wires it in one `$effect`. Counts stay `null` until a read
// succeeds: an unknown count is never shown as an empty kind, so the menu
// never offers "+" for something that may already exist.
//
// Every write to any of the four kinds sends `project.updated` for its
// project (src/api/resources.rs, plans.rs, features.rs, milestones.rs and
// the MCP tools), so that event, plus `sync_required` for the project and a
// global `resync.required`, refreshes the counts. A row lights up in place
// when someone else creates its first record.

import {
  createModule,
  createPlan,
  getPlanningCounts,
  onSessionChange,
  sessionKey,
  type Project,
  type RequestResult,
} from "../api";
import { startAutoRefresh, type RealtimeEvent } from "../autoRefresh.svelte";
import { createFeatureNamed, createMilestoneNamed } from "../planning/shared/create";
import { projectRole } from "../projectRole.svelte";
import { isSignedOut, onSignedOutChange } from "../signedOut";
import type { PlanningSlug } from "./views";

export type PlanningCountMap = Record<PlanningSlug, number>;

export type PlanningCreateResult = { ok: true; path: string } | { ok: false; error: string };

type DockProject = Pick<Project, "id" | "identifier">;

/** What the class talks to. Injectable so tests need no server. */
export interface DockPlanningDeps {
  readCounts: (projectId: number) => Promise<RequestResult<PlanningCountMap>>;
  createRecord: (project: DockProject, slug: PlanningSlug, name: string) => Promise<PlanningCreateResult>;
  watch: (projectId: number, refresh: () => Promise<void>) => () => void;
  onAudienceChange: (listener: () => void) => () => void;
  session: () => string | null;
  signedOutNow: () => boolean;
}

const SLUGS: readonly PlanningSlug[] = ["plans", "modules", "features", "milestones"];

/** Does this realtime event change what the counts for `projectId` say? */
export function planningEventMatters(event: RealtimeEvent, projectId: number): boolean {
  if (event.type === "resync.required") return true;
  return (
    (event.type === "project.updated" || event.type === "sync_required") &&
    event.project_id === projectId
  );
}

/** A server answer as a complete map, or null when any count is missing. */
export function normalizeCounts(data: unknown): PlanningCountMap | null {
  if (!data || typeof data !== "object") return null;
  const source = data as Record<string, unknown>;
  const out = {} as PlanningCountMap;
  for (const slug of SLUGS) {
    const n = source[slug];
    if (typeof n !== "number" || !Number.isSafeInteger(n) || n < 0) return null;
    out[slug] = n;
  }
  return out;
}

/** Plus and the first-create form only for a confirmed editor of this very
 *  project. Unknown or failed roles fail closed here, unlike other gates:
 *  the plus is an offer to write, not a control on a record already shown. */
export function canCreateIn(
  projectId: number,
  signedOut: boolean,
  role: { known: boolean; projectId: number | null; canEdit: boolean },
): boolean {
  return !signedOut && role.known && role.projectId === projectId && role.canEdit;
}

async function createRecord(project: DockProject, slug: PlanningSlug, name: string): Promise<PlanningCreateResult> {
  switch (slug) {
    case "plans": {
      const res = await createPlan({ project_id: project.id, title: name });
      return res.ok ? { ok: true, path: `/${project.identifier}/plans/${res.data.id}` } : { ok: false, error: res.error };
    }
    case "modules": {
      const res = await createModule({ project_id: project.id, name, status: "active" });
      return res.ok ? { ok: true, path: `/${project.identifier}/modules/${res.data.id}` } : { ok: false, error: res.error };
    }
    case "features": {
      const res = await createFeatureNamed(project, name);
      return res.ok && res.route ? { ok: true, path: res.route } : { ok: false, error: res.ok ? "Created, but no link came back." : res.error };
    }
    case "milestones": {
      const res = await createMilestoneNamed(project, name);
      return res.ok && res.route ? { ok: true, path: res.route } : { ok: false, error: res.ok ? "Created, but no link came back." : res.error };
    }
  }
}

const defaultDeps: DockPlanningDeps = {
  readCounts: async (projectId) => {
    const res = await getPlanningCounts(projectId);
    if (!res.ok) return res;
    const counts = normalizeCounts(res.data);
    return counts ? { ok: true, data: counts } : { ok: false, error: "The counts came back incomplete.", status: null };
  },
  createRecord,
  watch: (projectId, refresh) =>
    startAutoRefresh({
      refresh,
      shouldRefresh: (event) => planningEventMatters(event, projectId),
      realtimeDebounceMs: 200,
      realtimeMaxWaitMs: 1500,
    }),
  onAudienceChange: (listener) => {
    const offSignedOut = onSignedOutChange(listener);
    const offSession = typeof window === "undefined" ? () => {} : onSessionChange(listener);
    return () => {
      offSignedOut();
      offSession();
    };
  },
  session: sessionKey,
  signedOutNow: isSignedOut,
};

const NOUN: Record<PlanningSlug, string> = {
  plans: "plan",
  modules: "module",
  features: "feature",
  milestones: "milestone",
};

export class DockPlanning {
  /** Null while unknown: not read yet, or every read so far failed. */
  counts = $state<PlanningCountMap | null>(null);
  /** The last read's failure, shown with a retry when there are no counts. */
  error = $state("");
  loading = $state(false);

  readonly #project: DockProject;
  readonly #signedOut: boolean;
  readonly #deps: DockPlanningDeps;
  /** Bumped by every read, disconnect and audience change, so an answer
   *  that arrives after any of them is dropped instead of written. */
  #generation = 0;
  #connections = 0;
  /** The live connection's number, or null while nothing is watching. */
  #live: number | null = null;

  constructor(project: DockProject, signedOut: boolean, deps: Partial<DockPlanningDeps> = {}) {
    this.#project = { id: project.id, identifier: project.identifier };
    this.#signedOut = signedOut;
    this.#deps = { ...defaultDeps, ...deps };
  }

  get canCreate(): boolean {
    return canCreateIn(this.#project.id, this.#signedOut || this.#deps.signedOutNow(), projectRole);
  }

  /** Start reading and watching. Returns the cleanup for `$effect`. */
  connect(): () => void {
    const token = ++this.#connections;
    this.#live = token;
    const stopWatch = this.#deps.watch(this.#project.id, () => this.#read(token));
    const stopAudience = this.#deps.onAudienceChange(() => {
      // Another account is asking now: what the last one could see is gone.
      this.#generation += 1;
      this.counts = null;
      this.error = "";
      void this.#read(token);
    });
    void this.#read(token);
    return () => {
      stopWatch();
      stopAudience();
      if (this.#live === token) {
        this.#live = null;
        this.#generation += 1;
        this.loading = false;
      }
    };
  }

  retry(): void {
    if (this.#live !== null) void this.#read(this.#live);
  }

  async create(slug: PlanningSlug, name: string): Promise<PlanningCreateResult> {
    const trimmed = name.trim();
    if (!trimmed) return { ok: false, error: `Name the ${NOUN[slug]} first.` };
    if (!this.canCreate) return { ok: false, error: `You can't create a ${NOUN[slug]} in this project.` };
    const session = this.#deps.session();
    const res = await this.#deps.createRecord(this.#project, slug, trimmed);
    if (!res.ok) return res;
    // Show the new record at once when this answer still belongs to the same
    // account; the refresh below (and the realtime echo) settle the number.
    if (this.#deps.session() === session && this.counts) {
      this.counts = { ...this.counts, [slug]: this.counts[slug] + 1 };
    }
    if (this.#live !== null) void this.#read(this.#live);
    return res;
  }

  async #read(token: number): Promise<void> {
    if (token !== this.#live) return;
    const generation = ++this.#generation;
    const session = this.#deps.session();
    this.loading = true;
    const res = await this.#deps.readCounts(this.#project.id);
    if (generation !== this.#generation || token !== this.#live || session !== this.#deps.session()) return;
    this.loading = false;
    if (res.ok) {
      this.counts = res.data;
      this.error = "";
      return;
    }
    // Losing access means the old numbers are no longer this reader's to see.
    // Any other failure keeps numbers already shown; they stay usable links.
    if (res.status === 401 || res.status === 403 || res.status === 404) this.counts = null;
    this.error = res.error || "Couldn't load the counts.";
  }
}
