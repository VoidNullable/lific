// Every kind of audit row and how it reads, shared by the wording tests.
// `triggerRows` reads the migrations, so a trigger that writes something new
// fails the test that checks ROWS is complete.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { Activity } from "../src/lib/api";

export type Fields = Partial<Activity>;

export function row(over: Fields): Activity {
  return {
    id: 1,
    ts: "2026-12-16 15:00:00",
    actor_user_id: 1,
    actor_username: "ada",
    actor_display_name: "Ada",
    actor_is_bot: false,
    transport: "web",
    entity_type: "issue",
    entity_id: 7,
    entity_label: LABEL[over.entity_type ?? "issue"],
    project_id: 1,
    issue_id: null,
    page_id: null,
    action: "update",
    field: null,
    old_value: null,
    new_value: null,
    ...over,
  };
}

export const LABEL: Record<string, string> = {
  issue: "PAY-7",
  comment: "PAY-7",
  page: "PAY-DOC-2",
  plan: "PAY-PLAN-1",
  plan_step: "PAY-PLAN-1",
  module: "Billing",
  label: "bug",
  folder: "Runbooks",
  project: "PAY",
  member: "max",
  repo_binding: "PAY",
  repo_identity: "github.com/ada/pay",
  feature: "PAY-FEAT-1",
  milestone: "PAY-MS-1",
};

export const read = (w: { verb: string; target: string | null; detail: string | null }) =>
  [w.verb, w.target, w.detail].filter(Boolean).join(" ");

export const YEAR = new Date().getFullYear();

/** "entity action field", old value, new value, the sentence in a project's
 *  feed and, for a record with a page, on that page. */
