// Stable links for Features and Milestones.
//
// Like Issues, the canonical link carries the full identifier
// (`/PAY/features/PAY-FEAT-3`, `/PAY/milestones/PAY-MS-1`), so it reads the
// same in a chat, a commit or a browser tab and survives any database id.
// A bare number (`/PAY/milestones/1`) is accepted as a short alias for the
// same record and is never produced here. A check opens inside its
// Milestone through `?check={number}`, the same query convention comment
// links use, since the hash already holds the route.

export type PlanningKind = "feature" | "milestone";

const SEGMENT: Record<PlanningKind, string> = {
  feature: "features",
  milestone: "milestones",
};

const INFIX: Record<PlanningKind, string> = {
  feature: "FEAT",
  milestone: "MS",
};

export function indexRoute(project: string, kind: PlanningKind): string {
  return `/${project}/${SEGMENT[kind]}`;
}

export function featuresRoute(project: string): string {
  return indexRoute(project, "feature");
}

export function milestonesRoute(project: string): string {
  return indexRoute(project, "milestone");
}

/** `/{PROJECT}/features/{PROJECT}-FEAT-{n}` from a full identifier. */
export function featureRoute(project: string, identifier: string): string {
  return `/${project}/features/${identifier}`;
}

/** `/{PROJECT}/milestones/{PROJECT}-MS-{n}`, optionally opened at a check. */
export function milestoneRoute(project: string, identifier: string, checkNumber?: number | null): string {
  const base = `/${project}/milestones/${identifier}`;
  return checkNumber ? `${base}?check=${checkNumber}` : base;
}

/** The record's own route from its kind and identifier. */
export function recordRoute(project: string, kind: PlanningKind, identifier: string): string {
  return kind === "feature" ? featureRoute(project, identifier) : milestoneRoute(project, identifier);
}

/** Short label of a check inside its Milestone: `C1`. The full identifier
 *  (`PAY-MS-1-C1`) is what Copy link and agents use. */
export function checkLabel(check: { number: number }): string {
  return `C${check.number}`;
}

export interface ParsedIdentifier {
  project: string;
  kind: PlanningKind;
  sequence: number;
  /** Set for a check identifier (`PAY-MS-1-C2`). */
  check?: number;
}

const IDENTIFIER = /^([A-Za-z][A-Za-z0-9_]*)-(FEAT|MS)-([1-9]\d*)(?:-C([1-9]\d*))?$/i;

/** Parse `PAY-FEAT-3`, `PAY-MS-1` or `PAY-MS-1-C2`. Null for anything else,
 *  including an Issue (`PAY-3`) or a check on a Feature. */
export function parsePlanningIdentifier(text: string): ParsedIdentifier | null {
  const match = text.trim().match(IDENTIFIER);
  if (!match) return null;
  const kind: PlanningKind = match[2].toUpperCase() === "FEAT" ? "feature" : "milestone";
  if (match[4] && kind !== "milestone") return null;
  return {
    project: match[1].toUpperCase(),
    kind,
    sequence: Number(match[3]),
    ...(match[4] ? { check: Number(match[4]) } : {}),
  };
}

/**
 * The full identifier a detail route names, from its last path segment:
 * a full identifier of the right kind in this project, or a bare sequence
 * number. Null when the segment cannot name a record of this kind here,
 * which the router treats as not found.
 */
export function routeIdentifier(project: string, kind: PlanningKind, segment: string): string | null {
  const code = project.toUpperCase();
  if (/^[1-9]\d*$/.test(segment)) return `${code}-${INFIX[kind]}-${Number(segment)}`;
  const parsed = parsePlanningIdentifier(segment);
  if (!parsed || parsed.kind !== kind || parsed.check !== undefined || parsed.project !== code) return null;
  return `${code}-${INFIX[kind]}-${parsed.sequence}`;
}

/** `?check=2` on a milestone route, or null. */
export function checkFromQuery(query: URLSearchParams): number | null {
  const raw = query.get("check");
  if (!raw) return null;
  const match = raw.match(/^C?([1-9]\d*)$/i);
  return match ? Number(match[1]) : null;
}
