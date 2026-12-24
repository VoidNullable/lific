// Which pages a typed query names, and how surely. Free of components so
// the ranking can be tested on its own; the pages live in views.ts.

interface Named {
  label: string;
  also?: readonly string[];
}

interface ProjectName {
  id: number;
  name: string;
  identifier: string;
}

/** The query is the page's own name, or another word for it. */
export const EXACT_LABEL = 2;
export const EXACT_ALIAS = 1.9;
/** The query starts the name. Just under a command whose word it completes,
 *  so "feature" still offers "New feature" first. */
export const NAME_PREFIX = 0.89;

const MIN_PREFIX = 2;

function words(query: string): string[] {
  return query.trim().toLowerCase().split(/\s+/).filter(Boolean);
}

/** How well `query` names `view`, or 0. Only whole names and their
 *  beginnings count, so ordinary searches are not topped by pages. */
export function viewScore(query: string, view: Named): number {
  const typed = words(query).join(" ");
  if (typed === "go to") return NAME_PREFIX;
  const q = typed.replace(/^(?:go to|open) /, "");
  if (!q) return 0;
  const label = view.label.toLowerCase();
  const also = view.also ?? [];
  if (q === label) return EXACT_LABEL;
  if (also.includes(q)) return EXACT_ALIAS;
  if (q.length < MIN_PREFIX) return 0;
  return [label, ...also].some((name) => name.startsWith(q)) ? NAME_PREFIX : 0;
}

/** Pages of a project the query also names, on either side: "omni board",
 *  "board omn". Best first, at most `limit`. */
export function projectViewHits<P extends ProjectName, V extends Named>(
  query: string,
  projects: readonly P[],
  views: readonly V[],
  limit = 5,
): Array<{ project: P; view: V; score: number }> {
  const parts = words(query.trim().replace(/^(?:go to|open)\s+/i, ""));
  const hits = new Map<string, { project: P; view: V; score: number }>();
  for (let at = 1; at < parts.length; at++) {
    const head = parts.slice(0, at).join(" ");
    const tail = parts.slice(at).join(" ");
    for (const [named, viewed] of [[head, tail], [tail, head]]) {
      const found = views.flatMap((view) => {
        const score = viewScore(viewed, view);
        return score ? [{ view, score }] : [];
      });
      if (!found.length || named.length < MIN_PREFIX) continue;
      for (const project of projects) {
        const name = project.name.toLowerCase();
        const exact = name === named || project.identifier.toLowerCase() === named;
        if (!exact && !name.startsWith(named)) continue;
        for (const { view, score } of found) {
          const key = `${project.id}:${view.label}`;
          const total = exact ? score : Math.min(score, NAME_PREFIX);
          if (total > (hits.get(key)?.score ?? 0)) hits.set(key, { project, view, score: total });
        }
      }
    }
  }
  return [...hits.values()].sort((a, b) => b.score - a.score).slice(0, limit);
}
