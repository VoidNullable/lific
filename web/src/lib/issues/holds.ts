// What holds an issue, and when it is due, as the full issue and its preview
// both say it.
//
// A blocker holds until it is done; cancelling it does not clear the block.
// That is the server's `HAS_BLOCKER` rule (src/db/queries/issues.rs), so the
// UI never calls an issue free that `workable` leaves out, or the reverse.

import type { Issue, IssueWait, WaitState } from "../api";
import { TERMINAL_STATUSES } from "./grouping";
import { describeWait, formatDay, localDay } from "./waits";

export type BlockerIssue = Pick<Issue, "id" | "identifier" | "title" | "status">;

export interface Blocker {
  id: string;
  /** Missing when its status could not be read: it may still hold. */
  other: BlockerIssue | undefined;
}

export interface HeldWait {
  wait: IssueWait;
  state: WaitState;
  headline: string;
}

export interface Holds {
  /** Blocking issues that are not done. */
  blockers: Blocker[];
  /** Something unfinished in a project the reader can't open holds it too. */
  hidden: boolean;
  /** A blocker's status is still on its way, so it is not in `blockers`. */
  checking: boolean;
  /** Uncleared waits, the most pressing first. */
  waits: HeldWait[];
}

const PROMINENCE: Record<WaitState, number> = { overdue: 0, holding: 1, due: 2 };

/** `related` maps identifiers to the issues read so far, `ready` says that
 *  every read has settled, and `today` is the server's day. */
export function holdsOf(
  issue: Issue,
  related: Map<string, BlockerIssue>,
  ready: boolean,
  today: string | null,
): Holds {
  const all = [...new Set(issue.blocked_by ?? [])].map((id) => ({ id, other: related.get(id) }));
  return {
    blockers: all.filter(({ other }) => (other ? other.status !== "done" : ready)),
    hidden: issue.hidden_blocker === true,
    checking: !ready && all.some(({ other }) => !other),
    waits: (issue.waits ?? [])
      .map((wait) => ({ wait, ...describeWait(wait, today) }))
      .sort((a, b) => PROMINENCE[a.state] - PROMINENCE[b.state]),
  };
}

export interface Due {
  /** `Dec 26`, `Today`, `Tomorrow`, or `Overdue, Dec 10`. */
  value: string;
  /** The same as a sentence: `Due Dec 26`, `Overdue, due Dec 10`. */
  text: string;
  tone: string;
}

/** The due date in words, or null without one. A closed issue is never
 *  late, so it only names the date. */
export function describeDue(issue: Pick<Issue, "target_date" | "status">, nowMs: number): Due | null {
  const day = issue.target_date;
  if (!day) return null;
  const date = formatDay(day);
  const plain: Due = { value: date, text: `Due ${date}`, tone: "" };
  if (TERMINAL_STATUSES.includes(issue.status)) return plain;
  const ahead = (days: number) => {
    const d = new Date(nowMs);
    d.setDate(d.getDate() + days);
    return localDay(d);
  };
  const soon = "text-[var(--warn-text)]";
  if (day < ahead(0)) {
    return { value: `Overdue, ${date}`, text: `Overdue, due ${date}`, tone: "text-[var(--error)] font-medium" };
  }
  if (day === ahead(0)) return { value: "Today", text: "Due today", tone: soon };
  if (day === ahead(1)) return { value: "Tomorrow", text: "Due tomorrow", tone: soon };
  return day <= ahead(3) ? { ...plain, tone: soon } : plain;
}
