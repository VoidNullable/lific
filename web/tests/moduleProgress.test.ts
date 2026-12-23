import { describe, expect, test } from "bun:test";
import { EMPTY_TALLY, progressOf, summaryLine, tallyByModule } from "../src/lib/modules/progress";

const rows = (module_id: number | null, ...statuses: string[]) => statuses.map((status) => ({ module_id, status }));

describe("module progress", () => {
  test("counts every status toward the total and leaves out issues without a module", () => {
    const tallies = tallyByModule([
      ...rows(1, "backlog", "todo", "active", "active", "done", "cancelled"),
      ...rows(2, "done"),
      ...rows(null, "done", "active"),
    ]);
    expect(tallies.get(1)).toEqual({ total: 6, done: 1, active: 2, cancelled: 1 });
    expect(tallies.get(2)).toEqual({ total: 1, done: 1, active: 0, cancelled: 0 });
    expect(tallies.size).toBe(2);
  });

  test("cancelled issues hold progress below 100%, as Overview counts it", () => {
    expect(progressOf(tallyByModule(rows(1, "done", "done", "done", "cancelled")).get(1)!)).toBe(0.75);
    expect(progressOf(EMPTY_TALLY)).toBe(0);
  });

  test("the summary counts only the modules it is given", () => {
    const tallies = tallyByModule([...rows(1, "done", "todo"), ...rows(2, "done"), ...rows(3, "active")]);
    expect(summaryLine([{ id: 1 }, { id: 3 }], tallies)).toBe("1 of 3 issues done in 2 modules");
    expect(summaryLine([{ id: 2 }], tallies)).toBe("1 of 1 issue done in 1 module");
    expect(summaryLine([{ id: 9 }], tallies)).toBe("No issues in 1 module yet");
  });
});