export const ROWS: [key: string, old: string | null, now: string | null, sentence: string, onPage?: string][] = [
  ["issue create", null, "Pay once", "opened PAY-7", "opened this issue"],
  ["issue delete", "Pay once", null, "deleted PAY-7", "deleted this"],
  ["issue restore", null, "Pay once", "restored PAY-7", "restored this"],
  ["issue update title", "A", "Pay once", "renamed PAY-7 to “Pay once”", "renamed this to “Pay once” (was “A”)"],
  ["issue update description", "a", "b", "edited the description of PAY-7", "edited the description"],
  ["issue update status", "todo", "active", "moved PAY-7 to Active", "moved this to Active (was Todo)"],
  ["issue update status", "active", "done", "closed PAY-7", "closed this (was Active)"],
  ["issue update status", "todo", "cancelled", "cancelled PAY-7", "cancelled this (was Todo)"],
  ["issue update status", "done", "todo", "reopened PAY-7", "reopened this (was Done)"],
  ["issue update status", "done", "active", "reopened PAY-7 as Active", "reopened this as Active (was Done)"],
  ["issue update priority", "none", "high", "set PAY-7 to high priority", "set this to high priority"],
  ["issue update priority", "high", "none", "cleared the priority of PAY-7", "cleared the priority (was high)"],
  ["issue update module", null, "Billing", "moved PAY-7 to module Billing", "moved this to module Billing"],
  ["issue update module", "Billing", null, "moved PAY-7 out of module Billing", "moved this out of module Billing"],
  ["issue update start_date", null, `${YEAR}-12-30`, "set the start date of PAY-7 to Dec 30", "set the start date to Dec 30"],
  ["issue update target_date", `${YEAR}-12-30`, null, "cleared the target date of PAY-7", "cleared the target date (was Dec 30)"],
  ["issue update project", "OPS-3", "PAY-7", "moved PAY-7 here from OPS-3", "moved this here from OPS-3"],
  ["issue update project", "a private issue", "PAY-7", "moved PAY-7 here from a private issue", "moved this here from a private issue"],
  ["issue assign assignee", null, "@max", "assigned PAY-7 to @max", "assigned this to @max"],
  ["issue assign assignee", null, "human", "marked PAY-7 for any person", "marked this for any person"],
  ["issue unassign assignee", "@max", null, "unassigned @max from PAY-7", "unassigned @max"],
  ["issue unassign assignee", "human", null, "cleared the any-person mark from PAY-7", "cleared the any-person mark"],
  ["issue attach label", null, "bug", "added the label bug to PAY-7", "added the label bug"],
  ["issue detach label", "bug", null, "removed the label bug from PAY-7", "removed the label bug"],
  ["issue wait user", null, "@max", "set PAY-7 to wait on @max", "set this to wait on @max"],
  ["issue wait date", null, `${YEAR}-12-28..${YEAR}-12-30`, "set PAY-7 to wait until Dec 28 to 30", "set this to wait until Dec 28 to 30"],
  ["issue wait date", null, `${YEAR}-12-28`, "set PAY-7 to wait until Dec 28", "set this to wait until Dec 28"],
  ["issue wait user", null, "@max: Pick stores: ten", "set PAY-7 to wait on @max: Pick stores: ten", "set this to wait on @max: Pick stores: ten"],
  ["issue wait date", null, `${YEAR}-12-28..${YEAR}-12-30: Parts arrive`, "set PAY-7 to wait until Dec 28 to 30: Parts arrive", "set this to wait until Dec 28 to 30: Parts arrive"],
  ["issue unwait date", `${YEAR}-12-28: Parts arrive`, null, "cleared the wait until Dec 28 on PAY-7", "cleared the wait until Dec 28"],
  ["issue unwait user", "@max: Pick stores", null, "cleared the wait on @max from PAY-7", "cleared the wait on @max"],
  ["issue unwait user", "@max", null, "cleared the wait on @max from PAY-7", "cleared the wait on @max"],
  ["issue unwait date", `${YEAR}-12-28`, null, "cleared the wait until Dec 28 on PAY-7", "cleared the wait until Dec 28"],
  ["issue link blocks", null, "PAY-6", "marked PAY-7 as a blocker of PAY-6", "marked this as a blocker of PAY-6"],
  ["issue unlink blocks", "PAY-6", null, "removed PAY-7 as a blocker of PAY-6", "removed this as a blocker of PAY-6"],
  ["issue link relates_to", null, "PAY-6", "linked PAY-7 to PAY-6", "linked this to PAY-6"],
  ["issue unlink relates_to", "PAY-6", null, "unlinked PAY-7 from PAY-6", "unlinked this from PAY-6"],
  ["issue link duplicate", null, "PAY-6", "marked PAY-7 as a duplicate of PAY-6", "marked this as a duplicate of PAY-6"],
  ["issue unlink duplicate", "PAY-6", null, "removed PAY-7 as a duplicate of PAY-6", "removed this as a duplicate of PAY-6"],
  ["comment create", null, "On it", "commented on PAY-7", "commented"],
  ["comment update content", "a", "b", "edited a comment on PAY-7", "edited a comment"],
  ["comment delete", "On it", null, "deleted a comment on PAY-7", "deleted a comment"],
  ["comment restore", null, "On it", "restored a comment on PAY-7", "restored a comment"],
  ["comment mention", null, "max", "mentioned @max on PAY-7", "mentioned @max"],
  ["page create", null, "Notes", "created page PAY-DOC-2", "created this page"],
  ["page delete", "Notes", null, "deleted PAY-DOC-2", "deleted this"],
  ["page restore", null, "Notes", "restored PAY-DOC-2", "restored this"],
  ["page update title", "Notes", "Runbook", "renamed PAY-DOC-2 to “Runbook”", "renamed this to “Runbook” (was “Notes”)"],
  ["page update content", "a", "b", "edited PAY-DOC-2", "edited this"],
  ["page update content_diff", null, "@@ -1 +1 @@\n-a\n+b\n", "edited PAY-DOC-2", "edited this"],
  ["page update status", "draft", "active", "marked PAY-DOC-2 as active", "marked this as active (was draft)"],
  ["page update folder", null, "Runbooks", "moved PAY-DOC-2 to folder Runbooks", "moved this to folder Runbooks"],
  ["page update folder", "Runbooks", null, "moved PAY-DOC-2 out of folder Runbooks", "moved this out of folder Runbooks"],
  ["page attach label", null, "bug", "added the label bug to PAY-DOC-2", "added the label bug"],
  ["page detach label", "bug", null, "removed the label bug from PAY-DOC-2", "removed the label bug"],
  ["plan create", null, "Retries", "created plan PAY-PLAN-1", "created this plan"],
  ["plan delete", "Retries", null, "deleted PAY-PLAN-1", "deleted this"],
  ["plan update title", "A", "Retries", "renamed PAY-PLAN-1 to “Retries”", "renamed this to “Retries” (was “A”)"],
  ["plan update status", "active", "done", "completed PAY-PLAN-1", "completed this (was active)"],
  ["plan update status", "active", "archived", "archived PAY-PLAN-1", "archived this (was active)"],
  ["plan update status", "done", "active", "reopened PAY-PLAN-1", "reopened this (was done)"],
  ["plan update anchor_issue", null, "PAY-7", "anchored PAY-PLAN-1 to PAY-7", "anchored this to PAY-7"],
  ["plan update anchor_issue", "PAY-7", null, "detached PAY-PLAN-1 from PAY-7", "detached this from PAY-7"],
  ["plan auto-complete status", "active", "done", "completed PAY-PLAN-1 because every step was resolved", "completed this because every step was resolved"],
  ["plan auto-reopen status", "done", "active", "reopened PAY-PLAN-1 because a step reopened", "reopened this because a step reopened"],
  ["plan auto-archive status", "active", "archived", "archived PAY-PLAN-1 because its issue closed", "archived this because its issue closed"],
  ["plan_step create", null, "Save the ID", "added a step to PAY-PLAN-1", "added a step"],
  ["plan_step delete", "Save the ID", null, "removed a step from PAY-PLAN-1", "removed a step"],
  ["plan_step update title", "A", "Save the ID", "renamed a step in PAY-PLAN-1 to “Save the ID”", "renamed a step to “Save the ID” (was “A”)"],
  ["plan_step update description", "a", "b", "edited a step in PAY-PLAN-1", "edited a step"],
  ["plan_step update done", "0", "1", "checked off a step in PAY-PLAN-1", "checked off a step"],
  ["plan_step update done", "1", "0", "reopened a step in PAY-PLAN-1", "reopened a step"],
  ["plan_step update issue", null, "PAY-7", "linked a step in PAY-PLAN-1 to PAY-7", "linked a step to PAY-7"],
  ["plan_step update issue", "PAY-7", null, "unlinked a step in PAY-PLAN-1 from PAY-7", "unlinked a step from PAY-7"],
  ["plan_step auto-complete done", "0", "1", "checked off a step in PAY-PLAN-1 because its issue closed", "checked off a step because its issue closed"],
  ["plan_step auto-reopen done", "1", "0", "reopened a step in PAY-PLAN-1 because its issue reopened", "reopened a step because its issue reopened"],
  ["module create", null, "Billing", "created module Billing"],
  ["module delete", "Billing", null, "deleted module Billing"],
  ["module update name", "Money", "Billing", "renamed module Billing from “Money”"],
  ["module update description", "a", "b", "edited the description of module Billing"],
  ["module update status", "active", "paused", "marked module Billing as paused"],
  ["module update emoji", null, "💸", "changed the icon of module Billing"],
  ["label create", null, "bug", "created label bug"],
  ["label delete", "bug", null, "deleted label bug"],
  ["folder create", null, "Runbooks", "created folder Runbooks"],
  ["folder delete", "Runbooks", null, "deleted folder Runbooks"],
  ["folder update name", "Docs", "Runbooks", "renamed folder Runbooks from “Docs”"],
  ["project create", null, "Payments", "created the project"],
  ["project delete", "Payments", null, "deleted the project"],
  ["project update name", "Pay", "Payments", "renamed the project to “Payments”"],
  ["project update identifier", "PMT", "PAY", "changed the project identifier from PMT to PAY"],
  ["project update description", "a", "b", "edited the project description"],
  ["project update emoji", null, "💳", "changed the project icon"],
  ["project update lead", null, "max", "made @max the project lead"],
  ["project update lead", "max", null, "removed @max as project lead"],
  ["project update is_public", "private", "public", "published the project"],
  ["project update is_public", "public", "private", "unpublished the project"],
  ["member create", null, "maintainer", "added @max to the project as a maintainer"],
  ["member delete", "viewer", null, "removed @max from the project"],
  ["member update role", "viewer", "lead", "made @max a lead"],
  ["repo_binding create", null, "PAY", "bound a repository to PAY"],
  ["repo_binding delete", "PAY", null, "unbound a repository from PAY"],
  ["repo_binding update project", "OPS", "PAY", "moved a repository binding to PAY from OPS"],
  ["repo_identity create", null, "remote", "added the repository remote github.com/ada/pay"],
  ["repo_identity delete", "root", null, "removed the repository root commit github.com/ada/pay"],
  ["feature create", null, "Refunds", "created PAY-FEAT-1", "created this feature"],
  ["feature delete", "Refunds", null, "deleted PAY-FEAT-1", "deleted this"],
  ["feature update title", "A", "Refunds", "renamed PAY-FEAT-1 to “Refunds”", "renamed this to “Refunds” (was “A”)"],
  ["feature update description", "a", "b", "edited the description of PAY-FEAT-1", "edited the description"],
  ["feature update status", "active", "archived", "archived PAY-FEAT-1", "archived this"],
  ["feature update status", "archived", "active", "unarchived PAY-FEAT-1", "unarchived this"],
  ["feature update module", null, "Billing", "moved PAY-FEAT-1 to module Billing", "moved this to module Billing"],
  ["feature update emoji", null, "💸", "changed the icon of PAY-FEAT-1", "changed the icon"],
  ["feature attach issue", null, "PAY-7", "linked PAY-7 to PAY-FEAT-1", "linked PAY-7"],
  ["feature detach issue", "PAY-7", null, "unlinked PAY-7 from PAY-FEAT-1", "unlinked PAY-7"],
  ["feature attach plan", null, "PAY-PLAN-1", "linked PAY-PLAN-1 to PAY-FEAT-1", "linked PAY-PLAN-1"],
  ["feature detach plan", "PAY-PLAN-1", null, "unlinked PAY-PLAN-1 from PAY-FEAT-1", "unlinked PAY-PLAN-1"],
  ["milestone create", null, "Pilot", "created PAY-MS-1", "created this milestone"],
  ["milestone delete", "Pilot", null, "deleted PAY-MS-1", "deleted this"],
  ["milestone update title", "A", "Pilot", "renamed PAY-MS-1 to “Pilot”", "renamed this to “Pilot” (was “A”)"],
  ["milestone update goal", "a", "b", "edited the goal of PAY-MS-1", "edited the goal"],
  ["milestone update status", "planned", "active", "activated PAY-MS-1", "activated this"],
  ["milestone update status", "active", "completed", "completed PAY-MS-1", "completed this"],
  ["milestone update status", "active", "cancelled", "cancelled PAY-MS-1", "cancelled this"],
  ["milestone update start_date", null, `${YEAR}-12-30`, "set the start date of PAY-MS-1 to Dec 30", "set the start date to Dec 30"],
  ["milestone update target_date", null, `${YEAR}-12-30`, "set the target date of PAY-MS-1 to Dec 30", "set the target date to Dec 30"],
  ["milestone attach issue", null, "PAY-7", "added PAY-7 to PAY-MS-1", "added PAY-7"],
  ["milestone detach issue", "PAY-7", null, "removed PAY-7 from PAY-MS-1", "removed PAY-7"],
  ["milestone attach plan", null, "PAY-PLAN-1", "added PAY-PLAN-1 to PAY-MS-1", "added PAY-PLAN-1"],
  ["milestone detach plan", "PAY-PLAN-1", null, "removed PAY-PLAN-1 from PAY-MS-1", "removed PAY-PLAN-1"],
  ["milestone attach feature", null, "PAY-FEAT-1", "added PAY-FEAT-1 to PAY-MS-1", "added PAY-FEAT-1"],
  ["milestone detach feature", "PAY-FEAT-1", null, "removed PAY-FEAT-1 from PAY-MS-1", "removed PAY-FEAT-1"],
  ["milestone attach check", null, "C1 Replay it", "added check C1 to PAY-MS-1", "added check C1"],
  ["milestone detach check", "C1 Replay it", null, "removed check C1 from PAY-MS-1", "removed check C1"],
  ["milestone update check C1", "pending", "passed", "marked C1 passed on PAY-MS-1", "marked C1 passed"],
  ["milestone update check C1", "passed", "failed", "marked C1 failed on PAY-MS-1", "marked C1 failed"],
  ["milestone update check C1", "failed", "pending", "marked C1 pending on PAY-MS-1", "marked C1 pending"],
  ["milestone update check C1 title", "a", "b", "renamed C1 on PAY-MS-1", "renamed C1 (was “a”)"],
  ["milestone update check C1 description", "a", "b", "edited C1 on PAY-MS-1", "edited C1"],
  ["milestone update check C1 required", "required", "optional", "made C1 optional on PAY-MS-1", "made C1 optional"],
];

