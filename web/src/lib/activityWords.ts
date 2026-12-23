// How an audit row reads: the one set of words for the project's activity
// log, the Overview's recent activity and any other feed.
//
// Every row becomes "{actor} {verb} {target} {detail}", which reads as a
// sentence with or without the title behind it: "ada marked PAY-6 as a
// blocker of PAY-7". The rows come from the audit triggers in `migrations/`;
// tests/activityWords.test.ts reads those files and fails when a trigger
// writes an action or field that has no words here.

import type { Activity } from "./api";
import { formatDay, formatWindow } from "./issues/waits";
import { HUMAN } from "./issues/assignees";
import { statusLabel } from "./issues/grouping";
import { isPlanningActivity, planningActivityText } from "./planning/shared/activity";
import { milestoneRoute, parsePlanningIdentifier } from "./planning/shared/routes";

export interface ActivityWords {
  verb: string;
  /** The thing acted on: an identifier, a module, label or folder name. */
  target: string | null;
  /** Finishes the sentence: "to Active", "as a blocker of PAY-7". */
  detail: string | null;
  /** What the sentence is about, by name: the check or step it changed,
   *  else the issue, page, plan, feature or milestone. */
  title: string | null;
  /** A check that failed. */
  failed: boolean;
  /** The values in `verb` and `detail` that read faster as more than text. */
  parts: ActivityPart[];
}

/** A stretch of a sentence with a look of its own: a status or priority with
 *  its icon, a label pill, a link to another record, or a plain value. */
export interface ActivityPart {
  in: "verb" | "detail";
  /** Where `text` starts in it. */
  at: number;
  text: string;
  kind: "status" | "priority" | "label" | "record" | "failed" | "value";
  /** The status or priority itself. */
  value?: string;
  /** Where a record opens. */
  route?: string;
}

type Sentence = Pick<ActivityWords, "verb" | "target" | "detail"> & { title?: string | null };

const CHECK_RESULT = /^check (C\d+)$/;

/** The label of the check a row records a failure for, or null. */
export function failedCheck(a: Activity): string | null {
  if (a.entity_type !== "milestone" || a.action !== "update" || a.new_value !== "failed") return null;
  return a.field?.match(CHECK_RESULT)?.[1] ?? null;
}

/** Whether the row records any check result. */
export function isCheckResult(a: Activity): boolean {
  return a.entity_type === "milestone" && a.action === "update" && CHECK_RESULT.test(a.field ?? "");
}

function clip(value: string, max = 60): string {
  const flat = value.replace(/\s+/g, " ").trim();
  return flat.length > max ? `${flat.slice(0, max - 1).trimEnd()}…` : flat;
}

const quoted = (value: string) => `“${clip(value)}”`;
const spaced = (value: string) => value.replace(/[_-]+/g, " ");
const withArticle = (word: string) => `${/^[aeiou]/i.test(word) ? "an" : "a"} ${word}`;

/** "issue" and "page" speak through their identifiers; a module or label
 *  target is a bare name, so its kind goes in front. */
const NAMED = new Set(["module", "label", "folder"]);
const kindBefore = (type: string) => (NAMED.has(type) ? `${type} ` : "");

/** The name an entry carries itself, for a record that is gone. */
function entryTitle(a: Activity): string | null {
  if (!["issue", "page", "plan", "plan_step", "feature", "milestone"].includes(a.entity_type)) return null;
  if (a.action === "create" || a.action === "restore") return a.new_value;
  if (a.action === "delete") return a.old_value;
  return null;
}

/** One row as words. */
export function activityWords(a: Activity): ActivityWords {
  const s = sentence(a);
  const title = s.title !== undefined ? s.title : (a.part_title ?? entryTitle(a) ?? a.entity_title);
  return {
    verb: s.verb,
    target: s.target,
    detail: s.detail,
    title: title || null,
    failed: failedCheck(a) !== null,
    parts: sentenceParts(a, s),
  };
}

/** Rows whose value is the identifier of another record. A moved issue's old
 *  identifier is left out: it names the issue itself. */
