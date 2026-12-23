// What the acceptance checks of a Milestone say on screen (LIF-527), as pure
// functions over the server payload so the wording is unit-tested and the
// Milestone page, its deep links and the recording form cannot drift apart.
//
// Work and acceptance are separate questions. Nothing here completes a
// Milestone, turns checks into a percentage or treats an optional check as
// blocking: completion stays an explicit step on the Milestone itself.

import type {
  CheckResult,
  Milestone,
  MilestoneCheck,
  MilestoneCheckResult,
  RecordCheckResultInput,
} from "../../api";
import { checkLabel, milestoneRoute } from "../shared/routes";
import { milestoneIsClosed } from "../shared/marks";
import { parseServerTime, shortDay } from "../shared/milestoneModel";

/** Checks in their stable order: by number, never re-sorted by result, so
 *  a row keeps its place while its result changes. */
export function orderedChecks(m: Pick<Milestone, "checks">): MilestoneCheck[] {
  return [...m.checks].sort((a, b) => a.number - b.number);
}

/** The check that opens on its own when the page loads without a deep link:
 *  the first failed required check, else the first failed one. Pending
 *  checks stay closed; there is nothing to read yet. */
export function initiallyOpen(m: Pick<Milestone, "checks">): MilestoneCheck | null {
  const checks = orderedChecks(m);
  return (
    checks.find((c) => c.required && c.result === "failed") ??
    checks.find((c) => c.result === "failed") ??
    null
  );
}

/** The result row behind the check's current state, when one exists. */
export function currentRecord(check: MilestoneCheck): MilestoneCheckResult | null {
  const latest = check.history[0];
  return latest && latest.result === check.result ? latest : null;
}

/** Results before the current one, newest first. */
export function earlierRecords(check: MilestoneCheck): MilestoneCheckResult[] {
  return currentRecord(check) ? check.history.slice(1) : check.history;
}

export const RESULT_WORD: Record<CheckResult, string> = {
  failed: "Failed",
  passed: "Passed",
  pending: "Pending",
};

/** `in the web app`, `over MCP`: how a result reached the server. */
export function transportPhrase(transport: string): string {
  switch (transport) {
    case "web":
      return "in the web app";
    case "mcp":
      return "over MCP";
    case "api":
      return "through the API";
    case "cli":
      return "from the CLI";
    default:
      return "";
  }
}

/** `Dec 16, 2:04 PM`, with the year outside the current one. */
export function preciseTime(value: string, now: Date = new Date()): string {
  const date = parseServerTime(value);
  return date.toLocaleString("en-US", {
    month: "short",
    day: "numeric",
    ...(date.getFullYear() !== now.getFullYear() ? { year: "numeric" } : {}),
    hour: "numeric",
    minute: "2-digit",
  });
}

export interface RowMeta {
  /** `Failed`, `Passed`, `Pending`, or `No result yet`. Colored by result. */
  word: string;
  /** Who recorded the current result. */
  who: string | null;
  /** Short day of the current result. */
  when: string | null;
  /** The full sentence, for a tooltip and screen readers. */
  sentence: string;
}

/** The right-hand column of a check row: result, verifier and day. */
export function rowMeta(check: MilestoneCheck, now: Date = new Date()): RowMeta {
  const record = currentRecord(check);
  if (!record) {
    return { word: "No result yet", who: null, when: null, sentence: `${checkLabel(check)} has no result yet` };
  }
  const word = RESULT_WORD[record.result];
  const who = record.verified_by;
  return {
    word,
    who,
    when: shortDay(record.recorded_at, now),
    sentence: recordSentence(record, now),
  };
}

/** `Failed by opencode-blake on Dec 16, 2:04 PM over MCP`. */
export function recordSentence(record: MilestoneCheckResult, now: Date = new Date()): string {
  const by = record.verified_by ? ` by ${record.verified_by}` : "";
  const how = transportPhrase(record.transport);
  return `${RESULT_WORD[record.result]}${by} on ${preciseTime(record.recorded_at, now)}${how ? ` ${how}` : ""}`;
}

function listJoin(items: string[]): string {
  if (items.length <= 1) return items.join("");
  return `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;
}

/** The one sentence under the Acceptance heading: why the Milestone cannot
 *  be completed yet, that completing is still a separate step, or that the
 *  results are final. Null when there is nothing worth saying. */
export function sectionNote(m: Milestone, now: Date = new Date()): string | null {
  if (m.status === "completed" || m.status === "cancelled") {
    const how = m.status === "completed" ? "completed" : "cancelled";
    return m.closed_at
      ? `Results are final: the milestone was ${how} on ${shortDay(m.closed_at, now)}.`
      : `Results are final: the milestone was ${how}.`;
  }
  if (m.status !== "active" || m.checks.length === 0) return null;
  const blocking = orderedChecks(m).filter((c) => c.required && c.result !== "passed");
  if (blocking.length > 0) {
    const names = listJoin(blocking.map(checkLabel));
    return `The milestone stays open until ${names} ${blocking.length === 1 ? "passes" : "pass"}.`;
  }
  if (m.check_summary.blocking > 0) return "The milestone stays open until every required check passes.";
  if (m.check_summary.required === 0) return "Optional checks never block completing the milestone.";
  return "Every required check passed. Completing the milestone is still a separate step.";
}

/** Recording results and editing checks: editors, while the Milestone is
 *  not completed or cancelled. */
export function canChange(m: Pick<Milestone, "status">, editable: boolean): boolean {
  return editable && !milestoneIsClosed(m.status);
}

/** A check with results is history the server keeps: it cannot be deleted. */
export function canDelete(check: MilestoneCheck): boolean {
  return check.history.length === 0;
}

/** Once a required check has results it stays required. */
export function requiredIsLocked(check: MilestoneCheck): boolean {
  return check.required && check.history.length > 0;
}

/** Once a check has results, its title and description are what those
 *  results verified: rewording would carry a pass to a different
 *  criterion. A different criterion is a new check. */
export function wordingIsFixed(check: MilestoneCheck): boolean {
  return check.history.length > 0;
}

/** What a new check starts from when it replaces one whose wording is
 *  fixed: the recorded wording, to adjust. */
export interface CheckSeed {
  title: string;
  description: string;
}

/** The absolute link to a check, as Copy link puts it on the clipboard. */
export function checkUrl(
  location: { origin: string; pathname: string },
  project: string,
  m: Pick<Milestone, "identifier">,
  check: Pick<MilestoneCheck, "number">,
): string {
  return `${location.origin}${location.pathname}#${milestoneRoute(project, m.identifier, check.number)}`;
}

