import { describe, expect, it } from "bun:test";
import { idColumnWidth } from "../src/lib/issues/idColumn";

describe("idColumnWidth", () => {
  it("fits the longest identifier of the list, one ch per character", () => {
    expect(idColumnWidth(["ACME-7", "ACME-312", "ACME-1234"])).toBe("9ch");
  });

  it("keeps a list of short identifiers narrow", () => {
    expect(idColumnWidth(["ABC-7", "ABC-8"])).toBe("5ch");
  });

  it("grows with the project key as well as the number", () => {
    expect(idColumnWidth(["ABC-12", "MOONB-1234"])).toBe("10ch");
  });

  it("is zero for an empty list", () => {
    expect(idColumnWidth([])).toBe("0ch");
  });
});
