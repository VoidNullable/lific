import { listFolders } from "../api";
import { whenQuiet } from "../parts/quiet";
import { peekProjectModel } from "../sync/readModel.svelte";

/** Have a project's folders with its local copy before its page list opens. */
export function fetchFoldersAhead(projectId: number) {
  whenQuiet(async () => {
    const model = peekProjectModel(projectId);
    if (!model || model.folders) return;
    const res = await listFolders(projectId);
    if (res.ok && !model.folders) model.keepFolders(res.data);
  });
}
