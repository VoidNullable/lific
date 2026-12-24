import { describe, expect, test } from "bun:test";
import type { Activity } from "../src/lib/api";
import { activityRoute, activityWords, pageRecord, previousParts, previousValue, wordsOnPage, type ActivityPart } from "../src/lib/activityWords";
import { parse, read, row, ROWS, triggerRows, type Fields } from "./activityRows";

const say = (a: Activity) => read(activityWords(a));

describe("activity words", () => {
  for (const entry of ROWS) {
    test(`${entry[0]} (${entry[1]} to ${entry[2]?.split("\n")[0]})`, () => expect(say(parse(entry))).toBe(entry[3]));
  }

  test("a record's own page calls it this, or leaves it out", () => {
    const withPage = new Set(["issue", "comment", "page", "plan", "plan_step", "feature", "milestone"]);
    for (const entry of ROWS) {
      const a = parse(entry);
      if (!withPage.has(a.entity_type)) continue;
      const self = a.entity_type === "feature" || a.entity_type === "milestone" ? a.entity_label! : undefined;
      const was = previousValue(a);
      const text = read(wordsOnPage(a, pageRecord([a], self))) + (was ? ` (was ${was})` : "");
      expect(`${entry[0]}: ${text}`).toBe(`${entry[0]}: ${entry[4]}`);
      expect(text).not.toContain(a.entity_label!);
    }
  });

  /** A sentence with its parts marked: "moved this to [status:Active]". */
  const drawn = (w: ReturnType<typeof activityWords>) => {
    const side = (text: string | null, where: ActivityPart["in"]) => {
      let out = text ?? "";
      for (const p of w.parts.filter((x) => x.in === where).sort((a, b) => b.at - a.at)) {
        expect(out.slice(p.at, p.at + p.text.length)).toBe(p.text);
        out = `${out.slice(0, p.at)}[${p.kind}:${p.route ?? p.text}]${out.slice(p.at + p.text.length)}`;
      }
      return out;
    };
    return [side(w.verb, "verb"), w.target, side(w.detail, "detail")].filter(Boolean).join(" ");
  };
  const own = (a: Activity) => drawn(wordsOnPage(a, pageRecord([a], /-(FEAT|MS)-/.test(a.entity_label!) ? a.entity_label! : undefined)));

  test("values keep their icon, pill or link", () => {
    const issue = (over: Fields) => own(row(over));
    expect(issue({ field: "status", new_value: "active" })).toBe("moved this to [status:Active]");
    expect(issue({ field: "status", new_value: "done" })).toBe("[status:closed] this");
    expect(issue({ field: "status", old_value: "done", new_value: "todo" })).toBe("[status:reopened] this");
    expect(issue({ field: "status", old_value: "done", new_value: "active" })).toBe("reopened this as [status:Active]");
    expect(issue({ field: "priority", new_value: "urgent" })).toBe("set this to [priority:urgent] priority");
    expect(issue({ entity_type: "page", field: "status", new_value: "active" })).toBe("marked this as [status:active]");
    // Pinned to its place, whatever the label is called.
    expect(issue({ action: "attach", field: "label", new_value: "label" })).toBe("added the label [label:label]");
    expect(issue({ action: "detach", field: "label", old_value: "the" })).toBe("removed the label [label:the]");
    expect(issue({ action: "link", field: "blocks", new_value: "OPS-7" })).toBe("marked this as a blocker of [record:/OPS/issues/OPS-7]");
    expect(issue({ action: "unassign", field: "assignee", old_value: "@max" })).toBe("unassigned [value:@max]");
    expect(issue({ action: "unwait", field: "user", old_value: "@max: Pick" })).toBe("cleared the wait [value:on @max]");
    expect(issue({ entity_type: "comment", action: "mention", new_value: "max" })).toBe("mentioned [value:@max]");
    expect(issue({ entity_type: "milestone", field: "check C1", new_value: "failed" })).toBe("marked C1 [failed:failed]");
    expect(issue({ entity_type: "milestone", field: "check C1", new_value: "passed" })).toBe("marked [value:C1 passed]");
  });

  test("every other record a row names is a link, and only when it can be opened", () => {
    for (const entry of ROWS) {
      const a = { ...parse(entry), plan_id: 3 };
      const w = activityWords(a);
      // A moved issue's old identifier is the issue itself.
      if (a.field === "project" || a.field === "identifier") continue;
      const named = `${w.verb} ${w.detail ?? ""}`.match(/\bPAY-(?:[A-Z]+-)?\d+\b/g) ?? [];
      expect(`${entry[0]}: ${w.parts.filter((p) => p.kind === "record").map((p) => p.text)}`).toBe(`${entry[0]}: ${named}`);
    }
    const linked = (over: Fields) => own(row({ entity_type: "milestone", action: "attach", field: "plan", new_value: "PAY-PLAN-1", ...over }));
    expect(linked({ plan_id: 3 })).toBe("added [record:/PAY/plans/3]");
    expect(linked({})).toBe("added PAY-PLAN-1");
    expect(linked({ field: "feature", new_value: "PAY-FEAT-2" })).toBe("added [record:/PAY/features/PAY-FEAT-2]");
    expect(own(row({ action: "link", field: "blocks", new_value: "a private issue" }))).toBe("marked this as a blocker of a private issue");
  });

  test("the replaced value is drawn like the new one", () => {
    const was = (over: Fields) => {
      const a = row(over);
      const [part] = previousParts(a, previousValue(a)!);
      return part && [part.kind, part.value ?? part.route, part.text];
    };
    expect(was({ field: "status", old_value: "todo", new_value: "done" })).toEqual(["status", "todo", "Todo"]);
    expect(was({ field: "priority", old_value: "high", new_value: "none" })).toEqual(["priority", "high", "high"]);
    expect(was({ entity_type: "plan", field: "anchor_issue", old_value: "PAY-3", new_value: "PAY-4" })).toEqual(["record", "/PAY/issues/PAY-3", "PAY-3"]);
    expect(was({ field: "module", old_value: "Billing", new_value: "Checkout" })).toBeUndefined();
  });

  test("another record's row on an issue's page keeps its name and calls the issue this", () => {
    const rows = [
      row({ action: "create", new_value: "Pay once" }),
      row({ entity_type: "milestone", action: "attach", field: "issue", new_value: "PAY-7", entity_title: "Pilot" }),
      row({ entity_type: "feature", action: "detach", field: "issue", old_value: "PAY-7" }),
      row({ entity_type: "plan", field: "anchor_issue", new_value: "PAY-7" }),
      row({ entity_type: "plan_step", field: "issue", new_value: "PAY-7" }),
      row({ entity_type: "plan_step", field: "issue", new_value: "PAY-71" }),
    ];
    const page = pageRecord(rows);
    expect(rows.map((a) => read(wordsOnPage(a, page)))).toEqual([
      "opened this issue",
      "added this to PAY-MS-1",
      "unlinked this from PAY-FEAT-1",
      "anchored PAY-PLAN-1 to this",
      "linked a step in PAY-PLAN-1 to this",
      "linked a step in PAY-PLAN-1 to PAY-71",
    ]);
    // The page shows its own title; another record brings its own.
    expect(rows.slice(0, 2).map((a) => wordsOnPage(a, page).title)).toEqual([null, "Pilot"]);
    // An issue whose loaded rows all come from a plan is still an issue.
    const step = row({ entity_type: "plan_step", action: "create" });
    expect(read(wordsOnPage(step, pageRecord([step], undefined, true)))).toBe("added a step to PAY-PLAN-1");
  });

  test("a moved issue's earlier rows are still its own", () => {
    const rows = [row({ action: "create", entity_label: "OPS-3" }), row({ field: "project", old_value: "OPS-3", new_value: "PAY-7" })];
    expect(rows.map((a) => read(wordsOnPage(a, pageRecord(rows))))).toEqual(["opened this issue", "moved this here from OPS-3"]);
  });

  test("every action and field the audit triggers write has words here", () => {
    const written = triggerRows();
    expect(written.size).toBeGreaterThan(80);
    const known = new Set(ROWS.map(([key]) => key));
    expect([...written].filter((key) => !known.has(key))).toEqual([]);
  });

  test("an action or field this build does not know still reads", () => {
    expect(say(row({ action: "auto-snooze" }))).toBe("recorded “auto snooze” on PAY-7");
    expect(say(row({ field: "story_points", new_value: "3" }))).toBe("changed the story points of PAY-7 to 3");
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
