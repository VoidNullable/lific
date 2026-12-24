<script lang="ts">
  // The Feature's home Module: where the capability lives. Linked Issues
  // keep their own Modules; this only says where to look first. Editors
  // change it from a menu loaded on first open; readers see the name, or no
  // field at all when there is none.

  import { ArrowUpRight, Check } from "lucide-svelte";
  import { tick } from "svelte";
  import { listModules, type Module } from "../../api";
  import ProjectIcon from "../../ProjectIcon.svelte";

  let {
    projectId,
    project,
    moduleId,
    moduleName,
    editable,
    navigate,
    onChange,
  }: {
    projectId: number;
    project: string;
    moduleId: number | null;
    moduleName?: string;
    editable: boolean;
    navigate: (path: string) => void;
    /** Resolve with an error message to keep the menu open. */
    onChange: (moduleId: number | null) => Promise<string | null>;
  } = $props();

  let open = $state(false);
  let modules = $state<Module[] | null>(null);
  let loadError = $state("");
  let saveError = $state("");
  let busy = $state(false);
  let triggerEl = $state<HTMLButtonElement | null>(null);
  let menuEl = $state<HTMLDivElement | null>(null);

  const current = $derived(modules?.find((m) => m.id === moduleId) ?? null);

  async function toggle() {
    if (!editable) return;
    open = !open;
    saveError = "";
    if (!open) return;
    if (!modules) {
      const res = await listModules(projectId);
      if (res.ok) modules = res.data.filter((m) => m.status !== "cancelled" || m.id === moduleId);
      else loadError = res.error;
    }
    await tick();
    (menuEl?.querySelector<HTMLElement>('[aria-checked="true"]') ?? menuEl?.querySelector<HTMLElement>("[role=menuitemradio]"))?.focus();
  }

  function close(refocus = true) {
    open = false;
    if (refocus) triggerEl?.focus();
  }

  async function choose(id: number | null) {
    if (busy) return;
    if (id === moduleId) return close();
    busy = true;
    const error = await onChange(id);
    busy = false;
    if (error) saveError = error;
    else close();
  }

  function onMenuKey(e: KeyboardEvent) {
    const items = [...(menuEl?.querySelectorAll<HTMLElement>("[role=menuitemradio]") ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      items[Math.min(at + 1, items.length - 1)]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      items[Math.max(at - 1, 0)]?.focus();
    } else if (e.key === "Tab") {
      close(false);
    }
  }

  function outside(e: MouseEvent) {
    if (!open) return;
    const t = e.target as Node;
    if (menuEl?.contains(t) || triggerEl?.contains(t)) return;
    open = false;
  }
</script>

<svelte:window onclick={outside} />

{#if moduleId != null || editable}
  <div class="issue-meta-field" data-testid="feature-home-module">
    <p class="issue-meta-field-label">Home module</p>
    <div class="relative flex items-center min-w-0 -mx-2">
      {#if editable}
        <button
          bind:this={triggerEl}
          type="button"
          class="trigger"
          aria-haspopup="menu"
          aria-expanded={open}
          title="Change home module"
          onclick={toggle}
        >
          {#if current?.emoji}<ProjectIcon value={current.emoji} size={14} class="text-[var(--text-muted)] shrink-0" />{/if}
          <span class="min-w-0 [overflow-wrap:anywhere] {moduleId != null ? 'text-[var(--text)]' : 'text-[var(--text-faint)]'}">
            {moduleName ?? (moduleId != null ? "Module" : "Choose a module")}
          </span>
        </button>
      {:else}
        <span class="px-2 py-1 text-body-sm text-[var(--text)] min-w-0 flex-1 [overflow-wrap:anywhere]">{moduleName}</span>
      {/if}
      {#if moduleId != null}
        <a
          href={`#/${project}/modules/${moduleId}`}
          onclick={(e) => {
            if (e.metaKey || e.ctrlKey || e.shiftKey) return;
            e.preventDefault();
            navigate(`/${project}/modules/${moduleId}`);
          }}
          class="size-6 flex items-center justify-center rounded text-[var(--text-faint)]
                 hover:text-[var(--accent)] hover:bg-[var(--bg-subtle)] transition-colors shrink-0
                 focus-visible:outline-2 focus-visible:outline-[var(--accent)]"
          title="Open module"
          aria-label={`Open module ${moduleName ?? ""}`}
        >
          <ArrowUpRight size={13} />
        </a>
      {/if}

      {#if open}
        <!-- svelte-ignore a11y_interactive_supports_focus -->
        <div
          bind:this={menuEl}
          class="menu"
          role="menu"
          aria-label="Home module"
          aria-busy={busy}
          onkeydown={onMenuKey}
        >
          {#if loadError}
            <p class="px-3 py-1.5 text-body-sm text-[var(--error)]" role="alert">{loadError}</p>
          {:else if !modules}
            <p class="px-3 py-1.5 text-body-sm text-[var(--text-faint)]">Loading…</p>
          {:else}
            {#each modules as m (m.id)}
              <button
                type="button"
                role="menuitemradio"
                aria-checked={m.id === moduleId}
                class="item"
                onclick={() => choose(m.id)}
              >
                {#if m.emoji}<ProjectIcon value={m.emoji} size={13} class="text-[var(--text-muted)] shrink-0" />{/if}
                <span class="min-w-0 flex-1 [overflow-wrap:anywhere]">{m.name}</span>
                {#if m.id === moduleId}<Check size={13} class="text-[var(--accent)] shrink-0" />{/if}
              </button>
            {/each}
            {#if modules.length === 0}
              <p class="px-3 py-1.5 text-body-sm text-[var(--text-faint)]">This project has no modules yet.</p>
            {/if}
            {#if moduleId != null}
              <div class="my-1 h-px bg-[var(--border)]"></div>
              <button type="button" role="menuitemradio" aria-checked="false" class="item" onclick={() => choose(null)}>
                <span class="flex-1 text-[var(--text-muted)]">No home module</span>
              </button>
            {/if}
          {/if}
          {#if saveError}
            <p class="px-3 pt-1 pb-1.5 text-caption text-[var(--error)]" role="alert">{saveError}</p>
          {/if}
        </div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .trigger {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.25rem 0.5rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    text-align: left;
  }
  .trigger[aria-expanded="true"] {
    background: var(--bg-subtle);
  }
  .trigger:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  @media (hover: hover) {
    .trigger:hover {
      background: var(--bg-subtle);
    }
  }
  .menu {
    position: absolute;
    left: 0;
    top: 100%;
    margin-top: 0.25rem;
    z-index: 30;
    width: min(240px, 100%);
    min-width: 200px;
    max-height: 18rem;
    overflow-y: auto;
    padding: 0.375rem 0;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    box-shadow: 0 10px 24px -8px rgb(0 0 0 / 0.35);
  }
  .item {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.375rem 0.75rem;
    text-align: left;
    font-size: var(--text-body-sm);
    color: var(--text);
  }
  .item:hover,
  .item:focus-visible {
    background: var(--bg-subtle);
    outline: none;
  }
  .item[aria-checked="true"] {
    font-weight: 500;
  }
</style>
