import { describe, expect, test } from "bun:test";
import type { Activity } from "../src/lib/api";
import { isPlanningActivity, planningActivityText } from "../src/lib/planning/shared/activity";

function row(over: Partial<Activity>): Activity {
  return {
    id: 1,
    ts: "2026-12-16 15:00:00",
    actor_user_id: 1,
    actor_username: "blake",
    actor_display_name: "Blake",
    actor_is_bot: false,
    transport: "web",
    entity_type: "feature",
    entity_id: 1,
    entity_label: "PAY-FEAT-1",
    project_id: 1,
    issue_id: null,
    page_id: null,
    action: "create",
    field: null,
    old_value: null,
    new_value: null,
    ...over,
  };
}

const say = (a: Activity) => {
  const t = planningActivityText(a)!;
  return [t.verb, t.value, t.joiner, t.target].filter(Boolean).join(" ");
};

describe("feature and milestone activity", () => {
  test("only feature and milestone rows are phrased here", () => {
    expect(isPlanningActivity(row({ entity_type: "issue" }))).toBe(false);
    expect(planningActivityText(row({ entity_type: "issue" }))).toBeNull();
  });

  test("links read the same in the record's feed and the Issue's", () => {
    expect(say(row({ action: "attach", field: "issue", new_value: "PAY-1", issue_id: 1 }))).toBe("linked PAY-1 to PAY-FEAT-1");
    expect(say(row({ action: "detach", field: "plan", old_value: "PAY-PLAN-2" }))).toBe("unlinked PAY-PLAN-2 from PAY-FEAT-1");
    const ms = { entity_type: "milestone", entity_label: "PAY-MS-1" };
    expect(say(row({ ...ms, action: "attach", field: "issue", new_value: "PAY-11" }))).toBe("added PAY-11 to PAY-MS-1");
    expect(say(row({ ...ms, action: "detach", field: "issue", old_value: "PAY-6" }))).toBe("removed PAY-6 from PAY-MS-1");
  });

  test("status moves and check results", () => {
    const ms = { entity_type: "milestone", entity_label: "PAY-MS-1" };
    expect(say(row({ ...ms, action: "update", field: "status", old_value: "planned", new_value: "active" }))).toBe("activated PAY-MS-1");
    expect(say(row({ ...ms, action: "update", field: "check C1", old_value: "pending", new_value: "failed" }))).toBe("marked C1 failed on PAY-MS-1");
    expect(say(row({ ...ms, action: "update", field: "check C2 required", old_value: "required", new_value: "optional" }))).toBe("made C2 optional on PAY-MS-1");
    expect(say(row({ ...ms, action: "attach", field: "check", new_value: "C1 Replay 100 times" }))).toBe("added check C1 Replay 100 times to PAY-MS-1");
    expect(say(row({ ...ms, action: "update", field: "target_date", new_value: "2026-12-31" }))).toBe("changed the target date of PAY-MS-1");
  });

  test("the target links to the record", () => {
    expect(planningActivityText(row({}))!.targetRoute).toBe("/PAY/features/PAY-FEAT-1");
    expect(planningActivityText(row({ entity_type: "milestone", entity_label: "PAY-MS-3" }))!.targetRoute).toBe("/PAY/milestones/PAY-MS-3");
    expect(planningActivityText(row({ entity_label: null }))!.targetRoute).toBeNull();
  });
});
