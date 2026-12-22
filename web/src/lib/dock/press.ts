// Touch browsers can delay :active until after the finger lifts. Give the
// artwork feedback on contact, leaving clicks, scrolling and swipes native.
export function dockPress(event: PointerEvent) {
  if (!event.isPrimary || event.button !== 0 || !(event.target instanceof Element)) return;
  const button = event.target.closest("button, a");
  if (!button || button.matches(":disabled, [aria-disabled=true]")) return;

  const { pointerId } = event;
  const controller = new AbortController();
  button.setAttribute("data-dock-pressed", "");
  const release = (e: Event) => {
    if ((e as PointerEvent).pointerId !== pointerId) return;
    controller.abort();
    button.removeAttribute("data-dock-pressed");
  };
  for (const type of ["pointerup", "pointerleave", "pointercancel", "lostpointercapture"]) {
    button.addEventListener(type, release, { signal: controller.signal });
  }
}
