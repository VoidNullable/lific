// The docked sidebar keeps its workspace views pinned above the project tree,
// which then scrolls on its own. On a short window those pinned rows would
// leave the tree a sliver, so past this share of the navigation's height the
// whole navigation scrolls as one instead.
export const PINNED_SHARE_MAX = 1 / 3;

export function navScrollsAsOne(pinned: number, available: number): boolean {
  return available > 0 && pinned > available * PINNED_SHARE_MAX;
}

/** Everything in `nav` before the tree's scroller counts as pinned. The
 *  parameter only re-runs the measurement when the pinned rows change. */
export function observeNavFit(nav: HTMLElement, options: { tree: string; key: unknown; update: (asOne: boolean) => void }) {
  let current = options;
  let frame = 0;
  // Measured on the next frame, so switching layouts never resizes anything
  // during the observer's delivery. Only the pinned rows are observed, not
  // `nav` itself: the sidebar's text-size probe is nav's sibling, and a
  // same-depth resize caused by its callback would trip the browser's
  // ResizeObserver loop error. The window's resize covers nav's height.
  const schedule = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(measure);
  };
  const observer = new ResizeObserver(schedule);
  window.addEventListener("resize", schedule);
  function measure() {
    let pinned = 0;
    for (const child of nav.children) {
      if (child.matches(current.tree)) break;
      const style = getComputedStyle(child);
      pinned += (child as HTMLElement).offsetHeight + parseFloat(style.marginTop) + parseFloat(style.marginBottom);
    }
    current.update(navScrollsAsOne(pinned, nav.clientHeight));
  }
  function watch() {
    observer.disconnect();
    for (const child of nav.children) {
      if (child.matches(current.tree)) break;
      observer.observe(child);
    }
  }
  watch();
  return {
    update(next: typeof options) {
      current = next;
      watch();
    },
    destroy() {
      cancelAnimationFrame(frame);
      observer.disconnect();
      window.removeEventListener("resize", schedule);
    },
  };
}
