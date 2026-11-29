import { describe, expect, test } from "bun:test";
import { navScrollsAsOne } from "../src/lib/sidebarNav";

describe("navScrollsAsOne", () => {
  test("keeps the workspace views pinned while the tree has most of the height", () => {
    expect(navScrollsAsOne(240, 800)).toBe(false);
    expect(navScrollsAsOne(240, 720)).toBe(false);
  });

  test("scrolls everything together once the pinned rows take over a third", () => {
    expect(navScrollsAsOne(240, 719)).toBe(true);
    expect(navScrollsAsOne(240, 480)).toBe(true);
  });

  test("does not switch before the sidebar has a height", () => {
    expect(navScrollsAsOne(240, 0)).toBe(false);
  });
});
