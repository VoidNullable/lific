import { expect, test } from "bun:test";
import { activeFilters, type InboxFilterState } from "../src/lib/inbox/filters";

const state = (over: Partial<InboxFilterState> = {}): InboxFilterState => ({
  query: "",
  project: null,
  sort: "priority",
  group: "project",
  pressing: false,
  overdue: false,
  hideBlocked: false,
  hidden: 0,
  pressingCount: 0,
  overdueCount: 0,
  projects: [{ value: null, label: "All projects" }, { value: 7, label: "Payments" }],
  sorts: [{ value: "priority", label: "Priority" }, { value: "oldest", label: "Oldest" }],
  groups: [{ value: "project", label: "Project" }, { value: "none", label: "No grouping" }],
  ...over,
});

test("the defaults show nothing", () => {
  expect(activeFilters(state())).toEqual([]);
});

test("each choice away from its default is named and clears on its own", () => {
  const s = state({ project: 7, sort: "oldest", group: "none", pressing: true, overdue: true, hideBlocked: true, hidden: 3 });
  const shown = activeFilters(s);
  expect(shown.map((f) => `${f.name} ${f.value}`)).toEqual([
    "Hide blocked 3 hidden", "Project Payments", "Only urgent or high", "Only overdue", "Sort Oldest", "Group None",
  ]);
  for (const [i, f] of shown.entries()) {
    f.clear();
    expect(activeFilters(s)).toHaveLength(shown.length - i - 1);
  }
});

test("a chosen project that left the inbox can still be cleared", () => {
  const s = state({ project: 9 });
  expect(activeFilters(s)[0].value).toBe("Project 9");
  activeFilters(s)[0].clear();
  expect(s.project).toBeNull();
});