function namesRecord(a: Activity): boolean {
  if (a.action === "link" || a.action === "unlink") return true;
  if (a.action === "attach" || a.action === "detach") return ["issue", "plan", "feature"].includes(a.field ?? "");
  return a.action === "update" && (a.field === "anchor_issue" || (a.entity_type === "plan_step" && a.field === "issue"));
}

/** Where an identifier in a row's values opens. A plan's page goes by its id,
 *  which the server sends while the plan exists. "a private issue" and
 *  anything else that is not an identifier has none. */
function recordRoute(a: Activity, identifier: string): string | null {
  const planning = parsePlanningIdentifier(identifier);
  if (planning) return `/${planning.project}/${planning.kind}s/${identifier}`;
  const match = identifier.match(/^([A-Za-z][A-Za-z0-9_]*)-(PLAN-)?\d+$/);
  if (!match) return null;
  if (match[2]) return a.plan_id ? `/${match[1]}/plans/${a.plan_id}` : null;
  return `/${match[1]}/issues/${identifier}`;
}

function sentenceParts(a: Activity, { verb, detail }: Sentence): ActivityPart[] {
  const parts: ActivityPart[] = [];
  /** `lead` pins the text to its place: a label can be called "label". */
  const mark = (where: "verb" | "detail", lead: string, text: string | null | undefined, rest: Pick<ActivityPart, "kind" | "value" | "route">) => {
    const at = text ? ((where === "verb" ? verb : detail) ?? "").indexOf(lead + text) : -1;
    if (text && at >= 0) parts.push({ in: where, at: at + lead.length, text, ...rest });
  };
  const value = a.new_value ?? a.old_value;

  if (namesRecord(a) && value) {
    const route = recordRoute(a, value);
    if (route) for (const where of ["verb", "detail"] as const) mark(where, " ", value, { kind: "record", route });
  }
  if (a.field === "label") mark("verb", "the label ", value, { kind: "label" });
  if (a.action === "update" && a.new_value) {
    if (a.field === "status" && (a.entity_type === "issue" || a.entity_type === "page")) {
      const shown = a.entity_type === "issue" ? statusLabel(a.new_value) : spaced(a.new_value);
      const status = { kind: "status", value: a.new_value } as const;
      // "closed", "cancelled" and "reopened" say the status themselves.
      if (detail) for (const lead of ["to ", "as "]) mark("detail", lead, shown, status);
      else mark("verb", "", verb, status);
    }
    if (a.field === "priority") mark("detail", "to ", a.new_value, { kind: "priority", value: a.new_value });
  }
  if (isCheckResult(a) && failedCheck(a) === null) mark("verb", "marked ", `${a.field!.slice(6)} ${a.new_value}`, { kind: "value" });
  if (a.field?.endsWith(" required")) mark("verb", "made ", verb.match(/^made (C\d+ \w+)/)?.[1], { kind: "value" });
  if (failedCheck(a)) mark("verb", " ", "failed", { kind: "failed" });
  if (a.action === "unassign") mark("verb", "unassigned ", a.old_value, { kind: "value" });
  if (a.action === "unwait") mark("verb", "wait ", verb.match(/wait ((?:on|until) .*) (?:from|on)$/)?.[1], { kind: "value" });
  if (a.action === "mention") mark("verb", "mentioned ", a.new_value && `@${a.new_value}`, { kind: "value" });
  return parts;
}

function sentence(a: Activity): Sentence {
  const target = a.entity_label;
  const say = (verb: string, detail: string | null = null, title?: string | null): Sentence => ({ verb, target, detail, title });

  switch (a.entity_type) {
    case "comment":
      return comment(a, say);
    case "plan":
      return plan(a, say) ?? record(a, say);
    case "plan_step":
      return step(a, say) ?? other(a, say);
    case "project":
      return project(a);
    case "member":
      return member(a);
    case "repo_binding":
      if (a.action === "create") return say("bound a repository to");
      if (a.action === "delete") return say("unbound a repository from");
      if (a.field === "project") return say("moved a repository binding to", a.old_value && `from ${a.old_value}`);
      return other(a, say);
    case "repo_identity": {
      const kind = (a.new_value ?? a.old_value) === "root" ? "root commit" : "remote";
      if (a.action === "create") return say(`added the repository ${kind}`);
      if (a.action === "delete") return say(`removed the repository ${kind}`);
      return other(a, say);
    }
    default:
      return record(a, say);
  }
}

