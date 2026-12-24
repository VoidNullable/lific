import type { DockPinChange, Project } from "../api";

/** Where this browser kept an account's pins before the server saved them.
 * Only read while the account has no saved pins, and never written. */
export function pinsKey(account: number): string {
  return `lific:dock:${account}:pins`;
}

export function loadPins(account: number): number[] | null {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(pinsKey(account)) ?? "null");
    return Array.isArray(raw) && raw.every((id) => Number.isSafeInteger(id) && id > 0)
      ? [...new Set<number>(raw)]
      : null;
  } catch {
    return null;
  }
}

/** Before the first edit use the first few projects in the user's own
 * order. Deliberately unpinning everything is different from first use. */
export function pinnedProjects(projects: Project[], ids: number[] | null): Project[] {
  if (ids === null) return projects.slice(0, 4);
  const byId = new Map(projects.map((p) => [p.id, p]));
  return ids.flatMap((id) => byId.get(id) ?? []);
}

/** The pins the server holds after `change`, given the visible projects in
 * sidebar order. A first edit starts from the first four, as shown; an
 * import only sets up an account with no saved pins. Pins of projects
 * outside `order` are kept, since the server keeps them. */
export function applyPinChange(pins: number[] | null, change: DockPinChange, order: number[]): number[] | null {
  if ("import_ids" in change) return pins ?? [...new Set(change.import_ids)].filter((id) => order.includes(id));
  const current = pins ?? order.slice(0, 4);
  if (!change.pinned) return current.filter((id) => id !== change.project_id);
  return current.includes(change.project_id) ? current : [change.project_id, ...current];
}

/** Saved pins with the edits still on their way applied in order. */
export function replayPins(base: number[] | null, changes: DockPinChange[], order: number[]): number[] | null {
  return changes.reduce<number[] | null>((pins, change) => applyPinChange(pins, change, order), base);
}

/** Keep a place in a project, not an arbitrary URL. In particular, never
 * reopen an editor's "new" route or persist prefill, login or share params.
 * The route belongs to the current Layout only; it dies on account changes. */
export function returnPath(project: Pick<Project, "identifier">, route: string): string {
  const prefix = `/${project.identifier}/`;
  const fallback = `${prefix}overview`;
  const [path, query] = route.split("?", 2);
  if (!path.toUpperCase().startsWith(prefix.toUpperCase())) return fallback;
  const part = path.slice(prefix.length);
  if (/^(overview|board|graph|activity|insights|files|conventions|issues|modules|pages|plans|features|milestones)$/i.test(part)) {
    return prefix + part.toLowerCase();
  }
  if (/^(modules|pages|plans)\/\d+$/i.test(part)) return prefix + part.toLowerCase();
  if (/^issues\/new$/i.test(part)) return prefix + "issues";
  const match = /^(issues|features|milestones)\/([\w-]+)$/i.exec(part);
  if (!match) return fallback;
  const type = match[1].toLowerCase();
  const ref = match[2].toUpperCase();
  const suffix = type === "issues" ? "-" : type === "features" ? "-FEAT-" : "-MS-";
  const stem = project.identifier.toUpperCase() + suffix;
  const sequence = ref.startsWith(stem) ? ref.slice(stem.length) : type !== "issues" ? ref : "";
  if (!/^\d+$/.test(sequence)) return fallback;
  const check = type === "milestones" && /^check=\d+$/.test(query) ? `?${query}` : "";
  return `${prefix}${type}/${stem}${sequence}${check}`;
}
