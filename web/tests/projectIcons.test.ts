import { describe, expect, test } from "bun:test";
import emojiData from "unicode-emoji-json";
import { icons } from "lucide";
import { allIcons, iconsIn, loadIcons, projectIcon } from "../src/lib/projectIcons";

describe("project icons", () => {
  test("an icon is unknown until its file arrives, then drawn or refused", async () => {
    expect(projectIcon("lucide:Anvil")).toBeUndefined();
    await loadIcons(["lucide:Anvil", null, "\u{1f680}"]);
    expect(projectIcon("lucide:Anvil")).toEqual(icons.Anvil);
  });

  test("finds the icons of nested records and nothing in text that mentions one", () => {
    expect(iconsIn({ items: [{ emoji: "lucide:Star", description: "lucide:Moon" }, { emoji: null }], module: { emoji: "lucide:Sun" } }))
      .toEqual(["lucide:Star", "lucide:Sun"]);
  });

  test("the files together hold every icon", async () => {
    expect(await allIcons()).toEqual(icons);
  });

  test("draws every emoji the picker's data knows", () => {
    expect(Object.keys(emojiData).filter((emoji) => projectIcon(emoji) !== emoji)).toEqual([]);
  });

  test("accepts installed icons, emoji sequences, and the logo", async () => {
    await loadIcons(["lucide:Terminal"]);
    expect(Array.isArray(projectIcon("lucide:Terminal"))).toBe(true);
    expect(projectIcon("\u{1f680}")).toBe("\u{1f680}");
    expect(projectIcon("\u{1f469}\u200d\u{1f4bb}")).toBe("\u{1f469}\u200d\u{1f4bb}");
    expect(projectIcon("👩🏽‍💻")).toBe("👩🏽‍💻");
    expect(projectIcon("✌🏿")).toBe("✌🏿");
    expect(projectIcon("👋🏽🏽")).toBeNull();
    expect(projectIcon("lific:logo")).toBe("lific:logo");
  });

  test("rejects arbitrary text and inherited properties instead of rendering them", async () => {
    await loadIcons(["lucide:MissingIcon", "lucide:constructor", "lucide:__proto__"]);
    for (const value of [null, undefined, "", "Lucide:Terminal", "lucide:MissingIcon", "lucide:constructor", "lucide:__proto__", "constructor", "7", "#", "hello".repeat(1000)]) {
      expect(projectIcon(value)).toBeNull();
    }
  });
});
