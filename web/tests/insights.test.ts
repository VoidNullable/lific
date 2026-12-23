import { describe, expect, test } from "bun:test";
import type { InsightsReport, Milestone, MilestoneIssue } from "../src/lib/api";
import { comparison, impediments, scopeHistory, type ScopeHistory } from "../src/lib/insights/milestone";
import { shortDay } from "../src/lib/planning/shared/milestoneModel";
import type { IssueRow, PageRow } from "../src/lib/sync/types";
import {
  currentWork, durations, flowHeadline, flowRecords, pageRow, stampDay, timedIssues, timeline, timeLabel,
  validReport, weekEnd, workGroups,
} from "../src/lib/insights/report";

function issue(id: number, status: string, extra: Partial<IssueRow> = {}): IssueRow {
  return {
    id, identifier: `PAY-${id}`, title: `Order ${id}`, kind: "issue", seq: id, deleted: false, status,
    priority: "none", module_id: null, sort_order: id, start_date: null, target_date: null,
    created_at: "2026-12-06 23:59:59", updated_at: "2026-12-07 00:00:00", preview: "", labels: [], ...extra,
  };
}

function report(): InsightsReport {
  const starts = ["2026-11-30", "2026-12-07"];
  const work = { score: 3, ready: false, blocked: true, waiting: false, claimed: false };
  return {
    weeks: 2,
    created_per_week: starts.map((week_start, i) => ({ week_start, count: [3, 2][i] })),
    closed_per_week: starts.map((week_start, i) => ({ week_start, count: [1, 2][i] })),
    status_counts: { total: 5, todo: 2, active: 1, cancelled: 1, done: 1, backlog: 0 },
    module_counts: [{ module_id: 1, name: "Tax", count: 2 }, { module_id: null, name: "No module", count: 3 }],
    top_actors: [], priority_counts: { urgent: 0, high: 1, medium: 0, low: 0, none: 4, total: 5 },
    details: {
      through: "2026-12-08",
      weeks: starts.map((week_start, i) => ({
        week_start, done: 1, cancelled: i, issue_changes: 5, page_changes: 2, comment_changes: 3,
        planning_changes: i, other_changes: 0,
      })),
      issues: [
        issue(1, "cancelled", { module_id: 1 }),
        issue(2, "todo", { labels: ["bug", "refund"], priority: "high", target_date: "2026-12-07" }),
        issue(3, "active", { module_id: 1, needs_human: true, target_date: "2026-12-08" }),
        issue(4, "todo", { created_at: "2026-12-07 00:00:00", labels: ["bug"] }),
        issue(5, "done", { created_at: "2026-12-07 00:00:01" }),
      ],
      work: { 2: work, 3: { ...work, waiting: true }, 4: { ...work, ready: true, blocked: false } },
      relations: [
        { source_id: 1, source_identifier: "PAY-1", target_id: 2, target_identifier: "PAY-2", relation_type: "blocks" },
        { source_id: 5, source_identifier: "PAY-5", target_id: 2, target_identifier: "PAY-2", relation_type: "blocks" },
      ],
      pages: [],
      outcomes: [
        { issue_id: 1, closed_at: "2026-12-07 00:00:00", elapsed_seconds: null },
        { issue_id: 5, closed_at: "2026-12-08 12:00:00", elapsed_seconds: 120 },
      ],
    },
  };
}