/** What an open check row shows: its evidence, the recording form, or the
 *  check's own wording being edited. */
export type RowMode = "view" | "record" | "edit";

// ── Recording a result ──────────────────────────────────────

export interface EvidenceFile {
  id: number;
  filename: string;
  mime: string;
  size: number;
}

export interface ResultDraft {
  result: CheckResult | null;
  note: string;
  url: string;
  file: EvidenceFile | null;
}

export function emptyDraft(): ResultDraft {
  return { result: null, note: "", url: "", file: null };
}

export function draftIsEmpty(draft: ResultDraft): boolean {
  return draft.result === null && !draft.note.trim() && !draft.url.trim() && !draft.file;
}

export const URL_MAX = 2048;

/** The server's rule for an evidence link, checked before sending so the
 *  person sees the problem next to the field. Null when fine or empty. */
export function urlProblem(raw: string): string | null {
  const url = raw.trim();
  if (!url) return null;
  if (url.length > URL_MAX) return `Links can be at most ${URL_MAX} characters.`;
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return "Enter a full link starting with https:// or http://.";
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return "Only https:// and http:// links can be evidence.";
  }
  return null;
}

/** The request body for a draft, or the reason it cannot be sent yet. */
export function draftInput(draft: ResultDraft): { ok: true; input: RecordCheckResultInput } | { ok: false; error: string } {
  if (!draft.result) return { ok: false, error: "Choose Passed, Failed or Pending." };
  const problem = urlProblem(draft.url);
  if (problem) return { ok: false, error: problem };
  const input: RecordCheckResultInput = { result: draft.result };
  const note = draft.note.trim();
  if (note) input.note = note;
  const url = draft.url.trim();
  if (url) input.url = url;
  if (draft.file) input.attachment_id = draft.file.id;
  return { ok: true, input };
}

/** Same content, same key: a retried send of an unchanged draft reuses its
 *  Idempotency-Key, so a reply lost on the way back can never record the
 *  result twice. Any edit makes it a new action with a new key. */
export function draftSignature(draft: ResultDraft): string {
  return JSON.stringify([draft.result, draft.note.trim(), draft.url.trim(), draft.file?.id ?? null]);
}

/** What moved between the check someone judged and the one stored now: its
 *  wording, or a result they haven't read. Null when they judged this one. */
export function judgedDifferently(judged: MilestoneCheck, stored: MilestoneCheck): string | null {
  const label = checkLabel(stored);
  if (judged.title !== stored.title || judged.description !== stored.description) {
    return `${label} was reworded while you were writing. It now asks: “${stored.title}”.`;
  }
  const latest = stored.history[0];
  if (latest && latest.id !== judged.history[0]?.id) {
    return `${label} got another result while you were writing: ${recordSentence(latest)}.`;
  }
  return null;
}

/** A draft as text, for copying out of a form that can't record it. */
export function draftText(draft: ResultDraft): string {
  return [draft.note.trim(), draft.url.trim(), draft.file?.filename ?? ""].filter(Boolean).join("\n");
}

/** The primary button names what it will record. */
export function submitLabel(result: CheckResult | null, saving: boolean): string {
  if (saving) return "Recording…";
  if (result === "failed") return "Record failure";
  if (result === "passed") return "Record pass";
  if (result === "pending") return "Reset to pending";
  return "Record result";
}

/** `C1 recorded as failed. The milestone stays open.` for the live region. */
export function recordedAnnouncement(m: Milestone, check: MilestoneCheck): string {
  const head = `${checkLabel(check)} recorded as ${check.result}.`;
  if (m.status !== "active") return head;
  return m.check_summary.blocking > 0
    ? `${head} The milestone stays open.`
    : `${head} Every required check passed; completing the milestone is still a separate step.`;
}

/** The check a write created: the highest number not seen before. */
export function newestCheck(before: Pick<Milestone, "checks">, after: Pick<Milestone, "checks">): MilestoneCheck | null {
  const known = new Set(before.checks.map((c) => c.id));
  const added = after.checks.filter((c) => !known.has(c.id)).sort((a, b) => b.number - a.number);
  return added[0] ?? null;
}

/** `example.com/pilot/retry-report/63`: a link without its scheme, for
 *  display; the full address stays in the href and the title. */
export function displayUrl(raw: string): string {
  try {
    const url = new URL(raw);
    const path = `${url.pathname === "/" ? "" : url.pathname}${url.search}${url.hash}`;
    return `${url.host}${path}`;
  } catch {
    return raw;
  }
}
