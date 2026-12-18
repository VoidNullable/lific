// What a Feature page and the Features index say, as pure functions so the
// wording and the ordering are tested without a DOM.
//
// A Feature answers "what does this capability do today, and which work
// changed it?" The page reads in that order: the statement, the Plans that
// changed it (newest first, finished ones stay), then the linked Issues
// with open work first.

import type { Feature, FeatureIssue, FeaturePlan, PlanStep } from "../../api";
import { shortDay } from "../shared/milestoneModel";

export function plural(count: number, one: string, many = `${one}s`): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** Done and cancelled Issues are closed work; everything else is open. */
export function issueIsClosed(status: string): boolean {
  return status === "done" || status === "cancelled";
}

export interface WorkSplit {
  open: FeatureIssue[];
  closed: FeatureIssue[];
  /** Closed Issues left out until "Show all". */
  hiddenClosed: number;
}

/** Open work first, then closed, each in the project's issue order (the
 *  order the server sends). Only the first `cap` closed rows show until
 *  the reader asks for all of them. */
export function splitWork(issues: FeatureIssue[], showAll = false, cap = 5): WorkSplit {
  const open = issues.filter((i) => !issueIsClosed(i.status));
  const closedAll = issues.filter((i) => issueIsClosed(i.status));
  const closed = showAll ? closedAll : closedAll.slice(0, cap);
  return { open, closed, hiddenClosed: closedAll.length - closed.length };
}

/** Where an Issue sits inside a linked Plan: `Step 2.1 of PAY-PLAN-2`. */
export interface StepPlace {
  planId: number;
  planIdentifier: string;
  /** Outline number, `2` or `2.1`. */
  number: string;
  stepTitle: string;
}

/** Every linked step of the given Plans, by Issue id. Steps are numbered
 *  as an outline (`1`, `2`, `2.1`) in the Plan's own order. */
export function stepPlaces(
  plans: { id: number; identifier: string; steps: PlanStep[] }[],
): Map<number, StepPlace[]> {
  const places = new Map<number, StepPlace[]>();
  for (const plan of plans) {
    const walk = (steps: PlanStep[], prefix: string) => {
      steps.forEach((step, index) => {
        const number = prefix ? `${prefix}.${index + 1}` : String(index + 1);
        if (step.issue_id != null) {
          const list = places.get(step.issue_id) ?? [];
          list.push({ planId: plan.id, planIdentifier: plan.identifier, number, stepTitle: step.title });
          places.set(step.issue_id, list);
        }
        walk(step.children ?? [], number);
      });
    };
    walk(plan.steps, "");
  }
  return places;
}

export function stepPlaceText(places: StepPlace[] | undefined): string | null {
  if (!places || places.length === 0) return null;
  return places.map((p) => `Step ${p.number} of ${p.planIdentifier}`).join(", ");
}

const PLAN_STATE: Record<string, string> = {
  active: "Active",
  done: "Finished",
  archived: "Archived",
};

export function planStateLabel(status: string): string {
  return PLAN_STATE[status] ?? status.charAt(0).toUpperCase() + status.slice(1);
}

/** Names joined for a sentence: `A`, `A and B`, `A, B and 2 more`. */
export function nameList(names: string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  if (names.length === 2) return `${names[0]} and ${names[1]}`;
  if (names.length === 3) return `${names[0]}, ${names[1]} and ${names[2]}`;
  return `${names[0]}, ${names[1]} and ${names.length - 2} more`;
}

/** The faint line under a Plan on the rail:
 *  `Finished · 3 of 3 steps · linked Nov 20 · also linked to Receipts`. */
export function planLine(plan: FeaturePlan, alsoLinkedTo: string[] = [], now: Date = new Date()): string {
  const parts = [planStateLabel(plan.status)];
  parts.push(plan.step_count === 0 ? "No steps yet" : `${plan.done_count} of ${plural(plan.step_count, "step")}`);
  parts.push(`linked ${shortDay(plan.linked_at, now)}`);
  if (alsoLinkedTo.length > 0) parts.push(`also linked to ${nameList(alsoLinkedTo)}`);
  return parts.join(" · ");
}

