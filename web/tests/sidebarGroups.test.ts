import { describe, expect, test } from "bun:test";
import {
  SIDEBAR_GROUPS,
  SIDEBAR_GROUPS_KEY,
  ensureOpen,
  loadOpenGroups,
  saveOpenGroups,
  toggleGroup,
  type GroupStorage,
  type SidebarGroup,
} from "../src/lib/dock/sidebarGroups";

function fakeStorage(initial?: string | null, failWrites = false): GroupStorage & { value: string | null; writes: number } {
  const store = {
    value: initial ?? null,
    writes: 0,
    getItem(key: string) {
      return key === SIDEBAR_GROUPS_KEY ? store.value : null;
    },
    setItem(key: string, value: string) {
      if (failWrites) throw new Error("quota exceeded");
      if (key === SIDEBAR_GROUPS_KEY) {
        store.value = value;
        store.writes++;
      }
    },
  };
  return store;
}

function brokenStorage(failReads: boolean, failWrites: boolean): GroupStorage {
  return {
    getItem() {
      if (failReads) throw new Error("blocked");
      return null;
    },
    setItem() {
      if (failWrites) throw new Error("quota exceeded");
    },
  };
}

const all = [...SIDEBAR_GROUPS];

describe("open groups", () => {
  test("are all open without a stored preference", () => {
    expect(loadOpenGroups(fakeStorage())).toEqual(all);
    expect(loadOpenGroups(null)).toEqual(all);
    expect(loadOpenGroups(brokenStorage(true, false))).toEqual(all);
  });

  test("fall back to all open when the stored value is malformed", () => {
    for (const raw of [
      "",
      "not json",
      "{}",
      '"issues"',
      "null",
      "42",
      '["issues","unknown"]',
      '["issues",1]',
    ]) {
      expect(loadOpenGroups(fakeStorage(raw)), raw).toEqual(all);
    }
  });

  test("toggle collapses and reopens while preserving fixed order", () => {
    expect(toggleGroup(all, "planning")).toEqual(["issues", "library"]);
    expect(toggleGroup(["issues", "library"], "planning")).toEqual(all);
    expect(toggleGroup([], "library")).toEqual(["library"]);
    expect(toggleGroup(["planning"], "issues")).toEqual(["issues", "planning"]);
  });

  test("save and load round-trip a toggle and ignore duplicate or out-of-order entries", () => {
    const storage = fakeStorage();
    const closed = toggleGroup(all, "issues");
    saveOpenGroups(closed, storage);
    expect(storage.value).toBe(JSON.stringify(["planning", "library"]));
    expect(loadOpenGroups(storage)).toEqual(["planning", "library"]);

    saveOpenGroups(["library", "issues", "library"], storage);
    expect(storage.value).toBe(JSON.stringify(["issues", "library"]));
    expect(loadOpenGroups(storage)).toEqual(["issues", "library"]);
  });

  test("storage write failures are swallowed", () => {
    expect(() => saveOpenGroups(all, fakeStorage(null, true))).not.toThrow();
    expect(() => saveOpenGroups(all, brokenStorage(false, true))).not.toThrow();
    expect(() => saveOpenGroups(all, null)).not.toThrow();
  });
});

describe("ensure open", () => {
  test("returns the same set when the group is already open or when there is no group", () => {
    const open = ["issues", "planning"] as SidebarGroup[];
    expect(ensureOpen(open, "issues")).toBe(open);
    expect(ensureOpen(open, null)).toBe(open);
    expect(ensureOpen(open, undefined)).toBe(open);
  });

  test("adds a closed group in fixed order without replacing the input array", () => {
    const open = ["issues", "library"] as SidebarGroup[];
    const next = ensureOpen(open, "planning");
    expect(next).not.toBe(open);
    expect(next).toEqual(all);
    expect(open).toEqual(["issues", "library"]);
    expect(ensureOpen(["library"], "issues")).toEqual(["issues", "library"]);
  });
});

