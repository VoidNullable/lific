<script lang="ts">
  import { downloadProjectArchive, getArchiveCapabilities, me, onSessionChange, saveArchiveDownload, sessionKey } from "./api";
  import { Download } from "lucide-svelte";

  let { projectId, identifier }: { projectId: number; identifier: string } = $props();
  let eligible = $state(false);
  let confirmed = $state(false);
  let busy = $state(false);
  let error = $state("");
  let generation = 0;
  let userId: number | null = null;
  let session: string | null = null;
  let controller: AbortController | null = null;

  $effect(() => {
    const id = projectId;
    const ident = identifier;
    async function initialize() {
      const current = ++generation;
      controller?.abort(); controller = null;
      eligible = false; confirmed = false; busy = false; error = ""; userId = null;
      session = sessionKey();
      const token = session;
      if (!token) return;
      const [caps, user] = await Promise.all([getArchiveCapabilities(), me()]);
      if (current !== generation || id !== projectId || ident !== identifier || token !== sessionKey()) return;
      if (caps.ok && user.ok) { userId = user.data.id; eligible = true; }
    }
    void initialize();
    const unsubscribe = onSessionChange(() => { void initialize(); });
    return () => { generation++; controller?.abort(); unsubscribe(); };
  });

  async function download() {
    if (!eligible || !confirmed || busy || userId === null || !session) return;
    const current = generation;
    const id = projectId, ident = identifier, owner = userId, token = session;
    const live = () => current === generation && id === projectId && ident === identifier
      && owner === userId && token === session && token === sessionKey();
    if (!live()) return;
    controller = new AbortController();
    busy = true; error = "";
    const result = await downloadProjectArchive(ident, controller.signal);
    if (!live()) return;
    if (result.ok) {
      const user = await me();
      if (!live()) return;
      if (user.ok && user.data.id === owner) saveArchiveDownload(result.blob, result.filename);
      else error = "Your account changed. Download the file again after signing in.";
    }
    if (!result.ok) error = result.error;
    busy = false;
  }
</script>

{#if eligible}
  <section aria-labelledby="archive-transfer-heading" class="border-t border-[var(--border)] pt-6 space-y-3">
    <h2 id="archive-transfer-heading" class="text-body-sm font-semibold text-[var(--text)]">Copy to another Lific instance</h2>
    <p class="text-body-sm text-[var(--text-muted)]">
      Download the whole project as one file, called a project archive, and import it on the other
      instance. It includes linked files, history, deleted content and author names, so it can contain
      sensitive text no longer visible in the project. Accounts and permissions are not included;
      author names transfer as text only.
    </p>
    <p class="text-body-sm text-[var(--text-muted)]">This project stays here, unchanged. Importing the file creates a private project, never a merge.</p>
    <label class="flex items-start gap-2 text-body-sm text-[var(--text)]">
      <input type="checkbox" bind:checked={confirmed} disabled={busy} class="mt-1 accent-[var(--accent)]" />
      I understand this file includes history and deleted content.
    </label>
    {#if error}<p role="alert" class="text-body-sm text-[var(--error)] break-words">{error}</p>{/if}
    <button class="toolbar-pill disabled:opacity-40" disabled={!confirmed || busy} onclick={download}>
      <Download size={14} /> {busy ? "Preparing file..." : "Download transfer file"}
    </button>
  </section>
{/if}