describe("project report", () => {
  test("UTC Sundays and Mondays land in distinct drill-downs, and the current week ends today", () => {
    const data = report();
    const [a, b] = timeline(data);
    expect(weekEnd(a.week_start, data.details.through)).toBe("2026-12-06");
    expect(weekEnd(b.week_start, data.details.through)).toBe("2026-12-08");
    expect(flowRecords(data, "opened", a).rows).toHaveLength(3);
    expect(flowRecords(data, "opened", b).rows).toHaveLength(2);
    expect(flowRecords(data, "done", b).rows.map(r => r.id)).toEqual(["PAY-5"]);
    expect(flowRecords(data, "cancelled", b).rows.map(r => r.id)).toEqual(["PAY-1"]);
    expect(flowRecords(data, "done", a).note).toContain("1 no longer available");
    expect(a.changes).toBe(10);
    expect(b.changes).toBe(11);
    expect(flowHeadline(5, 2, 1)).toBe("2 more issues opened than closed");
    expect(flowHeadline(0, 0, 0)).toBe("No issues opened or closed");
  });

  test("a partial report cannot silently count missing state as zero", () => {
    const data = report();
    expect(validReport(data, 2)).toBe(true);
    expect(validReport(data, 4)).toBe(false);
    data.details.weeks[1].cancelled = 0;
    expect(validReport(data, 2)).toBe(false);
    data.details.weeks[1].cancelled = 1;
    delete data.details.work[3];
    expect(validReport(data, 2)).toBe(false);
  });

  test("blockers, waits, readiness and deadlines retain the server's distinctions", () => {
    const data = report();
    const w = currentWork(data);
    expect(w.open).toHaveLength(3);
    expect(w.overdue.map(r => r.id)).toEqual([2]);
    expect(w.waiting.map(r => r.id)).toEqual([3]);
    expect(w.blocked.map(r => r.id)).toEqual([2, 3]);
    expect(w.ready.map(r => r.id)).toEqual([4]);
    expect(w.people.map(r => r.id)).toEqual([3]);
    expect(w.note(w.people[0])).toContain("Any person");
    expect(w.blockers.map(([source]) => source.id)).toEqual([1]);
    expect(w.note(data.details.issues[1])).toContain("Blocked by PAY-1");
    data.details.relations = [];
    expect(currentWork(data).note(data.details.issues[1])).toBe("Blocked · Due Dec 7, 2026");
  });

  test("modules include unassigned issues, labels overlap and age uses UTC calendar days", () => {
    const data = report();
    expect(workGroups(data, "module").map(g => [g.title, g.all.length, g.open.length, g.blocked.length]))
      .toEqual([["No module", 3, 2, 1], ["Tax", 2, 1, 1]]);
    expect(workGroups(data, "label").find(g => g.title === "bug")?.open).toHaveLength(2);
    expect(workGroups(data, "priority").map(g => g.title)).toEqual(["High", "No priority"]);
    data.details.issues[0].created_at = "2026-11-08 03:00:00";
    expect(workGroups(data, "age").map(g => g.title)).toEqual(["Under a week", "30 to 89 days"]);
  });
});

describe("time to done", () => {
  test("long outcomes stay in P90 but do not skew the adjusted average", () => {
    const issues = Array.from({ length: 22 }, (_, i) => issue(i, i < 20 ? "done" : "active"));
    const outcomes = issues.map(i => ({ issue_id: i.id, closed_at: "2026-12-07", elapsed_seconds: i.id < 17 ? 1800 : 32400 }));
    const samples = timedIssues(issues, outcomes);
    expect(durations(samples)).toEqual({ count: 20, median: 1800, average: 1800, p90: 32400, outliers: 3 });
    expect(durations([])).toBeNull();
    expect(timeLabel(1800)).toBe("30 min");
    expect(timeLabel(32400)).toBe("9h");
  });

  test("preserve a real zero duration and skip cancellations and unknown starts", () => {
    const data = report().details;
    data.outcomes[0].elapsed_seconds = 2;
    data.outcomes[1].elapsed_seconds = null;
    expect(timedIssues(data.issues, data.outcomes)).toHaveLength(0);
    data.outcomes[1].elapsed_seconds = 0;
    expect(durations(timedIssues(data.issues, data.outcomes))?.median).toBe(0);
  });
});

const activation = "2026-11-01 12:00:00";
function chosen(id: number, status: string, extra: Partial<MilestoneIssue> = {}): MilestoneIssue {
  return {
    id, identifier: `PAY-${id}`, title: `Order ${id}`, status, priority: "none", module_id: null,
    in_baseline: true, baseline_status: "todo", added_at: activation, sources: [], blocked_by: [], ...extra,
  };
}

function milestone(issues: MilestoneIssue[]): Milestone {
  const done = issues.filter(i => i.status === "done");
  const cancelled = issues.filter(i => i.status === "cancelled").length;
  const added = issues.filter(i => !i.in_baseline).length;
  return {
    id: 2, project_id: 1, sequence: 2, identifier: "PAY-MS-2", title: "Open ten stores", goal: "",
    status: "active", start_date: null, target_date: "2026-12-10", activated_at: activation, activated_by: null,
    closed_at: null, closed_by: null, created_at: activation, updated_at: activation, figures_final: false,
    figures: {
      baseline: issues.length - added, scope: issues.length, added, removed: 0, delivered: done.length,
      baseline_delivered: done.filter(i => i.in_baseline).length, cancelled,
      open: issues.length - done.length - cancelled, blocked: 0,
    },
    plan_count: 0, feature_count: 0, check_summary: { total: 0, required: 0, passed: 0, failed: 0, pending: 0, blocking: 0 },
    can_complete: true, issues, plans: [], features: [], removed: [], checks: [],
  };
}

