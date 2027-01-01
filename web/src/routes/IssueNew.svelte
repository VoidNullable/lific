<script lang="ts">
  import {
    listProjects,
    listModules,
    listLabels,
    createLabel,
    createIssue,
    type Project,
    type Module,
    type Label,
  } from "../lib/api";
  import { ArrowLeft, ChevronDown } from "lucide-svelte";
  import LabelEditor from "../lib/LabelEditor.svelte";
  import PriorityIcon from "../lib/PriorityIcon.svelte";
  import StatusIcon from "../lib/StatusIcon.svelte";
  import { priorityLabel, statusLabel } from "../lib/issues/grouping";
  import ErrorState from "../lib/ErrorState.svelte";
  import AttachComposer from "../lib/attachments/AttachComposer.svelte";
  import AttachTrigger from "../lib/attachments/AttachTrigger.svelte";
  import { createComposerAttachments } from "../lib/attachments/composer.svelte";
  import { getContext, onDestroy, tick } from "svelte";
  import { readModelScope } from "../lib/sync/account";
  import { acknowledgeCreatedIssue, refreshProjectModel } from "../lib/sync/readModel.svelte";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte"; // LIF-234
  import { toast } from "../lib/toast/toast.svelte";

  // LIF-234: issue creation is maintainer-gated. A viewer who lands here
  // (e.g. via a stale link) gets a read-only notice instead of a form that
  // would 403 on submit.
  const canEdit = $derived(projectRole.canEdit);

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  let {
    navigate,
    projectIdentifier,
    defaultModuleId = null,
    defaultStatus = null,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
    /** LIF-121: pre-fill the module assignment from a query param so
     *  "+ Issue" on a module page lands here with that module already
     *  selected. */
    defaultModuleId?: number | null;
    /** Pre-fill status from ?status= so the board column "+" creates
     *  an issue in that column instead of silently defaulting to
     *  backlog. Validated by App's route parser. */
    defaultStatus?: string | null;
  } = $props();

  let project = $state<Project | null>(null);
  let modules = $state<Module[]>([]);
  let labels = $state<Label[]>([]);
  let loading = $state(true);
  let error = $state("");
  let saving = $state(false);

  // Draft fields
  let title = $state("");
  let description = $state("");
  let status = $state("backlog");
  let priority = $state("none");
  let moduleId = $state<number | null>(null);
  let selectedLabels = $state<string[]>([]);

  // Dropdown states
  let statusOpen = $state(false);
  let priorityOpen = $state(false);
  let moduleOpen = $state(false);
  let labelsOpen = $state(false);

  // Auto-resize
  let titleEl = $state<HTMLTextAreaElement | null>(null);
  let descriptionEl = $state<HTMLTextAreaElement | null>(null);
  let labelFieldEl = $state<HTMLDivElement | null>(null);

  // ⌘ on Mac, Ctrl elsewhere, for the create shortcut hint.
  const isMac =
    typeof navigator !== "undefined" && /Mac|iP(hone|ad|od)/.test(navigator.platform);

  // ── Draft ─────────────────────────────────────────────
  // Leaving the form (the back link, a dock or sidebar tap, a palette jump)
  // keeps what was typed for this tab, per project. Create and Discard are
  // the only ways a draft ends. Uploaded attachments stay referenced in the
  // description, and the server keeps an unlinked upload for 24h, so a
  // restored draft still binds them on create.
  const account = readModelScope();
  const DRAFT_PREFIX = `lific:new-issue-draft:${account}`;
  const RESTORE_EVENT = "lific:new-issue-draft-restore";
  type Draft = {
    title: string;
    description: string;
    status: string;
    priority: string;
    moduleId: number | null;
    labels: string[];
  };
  // The project whose draft the fields hold; null until restored, so the
  // save effect never writes the empty initial fields over a stored draft.
  let draftFor = $state<number | null>(null);

  function readDraft(project: number): Draft | null {
    try {
      const raw = sessionStorage.getItem(DRAFT_PREFIX + project);
      if (!raw) return null;
      const d = JSON.parse(raw);
      if (!d || typeof d.title !== "string" || typeof d.description !== "string") return null;
      return {
        title: d.title,
        description: d.description,
        status: typeof d.status === "string" ? d.status : "backlog",
        priority: typeof d.priority === "string" ? d.priority : "none",
        moduleId: typeof d.moduleId === "number" ? d.moduleId : null,
        labels: Array.isArray(d.labels) ? d.labels.filter((l: unknown) => typeof l === "string") : [],
      };
    } catch {
      return null;
    }
  }
  function writeDraft(project: number, d: Draft | null) {
    try {
      if (d) sessionStorage.setItem(DRAFT_PREFIX + project, JSON.stringify(d));
      else sessionStorage.removeItem(DRAFT_PREFIX + project);
    } catch {
      // Storage full or blocked: the form still works, it just won't survive
      // leaving the route.
    }
  }
  function currentDraft(): Draft {
    return { title, description, status, priority, moduleId, labels: selectedLabels };
  }
  const hasContent = $derived(title.trim().length > 0 || description.trim().length > 0);

  function restoreDraft(project: number) {
    // Always assign, so switching projects on a mounted form never carries
    // one project's text into another's draft.
    const d = readDraft(project);
    title = d?.title ?? "";
    description = d?.description ?? "";
    priority = d?.priority ?? "none";
    selectedLabels = d?.labels ?? [];
    // A board column "+" or a module's "+ Issue" is the fresher intent.
    status = defaultStatus ?? d?.status ?? "backlog";
    moduleId = defaultModuleId ?? d?.moduleId ?? null;
    draftFor = project;
    tick().then(() => {
      resizeTitle();
      autoResize();
    });
  }

  $effect(() => {
    const project = draftFor;
    if (!project) return;
    const d = currentDraft();
    // Track the label array's contents, not just its identity.
    void d.labels.length;
    writeDraft(project, d.title.trim() || d.description.trim() ? d : null);
  });

  // LIF-418: the new-issue form had no attachment support at all - no drop, no
  // paste, no Attach button - so the only way to put a screenshot on a fresh
  // issue was to create it empty and then edit it. It now runs the same shared
  // composer wiring as the body editor and the comment boxes.
  //
  // Uploads start immediately and stay unlinked (there is no issue id yet).
  // The markdown reference lands in the description, and the server binds the
  // attachment on create via sync_links; anything never referenced is swept
  // after 24h. Navigating away aborts whatever is still in flight.
  const attach = createComposerAttachments({
    el: () => descriptionEl,
    text: {
      read: () => description,
      write: (next, caret) => {
        description = next;
        requestAnimationFrame(() => {
          const el = descriptionEl;
          if (!el) return;
          // No caret means a background rewrite (the alt-text prompt): resize
          // for the new text, but leave focus and selection where they are.
          if (caret != null) {
            el.focus();
            el.setSelectionRange(caret, caret);
          }
          autoResize();
        });
      },
    },
  });
  let disposed = false;
  onDestroy(() => { disposed = true; attach.destroy(); });

  const STATUSES = [
    { value: "backlog", label: "Backlog" },
    { value: "todo", label: "Todo" },
    { value: "active", label: "Active" },
    { value: "done", label: "Done" },
    { value: "cancelled", label: "Cancelled" },
  ];

  const PRIORITIES = [
    { value: "urgent", label: "Urgent" },
    { value: "high", label: "High" },
    { value: "medium", label: "Medium" },
    { value: "low", label: "Low" },
    { value: "none", label: "None" },
  ];

  $effect(() => {
    void loadProject(projectIdentifier);
  });

  async function loadProject(identifier: string) {
    loading = true;
    const projRes = await listProjects();
    if (!projRes.ok) {
      error = projRes.error;
      loading = false;
      return;
    }
    const found = projRes.data.find((p: Project) => p.identifier === identifier.toUpperCase());
    if (!found) {
      error = `Project ${identifier} not found`;
      loading = false;
      return;
    }
    project = found;
    // Identifiers can be renamed or reused. Only the verified account and
    // the immutable project id may select a stored draft.
    restoreDraft(found.id);
    loadProjectRole(found.id); // LIF-234

    const [modRes, lblRes] = await Promise.all([
      listModules(found.id),
      listLabels(found.id),
    ]);
    if (modRes.ok) {
      modules = modRes.data;
      // A restored draft can name a module deleted since.
      if (moduleId != null && !modules.some((m) => m.id === moduleId)) moduleId = null;
    }
    if (lblRes.ok) {
      labels = lblRes.data;
      const known = new Set(labels.map((l) => l.name));
      if (selectedLabels.some((l) => !known.has(l))) {
        selectedLabels = selectedLabels.filter((l) => known.has(l));
      }
    }
    loading = false;
    tick().then(() => {
      resizeTitle();
      autoResize();
    });
  }

  function handleWindowClick() {
    statusOpen = false;
    priorityOpen = false;
    moduleOpen = false;
    labelsOpen = false;
  }

  // Creating while an upload is still running would drop the reference the
  // upload is about to insert, so Create waits for the strip to clear.
  let canSave = $derived(title.trim().length > 0 && !attach.uploads.pending);

  async function save() {
    if (!project || !canSave || saving || !canEdit) return;
    const projectId = project.id;
    const submitted = JSON.stringify(currentDraft());
    saving = true;
    error = "";

    const res = await createIssue({
      project_id: project.id,
      title: title.trim(),
      description: description,
      status,
      priority,
      module_id: moduleId ?? undefined,
      labels: selectedLabels.length > 0 ? selectedLabels : undefined,
    });

    if (res.ok) {
      draftFor = null;
      if (JSON.stringify(readDraft(projectId)) === submitted) writeDraft(projectId, null);
      if (readModelScope() === account) {
        acknowledgeCreatedIssue(res.data, account);
        refreshProjectModel(res.data.project_id);
        if (!disposed) navigate(`/${projectIdentifier}/issues/${res.data.identifier}`);
      }
    } else {
      error = res.error;
      saving = false;
    }
  }

  // Back keeps the draft for later; Discard throws it away, with an Undo
  // that brings it back rather than a confirm step in the way.
  function back() {
    navigate(`/${projectIdentifier}/issues`);
  }

  function discard() {
    if (!draftFor || saving) return;
    const draftId = draftFor;
    const project = projectIdentifier;
    const snapshot = hasContent ? $state.snapshot(currentDraft()) : null;
    draftFor = null;
    writeDraft(draftId, null);
    // Leave nothing running behind us: in-flight transfers are aborted and
    // their chips (and object URLs) go with them.
    attach.destroy();
    navigate(`/${project}/issues`);
    if (snapshot) {
      toast("Draft discarded", {
        kind: "info",
        action: {
          label: "Undo",
          fn: () => {
            if (readModelScope() !== account) return;
            if (readDraft(draftId)) {
              toast("A newer draft is already open for this project.", { kind: "info" });
              return;
            }
            writeDraft(draftId, snapshot);
            navigate(`/${project}/issues/new`);
            // Already on a fresh form for this project: the route doesn't
            // remount, so ask it to pick the draft up.
            window.dispatchEvent(new CustomEvent(RESTORE_EVENT, { detail: draftId }));
          },
        },
      });
    }
  }

  function onRestoreRequest(e: Event) {
    const id = (e as CustomEvent<number>).detail;
    if (id === draftFor && !hasContent) restoreDraft(id);
  }
  $effect(() => {
    window.addEventListener(RESTORE_EVENT, onRestoreRequest);
    return () => window.removeEventListener(RESTORE_EVENT, onRestoreRequest);
  });

  function isSubmitKey(e: KeyboardEvent) {
    return e.key === "Enter" && (e.metaKey || e.ctrlKey) && !e.isComposing;
  }

  // Titles are one line: Enter moves on to the description, ⌘/Ctrl+Enter
  // creates. Wrapping keeps a long title readable while it is typed.
  function onTitleKeydown(e: KeyboardEvent) {
    if (isSubmitKey(e)) {
      e.preventDefault();
      void save();
    } else if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      descriptionEl?.focus();
    }
  }
  function onTitleInput() {
    // A pasted multi-line title collapses to one line.
    if (/[\r\n]/.test(title)) title = title.replace(/\s*[\r\n]+\s*/g, " ");
    resizeTitle();
  }
  function resizeTitle() {
    const el = titleEl;
    if (!el) return;
    el.style.height = "0";
    el.style.height = el.scrollHeight + "px";
  }

  // The composer gets first refusal on Enter and Escape so the big-paste
  // offer can answer them. Everything else falls through to the textarea.
  function onDescriptionKeydown(e: KeyboardEvent) {
    if (attach.handleKeydown(e)) return;
    if (isSubmitKey(e)) {
      e.preventDefault();
      void save();
    }
  }

  // Status / priority / module menus: keyboard reachable, and scrolled into
  // view when they open near the bottom of a short screen.
  function revealMenu(node: HTMLElement) {
    requestAnimationFrame(() => {
      node.scrollIntoView({ block: "nearest" });
      const current =
        node.querySelector<HTMLElement>("[aria-checked='true']") ??
        node.querySelector<HTMLElement>("button");
      current?.focus({ preventScroll: true });
    });
  }
  /** Before a menu closes, hand focus back to the control that opened it. */
  function focusTrigger(inMenu: HTMLElement) {
    inMenu.closest("[role=menu]")?.parentElement?.querySelector<HTMLElement>("[aria-haspopup]")?.focus();
  }
  function onMenuKeydown(e: KeyboardEvent, close: () => void) {
    const items = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("button")];
    const at = items.indexOf(document.activeElement as HTMLElement);
    let next = -1;
    if (e.key === "ArrowDown") next = (at + 1) % items.length;
    else if (e.key === "ArrowUp") next = (at - 1 + items.length) % items.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = items.length - 1;
    else if (e.key === "Escape" || e.key === "Tab") {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
      }
      if (e.key === "Escape") focusTrigger(e.currentTarget as HTMLElement);
      close();
      return;
    }
    if (next >= 0) {
      e.preventDefault();
      items[next]?.focus();
    }
  }

  $effect(() => {
    if (!labelsOpen) return;
    requestAnimationFrame(() => {
      labelFieldEl
        ?.querySelector<HTMLElement>(".relative > .absolute.top-full")
        ?.scrollIntoView({ block: "nearest" });
    });
  });

  function autoResize() {
    const el = descriptionEl;
    if (!el) return;
    el.style.height = "0";
    el.style.height = el.scrollHeight + "px";
  }

  function moduleName(id: number | null): string {
    if (!id) return "No module";
    return modules.find((m) => m.id === id)?.name ?? "Unknown";
  }

  function toggleLabel(name: string) {
    const idx = selectedLabels.indexOf(name);
    if (idx >= 0) {
      selectedLabels = selectedLabels.filter((l) => l !== name);
    } else {
      selectedLabels = [...selectedLabels, name];
    }
  }

  // Inline label creation from the picker (label management). Creates the
  // project label, folds it into local `labels`, and selects it for the draft.
  async function createLabelInline(name: string, color: string): Promise<boolean> {
    if (!project) return false;
    const res = await createLabel({ project_id: project.id, name, color });
    if (!res.ok) return false;
    labels = [...labels, res.data].sort((a, b) => a.name.localeCompare(b.name));
    if (!selectedLabels.includes(res.data.name)) {
      selectedLabels = [...selectedLabels, res.data.name];
    }
    return true;
  }
