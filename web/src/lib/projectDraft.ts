/** The New project form's draft: one per account, kept for this browser tab.
 *  Leaving the form keeps it. Create and Cancel are the only ways it ends. */
import type { ConventionTemplateKey } from "./api";

const KEY = "lific:new-project-draft:";

export type ProjectDraft = {
  name: string;
  identifier: string;
  /** False while the identifier still follows the name. */
  identifierTouched: boolean;
  description: string;
  emoji: string;
  leadUserId: number | null;
  groupId: number | null;
  conventions: ConventionTemplateKey;
};

export function emptyProjectDraft(): ProjectDraft {
  return {
    name: "",
    identifier: "",
    identifierTouched: false,
    description: "",
    emoji: "",
    leadUserId: null,
    groupId: null,
    conventions: "empty",
  };
}

/** Whether the draft holds anything the person entered. */
export function hasProjectDraft(d: ProjectDraft): boolean {
  return (
    [d.name, d.description, d.emoji].some((s) => s.trim() !== "") ||
    (d.identifierTouched && d.identifier !== "") ||
    d.leadUserId !== null ||
    d.groupId !== null ||
    d.conventions !== "empty"
  );
}

export function readProjectDraft(account: string): ProjectDraft | null {
  try {
    const stored = JSON.parse(sessionStorage.getItem(KEY + account) ?? "null");
    if (!stored || typeof stored !== "object") return null;
    const text = (v: unknown) => (typeof v === "string" ? v : "");
    const id = (v: unknown) => (typeof v === "number" ? v : null);
    const draft: ProjectDraft = {
      name: text(stored.name),
      identifier: text(stored.identifier),
      identifierTouched: stored.identifierTouched === true,
      description: text(stored.description),
      emoji: text(stored.emoji),
      leadUserId: id(stored.leadUserId),
      groupId: id(stored.groupId),
      conventions: (text(stored.conventions) || "empty") as ConventionTemplateKey,
    };
    return hasProjectDraft(draft) ? draft : null;
  } catch {
    return null;
  }
}

export function writeProjectDraft(account: string, draft: ProjectDraft | null) {
  try {
    if (draft && hasProjectDraft(draft)) sessionStorage.setItem(KEY + account, JSON.stringify(draft));
    else sessionStorage.removeItem(KEY + account);
  } catch {
    // Storage full or blocked: the form still works, it just won't survive
    // leaving the route.
  }
}
