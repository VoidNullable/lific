// Which column the phone board is showing, and how to get to another one.
//
// Below md each column is an 85vw snap panel, so one column at a time is
// "current". With swimlanes every lane is its own horizontal scroller; they
// move together, so the current column is the same one in every lane.

import { tick } from "svelte";
import { motionReduced } from "../theme";

function statusOf(column: Element): string {
  return column.getAttribute("data-board-column")!.split("::")[1];
}

/** The row's open columns. Collapsed rails are never the current column. */
function panels(row: HTMLElement): HTMLElement[] {
  return [...row.querySelectorAll<HTMLElement>("[data-board-column]:not([data-board-rail])")];
}

function mostVisible(row: HTMLElement): string | null {
  const view = row.getBoundingClientRect();
  let best: string | null = null;
  let most = 0;
  for (const column of panels(row)) {
    const box = column.getBoundingClientRect();
    const shown = Math.min(box.right, view.right) - Math.max(box.left, view.left);
    if (shown > most + 1) {
      most = shown;
      best = statusOf(column);
    }
  }
  return best;
}

function scrollRow(row: HTMLElement, status: string, behavior: ScrollBehavior): boolean {
  const column = panels(row).find((c) => statusOf(c) === status);
  if (!column) return false;
  const left = row.scrollLeft + column.getBoundingClientRect().left - row.getBoundingClientRect().left;
  row.scrollTo({ left, behavior });
  return true;
}

export class ColumnPager {
  current = $state<string | null>(null);
  #rows = new Set<HTMLElement>();
  /** The row the person last touched. Its scroll position decides. */
  #lead: HTMLElement | null = null;
  /** Where a jump is heading, so the marker doesn't step through every
   *  column on the way. */
  #target: string | null = null;
  #enabled: () => boolean;

  constructor(enabled: () => boolean) {
    this.#enabled = enabled;
  }

  jump(status: string): void {
    this.#target = status;
    this.current = status;
    // The column may have been opened by the same tap.
    tick().then(() => {
      for (const row of this.#rows) scrollRow(row, status, motionReduced() ? "instant" : "smooth");
      this.#measure();
    });
  }

  /** The set of columns changed: stay on the current one if it is still
   *  there, otherwise take whichever is now on screen. */
  settle(): void {
    if (!this.#enabled() || this.#target) return;
    const status = this.current;
    if (status) for (const row of this.#rows) scrollRow(row, status, "instant");
    this.#measure();
  }

  #measure(): void {
    if (!this.#enabled()) return;
    const lead = this.#lead ?? this.#rows.values().next().value;
    const shown = lead ? mostVisible(lead) : null;
    if (this.#target) {
      if (shown === this.#target) this.#target = null;
      return;
    }
    if (shown === this.current) return;
    this.current = shown;
    if (!shown) return;
    for (const row of this.#rows)
      if (row !== lead) scrollRow(row, shown, motionReduced() ? "instant" : "smooth");
  }

  /** Action for each horizontal scroller. */
  row = (node: HTMLElement) => {
    const lead = () => {
      this.#lead = node;
      this.#target = null;
    };
    const onScroll = () => {
      if (!this.#lead || this.#lead === node) this.#measure();
    };
    this.#rows.add(node);
    if (this.#enabled() && this.current) scrollRow(node, this.current, "instant");
    node.addEventListener("pointerdown", lead, { passive: true });
    node.addEventListener("wheel", lead, { passive: true });
    node.addEventListener("focusin", lead);
    node.addEventListener("scroll", onScroll, { passive: true });
    const resize = new ResizeObserver(() => this.settle());
    resize.observe(node);
    return {
      destroy: () => {
        this.#rows.delete(node);
        if (this.#lead === node) this.#lead = null;
        resize.disconnect();
        node.removeEventListener("pointerdown", lead);
        node.removeEventListener("wheel", lead);
        node.removeEventListener("focusin", lead);
        node.removeEventListener("scroll", onScroll);
      },
    };
  };
}