type Say = (verb: string, detail?: string | null, title?: string | null) => Sentence;

function comment(a: Activity, say: Say): Sentence {
  switch (a.action) {
    case "create":
      return say("commented on");
    case "update":
      return say("edited a comment on");
    case "delete":
      return say("deleted a comment on");
    case "restore":
      return say("restored a comment on");
    case "mention":
      return say(`mentioned ${a.new_value ? `@${a.new_value}` : "someone"} on`);
    default:
      return other(a, say);
  }
}

function plan(a: Activity, say: Say): Sentence | null {
  if (a.action === "auto-complete") return say("completed", "because every step was resolved");
  if (a.action === "auto-reopen") return say("reopened", "because a step reopened");
  if (a.action === "auto-archive") return say("archived", "because its issue closed");
  if (a.action !== "update") return null;
  if (a.field === "status") {
    if (a.new_value === "done") return say("completed");
    if (a.new_value === "archived") return say("archived");
    if (a.new_value === "active") return say("reopened");
  }
  if (a.field === "anchor_issue") {
    return a.new_value ? say("anchored", `to ${a.new_value}`) : say("detached", `from ${a.old_value ?? "its issue"}`);
  }
  return null;
}

function step(a: Activity, say: Say): Sentence | null {
  switch (a.action) {
    case "create":
      return say("added a step to");
    case "delete":
      return say("removed a step from");
    case "auto-complete":
      return say("checked off a step in", "because its issue closed");
    case "auto-reopen":
      return say("reopened a step in", "because its issue reopened");
    case "update":
      if (a.field === "done") return say(a.new_value === "1" ? "checked off a step in" : "reopened a step in");
      if (a.field === "title") return say("renamed a step in", a.new_value && `to ${quoted(a.new_value)}`, null);
      if (a.field === "description") return say("edited a step in");
      if (a.field === "issue") {
        return a.new_value
          ? say("linked a step in", `to ${a.new_value}`)
          : say("unlinked a step in", `from ${a.old_value ?? "its issue"}`);
      }
  }
  return null;
}

function project(a: Activity): Sentence {
  const say = (verb: string, detail: string | null = null): Sentence => ({ verb, target: null, detail });
  if (a.action === "create") return say("created the project");
  if (a.action === "delete") return say("deleted the project");
  if (a.action === "update") {
    switch (a.field) {
      case "name":
        return say("renamed the project", a.new_value && `to ${quoted(a.new_value)}`);
      case "identifier":
        return say("changed the project identifier", `from ${a.old_value} to ${a.new_value}`);
      case "description":
        return say("edited the project description");
      case "emoji":
        return say("changed the project icon");
      case "lead":
        return a.new_value
          ? say(`made @${a.new_value} the project lead`)
          : say(`removed ${a.old_value ? `@${a.old_value}` : "someone"} as project lead`);
      case "is_public":
        return say(a.new_value === "public" ? "published the project" : "unpublished the project");
    }
    return say(`changed the project ${spaced(a.field ?? "settings")}`);
  }
  return say(`recorded “${spaced(a.action)}” on the project`);
}

function member(a: Activity): Sentence {
  const who = a.entity_label ? `@${a.entity_label}` : "a deleted user";
  const say = (verb: string, detail: string | null = null): Sentence => ({ verb, target: null, detail });
  if (a.action === "create") return say(`added ${who} to the project`, a.new_value && `as ${withArticle(a.new_value)}`);
  if (a.action === "delete") return say(`removed ${who} from the project`);
  if (a.action === "update" && a.new_value) return say(`made ${who} ${withArticle(a.new_value)}`);
  return say(`changed the membership of ${who}`);
}

