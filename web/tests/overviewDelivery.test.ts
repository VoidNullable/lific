import { afterEach, describe, expect, test } from "bun:test";
import {
  loadDeliveryChoice,
  noteExcerpt,
  pickMilestone,
  quietLine,
  saveDeliveryChoice,
  targetLine,
  unseenBlocked,
  unseenBlockedRow,
} from "../src/lib/overview/delivery";

const store = new Map<string, string>();
(globalThis as { localStorage?: unknown }).localStorage = {
  getItem: (k: string) => store.get(k) ?? null,
  setItem: (k: string, v: string) => void store.set(k, v),
  removeItem: (k: string) => void store.delete(k),
};
afterEach(() => store.clear());

const ms = (id: number, status = "active") => ({ id, status }) as { id: number; status: "active" | "planned" };

describe("pickMilestone", () => {
  test("shows nothing when no Milestone is active", () => {
    expect(pickMilestone([], null)).toBeNull();
    expect(pickMilestone([ms(1, "planned")], 1)).toBeNull();
  });

  test("keeps the remembered choice while it is still active", () => {
    expect(pickMilestone([ms(1), ms(2)], 2)?.id).toBe(2);
  });

  test("falls back to the first active one when the choice closed or is unknown", () => {
    expect(pickMilestone([ms(1), ms(2)], 9)?.id).toBe(1);
    expect(pickMilestone([ms(1), ms(2)], null)?.id).toBe(1);
  });

  test("a planned (draft) Milestone is never picked", () => {
    expect(pickMilestone([ms(3, "planned"), ms(4)], 3)?.id).toBe(4);
  });
});

describe("remembered choice", () => {
  test("is per project and survives a reload", () => {
    saveDeliveryChoice(7, 12);
    expect(loadDeliveryChoice(7)).toBe(12);
    expect(loadDeliveryChoice(8)).toBeNull();
  });

  test("ignores junk", () => {
    store.set("lific:overview-milestone:7", "nope");
    expect(loadDeliveryChoice(7)).toBeNull();
  });
});

describe("targetLine", () => {
  const now = new Date(2026, 11, 17, 15, 0);
  const base = { status: "active" as const, target_date: null, activated_at: null, start_date: null };

  test("an active Milestone's target is a commitment with calendar days left", () => {
    const t = targetLine({ ...base, target_date: "2026-12-31", activated_at: "2026-12-03 15:00:00" }, now);
    expect(t).toEqual({ date: "Dec 31", draft: false, remaining: "14 days left", started: "Dec 3" });
  });

  test("today and past targets", () => {
    expect(targetLine({ ...base, target_date: "2026-12-17" }, now).remaining).toBe("Due today");
    expect(targetLine({ ...base, target_date: "2026-12-16" }, now).remaining).toBe("1 day past");
  });

  test("a planned Milestone's date is a draft and gets no countdown", () => {
    const t = targetLine({ ...base, status: "planned", target_date: "2027-01-16" }, now);
    expect(t.draft).toBe(true);
    expect(t.remaining).toBeNull();
    expect(t.date).toBe("Jan 16, 2027");
  });

  test("no target date, no target", () => {
    expect(targetLine(base, now)).toEqual({ date: null, draft: false, remaining: null, started: null });
  });
});

describe("quietLine", () => {
  const figures = { baseline: 2, scope: 2, added: 0, removed: 0, delivered: 2, baseline_delivered: 2, cancelled: 0, open: 0, blocked: 0 };
  const summary = { total: 1, required: 1, passed: 1, failed: 0, pending: 0, blocking: 0 };

  test("never calls open work ready", () => {
    expect(quietLine({ figures: { ...figures, delivered: 1, open: 1 }, check_summary: summary })).toBe(
      "No check or blocker is holding it. 1 Issue is still open.",
    );
  });

  test("never says no blocker while the figures count one", () => {
    const line = quietLine({ figures: { ...figures, delivered: 0, open: 2, blocked: 1 }, check_summary: summary });
    expect(line).toBe("No check is holding it. 1 of 2 open Issues is blocked.");
    expect(line).not.toContain("blocker is holding");
  });

  test("all closed with passed checks", () => {
    expect(quietLine({ figures, check_summary: summary })).toBe("Nothing outstanding. Every required check passed.");
    expect(quietLine({ figures, check_summary: { ...summary, required: 0 } })).toBe(
      "Nothing outstanding. Every Issue is closed.",
    );
  });
});

describe("unseenBlocked", () => {
  const blocker = { id: 90, project_id: 2, identifier: "SEC-1", title: "Secret", status: "todo" };
  const issue = (id: number, status: string, blocked_by: (typeof blocker)[] = []) =>
    ({ id, status, blocked_by }) as never;
  const figures = { baseline: 3, scope: 3, added: 0, removed: 0, delivered: 0, baseline_delivered: 0, cancelled: 0, open: 3, blocked: 1 };

  test("counts a blocked Issue whose only blocker was left out of the read", () => {
    expect(unseenBlocked({ figures, issues: [issue(1, "todo"), issue(2, "todo"), issue(3, "todo")] })).toBe(1);
  });

  test("is zero when every blocked Issue shows its blocker", () => {
    expect(unseenBlocked({ figures, issues: [issue(1, "todo", [blocker]), issue(2, "todo"), issue(3, "todo")] })).toBe(0);
  });

  test("ignores blockers on closed Issues and list payloads without rows", () => {
    const both = { ...figures, blocked: 2 };
    expect(unseenBlocked({ figures: both, issues: [issue(1, "todo", [blocker]), issue(2, "done", [blocker]), issue(3, "todo")] })).toBe(1);
    expect(unseenBlocked({ figures, issues: [] })).toBe(0);
  });

  test("the row names no private record", () => {
    expect(unseenBlockedRow(1)).toEqual({ title: "1 Issue is blocked", detail: "Its blocker is in a project you can’t open." });
    expect(unseenBlockedRow(2).title).toBe("2 Issues are blocked");
  });
});

test("noteExcerpt keeps underscores and stars inside words", () => {
  expect(noteExcerpt("Ledger rows share request ID rf_7c1e, _not_ a **retry**.")).toBe(
    "Ledger rows share request ID rf_7c1e, not a retry.",
  );
});

test("noteExcerpt keeps the first paragraph as plain text", () => {
  expect(noteExcerpt("Store **7** got two credits ([report](https://x.test)).\n\nSecond paragraph.")).toBe(
    "Store 7 got two credits (report).",
  );
  expect(noteExcerpt("a".repeat(300), 20)).toHaveLength(20);
});
