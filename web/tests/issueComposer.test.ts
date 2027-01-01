import { describe, expect, it } from "bun:test";
import {
  composerKeyboardAction,
  composerOpenShortcutLabel,
  isMacPlatform,
} from "../src/lib/issues/composer";

describe("isMacPlatform & composerOpenShortcutLabel", () => {
  it("detects macOS and iOS from navigator.platform", () => {
    expect(isMacPlatform({ platform: "MacIntel" })).toBe(true);
    expect(isMacPlatform({ platform: "MacARM64" })).toBe(true);
    expect(isMacPlatform({ platform: "iPad" })).toBe(true);
    expect(isMacPlatform({ platform: "iPhone" })).toBe(true);
    expect(composerOpenShortcutLabel({ platform: "MacIntel" })).toBe("⌘ Enter");
  });

  it("prefers userAgentData.platform when present", () => {
    expect(
      isMacPlatform({
        platform: "",
        userAgentData: { platform: "macOS" },
      }),
    ).toBe(true);
    expect(
      composerOpenShortcutLabel({
        platform: "",
        userAgentData: { platform: "macOS" },
      }),
    ).toBe("⌘ Enter");
    expect(
      composerOpenShortcutLabel({
        platform: "MacIntel",
        userAgentData: { platform: "Windows" },
      }),
    ).toBe("Ctrl Enter");
  });

  it("falls back to userAgent when platform is empty", () => {
    expect(
      composerOpenShortcutLabel({
        platform: "",
        userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36",
      }),
    ).toBe("⌘ Enter");
    expect(
      composerOpenShortcutLabel({
        platform: "",
        userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
      }),
    ).toBe("Ctrl Enter");
  });

  it("uses Ctrl Enter on Windows, Linux, and when navigator is unavailable", () => {
    expect(composerOpenShortcutLabel({ platform: "Win32" })).toBe("Ctrl Enter");
    expect(composerOpenShortcutLabel({ platform: "Linux x86_64" })).toBe("Ctrl Enter");
    expect(isMacPlatform(null)).toBe(false);
    expect(composerOpenShortcutLabel(null)).toBe("Ctrl Enter");
  });
});

describe("composerKeyboardAction", () => {
  const titleReady = { target: "title" as const, hasTitle: true, statusOpen: false };
  const titleEmpty = { target: "title" as const, hasTitle: false, statusOpen: false };
  const composerReady = { target: "composer" as const, hasTitle: true, statusOpen: false };

  it("creates and opens on Cmd+Enter (metaKey) and Ctrl+Enter (ctrlKey)", () => {
    expect(composerKeyboardAction({ key: "Enter", metaKey: true }, titleReady)).toBe("create-open");
    expect(composerKeyboardAction({ key: "Enter", ctrlKey: true }, titleReady)).toBe("create-open");
    expect(
      composerKeyboardAction({ key: "Enter", metaKey: true, ctrlKey: true }, titleReady),
    ).toBe("create-open");
  });

  it("creates and opens on Cmd+Enter or Ctrl+Enter even when focus is on another composer control", () => {
    expect(composerKeyboardAction({ key: "Enter", metaKey: true }, composerReady)).toBe("create-open");
    expect(composerKeyboardAction({ key: "Enter", ctrlKey: true }, composerReady)).toBe("create-open");
  });

  it("creates and stays open on plain Enter only from the title input", () => {
    expect(composerKeyboardAction({ key: "Enter" }, titleReady)).toBe("create-next");
    expect(composerKeyboardAction({ key: "Enter" }, composerReady)).toBeNull();
  });

  it("does not submit when the title is empty", () => {
    expect(composerKeyboardAction({ key: "Enter" }, titleEmpty)).toBeNull();
    expect(composerKeyboardAction({ key: "Enter", metaKey: true }, titleEmpty)).toBeNull();
    expect(composerKeyboardAction({ key: "Enter", ctrlKey: true }, titleEmpty)).toBeNull();
  });

  it("ignores Alt, Shift, key repeats, and IME composition", () => {
    expect(composerKeyboardAction({ key: "Enter", altKey: true }, titleReady)).toBeNull();
    expect(composerKeyboardAction({ key: "Enter", shiftKey: true }, titleReady)).toBeNull();
    expect(
      composerKeyboardAction({ key: "Enter", metaKey: true, altKey: true }, titleReady),
    ).toBeNull();
    expect(
      composerKeyboardAction({ key: "Enter", metaKey: true, shiftKey: true }, titleReady),
    ).toBeNull();
    expect(composerKeyboardAction({ key: "Enter", metaKey: true, repeat: true }, titleReady)).toBeNull();
    expect(composerKeyboardAction({ key: "Enter", isComposing: true }, titleReady)).toBeNull();
    expect(
      composerKeyboardAction({ key: "Enter", metaKey: true, isComposing: true }, titleReady),
    ).toBeNull();
    expect(composerKeyboardAction({ key: "Enter", keyCode: 229 }, titleReady)).toBeNull();
    expect(composerKeyboardAction({ key: "Escape", isComposing: true }, titleReady)).toBeNull();
  });

  it("defers Enter to the status picker while it is open, and closes the picker first on Escape", () => {
    const pickerOpen = { target: "composer" as const, hasTitle: true, statusOpen: true };
    expect(composerKeyboardAction({ key: "Enter" }, pickerOpen)).toBeNull();
    expect(composerKeyboardAction({ key: "Enter", metaKey: true }, pickerOpen)).toBeNull();
    expect(composerKeyboardAction({ key: "Escape" }, pickerOpen)).toBe("close-status");
  });

  it("closes the composer on Escape when the status picker is closed", () => {
    expect(composerKeyboardAction({ key: "Escape" }, titleReady)).toBe("close");
    expect(composerKeyboardAction({ key: "Escape" }, titleEmpty)).toBe("close");
    expect(composerKeyboardAction({ key: "Escape" }, composerReady)).toBe("close");
  });
});