/** Relations are stored on their source: `blocks` on PAY-6 with PAY-7 means
 *  PAY-6 blocks PAY-7. */
function relation(a: Activity, say: Say): Sentence {
  const linked = a.action === "link";
  const end = (linked ? a.new_value : a.old_value) ?? "another issue";
  if (a.field === "blocks") return say(linked ? "marked" : "removed", `as a blocker of ${end}`);
  if (a.field === "duplicate") return say(linked ? "marked" : "removed", `as a duplicate of ${end}`);
  return linked ? say("linked", `to ${end}`) : say("unlinked", `from ${end}`);
}

/** A wait is stored as "@max", "2026-12-28" or "2026-12-28..2026-12-30",
 *  then ": " and its note when it has one. */
function wait(a: Activity, say: Say): Sentence {
  const started = a.action === "wait";
  const value = (started ? a.new_value : a.old_value) ?? "someone";
  const split = value.indexOf(": ");
  const subject = split < 0 ? value : value.slice(0, split);
  const note = split < 0 ? "" : `: ${clip(value.slice(split + 2))}`;
  if (a.field === "date") {
    const [earliest, latest] = subject.split("..");
    const day = formatWindow(earliest, latest ?? earliest);
    return started ? say("set", `to wait until ${day}${note}`) : say(`cleared the wait until ${day} on`);
  }
  return started ? say("set", `to wait on ${subject}${note}`) : say(`cleared the wait on ${subject} from`);
}

function status(a: Activity, say: Say): Sentence {
  const to = a.new_value ?? "";
  if (a.entity_type === "issue") {
    if (to === "done") return say("closed");
    if (to === "cancelled") return say("cancelled");
    if (a.old_value === "done" || a.old_value === "cancelled") {
      return say("reopened", to === "todo" ? null : `as ${statusLabel(to)}`);
    }
    return say("moved", `to ${statusLabel(to)}`);
  }
  return say(`marked ${kindBefore(a.entity_type)}`.trimEnd(), `as ${spaced(to)}`);
}

/** Issues, pages, plans, modules, labels, folders, features, milestones. */
function record(a: Activity, say: Say): Sentence {
  const type = a.entity_type;
  const kind = kindBefore(type);
  switch (a.action) {
    case "create":
      if (type === "issue") return say("opened");
      return say(isPlanningActivity(a) ? "created" : `created ${spaced(type)}`);
    case "delete":
      return say(`deleted ${kind}`.trimEnd());
    case "restore":
      return say(`restored ${kind}`.trimEnd());
    case "link":
    case "unlink":
      return relation(a, say);
    case "wait":
    case "unwait":
      return wait(a, say);
    case "assign":
      return say(a.new_value === HUMAN ? "marked" : "assigned", a.new_value === HUMAN ? "for any person" : `to ${a.new_value ?? "someone"}`);
    case "unassign":
      return say(a.old_value === HUMAN ? "cleared the any-person mark from" : `unassigned ${a.old_value ?? "someone"} from`);
    case "attach":
    case "detach": {
      const added = a.action === "attach";
      const value = (added ? a.new_value : a.old_value) ?? "";
      if (a.field === "label") return say(added ? `added the label ${value} to` : `removed the label ${value} from`);
      const check = a.field === "check" ? value.match(/^(C\d+) (.*)$/s) : null;
      if (check) return say(added ? `added check ${check[1]} to` : `removed check ${check[1]} from`, null, check[2]);
      return planning(a, say) ?? say(added ? `added ${value} to` : `removed ${value} from`);
    }
    case "update":
      return update(a, say, kind);
    default:
      return other(a, say);
  }
}

function planning(a: Activity, say: Say): Sentence | null {
  const text = planningActivityText(a);
  return text && say([text.verb, text.value, text.joiner].filter(Boolean).join(" "));
}

const DATE: Record<string, string> = { start_date: "start date", target_date: "target date" };