function history(): ScopeHistory {
  const template = report().details.weeks[0];
  return {
    weeks: ["2026-11-09", "2026-11-16", "2026-11-23", "2026-11-30", "2026-12-07"]
      .map(week_start => ({ ...template, week_start })),
    through: "2026-12-08", detached: new Map(), outcomes: [],
  };
}

describe("milestone report", () => {
  test("adding 60 after completing 40 leaves 120 of 160, even with overlapping sources", () => {
    const issues = Array.from({ length: 100 }, (_, id) => chosen(id, id < 40 ? "done" : "todo"));
    for (let i = 100; i < 160; i++) issues.push(chosen(i, "todo", {
      in_baseline: false, baseline_status: undefined, sources: [
        { kind: "feature", id: 1, identifier: "PAY-FEAT-1", added_at: activation },
        { kind: "plan", id: 1, identifier: "PAY-PLAN-1", added_at: activation },
      ],
    }));
    const view = comparison(milestone(issues), "PAY");
    expect(view.start?.counts.open).toBe(100);
    expect(view.current.counts).toEqual({ done: 40, open: 120, cancelled: 0 });
    expect(view.difference).toBe(20);
    expect(view.added).toHaveLength(60);
    expect(view.sources.filter(s => s.kind).map(s => s.rows.open.length)).toEqual([60, 60]);
  });

  test("closed figures and the starting snapshot survive later changes and lost issue links", () => {
    const m = milestone([chosen(1, "done"), chosen(2, "cancelled")]);
    m.figures.baseline = 3;
    m.figures.removed = 1;
    m.removed = [{ id: 3, title: "Removed", identifier: "PAY-3", baseline_status: "done", status: null }];
    const before = comparison(m, "PAY");
    expect(before.start?.counts).toEqual({ open: 2, done: 1, cancelled: 0 });
    expect(before.current.counts).toEqual({ open: 0, done: 1, cancelled: 1 });
    expect(before.removed[0].path).toBeUndefined();
    m.figures_final = true;
    m.status = "completed";
    m.issues[0].status = "active";
    const after = comparison(m, "PAY");
    expect(after.current.counts).toEqual(before.current.counts);
    expect(after.current.rows).toBeNull();
    expect(scopeHistory(m, history())).toBeNull();
  });

  test("only new in-scope completions support a pace, separate from prefinished and cancelled work", () => {
    const m = milestone([
      chosen(1, "done", { baseline_status: "done" }),
      chosen(2, "done", { in_baseline: false, added_at: "2026-11-23 14:00:00" }),
      chosen(3, "cancelled"), chosen(4, "todo"), chosen(5, "done"),
    ]);
    m.removed = [{ id: 6, title: "Gone", identifier: "PAY-6", baseline_status: "todo", status: "done" }];
    const h = history();
    h.detached.set(6, "2026-11-29 17:00:00");
    h.outcomes = [1, 2, 3, 5, 6].map(id => ({
      issue_id: id, elapsed_seconds: 480, closed_at: id === 1 ? activation : "2026-11-23 13:00:00",
    }));
    const result = scopeHistory(m, h)!;
    expect(result.active[0].rows.done.map(row => row.id)).toEqual(["PAY-5"]);
    expect(result.active[0].rows.cancelled).toHaveLength(1);
    expect(result.active[0].rows.removed).toHaveLength(1);
    expect(result.active[0].rows.added).toHaveLength(1);
    expect(result.timing?.count).toBe(1);
    expect(result.pace).toBeNull();
  });

  test("pace needs sustained completions in full weeks and excludes the current week", () => {
    const m = milestone(Array.from({ length: 13 }, (_, i) => chosen(i, i < 9 ? "done" : "todo")));
    const h = history();
    h.outcomes = Array.from({ length: 9 }, (_, i) => ({
      issue_id: i, closed_at: `${h.weeks[Math.floor(i / 2)].week_start} 12:00:00`, elapsed_seconds: null,
    }));
    expect(scopeHistory(m, h)?.pace).toEqual({ recent: 8, weeks: 2, beyondTarget: true });
    m.activated_at = "2026-11-09 15:00:00";
    expect(scopeHistory(m, h)?.pace).toBeNull();
    m.activated_at = activation;
    for (const o of h.outcomes) o.closed_at = "2026-11-30 12:00:00";
    expect(scopeHistory(m, h)?.pace).toBeNull();
  });

  test("a shared prerequisite is one bottleneck with only its open dependents", () => {
    const blocker = { id: 4, identifier: "BILL-4", title: "Tax", status: "cancelled", project_id: 8 };
    const m = milestone(["active", "todo", "done"].map((s, i) => chosen(i, s, { blocked_by: [blocker] })));
    const { blockers } = impediments(m, "PAY");
    expect(blockers).toHaveLength(1);
    expect(blockers[0].held).toHaveLength(2);
    expect(blockers[0].source.path).toBe("/BILL/issues/BILL-4");
  });
});

