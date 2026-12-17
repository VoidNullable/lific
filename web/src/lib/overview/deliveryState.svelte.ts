// What the Overview's delivery band is showing, kept apart from the page so
// switching between active Milestones is instant after the first read and a
// slow answer for an earlier choice never paints over the current one.
//
// The page lists active Milestones with its other reads and hands the list
// to `sync`; the band reads `list`, `current` and `selectedId`.

import { getMilestone, type Milestone } from "../api";
import { loadDeliveryChoice, pickMilestone, saveDeliveryChoice } from "./delivery";

export class DeliveryState {
  /** Active Milestones, in the server's order (soonest target first). */
  list = $state<Milestone[]>([]);
  selectedId = $state<number | null>(null);
  /** The full read of the selected Milestone (scope rows and checks). */
  current = $state<Milestone | null>(null);
  /** A different Milestone is being read; the previous one stays on screen. */
  switching = $state(false);
  error = $state("");

  #projectId: number | null = null;
  #cache = new Map<number, Milestone>();
  #token = 0;

  /**
   * After each Overview load. `list` null means the list read failed: keep
   * what is on screen for the same project, show nothing for a new one.
   */
  async sync(projectId: number, list: Milestone[] | null): Promise<void> {
    if (projectId !== this.#projectId) {
      this.#projectId = projectId;
      this.#cache.clear();
      this.selectedId = null;
      this.current = null;
      this.error = "";
      if (list === null) list = [];
    }
    if (list === null) return;
    this.list = list;
    const pick = pickMilestone(list, this.selectedId ?? loadDeliveryChoice(projectId));
    if (!pick) {
      this.#token++;
      this.selectedId = null;
      this.current = null;
      this.switching = false;
      this.error = "";
      return;
    }
    this.selectedId = pick.id;
    await this.#read(pick.id);
  }

  /** The reader picked another active Milestone. */
  async select(id: number): Promise<void> {
    if (id === this.selectedId || this.#projectId === null) return;
    if (!this.list.some((m) => m.id === id)) return;
    this.selectedId = id;
    saveDeliveryChoice(this.#projectId, id);
    const cached = this.#cache.get(id);
    if (cached) this.current = cached;
    await this.#read(id);
  }

  retry(): Promise<void> {
    return this.selectedId === null ? Promise.resolve() : this.#read(this.selectedId);
  }

  async #read(id: number): Promise<void> {
    const token = ++this.#token;
    this.switching = this.current?.id !== id;
    const res = await getMilestone(id);
    if (token !== this.#token) return;
    this.switching = false;
    if (res.ok) {
      this.#cache.set(id, res.data);
      this.current = res.data;
      this.error = "";
    } else if (this.current?.id !== id) {
      // Nothing of this Milestone to show: say so instead of the previous one.
      this.current = null;
      this.error = res.error;
    }
    // A failed refresh of the Milestone on screen keeps its last good read.
  }
}
