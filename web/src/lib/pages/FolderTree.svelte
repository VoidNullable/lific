<script lang="ts">
  import { tick } from "svelte";
  import {
    Archive, Check, ChevronRight, Clock, Ellipsis, FilePenLine, FilePlus2, Files,
    FolderClosed, FolderOpen, FolderPlus, PenLine, Trash2,
  } from "lucide-svelte";
  import type { Folder } from "../api";
  import { orderedFolders, PAGE_SCOPES, QUIET_DAYS, type FolderScope, type FolderStats } from "./list";

  let {
    folders, stats, allCount, draftCount, archivedCount, quietCount, scope, canEdit,
    dropTarget, dragging, onScope, onCreate, onRename, onDelete, onNewPage, onDragOver, onDrop,
  }: {
    folders: Folder[];
    stats: Map<number, FolderStats>;
    allCount: number;
    draftCount: number;
    archivedCount: number;
    quietCount: number;
    scope: FolderScope;
    canEdit: boolean;
    dropTarget: number | null | undefined;
    dragging: boolean;
    onScope: (scope: FolderScope) => void;
    onCreate: (parent: number | null, name: string) => Promise<boolean>;
    onRename: (id: number, name: string) => Promise<boolean>;
    onDelete: (id: number) => Promise<boolean>;
    onNewPage: (id: number) => void;
    onDragOver: (target: number | null | undefined) => void;
    onDrop: (target: number | null) => void;
  } = $props();

  const scopes = $derived([
    { key: "all", icon: Files, count: allCount },
    { key: "drafts", icon: FilePenLine, count: draftCount },
    { key: "quiet", icon: Clock, count: quietCount },
    { key: "archived", icon: Archive, count: archivedCount },
  ] as const);
  let collapsed = $state(new Set<number>());
  let menu = $state<number | null>(null);
  let confirming = $state(false);
  let editing = $state<{ kind: "new" | "rename"; id: number | null } | null>(null);
  let draft = $state("");
  let busy = $state(false);
  let tree: HTMLElement;
  const parents = $derived(new Set(folders.map((f) => f.parent_id)));
  const nested = $derived(folders.some((f) => f.parent_id != null));
  const nodes = $derived.by(() => {
    // The ordering is depth first, so skip a folded branch until the
    // next sibling or ancestor, including when the tree is very deep.
    let hiddenBelow = Infinity;
    return orderedFolders(folders).filter(({ folder, depth }) => {
      if (depth > hiddenBelow) return false;
      hiddenBelow = collapsed.has(folder.id) ? depth : Infinity;
      return true;
    });
  });

  function toggle(id: number) {
    const next = new Set(collapsed);
    if (!next.delete(id)) next.add(id);
    collapsed = next;
  }

  function edit(kind: "new" | "rename", folder?: Folder) {
    if (!canEdit || busy) return;
    if (folder && kind === "new" && collapsed.has(folder.id)) toggle(folder.id);
    menu = null;
    editing = { kind, id: folder?.id ?? null };
    draft = kind === "rename" && folder ? folder.name : "";
    void tick().then(() => {
      const input = tree?.querySelector("input");
      input?.focus();
      input?.select();
    });
  }

  async function commit() {
    const name = draft.trim();
    if (!editing || busy) return;
    if (!name) { editing = null; return; }
    busy = true;
    const ok = editing.kind === "rename" && editing.id != null
      ? await onRename(editing.id, name)
      : await onCreate(editing.id, name);
    busy = false;
    if (ok) editing = null;
  }

  function closeMenu() {
    const id = menu;
    menu = null;
    confirming = false;
    tree.querySelector<HTMLButtonElement>(`[data-folder-id="${id}"] .actions`)?.focus();
  }

  function escape(e: KeyboardEvent) {
    if (e.key !== "Escape" || (menu === null && !editing)) return;
    e.stopPropagation();
    e.preventDefault();
    if (editing) {
      editing = null;
      tree.focus({ preventScroll: true });
    } else if (confirming) confirming = false;
    else closeMenu();
  }

  function drop(event: DragEvent, id: number | null) {
    if (!dragging || !canEdit) return;
    event.preventDefault();
    onDrop(id);
  }
</script>

