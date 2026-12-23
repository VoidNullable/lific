import { describe, expect, test } from "bun:test";
import type { Activity } from "../src/lib/api";
import { homeActivityText } from "../src/lib/home/activity";

function say(over: Partial<Activity>): string {
  const { verb, target, detail } = homeActivityText(
    {
      id: 1,
      ts: "2026-12-16 15:00:00",
      actor_user_id: 1,
      actor_username: "blake",
      actor_display_name: "Blake",
      actor_is_bot: false,
      transport: "web",
      entity_type: "issue",
      entity_id: 1,
      entity_label: "PAY-1",
      project_id: 1,
      issue_id: null,
      page_id: null,
      action: "update",
      field: null,
      old_value: null,
      new_value: null,
      ...over,
    },
    "PAY",
  );
  return [verb, target, detail].filter(Boolean).join(" ");
}

describe("Home activity wording", () => {
  test("no audit field name reaches the page", () => {
    const fields: Record<string, string[]> = {
      issue: ["title", "description", "status", "priority", "module", "sort_order", "start_date", "target_date"],
      page: ["title", "content", "content_diff", "folder_id", "sort_order", "status"],
      plan: ["title", "description", "status", "anchor_issue_id"],
      plan_step: ["title", "description", "done", "parent_step_id", "issue_id", "position"],
      project: ["name", "description", "is_public", "lead_user_id"],
      feature: ["title", "module", "emoji", "status"],
      milestone: ["goal", "start_date", "target_date", "check C1 required"],
      member: ["role"],
      repo_binding: ["project_id"],
      repo_identity: ["canonical_key"],
    };
    for (const [entity_type, names] of Object.entries(fields)) {
      for (const field of names) {
        const text = say({ entity_type, field, old_value: null, new_value: null });
        expect(text).not.toMatch(/_|content.diff/);
      }
    }
    expect(say({ entity_type: "page", entity_label: "PAY-DOC-1", field: "content_diff" })).toMatch(/^(edited|updated) PAY-DOC-1$/);
  });

  test("no raw entity name reaches the page", () => {
    for (const entity_type of ["issue", "page", "plan", "plan_step", "module", "label", "folder", "member", "project", "feature", "milestone", "repo_binding", "repo_identity"]) {
      for (const action of ["create", "update", "delete"]) {
        expect(say({ entity_type, action, entity_label: null })).not.toContain("_");
      }
    }
  });

  test("rows say what changed, and name the project when there is no record", () => {
    expect(say({ field: "status", old_value: "todo", new_value: "active" })).toBe("moved PAY-1 to Active");
    expect(say({ action: "assign", new_value: "@sam" })).toBe("assigned PAY-1 to @sam");
    expect(say({ entity_type: "comment", action: "create" })).toBe("commented on PAY-1");
    expect(say({ entity_type: "milestone", entity_label: "PAY-MS-1", action: "attach", field: "issue", new_value: "PAY-1" })).toBe("added PAY-1 to PAY-MS-1");
    expect(say({ entity_type: "member", entity_label: "max", action: "create" })).toBe("added a member to PAY");
    expect(say({ entity_type: "repo_binding", entity_label: null, action: "create" })).toBe("connected a repository to PAY");
  });
});
