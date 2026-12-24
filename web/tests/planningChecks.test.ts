import { describe, expect, test } from "bun:test";
import type { Milestone, MilestoneCheck, MilestoneCheckResult } from "../src/lib/api";
import {
  canChange,
  canDelete,
  checkUrl,
  currentRecord,
  displayUrl,
  draftInput,
  draftSignature,
  earlierRecords,
  emptyDraft,
  initiallyOpen,
  newestCheck,
  orderedChecks,
  recordSentence,
  recordedAnnouncement,
  requiredIsLocked,
  rowMeta,
  sectionNote,
  submitLabel,
  urlProblem,
  wordingIsFixed,
} from "../src/lib/planning/checks/checksModel";

const NOW = new Date(2026, 11, 17, 12, 0);

function result(over: Partial<MilestoneCheckResult> = {}): MilestoneCheckResult {
  return {
    id: 1,
    result: "failed",
    note: "Store 7 got two credits.",
    url: null,
    attachment: null,
    verified_by: "opencode-blake",
    transport: "mcp",
    recorded_at: "2026-12-16 20:04:00",
    ...over,
  };
}

function check(number: number, over: Partial<MilestoneCheck> = {}): MilestoneCheck {
  return {
    id: number * 10,
    milestone_id: 1,
    number,
    identifier: `PAY-MS-1-C${number}`,
    title: `Check ${number}`,
    description: "",
    required: true,
    result: "pending",
    created_at: "2026-12-01 10:00:00",
    updated_at: "2026-12-01 10:00:00",
    history: [],
    ...over,
  };
}

function milestone(checks: MilestoneCheck[], over: Partial<Milestone> = {}): Milestone {
  const required = checks.filter((c) => c.required);
  return {
    id: 1,
    project_id: 1,
    sequence: 1,
    identifier: "PAY-MS-1",
    title: "Refunds pilot",
    goal: "",
    status: "active",
    start_date: null,
    target_date: null,
    activated_at: "2026-12-03 14:02:00",
    activated_by: "blake",
    closed_at: null,
    closed_by: null,
    created_at: "2026-12-01 10:00:00",
    updated_at: "2026-12-16 20:04:00",
    figures: { baseline: 3, scope: 3, added: 0, removed: 0, delivered: 3, baseline_delivered: 3, cancelled: 0, open: 0, blocked: 0 },
    figures_final: false,
    plan_count: 0,
    feature_count: 0,
    check_summary: {
      total: checks.length,
      required: required.length,
      passed: checks.filter((c) => c.result === "passed").length,
      failed: checks.filter((c) => c.result === "failed").length,
      pending: checks.filter((c) => c.result === "pending").length,
      blocking: required.filter((c) => c.result !== "passed").length,
    },
    can_complete: false,
    issues: [],
    plans: [],
    features: [],
    removed: [],
    checks,
    ...over,
  };
}

const failed = check(1, { result: "failed", history: [result()] });
const passed = check(2, { result: "passed", history: [result({ id: 2, result: "passed", verified_by: "blake", transport: "web" })] });
const optional = check(3, { required: false });

describe("order and arrival", () => {
  test("checks keep their number order whatever their result", () => {
    expect(orderedChecks(milestone([optional, passed, failed])).map((c) => c.number)).toEqual([1, 2, 3]);
  });

  test("the first failed required check opens on arrival, pending ones do not", () => {
    const optionalFailed = check(1, { required: false, result: "failed", history: [result()] });
    const requiredFailed = check(2, { result: "failed", history: [result()] });
    expect(initiallyOpen(milestone([optionalFailed, requiredFailed]))?.number).toBe(2);
    expect(initiallyOpen(milestone([optionalFailed]))?.number).toBe(1);
    expect(initiallyOpen(milestone([check(1), passed]))).toBeNull();
  });
});

describe("rows read as words", () => {
  test("a failed check names its result, verifier and day", () => {
    expect(rowMeta(failed, NOW)).toMatchObject({ word: "Failed", who: "opencode-blake" });
    expect(rowMeta(failed, NOW).when).toMatch(/^Dec 1[67]$/);
  });

  test("a check never recorded says so plainly", () => {
    expect(rowMeta(check(4), NOW)).toEqual({ word: "No result yet", who: null, when: null, sentence: "C4 has no result yet" });
  });

  test("the full sentence carries time and transport", () => {
    expect(recordSentence(result(), NOW)).toMatch(/^Failed by opencode-blake on Dec 1[67], \d{1,2}:04 [AP]M over MCP$/);
    expect(recordSentence(result({ transport: "system", verified_by: null }), NOW)).toMatch(/^Failed on Dec/);
  });

  test("a reset keeps the failure as an earlier result", () => {
    const reset = check(1, {
      result: "pending",
      history: [result({ id: 3, result: "pending", verified_by: "blake" }), result()],
    });
    expect(currentRecord(reset)?.id).toBe(3);
    expect(earlierRecords(reset).map((r) => r.id)).toEqual([1]);
    expect(rowMeta(reset, NOW).word).toBe("Pending");
  });
});

