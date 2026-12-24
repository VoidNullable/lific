// How Feature and Milestone audit rows read in an activity feed.
//
// They land in three feeds: the record's own, the project's, and the feed
// of every Issue they link (an Issue's feed carries the Feature or
// Milestone rows that name it). One phrasing has to read right in all
// three, so it always names both sides: "linked PAY-1 to PAY-FEAT-2",
// "marked C1 failed on PAY-MS-1".

import type { Activity } from "../../api";
import { parsePlanningIdentifier, recordRoute } from "./routes";

export interface PlanningActivityText {
  verb: string;
  /** The thing acted on (an identifier or a short value), if any. */
  value: string | null;
  /** Joins the value to the record: "to", "from", "on", "of". */
  joiner: string | null;
  /** The Feature or Milestone identifier. */
  target: string | null;
  /** Route of the target, when its identifier parses. */
  targetRoute: string | null;
}

const STATUS_VERB: Record<string, string> = {
  active: "activated",
  completed: "completed",
  cancelled: "cancelled",
  archived: "archived",
};

const FIELD_NAME: Record<string, string> = {
  goal: "the goal",
  description: "the description",
  start_date: "the start date",
  target_date: "the target date",
  module: "the home module",
  emoji: "the icon",
};

export function isPlanningActivity(a: Pick<Activity, "entity_type">): boolean {
  return a.entity_type === "feature" || a.entity_type === "milestone";
}

/** The phrase for a Feature or Milestone row, or null for any other row. */
export function planningActivityText(a: Activity): PlanningActivityText | null {
  if (!isPlanningActivity(a)) return null;
  const target = a.entity_label;
  const parsed = target ? parsePlanningIdentifier(target) : null;
  const targetRoute = parsed && target ? recordRoute(parsed.project, parsed.kind, target) : null;
  const text = (verb: string, value: string | null = null, joiner: string | null = null): PlanningActivityText => ({
    verb,
    value,
    joiner,
    target,
    targetRoute,
  });
  const field = a.field ?? "";

  switch (a.action) {
    case "create":
      return text("created");
    case "delete":
      return text("deleted");
    case "attach":
      if (field === "check") return text("added check", a.new_value, "to");
      return a.entity_type === "feature"
        ? text("linked", a.new_value, "to")
        : text("added", a.new_value, "to");
    case "detach":
      if (field === "check") return text("removed check", a.old_value, "from");
      return a.entity_type === "feature"
        ? text("unlinked", a.old_value, "from")
        : text("removed", a.old_value, "from");
    case "update": {
      const check = field.match(/^check (C\d+)(?: (title|description|required))?$/);
      if (check) {
        const [, label, part] = check;
        if (!part) return text("marked", `${label} ${a.new_value ?? "pending"}`, "on");
        if (part === "title") return text("renamed", label, "on");
        if (part === "description") return text("edited", label, "on");
        return text("made", `${label} ${a.new_value === "required" ? "required" : "optional"}`, "on");
      }
      if (field === "status") {
        // A Feature only becomes active again by leaving the archive.
        if (a.entity_type === "feature" && a.new_value === "active") return text("unarchived");
        const verb = STATUS_VERB[a.new_value ?? ""];
        return verb ? text(verb) : text("set the status of", null, null);
      }
      if (field === "title") return text("renamed");
      const name = FIELD_NAME[field] ?? field.replace(/_/g, " ");
      return text(`changed ${name} of`);
    }
    default:
      return text(a.action);
  }
}
