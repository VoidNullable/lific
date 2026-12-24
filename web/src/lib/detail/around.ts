import { untrack } from "svelte";
import { listParentAttachments } from "../api";
import { fetchLinks } from "../planning/shared/links";
import { projectCodeOf } from "../references";
import { cachedProject, peekProjectModel } from "../sync/readModel.svelte";
import { askAhead } from "./ahead";

/** Ask for everything drawn around an issue's or a page's text. The keys are
 *  the ones AttachmentSection and PlanningLinks look for. */
export function askAround(kind: "issue" | "page", id: number, projectId: number | null): Promise<unknown>[] {
  const answers = [askAhead(`files:${kind}:${id}`, () => listParentAttachments(kind, id))] as Promise<unknown>[];
  if (projectId === null) return answers;
  if (kind === "issue") answers.push(askAhead(`links:issue:${id}`, () => fetchLinks(kind, id, projectId)));
  return answers;
}

/** The same before the issue itself has answered, when its list was open. On
 *  a slow link the browser would queue these behind the issue's own reads. */
export function askAroundListed(identifier: string): Promise<unknown>[] | null {
  // Untracked: the list moves for its own reasons, and none of them is worth
  // opening the issue again.
  return untrack(() => {
    const project = cachedProject(projectCodeOf(identifier));
    const row = project && peekProjectModel(project.id)?.issueList.find((issue) => issue.identifier === identifier);
    return project && row ? askAround("issue", row.id, project.id) : null;
  });
}