describe("why completion is unavailable", () => {
  test("names the blocking checks, failed or pending", () => {
    expect(sectionNote(milestone([failed, passed, optional]), NOW)).toBe("The milestone stays open until C1 passes.");
    expect(sectionNote(milestone([failed, check(2), optional]), NOW)).toBe("The milestone stays open until C1 and C2 pass.");
  });

  test("passing every required check completes nothing", () => {
    const m = milestone([passed, optional], { can_complete: true });
    expect(sectionNote(m, NOW)).toBe("Every required check passed. Completing the milestone is still a separate step.");
    expect(recordedAnnouncement(m, passed)).toContain("completing the milestone is still a separate step");
  });

  test("optional checks never block", () => {
    expect(sectionNote(milestone([optional]), NOW)).toBe("Optional checks never block completing the milestone.");
  });

  test("closed milestones are final and read-only", () => {
    const done = milestone([passed], { status: "completed", closed_at: "2026-12-17 09:00:00" });
    expect(sectionNote(done, NOW)).toBe("Results are final: the milestone was completed on Dec 17.");
    expect(canChange(done, true)).toBe(false);
    expect(canChange(milestone([]), false)).toBe(false);
    expect(canChange(milestone([], { status: "planned" }), true)).toBe(true);
    expect(sectionNote(milestone([failed], { status: "planned" }), NOW)).toBeNull();
  });
});

describe("editing a check", () => {
  test("results lock deletion and the required flag", () => {
    expect(canDelete(check(4))).toBe(true);
    expect(canDelete(failed)).toBe(false);
    expect(requiredIsLocked(failed)).toBe(true);
    expect(requiredIsLocked(check(4))).toBe(false);
    expect(requiredIsLocked(check(4, { required: false, history: [result()] }))).toBe(false);
  });

  test("any result fixes the wording, so a pass cannot move to a different criterion", () => {
    expect(wordingIsFixed(passed)).toBe(true);
    expect(wordingIsFixed(failed)).toBe(true);
    expect(wordingIsFixed(check(4, { required: false, history: [result({ result: "pending" })] }))).toBe(true);
    expect(wordingIsFixed(check(4))).toBe(false);
  });

  test("the created check is the new one", () => {
    expect(newestCheck(milestone([failed]), milestone([failed, check(5)]))?.number).toBe(5);
    expect(newestCheck(milestone([failed]), milestone([failed]))).toBeNull();
  });
});

describe("recording a result", () => {
  test("a result must be chosen explicitly", () => {
    expect(draftInput(emptyDraft())).toEqual({ ok: false, error: "Choose Passed, Failed or Pending." });
  });

  test("links follow the server's rule", () => {
    expect(urlProblem("")).toBeNull();
    expect(urlProblem("https://ci.example.com/run/63")).toBeNull();
    expect(urlProblem("ftp://ci.example.com")).toBe("Only https:// and http:// links can be evidence.");
    expect(urlProblem("ci.example.com/run")).toBe("Enter a full link starting with https:// or http://.");
    expect(urlProblem(`https://x.test/${"a".repeat(2048)}`)).toBe("Links can be at most 2048 characters.");
  });

  test("the body carries only what was given", () => {
    const draft = { result: "passed" as const, note: "  100 of 100. ", url: " https://ci.example.com/64 ", file: { id: 9, filename: "r.txt", mime: "text/plain", size: 10 } };
    expect(draftInput(draft)).toEqual({
      ok: true,
      input: { result: "passed", note: "100 of 100.", url: "https://ci.example.com/64", attachment_id: 9 },
    });
    expect(draftInput({ ...emptyDraft(), result: "pending" })).toEqual({ ok: true, input: { result: "pending" } });
  });

  test("an unchanged draft keeps its signature, an edit changes it", () => {
    const a = { ...emptyDraft(), result: "passed" as const, note: "ok" };
    expect(draftSignature(a)).toBe(draftSignature({ ...a, note: " ok " }));
    expect(draftSignature(a)).not.toBe(draftSignature({ ...a, result: "failed" }));
  });

  test("the button names what it records", () => {
    expect(submitLabel(null, false)).toBe("Record result");
    expect(submitLabel("failed", false)).toBe("Record failure");
    expect(submitLabel("passed", false)).toBe("Record pass");
    expect(submitLabel("pending", false)).toBe("Reset to pending");
    expect(submitLabel("passed", true)).toBe("Recording…");
  });
});

describe("links", () => {
  test("a check link opens the check inside its milestone", () => {
    expect(checkUrl({ origin: "https://lific.test", pathname: "/" }, "PAY", milestone([]), failed)).toBe(
      "https://lific.test/#/PAY/milestones/PAY-MS-1?check=1",
    );
  });

  test("evidence links display without their scheme", () => {
    expect(displayUrl("https://ci.example.com/pilot/retry-report/63")).toBe("ci.example.com/pilot/retry-report/63");
    expect(displayUrl("https://ci.example.com/")).toBe("ci.example.com");
    expect(displayUrl("not a url")).toBe("not a url");
  });
});
