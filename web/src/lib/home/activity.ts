// Wording for one row of Home's "Recent activity". Home lists single audit
// rows from several projects, so it uses the shared sentences without the
// project overview's folding.

import type { Activity } from "../api";
import { describe } from "../overview/activity";
import { planningActivityText } from "../planning/shared/activity";

export interface HomeActivityText {
  verb: string;
  /** The record's identifier or name, else the project's. */
  target: string;
  /** What follows the target: "to Active", "@sam". */
  detail: string | null;
}

const REPOSITORY: Record<string, string> = {
  create: "connected a repository to",
  delete: "disconnected a repository from",
};

const REMOTE: Record<string, string> = {
  create: "added a Git remote to",
  delete: "removed a Git remote from",
};

const MEMBER: Record<string, string> = {
  create: "added a member to",
  delete: "removed a member from",
};

/** `project` is the identifier of the project the row belongs to. */
export function homeActivityText(a: Activity, project: string): HomeActivityText {
  if (a.entity_type === "member") {
    return { verb: MEMBER[a.action] ?? "changed a member's role in", target: project, detail: null };
  }
  if (a.entity_type === "repo_binding") {
    return { verb: REPOSITORY[a.action] ?? "moved a repository to", target: project, detail: null };
  }
  if (a.entity_type === "repo_identity") {
    return { verb: REMOTE[a.action] ?? "changed a Git remote of", target: project, detail: null };
  }
  const planning = planningActivityText(a);
  if (planning) {
    const verb = [planning.verb, planning.value, planning.joiner].filter(Boolean).join(" ");
    return { verb, target: planning.target ?? project, detail: null };
  }
  const { verb, target, detail } = describe(a);
  return { verb, target: target ?? project, detail };
}