export function parse([key, old_value, new_value]: (typeof ROWS)[number]): Activity {
  const [entity_type, action, ...field] = key.split(" ");
  return row({ entity_type, action, field: field.join(" ") || null, old_value, new_value });
}

/** Drop everything inside parentheses, so a value list splits on its commas. */
function flatten(sql: string): string {
  let depth = 0;
  let out = "";
  for (const c of sql) {
    if (c === ")") depth--;
    if (depth === 0) out += c === ")" ? "" : c;
    if (c === "(") depth++;
  }
  return out;
}

/** Every "entity action field" an audit trigger can write. */
export function triggerRows(): Set<string> {
  const dir = join(import.meta.dir, "../../migrations");
  const found = new Set<string>();
  for (const file of readdirSync(dir)) {
    const sql = readFileSync(join(dir, file), "utf8").replace(/--.*$/gm, "");
    for (const [, columns, rest] of sql.matchAll(/INSERT INTO audit_log\s*\(([^)]*)\)\s*([^;]*);/g)) {
      const names = columns.split(",").map((c) => c.trim());
      const inner = rest.startsWith("VALUES") ? rest.slice(rest.indexOf("(") + 1, rest.lastIndexOf(")")) : rest.replace(/^SELECT/, "");
      const values = flatten(inner).split(/\bFROM\b|\bWHERE\b/)[0].split(",").map((v) => v.trim());
      const get = (name: string) => values[names.indexOf(name)] ?? "";
      const literal = (v: string) => v.split("||").map((p) => p.trim().match(/^'(.*)'$/)?.[1] ?? "1").join("");
      const fieldAt = names.indexOf("field") >= 0 ? get("field") : "";
      const base = `${literal(get("entity_type"))} ${literal(get("action"))}`;
      // The relation and wait triggers write the row's own kind.
      const fields = /relation_type$/.test(fieldAt)
        ? ["blocks", "relates_to", "duplicate"]
        : /\.kind$/.test(fieldAt)
          ? ["user", "date"]
          : [fieldAt ? literal(fieldAt) : ""];
      for (const f of fields) found.add(`${base} ${f}`.trim());
    }
  }
  return found;
}
