// Where focus goes when a picker or dialog opened from a menu closes.
//
// A "…" menu item closes its menu before the picker it opens has mounted,
// so by the time the picker looks, the item is gone and focus sits on the
// body. The menu item's handler records the menu's own trigger here,
// synchronously, and the picker takes it when it opens.

let pending: HTMLElement | null = null;

/** The element that should get focus back: the trigger of the menu the
 *  active element sits in, or the active element itself. */
export function currentOpener(): HTMLElement | null {
  if (typeof document === "undefined") return null;
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const menu = active?.closest<HTMLElement>('[role="menu"]');
  const trigger = menu?.parentElement?.querySelector<HTMLElement>('[aria-haspopup="menu"]');
  return trigger ?? (active && active !== document.body ? active : null);
}

/** Call from a menu item's handler, before the menu closes around it. */
export function rememberOpener(): void {
  pending = currentOpener();
}

/** The remembered opener, once, or whatever has focus now. */
export function takeOpener(): HTMLElement | null {
  const remembered = pending;
  pending = null;
  return remembered?.isConnected ? remembered : currentOpener();
}