function update(a: Activity, say: Say, kind: string): Sentence {
  const field = a.field ?? "";
  if (field.startsWith("check ")) return planning(a, say) ?? other(a, say);
  if (DATE[field]) {
    return a.new_value
      ? say(`set the ${DATE[field]} of`, `to ${formatDay(a.new_value)}`)
      : say(`cleared the ${DATE[field]} of`);
  }
  switch (field) {
    case "status":
      return isPlanningActivity(a) ? (planning(a, say) ?? status(a, say)) : status(a, say);
    case "title":
      return say("renamed", a.new_value && `to ${quoted(a.new_value)}`, null);
    // The label already carries the new name.
    case "name":
      return say(`renamed ${kind}`.trimEnd(), a.old_value && `from ${quoted(a.old_value)}`);
    case "priority":
      return !a.new_value || a.new_value === "none" ? say("cleared the priority of") : say("set", `to ${a.new_value} priority`);
    case "module":
    case "folder":
      return a.new_value
        ? say("moved", `to ${field} ${a.new_value}`)
        : say("moved", `out of ${a.old_value ? `${field} ${a.old_value}` : `its ${field}`}`);
    case "project":
      return say("moved", `here from ${a.old_value ?? "another project"}`);
    case "content":
    case "content_diff":
      return say("edited");
    case "description":
    case "goal":
      return say(`edited the ${field} of ${kind}`.trimEnd());
    case "emoji":
      return say(`changed the icon of ${kind}`.trimEnd());
    default:
      return other(a, say);
  }
}

/** An action or field newer than this build. */
function other(a: Activity, say: Say): Sentence {
  const kind = kindBefore(a.entity_type);
  if (a.action === "update") {
    if (!a.field) return say(`updated ${kind}`.trimEnd());
    return say(`changed the ${spaced(a.field)} of ${kind}`.trimEnd(), a.new_value && `to ${clip(a.new_value)}`);
  }
  return say(`recorded “${spaced(a.action)}” on ${kind}`.trimEnd());
}

/** Whether the row changed text too long for a sentence. */
export function isLongText(a: Activity): boolean {
  return a.action === "update" && /^(description|content|content_diff|goal|check C\d+ description)$/.test(a.field ?? "");
}

/** The value a change replaced, when the sentence does not already say it. */
export function previousValue(a: Activity): string | null {
  const old = a.old_value;
  if (a.action !== "update" || !old || isLongText(a)) return null;
  switch (a.field) {
    case "done":
    case "project":
    case "emoji":
      return null;
    case "status":
      // "activated", "completed" and "archived" each have one way in.
      if (isPlanningActivity(a)) return null;
      return a.entity_type === "issue" ? statusLabel(old) : spaced(old);
    case "priority":
      return old === "none" ? null : old;
    case "title":
      return quoted(old);
    case "start_date":
    case "target_date":
      return formatDay(old);
    case "module":
    case "folder":
    case "anchor_issue":
    case "issue":
      return a.new_value ? old : null;
  }
  if (a.field?.startsWith("check ")) return a.field.endsWith(" title") ? quoted(old) : null;
  return clip(old);
}

/** How the replaced value looks, for the text {@link previousValue} gives. */
export function previousParts(a: Activity, text: string): ActivityPart[] {
  const part = (rest: Pick<ActivityPart, "kind" | "value" | "route">): ActivityPart[] => [{ in: "detail", at: 0, text, ...rest }];
  if (a.field === "status" && (a.entity_type === "issue" || a.entity_type === "page")) {
    return part({ kind: "status", value: a.old_value ?? "" });
  }
  if (a.field === "priority") return part({ kind: "priority", value: a.old_value ?? "" });
  const route = namesRecord(a) ? recordRoute(a, text) : null;
  return route ? part({ kind: "record", route }) : [];
}

/** The record a page's own history belongs to. */
export interface PageRecord {
  types: Set<string>;
  /** Every identifier it has had: an issue keeps its history when it moves. */
  labels: Set<string>;
}

const DOCUMENT = ["issue", "page", "comment"];

