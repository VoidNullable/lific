import { describe, expect, test } from "bun:test";
import { iconImage } from "../src/lib/projectIcons";

describe("iconImage", () => {
  test("only a stored picture's hash becomes an address", () => {
    const hash = "a".repeat(64);
    expect(iconImage(`image:${hash}`)).toBe(`/api/icons/${hash}`);
    for (const value of ["", null, "🧪", "lucide:Box", "image:../projects", `image:${hash}0`]) {
      expect(iconImage(value)).toBeNull();
    }
  });
});
