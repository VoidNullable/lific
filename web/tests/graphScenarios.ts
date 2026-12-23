/** Link structures the graph has to draw cleanly, by issue number. Shared by
 *  the geometry test and the browser suite (e2e/dependency-graph.ts). */
export type ScenarioLink = [source: number, target: number, type: "blocks" | "relates_to" | "duplicate"];

const b = (source: number, target: number): ScenarioLink => [source, target, "blocks"];
const r = (source: number, target: number): ScenarioLink => [source, target, "relates_to"];
const d = (source: number, target: number): ScenarioLink => [source, target, "duplicate"];

/** About 60 issues in seven stages, most blocking one or two in the next,
 *  some further on, with a few looser links. The same every run. */
function busy(): ScenarioLink[] {
  let seed = 7;
  const random = (below: number) => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return Math.floor((seed / 2147483648) * below);
  };
  const stages: number[][] = [];
  let next = 1;
  for (const size of [9, 11, 10, 9, 8, 7, 6]) stages.push(Array.from({ length: size }, () => next++));
  const seen = new Set<string>();
  const out: ScenarioLink[] = [];
  const add = (s: number, t: number, type: ScenarioLink[2]) => {
    if (s === t || seen.has(`${s}:${t}`) || seen.has(`${t}:${s}`)) return;
    seen.add(`${s}:${t}`);
    out.push([s, t, type]);
  };
  for (let i = 0; i + 1 < stages.length; i++) {
    const [from, to] = [stages[i], stages[i + 1]];
    from.forEach((s, k) => {
      const near = Math.floor((k / from.length) * to.length);
      add(s, to[near], "blocks");
      if (random(3) === 0) add(s, to[Math.min(to.length - 1, near + 1)], "blocks");
      if (i + 2 < stages.length && random(7) === 0) add(s, stages[i + 2][random(stages[i + 2].length)], "blocks");
    });
  }
  for (let i = 0; i < 6; i++) add(1 + random(60), 1 + random(60), i % 3 ? "relates_to" : "duplicate");
  return out;
}

export const SCENARIOS: Record<string, ScenarioLink[]> = {
  // The seeded fixture: 1 blocks 4 past 3, and a loose pair.
  fixture: [b(1, 4), b(2, 3), b(3, 4), r(5, 6)],
  // 1 blocks 9 past a column of six.
  crowded: [b(1, 2), b(1, 3), b(1, 4), b(1, 5), b(1, 6), b(1, 7), b(2, 8), b(5, 8), b(8, 9), b(1, 9), b(4, 9)],
  // Neighbours, a pair with a card between them, and a duplicate, in one column.
  sameLayer: [b(1, 4), b(2, 4), b(3, 4), r(1, 2), r(1, 3), d(3, 2), b(4, 5), b(4, 6), b(4, 7), r(5, 7), d(6, 5)],
  chain: Array.from({ length: 11 }, (_, i) => b(i + 1, i + 2)),
  cycle: [b(1, 2), b(2, 3), b(3, 4), b(4, 2), b(2, 5), b(5, 6), b(6, 5)],
  separate: [b(1, 2), b(2, 3), b(1, 3), b(4, 5), b(6, 7), b(7, 6), r(8, 9), d(10, 11), r(12, 13), r(12, 14), r(12, 15)],
  busy: busy(),
};
