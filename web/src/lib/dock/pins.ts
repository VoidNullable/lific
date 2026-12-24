import type { DockPinChange, RequestResult } from "../api";

/** A null result means the session ended before the save finished. */
export type PinOutcome = { ok: true } | { ok: false; error: string } | null;

/** What the dock shows: the account's saved pins (null before it has any)
 * and the edits still on their way, oldest first. */
export interface PinView {
  base: number[] | null;
  changes: DockPinChange[];
}

export interface DockPinOptions {
  /** The same verified account owns the browser key and every write, including retries. */
  readonly account: number;
  save: (account: number, change: DockPinChange) => Promise<RequestResult<{ dock_pins: number[] }>>;
  /** The current session. An edit is only sent, and its answer only used,
   * under the session it was made in. */
  session: () => string | null;
  legacy: (account: number) => number[] | null;
  importFailed: (error: string) => void;
  publish: (view: PinView) => void;
}

interface Pending {
  change: DockPinChange;
  session: string | null;
  settle: (outcome: PinOutcome) => void;
}

/** Keeps the dock in step with the pins saved for the account. Edits show at
 * once and go to the server one at a time. Each changes one project, so
 * edits made elsewhere in between survive. */
export class DockPins {
  #opts: DockPinOptions;
  /** undefined until a read reports pins; older servers never do. */
  #saved: number[] | null | undefined;
  /** undefined until read, which only happens while the account has none. */
  #legacy: number[] | null | undefined;
  #queue: Pending[] = [];
  #sending = false;
  #stopped = false;
  #epoch = 0;

  constructor(opts: DockPinOptions) {
    this.#opts = opts;
  }

  /** Advances whenever an edit is saved. A read begun before then may not
   * include it. */
  get epoch(): number {
    return this.#epoch;
  }

  /** The pins a layout read begun at `epoch` reported. */
  read(pins: number[] | null | undefined, epoch: number): void {
    if (this.#stopped || pins === undefined || epoch !== this.#epoch) return;
    this.#saved = pins;
    // Until the account saves pins, this browser's old ones stand in for
    // them and are offered to the server once.
    if (pins === null && this.#legacy === undefined) {
      this.#legacy = this.#opts.legacy(this.#opts.account);
      if (this.#legacy) {
        void this.#enqueue({ import_ids: this.#legacy });
        return;
      }
    }
    this.#publish();
  }

  edit(change: { project_id: number; pinned: boolean }): Promise<PinOutcome> {
    if (this.#stopped) return Promise.resolve(null);
    // A failed initial layout read must not let an edit initialize the
    // account from defaults before we can import its previous shortcuts.
    if (this.#saved === undefined) {
      return Promise.resolve({ ok: false, error: "Couldn't load your pins. Reload and try again." });
    }
    // If offering the old pins failed, offer them again first, so the
    // server starts from the pins on screen rather than the first four.
    if (this.#saved === null && this.#legacy && !this.#queue.some((p) => "import_ids" in p.change)) {
      void this.#enqueue({ import_ids: this.#legacy });
    }
    return this.#enqueue(change);
  }

  /** Abandon unsent edits and ignore answers still to come. */
  stop(): void {
    this.#stopped = true;
    this.#drop(null);
  }

  #enqueue(change: DockPinChange): Promise<PinOutcome> {
    const outcome = new Promise<PinOutcome>((settle) => {
      this.#queue.push({ change, session: this.#opts.session(), settle });
    });
    this.#publish();
    void this.#flush();
    return outcome;
  }

  async #flush(): Promise<void> {
    if (this.#sending) return;
    this.#sending = true;
    while (this.#queue.length > 0 && !this.#stopped) {
      const head = this.#queue[0];
      const res = head.session === this.#opts.session()
        ? await this.#opts.save(this.#opts.account, head.change) : null;
      if (this.#stopped) break;
      if (!res || head.session !== this.#opts.session()) {
        // Never send one session's edits, or use their answers, in another.
        this.#drop(null);
      } else {
        this.#queue.shift();
        if (res.ok) {
          this.#saved = res.data.dock_pins;
          this.#epoch++;
          head.settle({ ok: true });
        } else {
          head.settle({ ok: false, error: res.error });
          // The edits after an import assumed it. Without it the server
          // would start from the first four projects instead.
          if ("import_ids" in head.change) {
            if (this.#queue.length === 0) this.#opts.importFailed(res.error);
            this.#drop({ ok: false, error: res.error });
          }
        }
      }
      this.#publish();
    }
    this.#sending = false;
  }

  #drop(outcome: PinOutcome): void {
    for (const pending of this.#queue.splice(0)) pending.settle(outcome);
  }

  #publish(): void {
    if (this.#stopped) return;
    const base = this.#saved === null ? this.#legacy ?? null : this.#saved ?? null;
    this.#opts.publish({ base, changes: this.#queue.map((p) => p.change) });
  }
}
