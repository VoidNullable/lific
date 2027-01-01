export interface PlatformInfo {
  platform?: string;
  userAgent?: string;
  userAgentData?: { platform?: string };
}

export interface ComposerKeyEvent {
  key: string;
  metaKey?: boolean;
  ctrlKey?: boolean;
  altKey?: boolean;
  shiftKey?: boolean;
  isComposing?: boolean;
  keyCode?: number;
  repeat?: boolean;
}

export type ComposerKeyTarget = "title" | "composer";

export type ComposerAction =
  | "create-next"
  | "create-open"
  | "close-status"
  | "close";

export interface ComposerKeyContext {
  target: ComposerKeyTarget;
  hasTitle: boolean;
  statusOpen: boolean;
}

const APPLE_PLATFORM_RE = /Mac|iP(hone|ad|od)/i;
const APPLE_UA_RE = /Macintosh|Mac OS X|iP(hone|ad|od)/i;

/** True on macOS and iOS/iPadOS where Command (⌘) is the primary shortcut
 *  modifier. Prefers structured platform hints and falls back to userAgent
 *  when platform is empty or unavailable. */
export function isMacPlatform(
  nav: PlatformInfo | null = typeof navigator !== "undefined" ? navigator : null,
): boolean {
  if (!nav) return false;
  const platform = nav.userAgentData?.platform || nav.platform || "";
  if (platform) return APPLE_PLATFORM_RE.test(platform);
  const ua = nav.userAgent ?? "";
  return APPLE_UA_RE.test(ua);
}

/** Footer keycap label for the inline composer's "create & open" shortcut. */
export function composerOpenShortcutLabel(nav?: PlatformInfo | null): string {
  return isMacPlatform(nav) ? "⌘ Enter" : "Ctrl Enter";
}

/** Resolve a keydown event inside the inline issue composer into an action,
 *  or null when normal browser / status-picker handling should continue.
 *
 *  - IME composition (isComposing / keyCode 229) is never intercepted.
 *  - Both Cmd+Enter (metaKey) and Ctrl+Enter (ctrlKey) trigger "create-open"
 *    when the title is non-empty and the status picker is closed, whether
 *    focus is in the title input or on another composer control.
 *  - Plain Enter triggers "create-next" only from the title input.
 *  - Alt/Shift modifiers and key repeats are ignored.
 *  - Escape closes the status picker first, otherwise closes the composer. */
export function composerKeyboardAction(
  e: ComposerKeyEvent,
  ctx: ComposerKeyContext,
): ComposerAction | null {
  if (e.isComposing || e.keyCode === 229) return null;

  if (e.key === "Escape") {
    return ctx.statusOpen ? "close-status" : "close";
  }

  if (e.key !== "Enter" || e.repeat || ctx.statusOpen) return null;
  if (e.altKey || e.shiftKey) return null;

  if (e.metaKey || e.ctrlKey) {
    return ctx.hasTitle ? "create-open" : null;
  }

  if (ctx.target === "title" && ctx.hasTitle) {
    return "create-next";
  }

  return null;
}
