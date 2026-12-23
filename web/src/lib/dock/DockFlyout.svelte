<script lang="ts">
  // The dock's section menu: Issues, Planning or Library, anchored beside a
  // desktop trigger or just above a phone tab. Layout mounts one instance,
  // keyed per section and project, and owns opening, switching, history and
  // where focus lands after `dismiss`. This component owns geometry, the
  // keyboard and focus inside, Escape, outside pointers and the Planning
  // first-create form, which replaces the menu inside the same root.
  import { onMount, tick, untrack } from "svelte";
  import { Check, Plus, RotateCw } from "lucide-svelte";
  import type { Project } from "../api";
  import { contextMenuState } from "../contextMenuState.svelte";
  import { motionReduced } from "../theme";
  import { DockPlanning } from "./planning.svelte";
  import { dockPress } from "./press";
  import { currentLeaf, isPlanningSlug, menuItems, type DockSection, type PlanningSlug } from "./views";

  let {
    section,
    trigger,
    previous,
    closing,
    onClosed,
    project,
    route,
    signedOut,
    navigate,
    dismiss,
  }: {
    section: DockSection;
    trigger: HTMLButtonElement;
    previous?: HTMLButtonElement;
    closing: boolean;
    onClosed: () => void;
    project: Project;
    route: string;
    signedOut: boolean;
    navigate: (path: string) => void;
    dismiss: (restoreFocus: boolean) => void;
  } = $props();

  const SECTION_LABEL: Record<DockSection, string> = {
    issues: "Issues",
    planning: "Planning",
    library: "Library",
  };

  const NOUN: Record<PlanningSlug, string> = {
    plans: "plan",
    modules: "module",
    features: "feature",
    milestones: "milestone",
  };

  // Read by screen readers with the name field, and shown under it.
  const HELP: Record<PlanningSlug, string> = {
    plans: "A plan breaks a goal into steps that last across sessions. Steps can mirror issues.",
    modules: "A module groups issues by area, so progress shows for each part of the project.",
    features: "A feature keeps the plans and issues for one lasting capability, like refunds, together.",
    milestones: "A milestone names an agreed outcome and what counts as done, like a pilot.",
  };

  // The instance is keyed per section and project, so these never change.
  const phoneDock = untrack(() => trigger.closest<HTMLElement>("[data-mobile-dock]"));
  // The collapsed rail shows icons only, so its menus say which one opened.
  const titled = untrack(() => !!trigger.closest("[data-dock][data-collapsed]"));
  const planning = untrack(() => (section === "planning" ? new DockPlanning(project, signedOut) : null));
  const uid = $props.id();

  $effect(() => (section === "planning" && planning ? planning.connect() : undefined));

  let panel = $state<HTMLDivElement | null>(null);
  let input = $state<HTMLInputElement | null>(null);
  let placed = $state(false);
  let side = $state<"right" | "left" | "above" | "below">("right");
  let pos = $state({ top: 0, left: 0, maxHeight: 0 });
  let anchorX = $state(0);
  let fromX = $state(0);
  let fromY = $state(0);
  let towardTrigger = $state("none");

  // First-create form state. One form at a time; drafts survive Cancel for
  // as long as this flyout is open.
  let form = $state<PlanningSlug | null>(null);
  let drafts = $state<Record<string, string>>({});
  let formError = $state("");
  let inflight = $state<Partial<Record<PlanningSlug, number>>>({});
  let submitSeq = 0;
  let alive = true;
  let closed = false;

  const items = $derived(menuItems(section));
  const leaf = $derived.by(() => {
    const id = route.split(/[/?#]/, 3)[1] ?? "";
    return id.toLowerCase() === project.identifier.toLowerCase() ? currentLeaf(route) : "";
  });
  const counts = $derived(planning?.counts ?? null);
  const canCreate = $derived(planning?.canCreate ?? false);
  const countsFailed = $derived(!!planning && !counts && !!planning.error);
  const countsLoading = $derived(!!planning && !counts && !planning.error);
  const saving = $derived(form ? inflight[form] !== undefined : false);

  type RowKind = "link" | "populated" | "unused" | "create" | "unknown";
  function rowKind(slug: string): RowKind {
    if (!planning || !isPlanningSlug(slug)) return "link";
    if (!counts) return "unknown";
    if (counts[slug] > 0) return "populated";
    if (canCreate) return "create";
    return "unused";
  }

  // Someone else's first record lights its row in place.
  let flash = $state<Partial<Record<PlanningSlug, number>>>({});
  let lastCounts: Record<PlanningSlug, number> | null = null;
  $effect(() => {
    const next = counts;
    untrack(() => {
      if (next && lastCounts) {
        for (const slug of Object.keys(next) as PlanningSlug[]) {
          if (lastCounts[slug] === 0 && next[slug] > 0) flash = { ...flash, [slug]: (flash[slug] ?? 0) + 1 };
        }
      }
      if (next) lastCounts = next;
    });
  });

  // A count or role arriving can replace the focused link with a create
  // button, or vice versa. Keep the keyboard position through the swap.
  $effect.pre(() => {
    if (!planning || form || !panel) return;
    counts;
    canCreate;
    countsFailed;
    const focused = document.activeElement;
    if (!(focused instanceof HTMLElement) || !panel.contains(focused)) return;
    const slug = focused.dataset.dockLeaf;
    void tick().then(() => {
      if (closed || form || document.activeElement !== document.body) return;
      if (slug) focusRow(slug);
      else focusInitial();
    });
  });

  const hrefFor = (slug: string) => `#/${project.identifier}/${slug}`;
  const formatCount = (n: number) => n.toLocaleString();

  // ── Geometry ───────────────────────────────────────────────────────────
  const GAP = 6;
  const EDGE = 8;

  function place() {
    if (!panel || closed) return;
    if (!trigger.isConnected) { close(false); return; }
    const rect = trigger.getBoundingClientRect();
    // The phone dock hides while the software keyboard is up, so the
    // trigger can measure as nothing while the form is being typed in.
    // Keep the last horizontal anchor and pin to the visible foot instead.
    const dock = phoneDock;
    const hidden = !rect.width || !rect.height || dock?.hasAttribute("inert");
    if (!hidden) lastRect = rect;
    const t = lastRect ?? rect;

    // Fixed boxes live in the layout viewport. The visual viewport is what
    // is actually visible: it shrinks for the on-screen keyboard and shifts
    // under pinch zoom, so clamp to it.
    const vv = window.visualViewport;
    const vLeft = vv?.offsetLeft ?? 0;
    const vTop = vv?.offsetTop ?? 0;
    const vWidth = vv?.width ?? window.innerWidth;
    const vHeight = vv?.height ?? window.innerHeight;
    const minX = vLeft + EDGE;
    const maxX = vLeft + vWidth - EDGE;
    const minY = vTop + EDGE;
    // Leave the dock usable on short landscape screens. The menu can
    // scroll internally, including when the extra Retry row is present.
    const maxY = Math.min(vTop + vHeight - EDGE,
      dock && !hidden ? dock.getBoundingClientRect().top - GAP : Infinity);
    const room = Math.max(0, maxY - minY);

    const w = panel.offsetWidth;
    const natural = panel.scrollHeight + panel.offsetHeight - panel.clientHeight;
    const h = Math.min(natural, room);
    const fitsRight = t.right + GAP + w <= maxX;

    let nextSide: typeof side;
    let left: number;
    let top: number;
    if (hidden || dock) {
      nextSide = dock || side === "below" ? "above" : side;
      left = nextSide === "above" ? t.left + t.width / 2 - w / 2 : pos.left;
      top = maxY - h;
    } else if (fitsRight || t.left - GAP - w >= minX) {
      nextSide = fitsRight ? "right" : "left";
      left = nextSide === "right" ? t.right + GAP : t.left - GAP - w;
      // Align the first choice or form heading with the trigger. Measure
      // the panel's own inset, independent of the form's entrance transform.
      const first = panel.querySelector<HTMLElement>(":scope > .dock-leaf, :scope > [role=dialog]")!;
      const heading = first.querySelector<HTMLElement>(".form-head") ?? first;
      top = t.top + (t.height - heading.offsetHeight) / 2 - first.offsetTop - panel.clientTop;
    } else {
      left = t.left + t.width / 2 - w / 2;
      const above = t.top - GAP - minY;
      const below = maxY - (t.bottom + GAP);
      if (h <= above || above >= below) {
        nextSide = "above";
        top = t.top - GAP - h;
      } else {
        nextSide = "below";
        top = t.bottom + GAP;
      }
    }
    const clampX = (x: number) => Math.max(minX, Math.min(x, maxX - w));
    const clampY = (y: number) => Math.max(minY, Math.min(y, maxY - h));
    left = clampX(left);
    top = clampY(top);

    if (dock && !placed) {
      // Grow from the button even when the screen edge shifts the menu.
      anchorX = t.left + t.width / 2 - left;
      if (previous) {
        const direction = Math.sign(previous.getBoundingClientRect().left - t.left);
        fromX = clampX(left + direction * 14) - left;
      }
    } else if (!dock) {
      // Open across the gap and retreat along the same path. A switch
      // instead travels down or up from the previous row. Clamp both ends.
      const dx = nextSide === "right" ? -GAP : nextSide === "left" ? GAP : 0;
      const dy = nextSide === "above" ? GAP : nextSide === "below" ? -GAP : 0;
      towardTrigger = `translate(${clampX(left + dx) - left}px, ${clampY(top + dy) - top}px)`;
      if (!placed && previous) {
        const direction = Math.sign(previous.getBoundingClientRect().top - t.top);
        fromY = clampY(top + direction * 10) - top;
      }
    }
    if (nextSide !== side) side = nextSide;
    if (pos.top !== top || pos.left !== left || pos.maxHeight !== room) pos = { top, left, maxHeight: room };
    placed = true;
  }

  // Follow a trigger that moves without resizing (sidebar collapse, a
  // scrolling strip) for a short while after anything that could move it.
  let lastRect: DOMRect | null = null;
  let followUntil = 0;
  let frame = 0;
  function follow(ms = 400) {
    followUntil = Math.max(followUntil, performance.now() + ms);
    if (frame) return;
    const step = () => {
      frame = 0;
      place();
      if (!closed && performance.now() < followUntil) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
  }

  function close(restoreFocus: boolean) {
    if (closed) return;
    closed = true;
    dismiss(restoreFocus);
  }

  // An interrupted entrance should ease back from its current position.
  // Keep the outgoing menu out of the tab order and release the keyboard
  // immediately. Switching sections unmounts it and cancels this animation.
  $effect(() => {
    if (!closing || !panel) return;
    closed = true;
    if (!trigger.isConnected || motionReduced() || matchMedia("(prefers-reduced-motion: reduce)").matches) {
      onClosed();
      return;
    }
    const { opacity, transform } = getComputedStyle(panel);
    const exit = phoneDock ? `translateY(${GAP}px) scale(0.97)` : towardTrigger;
    const slide = panel.animate(
      [{ opacity, transform }, { opacity: 0, transform: exit }],
      { duration: phoneDock ? 115 : 95, easing: "cubic-bezier(0.4, 0, 1, 1)", fill: "forwards" },
    );
    slide.onfinish = onClosed;
    return () => slide.cancel();
  });

  // ── Focus and keyboard ─────────────────────────────────────────────────
  function menuElements(): HTMLElement[] {
    return panel ? [...panel.querySelectorAll<HTMLElement>('[role="menuitem"]')] : [];
  }

  function focusEl(el: HTMLElement | undefined | null) {
    el?.focus({ preventScroll: true });
    el?.scrollIntoView({ block: "nearest" });
  }

  function focusInitial() {
    const els = menuElements();
    focusEl(els.find((el) => el.getAttribute("aria-current") === "page") ?? els[0] ?? panel);
  }

  function focusRow(slug: string) {
    focusEl(panel?.querySelector<HTMLElement>(`[role="menuitem"][data-dock-leaf="${slug}"]`) ?? menuElements()[0]);
  }

  let typed = "";
  let typedAt = 0;
  function typeAhead(key: string): boolean {
    const now = performance.now();
    typed = now - typedAt > 700 ? key : typed + key;
    typedAt = now;
    const els = menuElements();
    if (!els.length) return false;
    const start = Math.max(0, els.indexOf(document.activeElement as HTMLElement));
    const order = typed.length === 1 ? [...els.slice(start + 1), ...els.slice(0, start + 1)] : [...els.slice(start), ...els.slice(0, start)];
    const hit = order.find((el) => (el.dataset.label ?? "").toLowerCase().startsWith(typed));
    if (hit) focusEl(hit);
    return true;
  }

  function onMenuKeydown(e: KeyboardEvent) {
    if (form || e.isComposing) return;
    const els = menuElements();
    const at = els.indexOf(document.activeElement as HTMLElement);
    const modified = e.metaKey || e.ctrlKey || e.altKey;
    let handled = true;
    if (e.key === "ArrowDown" && !modified) focusEl(els[(at + 1) % els.length]);
    else if (e.key === "ArrowUp" && !modified) focusEl(els[(at - 1 + els.length) % els.length]);
    else if (e.key === "Home" && !modified) focusEl(els[0]);
    else if (e.key === "End" && !modified) focusEl(els[els.length - 1]);
    else if ((e.key === "ArrowLeft" && side === "right") || (e.key === "ArrowRight" && side === "left")) close(true);
    else if (e.key === "Tab") {
      // Leave the menu as if focus were still on its trigger, so Tab and
      // Shift+Tab continue from the dock instead of the end of the page.
      trigger.focus({ preventScroll: true });
      close(false);
      return;
    } else if (e.key === " " && !modified && !e.shiftKey && document.activeElement instanceof HTMLAnchorElement) {
      document.activeElement.click();
    } else if (e.key.length === 1 && !modified && /\S/.test(e.key)) handled = typeAhead(e.key.toLowerCase());
    else handled = false;
    if (handled) e.preventDefault();
  }

  function onFormKeydown(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (e.key === "Tab") {
      // A small dialog: Tab cycles through its own controls.
      const controls = [...(panel?.querySelectorAll<HTMLElement>('[role="dialog"] :is(input, button):not([disabled])') ?? [])];
      if (!controls.length) return;
      const at = controls.indexOf(document.activeElement as HTMLElement);
      const next = e.shiftKey ? (at <= 0 ? controls.length - 1 : at - 1) : (at + 1) % controls.length;
      e.preventDefault();
      controls[next].focus();
    }
  }

  // Every key while open goes through here, in the window's capture phase,
  // so nothing behind the menu (list j/k, g-chords, the palette, route
  // Escape) acts on it. Native defaults (typing, Enter, Tab) still happen.
  // Escape anywhere: the form steps back to its row, the menu closes and
  // hands focus back to its trigger.
  function onWindowKeydown(e: KeyboardEvent) {
    if (closed || contextMenuState.open) return;
    const inside = isInside(e.target);
    if (e.key === "Escape" && !e.isComposing) {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (form) cancelForm();
      else close(true);
      return;
    }
    if (inside) {
      if (form) onFormKeydown(e);
      else onMenuKeydown(e);
      e.stopImmediatePropagation();
      return;
    }
    // Focus is outside (the trigger, or nothing): arrows step into the menu,
    // and plain keys are not handed to shortcuts behind it. Modified chords
    // and keys typed into another field pass through.
    const modified = e.metaKey || e.ctrlKey || e.altKey;
    const editable = e.target instanceof HTMLElement
      && (e.target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName));
    if (modified || editable || form) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const els = menuElements();
      focusEl(e.key === "ArrowDown" ? els[0] : els[els.length - 1]);
      e.stopImmediatePropagation();
    } else if (e.key.length === 1 && e.key !== " ") {
      e.stopImmediatePropagation();
    }
  }

  function isInside(target: EventTarget | null): boolean {
    return target instanceof Node && !!panel?.contains(target);
  }

  function onWindowPointerdown(e: PointerEvent) {
    if (isInside(e.target)) return;
    // Any dock trigger, this one included, is Layout's to toggle or switch.
    if (e.target instanceof Element && e.target.closest("[data-dock-menu-trigger]")) return;
    // The press continues to its target untouched. When that target takes
    // focus, focus goes there; otherwise hand it back to the trigger rather
    // than dropping it on the body.
    const focusable = e.target instanceof Element
      && !!e.target.closest('a[href], button, input, select, textarea, summary, [contenteditable=""], [contenteditable="true"], [tabindex]:not([tabindex="-1"])');
    close(!focusable);
  }

  function onFocusIn(e: FocusEvent) {
    // Focus moved elsewhere without a press (assistive tech, a script).
    if (isInside(e.target) || e.target === trigger || e.target === document.body) return;
    if (e.target instanceof Element && e.target.closest("[data-dock-menu-trigger]")) return;
    close(false);
  }

  // ── Rows ───────────────────────────────────────────────────────────────
  function onLinkClick(e: MouseEvent, slug: string) {
    // Modified and middle clicks keep the browser's own link behavior.
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    closed = true;
    navigate(`/${project.identifier}/${slug}`);
  }

  // A menu sliding under a stationary pointer fires pointerenter. Only
  // actual pointer movement should take focus away from keyboard navigation.
  function hover(e: PointerEvent) {
    if (e.pointerType === "touch" || form) return;
    const el = e.currentTarget as HTMLElement;
    if (document.activeElement !== el) el.focus({ preventScroll: true });
  }

  async function openForm(slug: PlanningSlug) {
    form = slug;
    formError = "";
    await tick();
    input?.focus({ preventScroll: true });
    input?.select();
    follow(250);
  }

  async function cancelForm() {
    const slug = form;
    form = null;
    formError = "";
    await tick();
    if (slug) focusRow(slug);
    follow(250);
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    const slug = form;
    if (!slug || !planning || inflight[slug] !== undefined) return;
    const name = (drafts[slug] ?? "").trim();
    if (!name) {
      formError = `Name the ${NOUN[slug]} first.`;
      input?.focus();
      return;
    }
    const seq = ++submitSeq;
    inflight = { ...inflight, [slug]: seq };
    formError = "";
    let result: Awaited<ReturnType<DockPlanning["create"]>>;
    try {
      result = await planning.create(slug, name);
    } catch {
      result = { ok: false, error: "" };
    }
    if (!alive) return;
    const { [slug]: _done, ...rest } = inflight;
    inflight = rest;
    // Cancelled, closed or replaced while saving: the record exists and its
    // row lights up, but nobody asked to be taken anywhere any more.
    if (form !== slug || closed) return;
    if (result.ok) {
      drafts = { ...drafts, [slug]: "" };
      closed = true;
      navigate(result.path);
      return;
    }
    formError = result.error || `Couldn't create the ${NOUN[slug]}. Try again.`;
    await tick();
    input?.focus();
  }

  onMount(() => {
    place();
    // Hidden elements can't take focus: wait for the placed panel to show.
    void tick().then(() => { if (!closed) focusInitial(); });
    const vv = window.visualViewport;
    const onMove = () => follow();
    const resize = new ResizeObserver(() => place());
    if (panel) resize.observe(panel);
    resize.observe(trigger);
    window.addEventListener("keydown", onWindowKeydown, true);
    window.addEventListener("pointerdown", onWindowPointerdown, true);
    document.addEventListener("focusin", onFocusIn);
    window.addEventListener("resize", onMove);
    window.addEventListener("scroll", onMove, true);
    // An expanding sidebar can still be sliding when its first menu opens.
    // Icon and hover transitions never move the anchor.
    if (trigger.closest(".dock-column")?.getAnimations().length) follow(180);
    vv?.addEventListener("resize", onMove);
    vv?.addEventListener("scroll", onMove);
    return () => {
      alive = false;
      closed = true;
      if (frame) cancelAnimationFrame(frame);
      resize.disconnect();
      window.removeEventListener("keydown", onWindowKeydown, true);
      window.removeEventListener("pointerdown", onWindowPointerdown, true);
      document.removeEventListener("focusin", onFocusIn);
      window.removeEventListener("resize", onMove);
      window.removeEventListener("scroll", onMove, true);
      vv?.removeEventListener("resize", onMove);
      vv?.removeEventListener("scroll", onMove);
    };
  });

</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
  bind:this={panel}
  inert={closing}
  onpointerdown={dockPress}
  data-dock-menu={closing ? undefined : section}
  data-side={side}
  role={form ? "presentation" : "menu"}
  aria-label={form ? undefined : SECTION_LABEL[section]}
  aria-busy={countsLoading || undefined}
  tabindex="-1"
  class="dock-flyout"
  class:on-phone={!!phoneDock}
  class:switching={!!previous}
  class:is-placed={placed}
  class:is-form={!!form}
  style:--anchor-x="{anchorX}px"
  style:--from-x="{fromX}px"
  style:--from-y="{fromY}px"
  style:--toward-trigger={towardTrigger}
  style="top: {pos.top}px; left: {pos.left}px; max-height: {pos.maxHeight || 0}px;"
>
  {#if form}
    {@const slug = form}
    {@const item = items.find((i) => i.slug === slug)}
    {@const Icon = item?.icon}
    <div role="dialog" aria-labelledby="{uid}-title" aria-describedby="{uid}-help" data-dock-create={slug}>
      <form onsubmit={submit} novalidate>
        <div class="form-head">
          {#if Icon}<Icon size={16} class="shrink-0" aria-hidden="true" />{/if}
          <span id="{uid}-title" class="min-w-0 flex-1 truncate">New {NOUN[slug]}</span>
        </div>
        <input
          bind:this={input}
          type="text"
          class="form-input input-field"
          value={drafts[slug] ?? ""}
          oninput={(e) => { drafts = { ...drafts, [slug]: e.currentTarget.value }; if (formError) formError = ""; }}
          placeholder="Name"
          aria-label="{NOUN[slug][0].toUpperCase()}{NOUN[slug].slice(1)} name"
          aria-describedby="{uid}-help{formError ? ` ${uid}-error` : ''}"
          aria-invalid={formError ? true : undefined}
          readonly={saving}
          autocomplete="off"
          enterkeyhint="done"
          maxlength={500}
        />
        {#if formError}
          <p id="{uid}-error" class="form-error" role="alert">{formError}</p>
        {/if}
        <p id="{uid}-help" class="form-help">{HELP[slug]}</p>
        <div class="form-actions">
          <button type="button" class="form-btn" onclick={cancelForm}>Cancel</button>
          <button type="submit" class="form-btn is-primary" aria-busy={saving || undefined} aria-disabled={saving || undefined}>
            {saving ? "Creating" : "Create"}
          </button>
        </div>
      </form>
    </div>
  {:else}
    {#if titled}
      <!-- The menu's own label already says this to a screen reader. -->
      <div class="menu-title" data-dock-menu-title aria-hidden="true">{SECTION_LABEL[section]}</div>
    {/if}
    {#each items as item (item.slug)}
      {@const Icon = item.icon}
      {@const kind = rowKind(item.slug)}
      {@const current = leaf === item.slug}
      {@const count = counts && isPlanningSlug(item.slug) ? counts[item.slug] : null}
      {#if kind === "create" && isPlanningSlug(item.slug)}
        {@const slug = item.slug}
        <button
          type="button"
          role="menuitem"
          tabindex="-1"
          class="dock-leaf is-unused"
          data-dock-leaf={slug}
          data-label={item.label}
          aria-haspopup="dialog"
          aria-current={current ? "page" : undefined}
          aria-label="{item.label}: none yet. Create the first {NOUN[slug]}"
          onpointermove={hover}
          onclick={() => openForm(slug)}
        >
          {#key flash[slug]}<span class="leaf-bg" class:row-flash={!!flash[slug]}></span>{/key}
          <Icon size={16} class="leaf-icon" aria-hidden="true" />
          <span class="leaf-label">{item.label}</span>
          <Plus size={15} class="leaf-plus" aria-hidden="true" />
        </button>
      {:else}
        <a
          role="menuitem"
          tabindex="-1"
          href={hrefFor(item.slug)}
          class="dock-leaf"
          class:is-unused={kind === "unused"}
          class:is-unknown={kind === "unknown"}
          class:is-current={current}
          data-dock-leaf={item.slug}
          data-label={item.label}
          aria-current={current ? "page" : undefined}
          onpointermove={hover}
          onclick={(e) => onLinkClick(e, item.slug)}
        >
          {#if isPlanningSlug(item.slug)}
            {#key flash[item.slug]}<span class="leaf-bg" class:row-flash={!!flash[item.slug]}></span>{/key}
          {/if}
          <Icon size={16} class="leaf-icon" aria-hidden="true" />
          <span class="leaf-label">{item.label}</span>
          {#if count !== null && count > 0}
            <span class="leaf-count">{formatCount(count)}</span>
          {:else if kind === "unused"}
            <span class="sr-only">, none yet</span>
          {:else if kind === "unknown" && countsLoading}
            <span class="leaf-pending" aria-hidden="true"></span>
          {/if}
          {#if current}<Check size={15} class="leaf-check" aria-hidden="true" />{/if}
        </a>
      {/if}
    {/each}
    {#if countsFailed}
      <div class="leaf-divider" role="separator"></div>
      <button
        type="button"
        role="menuitem"
        tabindex="-1"
        class="dock-leaf is-retry"
        data-dock-retry
        data-label="Retry"
        aria-label="Counts didn't load. Retry"
        onpointermove={hover}
        onclick={() => planning?.retry()}
      >
        <RotateCw size={15} class="leaf-icon" aria-hidden="true" />
        <span class="leaf-label">Counts didn't load</span>
        <span class="leaf-action">Retry</span>
      </button>
    {/if}
  {/if}
</div>

<style>
  .dock-flyout {
    position: fixed;
    z-index: 80;
    width: 210px;
    max-width: calc(100vw - 16px);
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 5px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 10px 28px -10px rgb(0 0 0 / 0.3), 0 2px 6px -2px rgb(0 0 0 / 0.12);
    outline: none;
    visibility: hidden;
    font-size: var(--text-body-sm);
    -webkit-tap-highlight-color: transparent;
  }
  .dock-flyout.is-form { width: 17.5rem; padding: 12px; }
  .dock-flyout.is-placed { visibility: visible; }
  .dock-flyout.on-phone {
    border-radius: 15px;
    transform-origin: var(--anchor-x, 50%) bottom;
  }
  @media (prefers-reduced-motion: no-preference) {
    :global(html:not([data-motion="reduced"])) .dock-flyout.is-placed {
      animation: dock-enter 155ms cubic-bezier(0.22, 0.8, 0.24, 1);
    }
    :global(html:not([data-motion="reduced"])) .dock-flyout.switching.is-placed {
      animation: dock-step 130ms var(--ease-out-expo);
    }
    :global(html:not([data-motion="reduced"])) .on-phone.is-placed {
      animation: dock-rise 195ms cubic-bezier(0.22, 0.8, 0.24, 1);
    }
    :global(html:not([data-motion="reduced"])) .on-phone.switching.is-placed {
      animation: dock-switch 165ms var(--ease-out-expo);
    }
    :global(html:not([data-motion="reduced"])) .dock-flyout [data-dock-create] {
      animation: dock-create 130ms var(--ease-out-expo);
    }
    :global(html:not([data-motion="reduced"])) .on-phone [data-dock-create] {
      animation-duration: 155ms;
    }
    :global(html:not([data-motion="reduced"])) .dock-leaf:global([data-dock-pressed]) :global(.leaf-icon),
    :global(html:not([data-motion="reduced"])) .on-phone .form-btn:global([data-dock-pressed]) {
      transform: scale(0.93);
      transition-duration: 75ms;
    }
  }
  @keyframes dock-enter {
    from { opacity: 0.2; transform: var(--toward-trigger); }
    45% { opacity: 1; }
  }
  @keyframes dock-step {
    from { transform: translateY(var(--from-y)); }
  }
  @keyframes dock-rise {
    from { opacity: 0.12; transform: translateY(6px) scale(0.94); }
    55% { opacity: 1; }
  }
  @keyframes dock-switch {
    from { opacity: 0.65; transform: translateX(var(--from-x)) scale(0.98); }
  }
  @keyframes dock-create {
    from { opacity: 0.55; transform: translateY(5px); }
  }

  .menu-title {
    padding: 5px 10px 4px;
    font-size: var(--text-caption);
    font-weight: 600;
    /* Whole pixels, so the first choice still lines up with its icon. */
    line-height: round(1.3em, 1px);
    color: var(--text-muted);
  }
  .dock-leaf {
    position: relative;
    isolation: isolate;
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 36px;
    padding: 0 10px;
    border-radius: 6px;
    color: var(--text);
    text-align: left;
    text-decoration: none;
    outline: none;
    transition: background-color 130ms ease;
  }
  .dock-leaf:focus-visible,
  .dock-leaf:hover:focus {
    background: color-mix(in oklab, var(--text) 7%, var(--surface));
  }
  .dock-leaf:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .dock-flyout .dock-leaf[aria-current="page"] {
    background: color-mix(in oklab, var(--accent) 10%, var(--surface));
  }
  .dock-flyout .dock-leaf[aria-current="page"] :global(.leaf-icon) { color: var(--accent); }
  .dock-flyout .dock-leaf:global([data-dock-pressed]):focus,
  .dock-flyout .dock-leaf:global([data-dock-pressed]) {
    background: color-mix(in oklab, var(--text) 10%, var(--surface));
    transition-duration: 65ms;
  }
  .leaf-bg {
    position: absolute;
    inset: 0;
    z-index: -1;
    border-radius: inherit;
    pointer-events: none;
  }
  .dock-leaf :global(.leaf-icon) {
    flex-shrink: 0;
    color: currentColor;
    transition: transform 150ms var(--ease-out-expo);
  }
  .leaf-label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .is-current .leaf-label { font-weight: 500; }
  .leaf-count {
    flex-shrink: 0;
    font-variant-numeric: tabular-nums;
    color: color-mix(in oklab, var(--text) 60%, var(--text-muted));
    font-size: var(--text-caption);
  }
  .dock-leaf :global(.leaf-check) { flex-shrink: 0; color: var(--accent); }
  .dock-leaf :global(.leaf-plus) { flex-shrink: 0; margin-left: auto; color: var(--text-muted); }
  .dock-leaf.is-unused { color: var(--text-muted); }
  .dock-leaf.is-unused:hover :global(.leaf-plus),
  .dock-leaf.is-unused:focus :global(.leaf-plus) { color: var(--text); }
  .dock-leaf.is-unknown :global(.leaf-icon) { color: var(--text-muted); }
  .leaf-pending {
    flex-shrink: 0;
    width: 14px;
    height: 6px;
    border-radius: 3px;
    background: color-mix(in oklab, var(--text) 12%, var(--surface));
    animation: leaf-pulse 1.2s ease-in-out infinite;
  }
  @keyframes leaf-pulse {
    50% { opacity: 0.4; }
  }
  .leaf-divider {
    height: 1px;
    margin: 4px 6px;
    background: var(--border);
  }
  .dock-leaf.is-retry { color: var(--text-muted); }
  .leaf-action {
    flex-shrink: 0;
    color: var(--accent);
    font-weight: 500;
  }

  .form-head {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 32px;
    padding: 0 5px;
    font-weight: 500;
  }
  .form-input {
    display: block;
    width: 100%;
    height: 34px;
    margin-top: 2px;
    padding: 0 9px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-size: var(--text-body-sm);
    outline: none;
  }
  .form-input::placeholder { color: var(--text-faint); }
  .form-input[readonly] { opacity: 0.7; }
  .form-error,
  .form-help {
    margin: 6px 5px 0;
    font-size: var(--text-caption);
    line-height: 1.4;
    overflow-wrap: anywhere;
  }
  .form-error { color: var(--error); }
  .form-help { color: var(--text-muted); }
  .form-actions {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
    margin-top: 8px;
  }
  .form-btn {
    min-height: 30px;
    padding: 0 10px;
    border-radius: 6px;
    color: var(--text-muted);
    font-size: var(--text-body-sm);
    outline: none;
    transition: background-color 130ms ease, color 130ms ease, box-shadow 100ms ease-out;
  }
  .form-btn:hover { background: var(--bg-subtle); color: var(--text); }
  .form-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  .form-btn.is-primary {
    background: var(--btn-success);
    color: var(--btn-success-text);
    font-weight: 500;
  }
  .form-btn.is-primary:hover { background: var(--btn-success-hover); color: var(--btn-success-text); }
  .dock-flyout:not(.on-phone) .form-btn:global([data-dock-pressed]) {
    box-shadow: inset 0 0 0 1px color-mix(in oklab, currentColor 25%, transparent);
  }
  .form-btn[aria-disabled="true"] { opacity: 0.7; cursor: progress; }

  .on-phone .dock-leaf {
    border-radius: 10px;
    padding: 0 12px;
    gap: 12px;
    touch-action: manipulation;
  }
  /* Initial focus on a touch-opened menu isn't a selection. */
  .on-phone .dock-leaf:focus:not(:focus-visible):not(:global([data-dock-pressed])) { background: transparent; }
  .on-phone .dock-leaf :global(.leaf-icon) {
    width: 18px;
    height: 18px;
  }
  .on-phone .form-btn {
    min-height: 44px;
    transition: transform 145ms var(--ease-out-expo), background-color 120ms ease-out;
  }

  @media (pointer: coarse), (width < 48rem) {
    .dock-flyout { font-size: var(--text-body); }
    .dock-leaf { min-height: 46px; }
    .form-input { height: 42px; font-size: max(16px, var(--text-body-sm)); }
    .form-btn { min-height: 40px; padding: 0 14px; }
  }
</style>
