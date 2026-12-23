// Issue counts per module, shared by the Modules list and Module detail.
// Progress is done ÷ every issue in the module, cancelled ones included, the
// same figure Overview shows. Pages that show it also name the cancelled
// count, since those issues keep a finished module below 100%.

export interface ModuleTally {
  total: number;
  done: number;
  active: number;
  cancelled: number;
}

export const EMPTY_TALLY: Readonly<ModuleTally> = { total: 0, done: 0, active: 0, cancelled: 0 };

/** One pass over the project's issues; modules without issues are absent. */
export function tallyByModule(
  issues: Iterable<{ module_id: number | null; status: string }>,
): Map<number, ModuleTally> {
  const tallies = new Map<number, ModuleTally>();
  for (const { module_id, status } of issues) {
    if (module_id === null) continue;
    let tally = tallies.get(module_id);
    if (!tally) tallies.set(module_id, (tally = { ...EMPTY_TALLY }));
    tally.total++;
    if (status === "done" || status === "active" || status === "cancelled") tally[status]++;
  }
  return tallies;
}

/** 0..1, and 0 for a module without issues. */
export function progressOf(tally: Pick<ModuleTally, "done" | "total">): number {
  return tally.total > 0 ? tally.done / tally.total : 0;
}

/** The line above the Modules list, for the modules in the selected tab. */
export function summaryLine(
  modules: readonly { id: number }[],
  tallies: ReadonlyMap<number, ModuleTally>,
): string {
  let done = 0;
  let total = 0;
  for (const { id } of modules) {
    const tally = tallies.get(id);
    done += tally?.done ?? 0;
    total += tally?.total ?? 0;
  }
  const n = modules.length;
  const scope = n === 1 ? "1 module" : `${n} modules`;
  if (total === 0) return `No issues in ${scope} yet`;
  return `${done} of ${total} ${total === 1 ? "issue" : "issues"} done in ${scope}`;
}
