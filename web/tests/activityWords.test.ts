import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { Activity } from "../src/lib/api";
import { activityRoute, activityWords } from "../src/lib/activityWords";

type Fields = Partial<Activity>;

function row(over: Fields): Activity {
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

const LABEL: Record<string, string> = {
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

const say = (a: Activity) => {
  const w = activityWords(a);
  return [w.verb, w.target, w.detail].filter(Boolean).join(" ");
};

const YEAR = new Date().getFullYear();

/** "entity action field": [old value, new value, sentence]. */
const ROWS: [string, string | null, string | null, string][] = [
  ["issue create", null, "Pay once", "opened PAY-7"],
  ["issue delete", "Pay once", null, "deleted PAY-7"],
  ["issue restore", null, "Pay once", "restored PAY-7"],
  ["issue update title", "A", "Pay once", "renamed PAY-7 to “Pay once”"],
  ["issue update description", "a", "b", "edited the description of PAY-7"],
  ["issue update status", "todo", "active", "moved PAY-7 to Active"],
  ["issue update status", "active", "done", "closed PAY-7"],
  ["issue update status", "todo", "cancelled", "cancelled PAY-7"],
  ["issue update status", "done", "todo", "reopened PAY-7"],
  ["issue update status", "done", "active", "reopened PAY-7 as Active"],
  ["issue update priority", "none", "high", "set PAY-7 to high priority"],
  ["issue update priority", "high", "none", "cleared the priority of PAY-7"],
  ["issue update module", null, "Billing", "moved PAY-7 to module Billing"],
  ["issue update module", "Billing", null, "moved PAY-7 out of module Billing"],
  ["issue update start_date", null, `${YEAR}-12-30`, "set the start date of PAY-7 to Dec 30"],
  ["issue update target_date", `${YEAR}-12-30`, null, "cleared the target date of PAY-7"],
  ["issue update project", "OPS-3", "PAY-7", "moved PAY-7 here from OPS-3"],
  ["issue update project", "a private issue", "PAY-7", "moved PAY-7 here from a private issue"],
  ["issue assign assignee", null, "@max", "assigned PAY-7 to @max"],
  ["issue assign assignee", null, "human", "marked PAY-7 for any person"],
  ["issue unassign assignee", "@max", null, "unassigned @max from PAY-7"],
  ["issue unassign assignee", "human", null, "cleared the any-person mark from PAY-7"],
  ["issue attach label", null, "bug", "added the label bug to PAY-7"],
  ["issue detach label", "bug", null, "removed the label bug from PAY-7"],
  ["issue wait user", null, "@max", "set PAY-7 to wait on @max"],
  ["issue wait date", null, `${YEAR}-12-28..${YEAR}-12-30`, "set PAY-7 to wait until Dec 28 to 30"],
  ["issue wait date", null, `${YEAR}-12-28`, "set PAY-7 to wait until Dec 28"],
  ["issue wait user", null, "@max: Pick stores: ten", "set PAY-7 to wait on @max: Pick stores: ten"],
  ["issue wait date", null, `${YEAR}-12-28..${YEAR}-12-30: Parts arrive`, "set PAY-7 to wait until Dec 28 to 30: Parts arrive"],
  ["issue unwait date", `${YEAR}-12-28: Parts arrive`, null, "cleared the wait until Dec 28 on PAY-7"],
  ["issue unwait user", "@max: Pick stores", null, "cleared the wait on @max from PAY-7"],
  ["issue unwait user", "@max", null, "cleared the wait on @max from PAY-7"],
  ["issue unwait date", `${YEAR}-12-28`, null, "cleared the wait until Dec 28 on PAY-7"],
  ["issue link blocks", null, "PAY-6", "marked PAY-7 as a blocker of PAY-6"],
  ["issue unlink blocks", "PAY-6", null, "removed PAY-7 as a blocker of PAY-6"],
  ["issue link relates_to", null, "PAY-6", "linked PAY-7 to PAY-6"],
  ["issue unlink relates_to", "PAY-6", null, "unlinked PAY-7 from PAY-6"],
  ["issue link duplicate", null, "PAY-6", "marked PAY-7 as a duplicate of PAY-6"],
  ["issue unlink duplicate", "PAY-6", null, "removed PAY-7 as a duplicate of PAY-6"],
  ["comment create", null, "On it", "commented on PAY-7"],
  ["comment update content", "a", "b", "edited a comment on PAY-7"],
  ["comment delete", "On it", null, "deleted a comment on PAY-7"],
  ["comment restore", null, "On it", "restored a comment on PAY-7"],
  ["comment mention", null, "max", "mentioned @max on PAY-7"],
  ["page create", null, "Notes", "created page PAY-DOC-2"],
  ["page delete", "Notes", null, "deleted PAY-DOC-2"],
  ["page restore", null, "Notes", "restored PAY-DOC-2"],
  ["page update title", "Notes", "Runbook", "renamed PAY-DOC-2 to “Runbook”"],
  ["page update content", "a", "b", "edited PAY-DOC-2"],
  ["page update content_diff", null, "@@ -1 +1 @@\n-a\n+b\n", "edited PAY-DOC-2"],
  ["page update status", "draft", "active", "marked PAY-DOC-2 as active"],
  ["page update folder", null, "Runbooks", "moved PAY-DOC-2 to folder Runbooks"],
  ["page update folder", "Runbooks", null, "moved PAY-DOC-2 out of folder Runbooks"],
  ["page attach label", null, "bug", "added the label bug to PAY-DOC-2"],
  ["page detach label", "bug", null, "removed the label bug from PAY-DOC-2"],
  ["plan create", null, "Retries", "created plan PAY-PLAN-1"],
  ["plan delete", "Retries", null, "deleted PAY-PLAN-1"],
  ["plan update title", "A", "Retries", "renamed PAY-PLAN-1 to “Retries”"],
  ["plan update status", "active", "done", "completed PAY-PLAN-1"],
  ["plan update status", "active", "archived", "archived PAY-PLAN-1"],
  ["plan update status", "done", "active", "reopened PAY-PLAN-1"],
  ["plan update anchor_issue", null, "PAY-7", "anchored PAY-PLAN-1 to PAY-7"],
  ["plan update anchor_issue", "PAY-7", null, "detached PAY-PLAN-1 from PAY-7"],
  ["plan auto-complete status", "active", "done", "completed PAY-PLAN-1 because every step was resolved"],
  ["plan auto-reopen status", "done", "active", "reopened PAY-PLAN-1 because a step reopened"],
  ["plan auto-archive status", "active", "archived", "archived PAY-PLAN-1 because its issue closed"],
  ["plan_step create", null, "Save the ID", "added a step to PAY-PLAN-1"],
  ["plan_step delete", "Save the ID", null, "removed a step from PAY-PLAN-1"],
  ["plan_step update title", "A", "Save the ID", "renamed a step in PAY-PLAN-1 to “Save the ID”"],
  ["plan_step update description", "a", "b", "edited a step in PAY-PLAN-1"],
  ["plan_step update done", "0", "1", "checked off a step in PAY-PLAN-1"],
  ["plan_step update done", "1", "0", "reopened a step in PAY-PLAN-1"],
  ["plan_step update issue", null, "PAY-7", "linked a step in PAY-PLAN-1 to PAY-7"],
  ["plan_step update issue", "PAY-7", null, "unlinked a step in PAY-PLAN-1 from PAY-7"],
  ["plan_step auto-complete done", "0", "1", "checked off a step in PAY-PLAN-1 because its issue closed"],
  ["plan_step auto-reopen done", "1", "0", "reopened a step in PAY-PLAN-1 because its issue reopened"],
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
  ["feature create", null, "Refunds", "created PAY-FEAT-1"],
  ["feature delete", "Refunds", null, "deleted PAY-FEAT-1"],
  ["feature update title", "A", "Refunds", "renamed PAY-FEAT-1 to “Refunds”"],
  ["feature update description", "a", "b", "edited the description of PAY-FEAT-1"],
  ["feature update status", "active", "archived", "archived PAY-FEAT-1"],
  ["feature update status", "archived", "active", "unarchived PAY-FEAT-1"],
  ["feature update module", null, "Billing", "moved PAY-FEAT-1 to module Billing"],
  ["feature update emoji", null, "💸", "changed the icon of PAY-FEAT-1"],
  ["feature attach issue", null, "PAY-7", "linked PAY-7 to PAY-FEAT-1"],
  ["feature detach issue", "PAY-7", null, "unlinked PAY-7 from PAY-FEAT-1"],
  ["feature attach plan", null, "PAY-PLAN-1", "linked PAY-PLAN-1 to PAY-FEAT-1"],
  ["feature detach plan", "PAY-PLAN-1", null, "unlinked PAY-PLAN-1 from PAY-FEAT-1"],
  ["milestone create", null, "Pilot", "created PAY-MS-1"],
  ["milestone delete", "Pilot", null, "deleted PAY-MS-1"],
  ["milestone update title", "A", "Pilot", "renamed PAY-MS-1 to “Pilot”"],
  ["milestone update goal", "a", "b", "edited the goal of PAY-MS-1"],
  ["milestone update status", "planned", "active", "activated PAY-MS-1"],
  ["milestone update status", "active", "completed", "completed PAY-MS-1"],
  ["milestone update status", "active", "cancelled", "cancelled PAY-MS-1"],
  ["milestone update start_date", null, `${YEAR}-12-30`, "set the start date of PAY-MS-1 to Dec 30"],
  ["milestone update target_date", null, `${YEAR}-12-30`, "set the target date of PAY-MS-1 to Dec 30"],
  ["milestone attach issue", null, "PAY-7", "added PAY-7 to PAY-MS-1"],
  ["milestone detach issue", "PAY-7", null, "removed PAY-7 from PAY-MS-1"],
  ["milestone attach plan", null, "PAY-PLAN-1", "added PAY-PLAN-1 to PAY-MS-1"],
  ["milestone detach plan", "PAY-PLAN-1", null, "removed PAY-PLAN-1 from PAY-MS-1"],
  ["milestone attach feature", null, "PAY-FEAT-1", "added PAY-FEAT-1 to PAY-MS-1"],
  ["milestone detach feature", "PAY-FEAT-1", null, "removed PAY-FEAT-1 from PAY-MS-1"],
  ["milestone attach check", null, "C1 Replay it", "added check C1 to PAY-MS-1"],
  ["milestone detach check", "C1 Replay it", null, "removed check C1 from PAY-MS-1"],
  ["milestone update check C1", "pending", "passed", "marked C1 passed on PAY-MS-1"],
  ["milestone update check C1", "passed", "failed", "marked C1 failed on PAY-MS-1"],
  ["milestone update check C1", "failed", "pending", "marked C1 pending on PAY-MS-1"],
  ["milestone update check C1 title", "a", "b", "renamed C1 on PAY-MS-1"],
  ["milestone update check C1 description", "a", "b", "edited C1 on PAY-MS-1"],
  ["milestone update check C1 required", "required", "optional", "made C1 optional on PAY-MS-1"],
];

function parse([key, old_value, new_value]: (typeof ROWS)[number]): Activity {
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
function triggerRows(): Set<string> {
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

describe("activity words", () => {
  for (const entry of ROWS) {
    test(`${entry[0]} (${entry[1]} to ${entry[2]?.split("\n")[0]})`, () => expect(say(parse(entry))).toBe(entry[3]));
  }

  test("every action and field the audit triggers write has words here", () => {
    const written = triggerRows();
    expect(written.size).toBeGreaterThan(80);
    const known = new Set(ROWS.map(([key]) => key));
    expect([...written].filter((key) => !known.has(key))).toEqual([]);
  });

  test("an action or field this build does not know still reads", () => {
    expect(say(row({ action: "auto-snooze" }))).toBe("recorded “auto snooze” on PAY-7");
    expect(say(row({ field: "story_points", new_value: "3" }))).toBe("changed the story points of PAY-7");
    expect(say(row({ entity_type: "sprint_goal", entity_label: "PAY-SG-1", action: "create" }))).toBe("created sprint goal PAY-SG-1");
    expect(say(row({ entity_type: "plan_step", field: "due" }))).toBe("changed the due of PAY-PLAN-1");
    expect(say(row({ entity_type: "project", action: "merge" }))).toBe("recorded “merge” on the project");
  });

  test("the title names the check or step that changed, else the record", () => {
    const title = (over: Fields) => activityWords(row(over)).title;
    expect(title({ field: "status", new_value: "done", entity_title: "Pay once" })).toBe("Pay once");
    expect(title({ entity_type: "plan_step", field: "done", new_value: "1", entity_title: "Retries", part_title: "Save the ID" })).toBe("Save the ID");
    expect(title({ entity_type: "plan_step", action: "delete", old_value: "Old step", entity_title: "Retries" })).toBe("Old step");
    expect(title({ entity_type: "milestone", field: "check C1", new_value: "failed", entity_title: "Pilot", part_title: "Replay it" })).toBe("Replay it");
    expect(title({ entity_type: "milestone", action: "attach", field: "check", new_value: "C1 Replay it", entity_title: "Pilot" })).toBe("Replay it");
    expect(title({ action: "delete", old_value: "Pay once" })).toBe("Pay once");
    // The new title is already in the sentence.
    expect(title({ field: "title", new_value: "Pay once", entity_title: "Pay once" })).toBeNull();
    // A role and a remote are not titles.
    expect(title({ entity_type: "member", action: "create", new_value: "lead" })).toBeNull();
  });

  test("only a failed check result reads as a failure", () => {
    const failed = (over: Fields) => activityWords(row({ entity_type: "milestone", ...over })).failed;
    expect(failed({ field: "check C1", new_value: "failed" })).toBe(true);
    expect(failed({ field: "check C1", new_value: "passed" })).toBe(false);
    expect(failed({ field: "check C1 title", new_value: "failed" })).toBe(false);
    expect(failed({ entity_type: "issue", field: "title", new_value: "failed" })).toBe(false);
  });

  test("a row opens what it names", () => {
    const route = (over: Fields) => activityRoute(row(over), "PAY");
    expect(route({ field: "status" })).toBe("/PAY/issues/PAY-7");
    expect(route({ action: "delete" })).toBeNull();
    expect(route({ entity_type: "comment", action: "create", page_id: 4, entity_label: "PAY-DOC-2" })).toBe("/PAY/pages/4");
    expect(route({ entity_type: "plan_step", action: "delete", plan_id: 3 })).toBe("/PAY/plans/3");
    expect(route({ entity_type: "plan_step" })).toBeNull();
    expect(route({ entity_type: "milestone", action: "attach", field: "issue" })).toBe("/PAY/milestones/PAY-MS-1");
    expect(route({ entity_type: "milestone", field: "check C2" })).toBe("/PAY/milestones/PAY-MS-1?check=2");
  });
});