/** The right-hand note on a work row: the Issue's own Module, only when it
 *  is not the Feature's home (a cross-Module Issue keeps its Module). */
export function moduleNote(issue: FeatureIssue, feature: Pick<Feature, "module_id">): string | null {
  if (!issue.module_name) return null;
  if (feature.module_id != null && issue.module_id === feature.module_id) return null;
  return issue.module_name;
}

/** One line of narrative under the statement:
 *  `Home module Billing · changed by 2 Plans · 1 open Issue`. */
export function summaryLine(feature: Feature): string {
  const parts: string[] = [];
  if (feature.module_name) parts.push(`Home module ${feature.module_name}`);
  if (feature.plan_count > 0) parts.push(`changed by ${plural(feature.plan_count, "Plan")}`);
  if (feature.open_issue_count > 0) parts.push(`${plural(feature.open_issue_count, "open Issue")}`);
  else if (feature.issue_count > 0) parts.push("all linked work closed");
  return parts.join(" · ");
}

/** The first readable line of a statement, Markdown stripped, for a row. */
export function statementLead(description: string, max = 160): string {
  for (const raw of description.split("\n")) {
    const line = raw
      .replace(/^\s{0,3}(#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+)/, "")
      .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
      .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
      .replace(/[*_`~]+/g, "")
      .replace(/\s+/g, " ")
      .trim();
    if (line && !/^(```|---|\|)/.test(raw.trim())) {
      return line.length > max ? `${line.slice(0, max - 1).trimEnd()}…` : line;
    }
  }
  return "";
}

export interface IndexFigures {
  /** `3 open`, `All closed`, or null with no linked Issues. */
  open: string | null;
  /** Open work makes the figure worth reading; closed reads faint. */
  hasOpen: boolean;
  plans: string | null;
}

export function indexFigures(f: Pick<Feature, "open_issue_count" | "issue_count" | "plan_count">): IndexFigures {
  return {
    open: f.open_issue_count > 0 ? `${f.open_issue_count} open` : f.issue_count > 0 ? "All closed" : null,
    hasOpen: f.open_issue_count > 0,
    plans: f.plan_count > 0 ? plural(f.plan_count, "plan") : null,
  };
}

/** Active Features, then archived ones, each by title. */
export function splitIndex<T extends { status: string; title: string }>(rows: T[]): { active: T[]; archived: T[] } {
  const byTitle = (a: T, b: T) => a.title.localeCompare(b.title, undefined, { sensitivity: "base" });
  return {
    active: rows.filter((r) => r.status !== "archived").sort(byTitle),
    archived: rows.filter((r) => r.status === "archived").sort(byTitle),
  };
}

export interface FeatureGroup {
  id: number | null;
  name: string;
  rows: Feature[];
}

/** Keep the home Module distinct from the Modules of the linked Issues.
 *  Unfiled Features come last, even when a Module is named "No module". */
export function groupByHome(rows: Feature[]): FeatureGroup[] {
  const groups = new Map<number | null, FeatureGroup>();
  for (const row of rows) {
    const id = row.module_id;
    if (!groups.has(id)) groups.set(id, { id, name: row.module_name ?? "No module", rows: [] });
    groups.get(id)!.rows.push(row);
  }
  return [...groups.values()].sort((a, b) =>
    a.id === null ? 1 : b.id === null ? -1 : a.name.localeCompare(b.name, undefined, { sensitivity: "base" }),
  );
}

/** Match a whole number as a sequence, so 2 doesn't also return 20 through 29. */
export function matchingFeatures(rows: Feature[], search: string, openOnly: boolean): Feature[] {
  const query = search.trim().toLowerCase();
  const number = /^#?(\d+)$/.exec(query);
  const words = query.split(/\s+/);
  return rows.filter((f) => {
    if (openOnly && f.open_issue_count === 0) return false;
    if (!query) return true;
    if (number) return f.sequence === Number(number[1]);
    const text = `${f.title} ${f.identifier} ${f.module_name ?? ""}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
}