</script>

<svelte:window
  onclick={handleWindowClick}
  onresize={() => {
    resizeTitle();
    autoResize();
  }}
/>

{#if loading}
  <div class="h-full flex items-center justify-center">
    <div
      class="size-6 rounded-full border-2 border-[var(--border)]
             border-t-[var(--accent)] animate-spin"
    ></div>
  </div>
{:else if !project}
  <ErrorState title="Couldn't load this project" message={error}>
    <button
      class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
      onclick={() => loadProject(projectIdentifier)}
    >
      Try again
    </button>
    <button
      class="text-body-sm text-[var(--text-muted)] border border-[var(--border)] px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
      onclick={() => navigate(`/${projectIdentifier}/issues`)}
    >
      Back to issues
    </button>
  </ErrorState>
{:else if !canEdit}
  <!-- LIF-234: viewer landed on the create form (stale link / manual URL). -->
  <ErrorState
    title="You can't create issues here"
    message="You're a viewer on this project. Only maintainers and leads can create issues. You can still read and comment."
  >
    <button
      class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
      onclick={() => navigate(`/${projectIdentifier}/issues`)}
    >
      Back to issues
    </button>
  </ErrorState>
{:else}
  <div class="h-full flex flex-col">
    <!-- Content -->
    <div class="flex-1 overflow-y-auto">
      <!-- LIF-274: stacks below md (form on top, meta below) — the fixed
           220px sidebar next to a px-8 column left ~76px of usable form
           width on phones. -->
      <div class="max-w-[960px] mx-auto flex flex-col md:flex-row gap-0 min-h-full">
        <!-- Main column -->
        <div class="flex-1 min-w-0 px-4 sm:px-6 md:px-8 py-6">
          {#if error}
            <p
              class="mb-4 text-body-sm text-[var(--error)] bg-[var(--error-bg,var(--bg-subtle))]
                     rounded-md px-3 py-2 break-words"
              role="alert"
            >
              Couldn't create the issue: {error}
            </p>
          {/if}

          <!-- Title. One line of text, wrapped on screen so a long title
               stays readable; Enter moves on to the description. -->
          <textarea
            bind:value={title}
            bind:this={titleEl}
            rows="1"
            class="block w-full text-title font-display tracking-tight
                   bg-transparent border-none outline-none resize-none overflow-hidden
                   text-[var(--text)] py-1 mb-4 break-words
                   placeholder:text-[var(--text-faint)]"
            placeholder="Issue title"
            aria-label="Issue title"
            enterkeyhint="next"
            autofocus
            oninput={onTitleInput}
            onkeydown={onTitleKeydown}
          ></textarea>

          <!-- Description. Wrapped in the shared attach composer so drag,
               paste and the Attach button behave exactly as they do on the
               issue detail page. -->
          <section class="mb-8">
            <AttachComposer composer={attach} radius="0.375rem" footer={descriptionFooter}>
              <textarea
                bind:value={description}
                bind:this={descriptionEl}
                class="w-full text-body leading-[1.7] text-[var(--text)]
                       bg-transparent border-none outline-none resize-none
                       p-0 m-0 font-[var(--font-body)] min-h-[120px]"
                placeholder="Add a description... (markdown supported)"
                aria-label="Description"
                oninput={autoResize}
                onkeydown={onDescriptionKeydown}
                onpaste={(e) => attach.handlePaste(e)}
              ></textarea>
            </AttachComposer>
          </section>
        </div>

        <!-- Sidebar. Same issue-meta-* spacing system as IssueDetail so
             the field rhythm matches the detail page exactly (LIF-126). -->
        <aside
          class="w-full md:w-[220px] shrink-0 border-t md:border-t-0 md:border-l
                 border-[var(--border)] py-4 md:py-6 px-4 sm:px-6 md:px-5"
        >
          <div class="issue-meta-aside">
            <!-- Status -->
            <div class="issue-meta-field">
              {@render sidebarField("Status")}
              <div class="relative">
                <button
                  class="prop-trigger"
                  aria-label={`Status: ${statusLabel(status)}`}
                  aria-haspopup="menu"
                  aria-expanded={statusOpen}
                  onclick={(e) => {
                    e.stopPropagation();
                    statusOpen = !statusOpen;
                    priorityOpen = false;
                    moduleOpen = false;
                    labelsOpen = false;
                  }}
                >
                  <StatusIcon {status} size={14} />
                  <span class="text-[var(--text)]">{statusLabel(status)}</span>
                  <ChevronDown size={12} class="text-[var(--text-faint)] shrink-0" />
                </button>
                {#if statusOpen}
                  <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
                  <div
                    class="absolute left-0 top-full mt-1 z-20 w-[180px]
                           bg-[var(--surface)] border border-[var(--border)]
                           rounded-md shadow-lg py-1"
                    role="menu"
                    tabindex="-1"
                    use:revealMenu
                    onkeydown={(e) => onMenuKeydown(e, () => (statusOpen = false))}
                    onclick={(e) => e.stopPropagation()}
                  >
                    {#each STATUSES as s}
                      <button
                        class="w-full flex items-center gap-2 px-3 py-1.5 text-left
                               text-body-sm transition-colors
                               {s.value === status
                          ? 'text-[var(--accent)] bg-[var(--accent-subtle)]'
                          : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
                        role="menuitemradio"
                        aria-checked={s.value === status}
                        onclick={(e) => { focusTrigger(e.currentTarget); status = s.value; statusOpen = false; }}
                      >
                        <StatusIcon status={s.value} size={14} />
                        {s.label}
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>
            </div>

            <!-- Priority -->
            <div class="issue-meta-field">
              {@render sidebarField("Priority")}
              <div class="relative">
                <button
                  class="prop-trigger"
                  aria-label={`Priority: ${priorityLabel(priority)}`}
                  aria-haspopup="menu"
                  aria-expanded={priorityOpen}
                  onclick={(e) => {
                    e.stopPropagation();
                    priorityOpen = !priorityOpen;
                    statusOpen = false;
                    moduleOpen = false;
                    labelsOpen = false;
                  }}
                >
                  {#if priority !== "none"}<PriorityIcon {priority} />{/if}
                  <span class={priorityTextClass(priority)}>{priorityLabel(priority)}</span>
                  <ChevronDown size={12} class="text-[var(--text-faint)] shrink-0" />
                </button>
                {#if priorityOpen}
                  <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
                  <div
                    class="absolute left-0 top-full mt-1 z-20 w-[180px]
                           bg-[var(--surface)] border border-[var(--border)]
                           rounded-md shadow-lg py-1"
                    role="menu"
                    tabindex="-1"
                    use:revealMenu
                    onkeydown={(e) => onMenuKeydown(e, () => (priorityOpen = false))}
                    onclick={(e) => e.stopPropagation()}
                  >
                    {#each PRIORITIES as p}
                      <button
                        class="w-full flex items-center gap-2 px-3 py-1.5 text-left
                               text-body-sm transition-colors
                               {p.value === priority
                          ? 'text-[var(--accent)] bg-[var(--accent-subtle)]'
                          : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
                        role="menuitemradio"
                        aria-checked={p.value === priority}
                        onclick={(e) => { focusTrigger(e.currentTarget); priority = p.value; priorityOpen = false; }}
                      >
                        <PriorityIcon priority={p.value} />
                        {p.label}
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>
            </div>

            <!-- Module -->
            {#if modules.length > 0}
              <div class="issue-meta-field">
                {@render sidebarField("Module")}
                <div class="relative">
                  <button
                    class="prop-trigger"
                  aria-label={`Module: ${moduleName(moduleId)}`}
                    aria-haspopup="menu"
                  aria-expanded={moduleOpen}
                  onclick={(e) => {
                      e.stopPropagation();
                      moduleOpen = !moduleOpen;
                      statusOpen = false;
                      priorityOpen = false;
                      labelsOpen = false;
                    }}
                  >
                    <span class="min-w-0 break-words {moduleId ? 'text-[var(--text)]' : 'text-[var(--text-muted)]'}">
                      {moduleName(moduleId)}
                    </span>
                    <ChevronDown size={12} class="text-[var(--text-faint)] shrink-0" />
                  </button>
                  {#if moduleOpen}
                    <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
                    <div
                      class="absolute left-0 top-full mt-1 z-20 w-[180px]
                             bg-[var(--surface)] border border-[var(--border)]
                             rounded-md shadow-lg py-1"
                      role="menu"
                    tabindex="-1"
                    use:revealMenu
                    onkeydown={(e) => onMenuKeydown(e, () => (moduleOpen = false))}
                    onclick={(e) => e.stopPropagation()}
                    >
                      <button
                        class="w-full px-3 py-1.5 text-left text-body-sm
                               text-[var(--text-faint)] hover:bg-[var(--bg-subtle)]
                               transition-colors"
                        role="menuitemradio"
                        aria-checked={moduleId === null}
                        onclick={(e) => { focusTrigger(e.currentTarget); moduleId = null; moduleOpen = false; }}
                      >
                        None
                      </button>
                      {#each modules as mod}
                        <button
                          class="w-full px-3 py-1.5 text-left text-body-sm break-words
                                 transition-colors
                                 {mod.id === moduleId
                            ? 'text-[var(--accent)] bg-[var(--accent-subtle)]'
                            : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
                          role="menuitemradio"
                          aria-checked={mod.id === moduleId}
                          onclick={(e) => { focusTrigger(e.currentTarget); moduleId = mod.id; moduleOpen = false; }}
                        >
                          {mod.name}
                        </button>
                      {/each}
                    </div>
                  {/if}
                </div>
              </div>
            {/if}

            <!-- Labels (shared with IssueDetail via LabelEditor). Always
                 shown — inline create lets you mint the project's first
                 label without leaving the new-issue form. -->
            <div class="issue-meta-field new-label-field" bind:this={labelFieldEl}>
              {@render sidebarField("Labels")}
              <LabelEditor
                attached={selectedLabels}
                all={labels}
                hideEmptyWhenEditable
                showAddText
                onToggle={toggleLabel}
                onCreate={createLabelInline}
                bind:open={labelsOpen}
                onOpen={() => {
                  statusOpen = false;
                  priorityOpen = false;
                  moduleOpen = false;
                }}
              />
            </div>
          </div>
        </aside>
      </div>
    </div>
  </div>
{/if}

{#snippet topbarContent()}
  <!-- Container queries, not viewport ones: the topbar's width depends on
       the sidebar as much as on the screen. The breadcrumb tail goes first
       on a narrow bar so Create never leaves the screen. -->
  <div class="@container w-full min-w-0">
    <div class="flex items-center gap-2 @[30rem]:gap-3 px-3 @[30rem]:px-6 py-2">
      <div class="flex items-center gap-1.5 min-w-0">
        <button
          class="flex items-center gap-1.5 text-body-sm text-[var(--text-muted)] shrink-0
                 hover:text-[var(--text)] transition-colors rounded px-1.5 py-0.5
                 pointer-coarse:py-1.5 hover:bg-[var(--bg-subtle)]"
          title="Back to issues. The draft stays here for later."
          onclick={back}
        >
          <ArrowLeft size={14} />
          Issues
        </button>
        <span class="text-[var(--text-faint)] @max-[27rem]:hidden">/</span>
        <span class="text-body-sm text-[var(--text-muted)] truncate @max-[27rem]:hidden">
          New issue
        </span>
      </div>

      <div class="ml-auto flex items-center gap-1 @[30rem]:gap-2 shrink-0">
        <button
          class="text-body-sm text-[var(--text-muted)] px-2.5 py-1 pointer-coarse:py-1.5
                 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
          disabled={saving}
          onclick={discard}
        >
          Discard
        </button>
        <button
          class="text-body-sm font-medium text-[var(--btn-success-text)]
                 bg-[var(--btn-success)] px-2.5 py-1 pointer-coarse:py-1.5 rounded-md
                 hover:bg-[var(--btn-success-hover)] transition-colors
                 disabled:opacity-40 disabled:cursor-not-allowed"
          title="{isMac ? '⌘' : 'Ctrl'}+Enter"
          disabled={!canSave || saving}
          onclick={save}
        >
          {saving ? "Creating..." : "Create issue"}
        </button>
      </div>
    </div>
  </div>
{/snippet}

{#snippet descriptionFooter()}
  <div class="flex items-center gap-2 mt-3 pt-3 border-t border-[var(--border)]">
    <!-- The trigger owns its own inputs: a picker on desktop with a mic beside
         it, and a Files / Camera / Voice menu on a touch device. -->
    <AttachTrigger
      busy={attach.uploads.busy}
      onFiles={(files, source) => attach.enqueue(files, source)}
    />
    <span class="max-md:hidden pointer-coarse:hidden text-caption text-[var(--text-faint)]">
      Markdown · drag, paste or attach files · {isMac ? "⌘" : "Ctrl"}+Enter to create
    </span>
  </div>
{/snippet}

{#snippet sidebarField(label: string)}
  <p class="issue-meta-field-label">{label}</p>
{/snippet}

<script lang="ts" module>
  function priorityTextClass(p: string): string {
    switch (p) {
      case "urgent": return "text-[var(--error)]";
      case "high": return "text-[var(--warn)]";
      case "medium": return "text-[var(--accent)]";
      case "none": return "text-[var(--text-muted)]";
      default: return "text-[var(--text)]";
    }
  }
</script>

<style>
  /* The icon or text starts on the field label's left edge; the padding
     only shows as the hover and focus shape around it. */
  .prop-trigger {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    width: fit-content;
    max-width: calc(100% + 1rem);
    min-height: 1.75rem;
    margin-inline: -0.5rem;
    padding: 0.25rem 0.5rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    text-align: left;
    cursor: pointer;
    transition: background-color 120ms;
  }
  .prop-trigger[aria-expanded="true"] {
    background: var(--bg-subtle);
  }
  .prop-trigger:focus-visible,
  .new-label-field :global(button[aria-label="Add label"]:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  @media (hover: hover) {
    .prop-trigger:hover {
      background: var(--bg-subtle);
    }
  }
  /* Taller controls take their height from the gaps, so the column keeps
     its length on a phone. */
  @media (pointer: coarse) {
    .issue-meta-aside { gap: 0.875rem; }
    .issue-meta-field { gap: 0.125rem; }
    .prop-trigger,
    [role="menuitemradio"] { min-height: 2.75rem; }
    .new-label-field :global(> .relative > .flex) { min-height: 2.75rem; }
    .new-label-field :global(button[aria-label="Add label"]) { min-height: 2.75rem; }
    /* Beside a label the add button is a small dashed square; only its
       touch area grows. */
    .new-label-field :global(button[aria-label="Add label"].border-dashed) {
      position: relative;
      min-width: 2rem;
      min-height: 2rem;
    }
    .new-label-field :global(button[aria-label="Add label"].border-dashed::after) {
      content: "";
      position: absolute;
      inset: -0.4375rem;
    }
  }

  /* Beside the form (md and up) the meta column is the screen's right edge
     and narrower than the 240px label picker, so the picker opens leftward
     instead of running off screen. Stacked below the form it keeps the
     shared left alignment. */
  @media (min-width: 768px) {
    .new-label-field :global(.relative > .absolute.top-full) {
      left: auto;
      right: 0;
    }
  }
</style>
