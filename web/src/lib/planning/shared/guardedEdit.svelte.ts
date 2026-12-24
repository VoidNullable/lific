// Editing one field that someone else may be editing too. The planning
// records have no version to save against, so a save first reads the stored
// text and compares it with the text the edit started from. When it moved,
// nothing is written: the draft stays and the person chooses. A failed save
// keeps the draft as well.

import { getMilestone, updateMilestone, type Milestone, type RequestResult } from "../../api";
import { copyToClipboard } from "../../clipboard";
import { toast } from "../../toast/toast.svelte";

export interface EditTarget {
  /** What the edit is called when it can't be saved: `The goal of PAY-MS-1`. */
  noun: string;
  read(): Promise<RequestResult<string>>;
  write(text: string): Promise<RequestResult<unknown>>;
}

/** Offer a draft that no longer has a field to stay in. */
export function offerDraft(message: string, draft: string) {
  toast(message, {
    kind: "error",
    duration: 0,
    action: { label: "Copy my text", fn: () => void copyToClipboard(draft, { label: "your text" }) },
  });
}

export class GuardedEdit {
  open = $state(false);
  draft = $state("");
  saving = $state(false);
  error = $state("");
  /** What is stored now, when it changed since the edit began. */
  theirs = $state<string | null>(null);

  #base = "";
  #target: EditTarget | null = null;
  /** Changes when the edit ends, so a late answer can't touch a newer one. */
  #run = 0;

  start(text: string, target: EditTarget) {
    this.discard();
    this.#base = text;
    this.#target = target;
    this.draft = text;
    this.open = true;
  }

  /** End the edit without saving. */
  discard() {
    this.#run++;
    this.open = false;
    this.saving = false;
    this.error = "";
    this.theirs = null;
  }

  /** True once the edit is over: saved, or nothing to save. */
  async save(): Promise<boolean> {
    const target = this.#target;
    if (!this.open || this.saving || this.theirs !== null || !target) return false;
    const next = this.draft.trim();
    const base = this.#base;
    if (next === base.trim()) {
      this.discard();
      return true;
    }
    const run = this.#run;
    this.saving = true;
    const stored = await target.read();
    if (stored.ok && stored.data !== base && stored.data !== next) {
      if (run === this.#run) {
        this.saving = false;
        this.error = "";
        this.theirs = stored.data;
      } else {
        offerDraft(`${target.noun} changed while you were editing, so yours wasn't saved.`, next);
      }
      return false;
    }
    const res = !stored.ok || stored.data === next ? stored : await target.write(next);
    if (!res.ok) {
      if (run === this.#run) {
        this.saving = false;
        this.error = res.error;
      } else {
        offerDraft(`${target.noun} wasn't saved: ${res.error}`, next);
      }
      return false;
    }
    if (run === this.#run) this.discard();
    return true;
  }

  /** Save the draft over the text the person has now seen. */
  keepMine(): Promise<boolean> {
    if (this.theirs !== null) this.#base = this.theirs;
    this.theirs = null;
    return this.save();
  }

  /** The page is going away: finish the save, or offer the draft. */
  leave() {
    if (!this.open) return;
    if (this.theirs !== null || this.error) {
      offerDraft(`${this.#target?.noun} wasn't saved.`, this.draft.trim());
    } else if (this.draft.trim()) {
      void this.save();
    }
    this.discard();
  }
}

/** One text or date field of a Milestone. An empty date clears it. */
export function milestoneField(
  m: Milestone,
  field: "title" | "goal" | "start_date" | "target_date",
  onChange: (m: Milestone) => void,
): EditTarget {
  const nouns = { title: "name", goal: "goal", start_date: "planned start", target_date: "target date" };
  const isDate = field === "start_date" || field === "target_date";
  return {
    noun: `The ${nouns[field]} of ${m.identifier}`,
    async read() {
      const res = await getMilestone(m.id);
      return res.ok ? { ok: true, data: res.data[field] ?? "" } : res;
    },
    async write(text) {
      const res = await updateMilestone(m.id, { [field]: isDate ? text || null : text });
      if (res.ok) onChange(res.data);
      return res;
    },
  };
}
