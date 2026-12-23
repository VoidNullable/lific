// Touch arbitration for a card inside a svelte-dnd-action zone.
//
// The library turns the first 3px of any touch into a drag, so a column of
// cards could not be scrolled or swiped past. Its own delayTouchStart lifts
// the card as soon as the delay passes, which eats slow taps and collides
// with press-and-hold previews. So the touch stays with the browser until
// it has rested for HOLD_MS, and only then is handed to the library:
//
//   move at once      scroll the column or the board
//   rest, then move   drag the card
//   keep holding      preview (the longpress action)
//   release           open the issue
//
// The preview dispatches HOLD_RELEASE on the card, so the finger that opened
// it can't also drag. Mouse and keyboard drags never pass through here.

const HOLD_MS = 150;
const MOVE_TOLERANCE = 8;
export const HOLD_RELEASE = "holdrelease";

export function holdToDrag(node: HTMLElement, enabled: boolean) {
  let on = enabled;
  let timer: number | undefined;
  let armed = false;
  /** The touch already opened the preview; its remaining moves do nothing. */
  let spent = false;
  let x = 0;
  let y = 0;

  function reset() {
    clearTimeout(timer);
    timer = undefined;
    if (!armed) return;
    armed = false;
    delete node.dataset.held;
  }

  /** Take the touch back before a drag starts, or drop the card where it is.
   *  The library treats a mouseup as either, without inventing a click. */
  function release() {
    if (armed) window.dispatchEvent(new MouseEvent("mouseup"));
    reset();
  }

  function onPreview() {
    release();
    spent = true;
  }

  function onStart(e: TouchEvent) {
    if (!on) return;
    e.stopPropagation();
    release();
    spent = false;
    if (e.touches.length > 1 || (e.target as Element).closest("button, a")) return;
    ({ clientX: x, clientY: y } = e.touches[0]);
    timer = window.setTimeout(() => {
      armed = true;
      node.dataset.held = "";
      const start = new Event("touchstart", { cancelable: true });
      Object.defineProperty(start, "touches", { value: [{ clientX: x, clientY: y }] });
      node.parentElement?.dispatchEvent(start);
    }, HOLD_MS);
  }

  function onMove(e: TouchEvent) {
    if (armed || spent) {
      e.preventDefault();
      return;
    }
    const touch = e.touches[0];
    if (Math.hypot(touch.clientX - x, touch.clientY - y) > MOVE_TOLERANCE) reset();
  }

  function onEnd() {
    // A drag in progress ends through the library's own touchend listener.
    if (armed && !document.getElementById("dnd-action-dragged-el")) release();
    else reset();
  }

  node.addEventListener("touchstart", onStart, { passive: true });
  // Registered up front and not passive: iOS ignores preventDefault from a
  // touchmove listener added after the touch began.
  node.addEventListener("touchmove", onMove, { passive: false });
  node.addEventListener("touchend", onEnd);
  node.addEventListener("touchcancel", release);
  node.addEventListener(HOLD_RELEASE, onPreview);

  return {
    update(next: boolean) {
      on = next;
      if (!on) release();
    },
    destroy() {
      reset();
      node.removeEventListener("touchstart", onStart);
      node.removeEventListener("touchmove", onMove);
      node.removeEventListener("touchend", onEnd);
      node.removeEventListener("touchcancel", release);
      node.removeEventListener(HOLD_RELEASE, onPreview);
    },
  };
}