{#snippet editor(depth: number)}
  <div class="line" style:padding-left="{Math.min(depth, 6) * 12 + 10}px">
    <FolderClosed size={15} class="shrink-0 text-[var(--accent)]" />
    <input
      class="flex-1 min-w-0 h-8 px-2 rounded bg-[var(--bg)] border border-[var(--accent)]"
      placeholder="Folder name" aria-label={editing?.kind === "rename" ? "Rename folder" : "New folder name"}
      bind:value={draft} disabled={busy}
      onkeydown={(e) => {
        if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); void commit(); }
      }}
      onblur={() => { if (!busy) void commit(); }}
    />
  </div>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<nav aria-label="Folders" data-testid="folder-tree" bind:this={tree} tabindex="-1" onkeydown={escape}>
  {#each scopes as item (item.key)}
    {#if item.key !== "quiet" || item.count || scope === item.key}
      <button class="line" aria-current={scope === item.key ? "true" : undefined}
        data-testid="{item.key}-entry" onclick={() => onScope(item.key)}
        title={item.key === "quiet" ? `Active pages last edited at least ${QUIET_DAYS} days ago` : undefined}>
        <item.icon size={16} />
        {PAGE_SCOPES[item.key]}
        <span class="count">{item.count}</span>
        <Check size={15} class="text-[var(--accent)] {scope === item.key ? '' : 'invisible'}" />
      </button>
    {/if}
  {/each}

  {#if dragging || folders.length || canEdit}
    <h3>Folders</h3>
  {/if}
  {#if dragging}
    <button class="line" class:target={dropTarget === null}
      ondragover={(e) => { e.preventDefault(); onDragOver(null); }}
      ondragleave={() => onDragOver(undefined)} ondrop={(e) => drop(e, null)}>
      <Files size={15} /> Unfiled
    </button>
  {/if}
  {#each nodes as { folder, depth } (folder.id)}
    {@const active = scope === folder.id}
    {@const expanded = !collapsed.has(folder.id)}
    {@const total = stats.get(folder.id)?.total ?? 0}
    {#if editing?.kind === "rename" && editing.id === folder.id}
      {@render editor(depth)}
    {:else}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="line folder" class:target={dragging && dropTarget === folder.id} class:active
        style:padding-left="{Math.min(depth, 6) * 12 + 10}px" data-folder-id={folder.id}
        ondragover={(e) => { if (dragging) { e.preventDefault(); onDragOver(folder.id); } }}
        ondragleave={() => onDragOver(undefined)} ondrop={(e) => drop(e, folder.id)}>
        {#if nested}
          {#if parents.has(folder.id)}
            <button class="expand" aria-label="{expanded ? 'Collapse' : 'Expand'} {folder.name}" aria-expanded={expanded}
              onclick={() => toggle(folder.id)}>
              <ChevronRight size={13} class={expanded ? "rotate-90" : ""} />
            </button>
          {:else}
            <span class="expand" aria-hidden="true"></span>
          {/if}
        {/if}
        <button class="name" aria-current={active ? "true" : undefined}
          title={folder.name} onclick={() => onScope(folder.id)}>
          {#if active}
            <FolderOpen size={16} class="shrink-0 text-[var(--accent)]" />
          {:else}
            <FolderClosed size={16} class="shrink-0" />
          {/if}
          <span class="truncate">{folder.name}</span>
        </button>
        <span class="count">{total}</span>
        {#if canEdit}
          <button class="actions" aria-label="{folder.name} actions" aria-expanded={menu === folder.id}
            onclick={() => {
              confirming = false;
              menu = menu === folder.id ? null : folder.id;
              void tick().then(() => tree?.querySelector(".choices")?.scrollIntoView({ block: "nearest" }));
            }}><Ellipsis size={16} /></button>
        {/if}
      </div>
    {/if}
    {#if canEdit && menu === folder.id}
      <div class="choices" role="group" aria-label="{folder.name} actions">
        {#if confirming}
          <p class="text-body-sm [overflow-wrap:anywhere]">
            Delete {folder.name}{parents.has(folder.id) ? " and its subfolders" : ""}?
            Its pages move to Unfiled.
          </p>
          <div class="flex flex-wrap gap-2 mt-2">
            <button class="px-2 py-1 rounded-md bg-[var(--error)] text-white" disabled={busy}
              onclick={async () => {
                busy = true;
                if (await onDelete(folder.id)) { menu = null; confirming = false; }
                busy = false;
              }}>Delete folder</button>
            <button disabled={busy} class="px-2" onclick={() => (confirming = false)}>Cancel</button>
          </div>
        {:else}
          <button class="line" onclick={() => onNewPage(folder.id)}><FilePlus2 size={15} /> New page here</button>
          <button class="line" onclick={() => edit("new", folder)}><FolderPlus size={15} /> New subfolder</button>
          <button class="line" onclick={() => edit("rename", folder)}><PenLine size={15} /> Rename</button>
          <button class="line danger" onclick={() => (confirming = true)}><Trash2 size={15} /> Delete folder…</button>
        {/if}
      </div>
    {/if}
    {#if editing?.kind === "new" && editing.id === folder.id}
      {@render editor(depth + 1)}
    {/if}
  {/each}
  {#if canEdit}
    <div class="add">
      {#if editing?.kind === "new" && editing.id === null}
        {@render editor(0)}
      {:else}
        <button class="line" onclick={() => edit("new")}><FolderPlus size={16} /> New folder</button>
      {/if}
    </div>
  {/if}
</nav>

<style>
  nav { font-size: var(--text-body-sm); outline: none; }
  .line, .name {
    display: flex;
    align-items: center;
    gap: 0.68rem;
    min-height: 2.25rem;
    text-align: left;
    min-width: 0;
  }
  .line { width: 100%; padding: 0 0.66rem; border-radius: 0.44rem; }
  .name { flex: 1; }
  .folder { padding-right: 0.2rem; gap: 0.3rem; }
  .line :global(svg) { color: var(--text-muted); }
  .expand, .actions { display: grid; flex: none; place-items: center; width: 1.9rem; height: 2rem; border-radius: 0.4rem; }
  .expand { margin-left: -0.5rem; }
  .line[aria-current], .active { background: var(--bg-subtle); font-weight: 550; }
  .line[aria-current] :global(svg:last-child), .active .name :global(svg) { color: var(--accent); }
  .target { outline: 1px dashed var(--accent); background: var(--accent-subtle); }
  .count { margin-left: auto; font-size: var(--text-caption); color: var(--text-faint); font-variant-numeric: tabular-nums; }
  h3, .add { border-top: 1px solid var(--border); margin-top: 0.3rem; padding-top: 0.3rem; }
  h3 { padding: 0.6rem 0.66rem 0.15rem; color: var(--text-faint); font-size: var(--text-caption); }
  .choices { padding: 0.25rem 0.5rem; margin-left: 0.9rem; border-left: 1px solid var(--border); }
  .danger, .danger :global(svg) { color: var(--error); }
  @media (hover: hover) {
    button:hover, .folder:hover { background: var(--bg-subtle); }
    .actions:hover, button.expand:hover { background: var(--surface); }
  }
  @media (pointer: coarse) {
    button, .line, .name, .actions, .expand { min-height: 44px; }
    .actions, .expand { width: 40px; }
    input { font-size: 1rem; }
  }
</style>