describe("dates around the reader's midnight", () => {
  // Date formatting keeps the zone a process started in, so each zone gets
  // its own run of this block.
  const zone = process.env.INSIGHTS_ZONE;

  // The last minute of Dec 22 and the first of Dec 23 in each zone, in UTC.
  for (const [tz, before, after] of [
    ["America/Chicago", "2026-12-23 05:59:00", "2026-12-23 06:00:00"],
    ["UTC", "2026-12-22 23:59:00", "2026-12-23 00:00:00"],
    ["Asia/Tokyo", "2026-12-22 14:59:00", "2026-12-22 15:00:00"],
  ]) {
    test(`${tz}: timestamps show the reader's day and weeks stay UTC`, () => {
      if (!zone) {
        const run = Bun.spawnSync([process.execPath, "test", import.meta.path, "-t", `${tz}: timestamps`], {
          env: { ...process.env, TZ: tz, INSIGHTS_ZONE: tz }, stderr: "pipe",
        });
        const output = run.stderr.toString();
        expect(run.exitCode, output).toBe(0);
        expect(output).toContain("1 pass");
        return;
      }
      for (const [ts, day] of [[before, "Dec 22"], [after, "Dec 23"]]) {
        const now = new Date(`${ts.replace(" ", "T")}Z`);
        expect(stampDay(ts)).toBe(day);
        expect(stampDay(ts)).toBe(shortDay(ts, now));
        expect(pageRow("PAY", { status: "active", updated_at: ts } as PageRow).note).toContain(`Edited ${day}, 2026`);

        const m = milestone([chosen(1, "todo", { in_baseline: false, added_at: ts }), chosen(2, "done")]);
        expect(comparison(m, "PAY").added[0].note).toBe(`Added ${day}`);
        const h = history();
        h.weeks = [{ ...h.weeks[0], week_start: "2026-12-21" }];
        h.through = "2026-12-23";
        h.outcomes = [{ issue_id: 2, closed_at: ts, elapsed_seconds: null }];
        m.removed = [{ id: 3, title: "Gone", identifier: "PAY-3", baseline_status: "todo", status: "todo" }];
        h.detached.set(3, ts);
        const [week] = scopeHistory(m, h)!.active;
        expect(week.start).toBe("2026-12-21");
        expect(week.rows.added[0].note).toBe(`Added ${day}, 2026`);
        expect(week.rows.done[0].note).toBe(`${day}, 2026`);
        expect(week.rows.removed[0].note).toContain(`Removed ${day}, 2026`);

        const data = report();
        data.details.issues[3].updated_at = before;
        data.details.work[4].blocked = false;
        expect(currentWork(data, now).note(data.details.issues[3])).toBe(day === "Dec 22" ? "Updated today" : "Updated 1d ago");
      }
      // Sunday 23:59:59 and Monday 00:00 UTC keep their weeks in every zone.
      const data = report();
      const [first, second] = timeline(data);
      expect(flowRecords(data, "opened", first).rows).toHaveLength(3);
      expect(flowRecords(data, "opened", second).rows).toHaveLength(2);
      expect(flowRecords(data, "opened", second).note).toStartWith("Dec 7 to Dec 8 UTC");
      expect(flowRecords(data, "opened", second).rows[0].note).toBe(tz === "America/Chicago" ? "Dec 6, 2026" : "Dec 7, 2026");
    });
  }
});