/** Whose history `items` is. A Feature or Milestone page says so (`self`), and
 *  `document` is an issue or page. Otherwise a feed without a row of an issue
 *  or page is a plan's, since plan rows also land on the issues they link. */
export function pageRecord(items: Activity[], self?: string, document = false): PageRecord {
  const kind = self ? parsePlanningIdentifier(self)?.kind : null;
  const types = new Set(
    kind ? [kind] : document || items.some((a) => DOCUMENT.includes(a.entity_type)) ? DOCUMENT : ["plan", "plan_step"],
  );
  const labels = new Set(items.filter((a) => types.has(a.entity_type)).flatMap((a) => a.entity_label ?? []));
  return { types, labels };
}

/** One row as words on a record's own page, where that record is "this" or
 *  goes without saying: "assigned this to @max", "commented". */
export function wordsOnPage(a: Activity, page: PageRecord): ActivityWords {
  const words = activityWords(a);
  if (!page.types.has(a.entity_type)) {
    // Another record's row names this one as its value.
    const named = [a.old_value, a.new_value].find((v) => v !== null && page.labels.has(v));
    const here = (text: string) => text.split(" ").map((word) => (word === named ? "this" : word)).join(" ");
    return named
      ? { ...words, verb: here(words.verb), detail: words.detail && here(words.detail), parts: words.parts.filter((p) => p.text !== named) }
      : words;
  }
  // The page shows the record's title; a step, a check and the name a plan
  // started with are not on it.
  const part = a.entity_type === "plan_step" || (a.entity_type === "plan" && a.action === "create") || a.field === "check" || a.field?.startsWith("check ");
  const own = { ...words, target: null, title: part ? words.title : null };
  if (a.action === "create" && a.entity_type !== "comment" && a.entity_type !== "plan_step") {
    return { ...own, verb: `${words.verb.split(" ")[0]} this ${spaced(a.entity_type)}` };
  }
  const verb = words.verb.replace(/ (of|on|to|from|in)$/, "");
  return { ...own, verb: verb === words.verb ? `${verb} this` : verb };
}

const IN_PROJECT = new Set(["project", "member", "repo_identity", ...NAMED]);

/** One row as words in a list of several projects. An identifier says which
 *  project it is in; a sentence without one ends "in PAY". */
export function wordsAcrossProjects(a: Activity, project: string): ActivityWords {
  const words = activityWords(a);
  const named =
    words.target === project ||
    (!IN_PROJECT.has(a.entity_type) && words.target?.startsWith(`${project}-`)) ||
    (a.field === "identifier" && a.new_value === project);
  if (named || !project) return words;
  return { ...words, detail: [words.detail, `in ${project}`].filter(Boolean).join(" ") };
}

/** Where a row leads inside `project`, or null when there is nothing to
 *  open: a deleted record, or a kind without a page of its own. */
export function activityRoute(a: Activity, project: string): string | null {
  if (a.action === "delete" && a.entity_type !== "comment" && a.entity_type !== "plan_step") return null;
  switch (a.entity_type) {
    case "issue":
      return a.entity_label ? `/${project}/issues/${a.entity_label}` : null;
    case "page":
      return `/${project}/pages/${a.entity_id}`;
    case "comment":
      if (a.issue_id !== null && a.entity_label) return `/${project}/issues/${a.entity_label}`;
      return a.page_id !== null ? `/${project}/pages/${a.page_id}` : null;
    case "module":
      return `/${project}/modules/${a.entity_id}`;
    case "plan":
      return `/${project}/plans/${a.entity_id}`;
    case "plan_step":
      return a.plan_id ? `/${project}/plans/${a.plan_id}` : null;
    case "feature":
    case "milestone": {
      const parsed = a.entity_label ? parsePlanningIdentifier(a.entity_label) : null;
      if (!parsed || !a.entity_label) return null;
      const check = a.field?.match(/^check C(\d+)/);
      if (check) return milestoneRoute(parsed.project, a.entity_label, Number(check[1]));
      return planningActivityText(a)?.targetRoute ?? null;
    }
    default:
      return null;
  }
}
