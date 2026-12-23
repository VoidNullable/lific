#!/usr/bin/env bun
/**
 * Route sweep for the 4.0 dock: every workspace and project route, signed in
 * and signed out, in four real browser profiles, on a seeded throwaway
 * instance (dock-fixture.ts). For each route and profile it waits until the
 * page is ready, then checks:
 *
 *   ready      the route rendered its own content (seeded text where it is
 *              stable), with no spinner, skeleton or error state left
 *   errors     no uncaught exception, route render failure, console error or
 *              failed API request
 *   content    `main` is visible, has text and keeps a usable share of the
 *              viewport
 *   sideways   nothing scrolls sideways unless it declares overflow-x itself
 *              (a board, a table, a tab strip); a vertical pane that scrolls
 *              sideways as a side effect is a leak
 *   scroll     a page with its own scroller leaves `main` nothing to scroll,
 *              so the last swipe cannot push the page off screen
 *   controls   every visible control sits inside the viewport, is not cut off
 *              by a clipping ancestor, can be reached by scrolling and is not
 *              covered by another element; reached again with a declared
 *              horizontal scroller scrolled to its end
 *   dock       on phones a visible `[data-mobile-dock]` at the bottom, its
 *              controls whole and tappable, no viewport-fixed element on top
 *              of it, and the end of every page reachable above it; above
 *              phone width no dock and a visible `.desktop-sidebar`
 *   keyboard   (desktop and tablet) the first tab stops in `main` are visible
 *              and not covered when focused
 *   motion     (reduced-motion profiles) no script animation still running
 *
 * Warnings (small touch targets, text cut without an ellipsis, an empty state
 * without an action) are reported but do not fail the run.
 *
 * Profiles: phone-320-large (320x640, large app text on an 18px browser base,
 * reduced motion, dark), phone-430 (430x932, light), tablet-820-short
 * (820x600, touch, dark), desktop-1440 (1440x900, reduced motion, light).
 *
 * Run:   cd e2e && LIFIC_BIN=../target/release/lific bun dock-quality.ts
 * Env:   LIFIC_BIN              lific binary (default ../target/debug/lific)
 *        LIFIC_WEB_DIST         serve this web build instead of the binary's
 *                               embedded one (an isolated `vite build --outDir`)
 *        DOCK_QUALITY_OUT       report and screenshots (default a new folder in
 *                               $TMPDIR)
 *        DOCK_QUALITY_ROUTES    comma list of route names or paths to run
 *        DOCK_QUALITY_PROFILES  comma list of profile names to run
 *        DOCK_QUALITY_DOCK      "required" (default) or "optional": whether a
 *                               phone without `[data-mobile-dock]` fails
 *        DOCK_QUALITY_SHOTS     "fail" (default) or "all"
 *        DOCK_QUALITY_OFFLINE=1 do not fetch the Google web fonts
 *        DOCK_QUALITY_DEADLINE_MS  whole-run limit (default 900000)
 * Each failure prints the command that reruns just that route and profile,
 * and a screenshot with the offending boxes outlined in red.
 */
import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { ADMIN, EMPTY, POPULATED, startFixture, type Fixture } from "./dock-fixture";

const ROOT = resolve(import.meta.dir, "..");
const BIN = process.env.LIFIC_BIN ?? join(ROOT, "target", "debug", "lific");
const WEB_DIST = process.env.LIFIC_WEB_DIST ? resolve(process.env.LIFIC_WEB_DIST) : null;
const OUT = process.env.DOCK_QUALITY_OUT ? resolve(process.env.DOCK_QUALITY_OUT) : mkdtempSync(join(tmpdir(), "dock-quality-"));
const list = (v?: string) => (v ? v.split(",").map((s) => s.trim()).filter(Boolean) : null);
const ONLY_ROUTES = list(process.env.DOCK_QUALITY_ROUTES);
const ONLY_PROFILES = list(process.env.DOCK_QUALITY_PROFILES);
const DOCK_REQUIRED = (process.env.DOCK_QUALITY_DOCK ?? "required") !== "optional";
const SHOTS_ALL = process.env.DOCK_QUALITY_SHOTS === "all";
const OFFLINE = process.env.DOCK_QUALITY_OFFLINE === "1";
const DEADLINE_MS = Number(process.env.DOCK_QUALITY_DEADLINE_MS ?? 900_000);
const ROUTE_TIMEOUT_MS = 60_000;
const READY_TIMEOUT_MS = 15_000;

// ── Profiles ──────────────────────────────────────────────────────────────
interface Profile {
  name: string;
  width: number;
  height: number;
  dpr: number;
  mobile: boolean;
  touch: boolean;
  theme: "light" | "dark";
  scale: "sm" | "md" | "lg";
  /** Browser default font size in px (the app's rem base before its scale). */
  baseFont?: number;
  reduceMotion: boolean;
}
const PROFILES: Profile[] = [
  { name: "phone-320-large", width: 320, height: 640, dpr: 2, mobile: true, touch: true, theme: "dark", scale: "lg", baseFont: 18, reduceMotion: true },
  { name: "phone-430", width: 430, height: 932, dpr: 2, mobile: true, touch: true, theme: "light", scale: "md", reduceMotion: false },
  { name: "tablet-820-short", width: 820, height: 600, dpr: 1, mobile: false, touch: true, theme: "dark", scale: "md", reduceMotion: false },
  { name: "desktop-1440", width: 1440, height: 900, dpr: 1, mobile: false, touch: false, theme: "light", scale: "md", reduceMotion: true },
];
/** Below this width the app shows the phone shell (Tailwind `md`). */
const PHONE_MAX = 767;

// ── Routes ────────────────────────────────────────────────────────────────
type Text = string | RegExp;
interface Route {
  name: string;
  path: string;
  /** Signed in as the admin, or a reader with no session. */
  auth: "user" | "anon";
  /** Text the route must show once loaded (stable seeded content only). */
  expect?: Text[];
  /** A selector that must be visible once loaded. */
  ready?: string;
  /** The route is expected to show an error state (a missing record). */
  errorState?: boolean;
  /** An empty state: warn when it offers no action. */
  empty?: boolean;
  /** Rendered outside the app shell (no `main`, no dock). */
  bare?: boolean;
  /** A creation form: focusing its first field on arrival is expected. */
  autofocus?: boolean;
  /** Extra interaction; returns findings. */
  interact?: (page: Page) => Promise<Finding[]>;
}

function routes(f: Fixture): Route[] {
  const P = POPULATED, E = EMPTY, I = f.ids.issues;
  const user = (name: string, path: string, more: Partial<Route> = {}): Route => ({ name, path, auth: "user", ...more });
  const anon = (name: string, path: string, more: Partial<Route> = {}): Route => ({ name, path, auth: "anon", ...more });
  const emptyProject = ["overview", "issues", "board", "graph", "pages", "conventions", "files", "plans", "modules", "features", "milestones", "activity", "insights", "settings"]
    .map((view) => user(`empty-${view}`, `/${E}/${view}`, { empty: true }));
  return [
    // Workspace
    user("home", "/"),
    user("inbox", "/inbox"),
    user("assigned", "/assigned", { expect: ["Turn on refunds for the ten pilot stores"] }),
    user("agents", "/agents", { expect: [/opencode/i] }),
    user("settings", "/settings"),
    user("instance-settings", "/settings/instance"),
    user("project-new", "/projects/new", { autofocus: true, interact: fillFirstField("Storefront experiments") }),
    user("project-import", "/projects/import"),
    // Populated project
    user("overview", `/${P}/overview`, { expect: ["Refunds pilot"] }),
    user("issues", `/${P}/issues`, { expect: ["Retrying a refund after a timeout", "When a customer changes currency"] }),
    user("board", `/${P}/board`, { expect: ["Retrying a refund after a timeout"] }),
    user("graph", `/${P}/graph`, { expect: [I.sdk.identifier] }),
    user("issue-new", `/${P}/issues/new`, { autofocus: true, interact: fillFirstField("Refund button stays enabled after the first click") }),
    user("issue-detail", `/${P}/issues/${I.retry.identifier}`, { expect: ["Retrying a refund after a timeout", "Confirmed in staging"] }),
    user("issue-long-title", `/${P}/issues/${I.long.identifier}`, { expect: ["When a customer changes currency"] }),
    user("issue-missing", `/${P}/issues/${P}-9999`, { errorState: true }),
    user("pages", `/${P}/pages`, { expect: ["How we verify a refund against the ledger"] }),
    user("page-detail", `/${P}/pages/${f.ids.pages.runbook}`, { expect: ["The replay test"] }),
    user("conventions", `/${P}/conventions`, { expect: ["One issue per change"] }),
    user("files", `/${P}/files`, { expect: ["ledger-replay.png"] }),
    user("plans", `/${P}/plans`, { expect: ["Make refund retries safe"] }),
    user("plan-detail", `/${P}/plans/${f.ids.plans.retries}`, { expect: ["Reuse it after a timeout"] }),
    user("modules", `/${P}/modules`, { expect: ["Storefront"] }),
    user("module-detail", `/${P}/modules/${f.ids.modules.Billing}`, { expect: ["Billing"] }),
    user("features", `/${P}/features`, { expect: ["Refunds"] }),
    user("feature-detail", `/${P}/features/${f.ids.features.refunds}`, { expect: ["Refunds"] }),
    user("feature-long-title", `/${P}/features/${f.ids.features.receipts}`, { expect: ["Receipts customers can read"] }),
    user("milestones", `/${P}/milestones`, { expect: ["Refunds pilot"] }),
    user("milestone-detail", `/${P}/milestones/${f.ids.milestones.pilot}`, { expect: ["Replay each accepted refund"] }),
    user("milestone-long-title", `/${P}/milestones/${f.ids.milestones.planned}`, { expect: ["Reverse-charge invoices"] }),
    user("activity", `/${P}/activity`),
    user("insights", `/${P}/insights`),
    user("project-settings", `/${P}/settings`),
    // Empty project
    ...emptyProject,
    user("empty-issue-new", `/${E}/issues/new`, { autofocus: true }),
    // Signed out
    anon("login", "/login", { bare: true, ready: "#login-identity" }),
    anon("public-home", "/"),
    anon("public-issues", `/${P}/issues`, { expect: ["Retrying a refund after a timeout"] }),
    anon("public-issue-detail", `/${P}/issues/${I.retry.identifier}`, { expect: ["Retrying a refund after a timeout"] }),
    anon("public-page-detail", `/${P}/pages/${f.ids.pages.runbook}`, { expect: ["The replay test"] }),
  ];
}

// ── Findings ──────────────────────────────────────────────────────────────
interface Box { x: number; y: number; w: number; h: number }
interface Finding { check: string; severity: "fail" | "warn"; message: string; box?: Box | null }
interface Result {
  profile: string;
  route: string;
  path: string;
  outcome: "PASS" | "WARN" | "FAIL";
  ms: number;
  findings: Finding[];
  notes: string[];
  screenshots: string[];
}

/** Type a value into the first text field in `main`, then check the form's
 *  primary action can still be reached and is not covered. */
function fillFirstField(value: string) {
  return async (page: Page): Promise<Finding[]> => {
    const field = page.locator("main").locator('input:not([type]), input[type="text"], textarea, [contenteditable="true"]').first();
    if (!(await field.count()) || !(await field.isVisible())) return [{ check: "interact", severity: "fail", message: "no visible text field in main" }];
    await field.click();
    await field.fill(value).catch(async () => { await page.keyboard.type(value); });
    await page.waitForTimeout(150);
    const submit = page.locator("main").getByRole("button", { name: /^(create|save|add|import)\b/i }).last();
    if (!(await submit.count())) return [{ check: "interact", severity: "warn", message: "no Create or Save button found after typing" }];
    await submit.scrollIntoViewIfNeeded().catch(() => {});
    await page.waitForTimeout(150);
    const problem = await submit.evaluate((el) => {
      const r = el.getBoundingClientRect();
      if (r.width < 1 || r.height < 1) return "the primary action has no size";
      if (r.bottom > innerHeight + 1 || r.top < -1 || r.left < -1 || r.right > innerWidth + 1) return `the primary action is outside the viewport (${Math.round(r.left)},${Math.round(r.top)})`;
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      if (hit && hit !== el && !el.contains(hit) && !hit.contains(el)) {
        const name = hit.tagName.toLowerCase() + (hit.getAttribute("aria-label") ? `[${hit.getAttribute("aria-label")}]` : "") + (hit.closest("[data-mobile-dock]") ? " in the dock" : "");
        return `the primary action is covered by ${name}`;
      }
      return null;
    });
    const box = await submit.boundingBox();
    return problem ? [{ check: "interact", severity: "fail", message: problem, box: box ? { x: box.x, y: box.y, w: box.width, h: box.height } : null }] : [];
  };
}

// ── In-page audit ─────────────────────────────────────────────────────────
// Runs inside the page. Self-contained: no closures over Node values.
interface AuditOptions {
  phase: "top" | "bottom" | "scroll-x";
  phone: boolean;
  touch: boolean;
  shell: boolean;
  dockRequired: boolean;
  errorState: boolean;
  empty: boolean;
}
interface AuditResult { findings: Finding[]; notes: string[] }

function audit(o: AuditOptions): AuditResult {
  const findings: Finding[] = [];
  const notes: string[] = [];
  const vw = document.documentElement.clientWidth, vh = innerHeight;
  const box = (r: DOMRect | { left: number; top: number; right: number; bottom: number }) => ({ x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.right - r.left), h: Math.round(r.bottom - r.top) });
  const fail = (check: string, message: string, r?: DOMRect | null) => findings.push({ check, severity: "fail", message, box: r ? box(r) : null });
  const warn = (check: string, message: string, r?: DOMRect | null) => findings.push({ check, severity: "warn", message, box: r ? box(r) : null });
  const name = (el: Element | null): string => {
    if (!el) return "nothing";
    const tag = el.tagName.toLowerCase();
    const label = el.getAttribute("aria-label") || el.getAttribute("title") || (el as HTMLElement).innerText?.trim().split("\n")[0] || "";
    const testid = el.getAttribute("data-testid");
    const cls = typeof el.className === "string" ? el.className.trim().split(/\s+/).filter((c) => !c.includes("[") && !c.startsWith("svelte-")).slice(0, 3).join(".") : "";
    return `${tag}${el.id ? "#" + el.id : ""}${testid ? `[data-testid=${testid}]` : ""}${cls ? "." + cls : ""}${label ? ` "${label.slice(0, 48)}"` : ""}`;
  };
  const style = (el: Element) => getComputedStyle(el);
  const scrolls = (v: string) => v === "auto" || v === "scroll";
  const clips = (v: string) => v !== "visible";
  const shown = (el: Element): boolean => {
    if (!el.getClientRects().length) return false;
    if (el.closest("[inert], [aria-hidden='true'], [hidden]")) return false;
    const s = style(el);
    if (s.visibility === "hidden" || s.visibility === "collapse") return false;
    for (let e: Element | null = el; e; e = e.parentElement) if (Number(style(e).opacity) < 0.05) return false;
    return true;
  };
  const isFixed = (el: Element | null) => { for (let e = el; e; e = e.parentElement) if (style(e).position === "fixed") return e; return null; };
  const modal = (el: Element) => !!el.closest("dialog, [role='dialog'], [role='alertdialog'], [aria-modal='true']");

  // Rules that declare overflow-x themselves (overflow shorthand included).
  // A pane that only declares overflow-y still computes overflow-x: auto,
  // and that is the sideways leak this separates from intentional scrollers.
  const w = window as unknown as { __dqRules?: { sel: string; media: string[] }[]; __dqSheets?: number; __dqDeclaresX?: (el: Element) => boolean };
  // Lazy route chunks add stylesheets after the first visit: re-index then.
  const sheetCount = document.styleSheets.length + (document.adoptedStyleSheets?.length ?? 0);
  if (!w.__dqRules || w.__dqSheets !== sheetCount) {
    w.__dqSheets = sheetCount;
    const out: { sel: string; media: string[] }[] = [];
    const walk = (rules: CSSRuleList, media: string[]) => {
      for (const r of Array.from(rules)) {
        if (r instanceof CSSStyleRule) {
          const x = r.style.getPropertyValue("overflow-x");
          if (x === "auto" || x === "scroll") out.push({ sel: r.selectorText, media });
          if (r.cssRules?.length) walk(r.cssRules, media);
        } else if (r instanceof CSSMediaRule) walk(r.cssRules, [...media, r.media.mediaText]);
        else if ((r as CSSGroupingRule).cssRules) walk((r as CSSGroupingRule).cssRules, media);
      }
    };
    const sheets = [...Array.from(document.styleSheets), ...(document.adoptedStyleSheets ?? [])];
    for (const sheet of sheets) { try { walk(sheet.cssRules, []); } catch { /* cross-origin */ } }
    w.__dqRules = out;
  }
  const declaresX = (el: Element) => {
    const inline = (el as HTMLElement).style;
    if (inline && scrolls(inline.overflowX)) return true;
    return w.__dqRules!.some((r) => r.media.every((m) => matchMedia(m).matches) && (() => { try { return el.matches(r.sel); } catch { return false; } })());
  };
  w.__dqDeclaresX = declaresX;

  const main = document.querySelector("main");
  const scope: Element = main ?? document.body;

  // ── Content ──
  if (o.shell && o.phase === "top") {
    if (!main || !shown(main)) fail("content", "no visible main element");
    else {
      const r = main.getBoundingClientRect();
      const visH = Math.min(r.bottom, vh) - Math.max(r.top, 0);
      const visW = Math.min(r.right, vw) - Math.max(r.left, 0);
      if (visH < Math.max(160, vh * 0.3)) fail("content", `main keeps only ${Math.round(visH)}px of a ${vh}px viewport`, r);
      if (o.phone && visW < vw * 0.9) fail("content", `main is ${Math.round(visW)}px wide on a ${vw}px phone`, r);
      const text = (main as HTMLElement).innerText.trim();
      if (text.length < 12) fail("content", "main has almost no text");
      const error = /Something went wrong|Page not found|Couldn['’]t (load|find|check)/.exec(text);
      if (error && !o.errorState) fail("content", `error state shown: "${error[0]}"`);
      if (!error && o.errorState) fail("content", "a missing record shows no error state");
    }
  }

  // ── Sideways scrolling ──
  if (o.phase !== "scroll-x") {
    const doc = document.scrollingElement ?? document.documentElement;
    if (doc.scrollWidth > vw + 1) {
      // Name the widest element that is not inside a scroller or clipper.
      let worst: Element | null = null, right = vw;
      for (const el of Array.from(document.body.querySelectorAll("*"))) {
        const r = el.getBoundingClientRect();
        if (r.right <= right + 0.5 || !shown(el)) continue;
        let contained = false;
        for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) if (clips(style(a).overflowX)) { contained = true; break; }
        if (!contained) { worst = el; right = r.right; }
      }
      fail("sideways", `the page scrolls sideways by ${doc.scrollWidth - vw}px${worst ? `; widest: ${name(worst)}` : ""}`, worst?.getBoundingClientRect());
    }
    for (const el of Array.from(scope.querySelectorAll("*")).concat(main ? [main] : [])) {
      const s = style(el);
      if (!scrolls(s.overflowX) || el.scrollWidth <= el.clientWidth + 1 || !shown(el)) continue;
      const by = el.scrollWidth - el.clientWidth;
      if (declaresX(el)) { if (o.phase === "top") notes.push(`intentional horizontal scroller ${name(el)} (+${by}px)`); continue; }
      // Leak: name the outermost descendant that sticks out furthest (not
      // the content of an inner scroller or clipper, which is contained).
      const edge = el.getBoundingClientRect().right;
      let worst: Element | null = null, right = edge;
      for (const d of Array.from(el.querySelectorAll("*"))) {
        const r = d.getBoundingClientRect();
        if (r.right <= right + 0.5 || !shown(d)) continue;
        let contained = false;
        for (let a = d.parentElement; a && a !== el; a = a.parentElement) if (clips(style(a).overflowX)) { contained = true; break; }
        if (!contained) { worst = d; right = r.right; }
      }
      fail("sideways", `${name(el)} scrolls sideways by ${by}px without declaring overflow-x${worst ? `; widest child: ${name(worst)}` : "; no child sticks out (padding, margin or a pseudo-element)"}`, worst?.getBoundingClientRect() ?? el.getBoundingClientRect());
    }
  }

  // ── One vertical scroller ──
  // Absolutely positioned text (sr-only) in a pane that isn't positioned is
  // laid out against `main`, which then scrolls past the end of the pane.
  if (main && o.phase !== "scroll-x" && main.scrollHeight > main.clientHeight + 1) {
    const pane = Array.from(main.querySelectorAll("*")).find((el) =>
      scrolls(style(el).overflowY) && el.clientHeight >= main.clientHeight * 0.5 && el.clientHeight <= main.clientHeight + 1 &&
      // A sideways scroller (a wide table) computes overflow-y: auto too.
      (!declaresX(el) || el.scrollHeight > el.clientHeight + 1));
    if (pane) {
      let worst: Element | null = null, bottom = main.getBoundingClientRect().bottom;
      for (const el of Array.from(pane.querySelectorAll("*"))) {
        if (style(el).position !== "absolute") continue;
        const held = (el as HTMLElement).offsetParent;
        const b = el.getBoundingClientRect().bottom;
        if (b > bottom && !(held && pane.contains(held))) { worst = el; bottom = b; }
      }
      fail("scroll", `main scrolls ${main.scrollHeight - main.clientHeight}px past ${name(pane)}, the page's own scroller${worst ? `; furthest down: ${name(worst)}` : ""}`, pane.getBoundingClientRect());
    }
  }

  // ── Controls ──
  const dock = document.querySelector("[data-mobile-dock]");
  const dockShown = !!dock && shown(dock);
  const dockRect = dockShown ? dock!.getBoundingClientRect() : null;
  const CONTROL = "a[href], button, input:not([type='hidden']), select, textarea, summary, [role='button'], [role='tab'], [role='link'], [role='menuitem'], [role='checkbox'], [role='switch'], [contenteditable='true'], [tabindex]:not([tabindex='-1'])";
  const controls = Array.from(document.querySelectorAll(CONTROL)).filter((el) =>
    // A control inside a control is part of it; a focusable container of
    // controls (a drag-and-drop list, an editor wrapper) is not one itself.
    !el.parentElement?.closest("a[href], button, [role='button'], [role='tab'], [role='link']") &&
    !el.closest("#dq-overlay") &&
    !(!el.matches("a[href], button, input, select, textarea, summary") && el.querySelector(CONTROL)));
  /** Name a hit by the control it belongs to, when it belongs to one. */
  const owner = (el: Element) => el.closest(CONTROL) ?? el;
  let hidden = 0, offscreen = 0, graphic = 0;
  const small: Element[] = [];
  for (const el of controls) {
    if (!shown(el)) { hidden++; continue; }
    // Focusable shapes inside a drawing (a graph's edges) have no box of
    // their own to clip or cover: the drawing is checked as a whole.
    if (el instanceof SVGElement && !(el instanceof SVGSVGElement)) { graphic++; continue; }
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) { hidden++; continue; } // visually hidden (skip links, sr-only)
    // Visible part after clipping ancestors. A scroller that clips it can
    // still bring it into view (it narrows what is on screen now but is not
    // a cut); any other clipping ancestor cuts it.
    let L = r.left, T = r.top, R = r.right, B = r.bottom;
    let cutBy: Element | null = null, inScrollerX = false, inScrollerY = false;
    let skipUntilPositioned = style(el).position === "absolute";
    if (!isFixed(el)) {
      for (let a = el.parentElement; a; a = a.parentElement) {
        const s = style(a);
        if (skipUntilPositioned) {
          if (s.position === "static" && s.transform === "none") continue;
          skipUntilPositioned = false;
        }
        if (s.position === "absolute") skipUntilPositioned = true;
        const cx = clips(s.overflowX), cy = clips(s.overflowY);
        if (cx || cy) {
          const ar = a.getBoundingClientRect();
          const sx = scrolls(s.overflowX) && a.scrollWidth > a.clientWidth + 1;
          const sy = (scrolls(s.overflowY) && a.scrollHeight > a.clientHeight + 1) || a === document.documentElement;
          if (sx) inScrollerX = true;
          if (sy) inScrollerY = true;
          const nl = cx ? Math.max(L, ar.left) : L, nr = cx ? Math.min(R, ar.right) : R;
          const nt = cy ? Math.max(T, ar.top) : T, nb = cy ? Math.min(B, ar.bottom) : B;
          const cutX = !sx && (nl > L + 2 || nr < R - 2), cutY = !sy && (nt > T + 2 || nb < B - 2);
          if ((cutX || cutY) && !cutBy && nr > nl && nb > nt) cutBy = a;
          L = nl; R = nr; T = nt; B = nb;
        }
        if (s.position === "fixed") break;
      }
    }
    const docScrollsY = (document.scrollingElement?.scrollHeight ?? 0) > vh + 1;
    if (R - L <= 0 || B - T <= 0) { hidden++; continue; } // fully clipped: a hidden variant
    // At a fractional scroll boundary the first pixel of the next row
    // can round into the dock in elementFromPoint. Sample that row after
    // scrolling it into view, not from a subpixel slice of its margin.
    if (inScrollerY && B - T < 2 && !cutBy) { offscreen++; continue; }
    if (cutBy && o.phase !== "bottom") {
      fail("controls", `${name(el)} is cut off by ${name(cutBy)} (shows ${Math.round(R - L)}x${Math.round(B - T)} of ${Math.round(r.width)}x${Math.round(r.height)})`, r);
      continue;
    }
    if ((L < -1 || R > vw + 1) && !inScrollerX) { fail("controls", `${name(el)} reaches outside the viewport horizontally (${Math.round(L)}..${Math.round(R)} of ${vw})`, r); continue; }
    if ((T >= vh || B > vh + 1) && !inScrollerY && !docScrollsY) { fail("controls", `${name(el)} is below the viewport and nothing scrolls to it`, r); continue; }
    if (L >= vw || R <= 0 || T >= vh || B <= 0) { offscreen++; continue; }
    // Covered: sample the centre of the part on screen.
    const x = (Math.max(L, 0) + Math.min(R, vw)) / 2, y = (Math.max(T, 0) + Math.min(B, vh)) / 2;
    const hit = document.elementFromPoint(x, y);
    const ownHit = !hit || hit === el || el.contains(hit) || hit.contains(el) || (hit instanceof HTMLLabelElement && hit.control === el) || !!hit.closest("#dq-overlay");
    if (!ownHit) {
      const fixed = isFixed(hit);
      const inDock = !!dock && dock.contains(hit) && !dock.contains(el);
      // Mid-scroll a sticky header legitimately covers content; at the top
      // nothing should, at the bottom only the dock or fixed layers matter.
      if (o.phase === "top" || inDock || (fixed && !modal(fixed) && !fixed.contains(el))) {
        if (!modal(el) || inDock) fail(inDock ? "dock" : "controls", `${name(el)} is covered by ${name(owner(hit))}${inDock ? " (the dock)" : fixed ? " (fixed)" : ""}`, r);
      }
    }
    if (o.touch && o.phase === "top") {
      const inline = style(el).display === "inline";
      if (!inline && (r.width < 24 || r.height < 24)) {
        // An associated label or a transparent pseudo-element can extend
        // the real target. Check what taps 24px apart would actually hit.
        const reaches = (dx: number, dy: number) => {
          const at = document.elementFromPoint(x + dx, y + dy);
          return !!at && (el.contains(at) || at.closest("label")?.control === el);
        };
        if (!reaches(-11.9, 0) || !reaches(11.9, 0) || !reaches(0, -11.9) || !reaches(0, 11.9)) small.push(el);
      }
    }
  }
  if (o.phase === "top") {
    notes.push(`${controls.length} controls: ${hidden} hidden, clipped or scrolled away, ${offscreen} out of view, ${graphic} drawing shapes`);
    if (small.length) warn("controls", `${small.length} touch targets smaller than 24px, e.g. ${small.slice(0, 3).map((el) => { const b = el.getBoundingClientRect(); return `${name(el)} ${Math.round(b.width)}x${Math.round(b.height)}`; }).join("; ")}`);
  }

  // ── Dock and desktop chrome ──
  if (o.shell && o.phase !== "scroll-x") {
    const sidebar = document.querySelector(".desktop-sidebar");
    const sidebarShown = !!sidebar && shown(sidebar);
    if (o.phone) {
      if (sidebarShown && o.phase === "top") fail("dock", "the desktop sidebar is visible on a phone", sidebar!.getBoundingClientRect());
      const active = document.activeElement;
      const editing = !!active && active.matches("input:not([type='checkbox'], [type='radio'], [type='range'], [type='button']), textarea, [contenteditable='true']");
      if (!dockShown) {
        // The dock steps aside for the keyboard while a field has focus.
        if (dock && editing) { if (o.phase === "top") notes.push(`dock hidden while ${name(active)} has focus`); }
        else if (o.phase === "top") (o.dockRequired ? fail : warn)("dock", dock ? "[data-mobile-dock] is present but not visible" : "no [data-mobile-dock] on a phone");
      } else {
        const d = dockRect!;
        if (o.phase === "top") {
          if (d.bottom > vh + 1 || d.bottom < vh - 2) fail("dock", `the dock ends at ${Math.round(d.bottom)}px, not the bottom of a ${vh}px viewport`, d);
          if (d.left > 1 || d.right < vw - 1) fail("dock", `the dock spans ${Math.round(d.left)}..${Math.round(d.right)} of ${vw}px`, d);
          if (d.height < 44) fail("dock", `the dock is ${Math.round(d.height)}px tall`, d);
          for (const c of Array.from(dock!.querySelectorAll("a[href], button, [role='button'], [role='tab'], [role='link']"))) {
            if (!shown(c)) continue;
            const cr = c.getBoundingClientRect();
            if (cr.left < d.left - 1 || cr.right > d.right + 1 || cr.top < d.top - 1 || cr.bottom > d.bottom + 1) fail("dock", `dock control ${name(c)} pokes out of the dock`, cr);
            if (cr.height < 40 || cr.width < 40) fail("dock", `dock control ${name(c)} is ${Math.round(cr.width)}x${Math.round(cr.height)}px, under a 40px touch target`, cr);
          }
        }
        // Viewport-fixed layers must clear the dock; modals above it may cover it.
        for (const el of Array.from(document.body.querySelectorAll("*"))) {
          if (style(el).position !== "fixed" || el.contains(dock!) || dock!.contains(el) || modal(el) || !shown(el)) continue;
          const r = el.getBoundingClientRect();
          if (r.width >= vw - 2 && r.height >= vh - 2) continue; // a full-screen layer (backdrop, drawer)
          const ix = Math.min(r.right, d.right) - Math.max(r.left, d.left), iy = Math.min(r.bottom, d.bottom) - Math.max(r.top, d.top);
          if (ix > 1 && iy > 1 && (el as HTMLElement).innerText?.trim()) fail("dock", `fixed ${name(el)} overlaps the dock by ${Math.round(iy)}px`, r);
        }
        // The end of the page must be reachable above the dock.
        if (o.phase === "bottom" && main) {
          const items = Array.from(main.querySelectorAll("*")).filter((el) => shown(el) && (controls.includes(el) || Array.from(el.childNodes).some((n) => n.nodeType === 3 && n.textContent!.trim())));
          const last = items.reverse().find((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0 && !isFixed(el); });
          if (last) {
            const r = last.getBoundingClientRect();
            const clip = main.getBoundingClientRect();
            const visibleBottom = Math.min(r.bottom, clip.bottom);
            if (visibleBottom > d.top + 1 && r.top < d.bottom) {
              const hit = document.elementFromPoint((Math.max(r.left, 0) + Math.min(r.right, vw)) / 2, Math.min((Math.max(r.top, d.top) + Math.min(visibleBottom, d.bottom)) / 2, vh - 1));
              if (hit && dock!.contains(hit)) fail("dock", `the end of the page (${name(last)}) stays under the dock after scrolling to the bottom`, r);
            }
            if (r.bottom > clip.bottom + 1 && r.top < clip.bottom) fail("dock", `the end of the page (${name(last)}) is cut off at the bottom of main after scrolling to the bottom`, r);
          }
        }
      }
    } else if (o.phase === "top") {
      if (dockShown) fail("dock", `the phone dock is visible at ${vw}px`, dockRect);
      if (!sidebarShown) fail("dock", "no visible .desktop-sidebar above phone width");
    }
  }

  // ── Text cut without disclosure ──
  if (o.phase === "top") {
    let cut = 0;
    let example: Element | null = null;
    for (const el of Array.from(scope.querySelectorAll("h1, h2, h3, a, button, p, span, td, th, li"))) {
      const s = style(el);
      if (!clips(s.overflowX) || s.textOverflow === "ellipsis" || scrolls(s.overflowX)) continue;
      if ((s.clip !== "auto" || s.clipPath === "inset(50%)") && el.clientWidth <= 1 && el.clientHeight <= 1) continue; // screen-reader text
      if (el.scrollWidth <= el.clientWidth + 2 || !Array.from(el.childNodes).some((n) => n.nodeType === 3 && n.textContent!.trim()) || !shown(el)) continue;
      cut++; example ??= el;
    }
    if (cut) warn("text", `${cut} text elements cut off without an ellipsis, e.g. ${name(example)}`, example?.getBoundingClientRect());
    if (o.empty && main) {
      const actions = Array.from(main.querySelectorAll("a[href], button")).filter((el) => shown(el) && !(el as HTMLButtonElement).disabled);
      if (!actions.length) warn("content", "the empty state offers no action");
    }
  }
  return { findings, notes };
}

// ── Page helpers ──────────────────────────────────────────────────────────
/** Page-level vertical panes (the document, main and tall scrollers in it). */
async function scrollPanes(page: Page, to: "top" | "bottom") {
  await page.evaluate((to) => {
    const vh = innerHeight;
    const panes = [document.scrollingElement, document.querySelector("main"), ...Array.from(document.querySelectorAll("main *"))]
      .filter((el): el is Element => !!el && ["auto", "scroll"].includes(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight + 1 && el.clientHeight >= vh * 0.35);
    for (const el of [document.scrollingElement!, ...panes]) if (el) el.scrollTop = to === "top" ? 0 : el.scrollHeight;
  }, to);
  await page.waitForTimeout(to === "bottom" ? 250 : 60);
}

/** Declared horizontal scrollers at least half the viewport wide, scrolled to
 *  `to`. Uses the rule index the top-phase audit left on the window. */
async function scrollWide(page: Page, to: "start" | "end"): Promise<number> {
  return page.evaluate((to) => {
    const declares = (window as unknown as { __dqDeclaresX?: (el: Element) => boolean }).__dqDeclaresX;
    if (!declares) return 0;
    const wide = Array.from(document.querySelectorAll("main *")).filter((el) => {
      const s = getComputedStyle(el);
      return ["auto", "scroll"].includes(s.overflowX) && el.scrollWidth > el.clientWidth + 1 && el.clientWidth >= innerWidth * 0.5 && declares(el);
    });
    for (const el of wide) el.scrollLeft = to === "start" ? 0 : el.scrollWidth;
    return wide.length;
  }, to);
}

async function waitReady(page: Page, route: Route): Promise<string | null> {
  const deadline = Date.now() + READY_TIMEOUT_MS;
  let reason = "";
  while (Date.now() < deadline) {
    reason = await page.evaluate(({ bare, ready, expect }) => {
      const scope = bare ? document.body : document.querySelector("main");
      if (!scope) return "no main element";
      if (ready) {
        const el = document.querySelector(ready);
        if (!el || !el.getClientRects().length) return `waiting for ${ready}`;
      }
      const busy = Array.from(scope.querySelectorAll(".skeleton-shimmer, .animate-spin, [aria-busy='true']")).find((el) => el.getClientRects().length);
      if (busy) return `still loading (${busy.className.toString().split(" ")[0] || busy.tagName.toLowerCase()})`;
      const text = (scope as HTMLElement).innerText;
      for (const e of expect) {
        const hit = e.re ? new RegExp(e.source, e.flags).test(text) : text.includes(e.source);
        if (!hit) return `expected text ${e.re ? "/" + e.source + "/" : JSON.stringify(e.source)} never appeared`;
      }
      return "";
    }, { bare: !!route.bare, ready: route.ready ?? null, expect: (route.expect ?? []).map((t) => (t instanceof RegExp ? { re: true, source: t.source, flags: t.flags } : { re: false, source: t, flags: "" })) });
    if (!reason) return null;
    await page.waitForTimeout(120);
  }
  return reason;
}

/** Script animations still running under reduced motion. */
async function runningMotion(page: Page): Promise<string[]> {
  return page.evaluate(() => document.getAnimations().filter((a) => {
    const t = a.effect?.getComputedTiming();
    return a.playState === "running" && t && Number.isFinite(Number(t.activeDuration)) && Number(t.activeDuration) > 50;
  }).map((a) => {
    const target = (a.effect as KeyframeEffect | null)?.target as Element | null;
    return `${a.constructor.name} ${Math.round(Number(a.effect?.getComputedTiming().activeDuration))}ms on ${target ? target.tagName.toLowerCase() + "." + String(target.className).split(" ")[0] : "?"}`;
  }));
}

async function keyboardSweep(page: Page): Promise<{ findings: Finding[]; stops: number }> {
  const out: Finding[] = [];
  let stops = 0;
  // Start sequential navigation at the top of main: focus it (made focusable
  // just for this), take one Tab into it, then put the attribute back.
  const started = await page.evaluate(() => {
    const main = document.querySelector("main");
    if (!main) return false;
    (main as HTMLElement).dataset.dqTabindex = main.getAttribute("tabindex") ?? "";
    main.setAttribute("tabindex", "-1");
    (main as HTMLElement).focus({ preventScroll: true });
    return document.activeElement === main;
  });
  const restore = () => page.evaluate(() => {
    const main = document.querySelector<HTMLElement>("main[data-dq-tabindex]");
    if (!main) return;
    const had = main.dataset.dqTabindex!;
    delete main.dataset.dqTabindex;
    if (had === "") main.removeAttribute("tabindex"); else main.setAttribute("tabindex", had);
  });
  if (!started) { await restore(); return { findings: out, stops }; }
  for (let i = 0; i < 5; i++) {
    await page.keyboard.press("Tab");
    if (i === 0) await restore();
    await page.waitForTimeout(40);
    const r = await page.evaluate(() => {
      const el = document.activeElement;
      if (!el || el === document.body || !document.querySelector("main")?.contains(el)) return null;
      // A focused shape inside a drawing (a graph edge) draws its own focus.
      if (el instanceof SVGElement && !(el instanceof SVGSVGElement)) return { label: "", box: null, problem: "" };
      const b = el.getBoundingClientRect();
      const label = el.getAttribute("aria-label") || (el as HTMLElement).innerText?.trim().slice(0, 40) || el.tagName.toLowerCase();
      const box = { x: Math.round(b.left), y: Math.round(b.top), w: Math.round(b.width), h: Math.round(b.height) };
      if (b.width < 1 || b.height < 1) return { label, box, problem: "has no size" };
      if (b.bottom < 0 || b.top > innerHeight || b.right < 0 || b.left > innerWidth) return { label, box, problem: "is off screen" };
      const hit = document.elementFromPoint(Math.min(Math.max(b.left + b.width / 2, 0), innerWidth - 1), Math.min(Math.max(b.top + b.height / 2, 0), innerHeight - 1));
      if (hit && hit !== el && !el.contains(hit) && !hit.contains(el)) return { label, box, problem: `is covered by ${hit.tagName.toLowerCase()}${hit.getAttribute("aria-label") ? ` "${hit.getAttribute("aria-label")}"` : ""}` };
      return { label, box, problem: "" };
    });
    if (!r) break;
    stops++;
    if (r.problem) out.push({ check: "keyboard", severity: "fail", message: `tab stop ${i + 1} "${r.label}" ${r.problem} when focused`, box: r.box });
  }
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  return { findings: out, stops };
}

async function outline(page: Page, findings: Finding[]) {
  await page.evaluate((boxes) => {
    document.getElementById("dq-overlay")?.remove();
    const layer = document.createElement("div");
    layer.id = "dq-overlay";
    layer.style.cssText = "position:fixed;inset:0;pointer-events:none;z-index:2147483647";
    for (const b of boxes) {
      const d = document.createElement("div");
      d.style.cssText = `position:absolute;left:${b.x - 2}px;top:${b.y - 2}px;width:${b.w + 4}px;height:${b.h + 4}px;outline:2px solid #ff1744;background:rgba(255,23,68,.08)`;
      layer.append(d);
    }
    document.body.append(layer);
  }, findings.filter((f) => f.box).map((f) => f.box!));
}
async function clearOutline(page: Page) {
  await page.evaluate(() => document.getElementById("dq-overlay")?.remove()).catch(() => {});
}

// ── Running a profile ─────────────────────────────────────────────────────
async function newContext(browser: Browser, f: Fixture, p: Profile, signedIn: boolean): Promise<BrowserContext> {
  const context = await browser.newContext({
    viewport: { width: p.width, height: p.height },
    deviceScaleFactor: p.dpr,
    isMobile: p.mobile,
    hasTouch: p.touch,
    colorScheme: p.theme,
    reducedMotion: p.reduceMotion ? "reduce" : "no-preference",
    serviceWorkers: "block",
    timezoneId: "America/Chicago",
    locale: "en-US",
  });
  await context.addInitScript(({ theme, scale }) => {
    localStorage.setItem("lific_theme", theme);
    localStorage.setItem("lific_font_scale", scale);
  }, { theme: p.theme, scale: p.scale });
  if (signedIn) await context.addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
  if (OFFLINE) {
    await context.route("https://fonts.googleapis.com/**", (r) => r.fulfill({ status: 200, contentType: "text/css", body: "" }));
    await context.route("https://fonts.gstatic.com/**", (r) => r.abort());
  }
  if (WEB_DIST) {
    await context.route(`${f.base}/**`, async (r) => {
      const url = new URL(r.request().url());
      if (/^\/(api|mcp|oauth|\.well-known)(\/|$)/.test(url.pathname)) return r.continue();
      if (r.request().resourceType() === "document") return r.fulfill({ path: join(WEB_DIST, "index.html") });
      const file = join(WEB_DIST, decodeURIComponent(url.pathname));
      if (file.startsWith(WEB_DIST) && existsSync(file) && !file.endsWith("/")) return r.fulfill({ path: file });
      return r.continue();
    });
  }
  return context;
}

async function runProfile(browser: Browser, f: Fixture, p: Profile, all: Route[], results: Result[]) {
  const phone = p.width <= PHONE_MAX;
  for (const auth of ["user", "anon"] as const) {
    const mine = all.filter((r) => r.auth === auth);
    if (!mine.length) continue;
    const context = await newContext(browser, f, p, auth === "user");
    let page: Page | null = null;
    const events: { at: number; text: string }[] = [];
    const open = async () => {
      page = await context.newPage();
      page.setDefaultTimeout(10_000);
      page.on("dialog", (d) => d.dismiss().catch(() => {}));
      page.on("pageerror", (e) => events.push({ at: Date.now(), text: `uncaught: ${e.message.split("\n")[0]}` }));
      page.on("console", (m) => {
        if (m.type() !== "error") return;
        const text = m.text();
        // Network failures are reported from the responses below, with their URL.
        if (/^Failed to load resource/.test(text)) return;
        events.push({ at: Date.now(), text: `console: ${text.split("\n")[0].slice(0, 220)}` });
      });
      page.on("response", (res) => {
        const url = new URL(res.url());
        if (url.origin !== f.base || !url.pathname.startsWith("/api/")) return;
        if (res.status() >= 400) events.push({ at: Date.now(), text: `http ${res.status()} ${res.request().method()} ${url.pathname}` });
      });
      if (p.baseFont) {
        const cdp = await context.newCDPSession(page);
        await cdp.send("Page.setFontSizes", { fontSizes: { standard: p.baseFont } });
      }
    };
    let fresh = true;
    for (const route of mine) {
      if (Date.now() > deadlineAt) break;
      const started = Date.now();
      const result: Result = { profile: p.name, route: route.name, path: route.path, outcome: "PASS", ms: 0, findings: [], notes: [], screenshots: [] };
      const add = (fs: Finding[]) => result.findings.push(...fs);
      const shoot = async (phase: string, fs: Finding[]) => {
        if (!page) return;
        const failing = fs.filter((x) => x.severity === "fail");
        if (!failing.length && !SHOTS_ALL) return;
        const file = join(OUT, `${p.name}__${route.name}__${phase}.png`);
        await outline(page, failing);
        await page.screenshot({ path: file }).catch(() => {});
        await clearOutline(page);
        result.screenshots.push(file);
      };
      try {
        await Promise.race([
          (async () => {
            if (fresh || !page) {
              if (page) await (page as Page).close().catch(() => {});
              await open();
            }
            const pg = page!;
            const since = Date.now();
            await pg.goto(`${f.base}/#${route.path}`, { waitUntil: "domcontentloaded" });
            if (p.reduceMotion) {
              await pg.waitForTimeout(30);
              const moving = await runningMotion(pg);
              if (moving.length) add([{ check: "motion", severity: "fail", message: `animation running under reduced motion: ${moving.slice(0, 3).join("; ")}` }]);
            }
            const notReady = await waitReady(pg, route);
            if (notReady) {
              add([{ check: "ready", severity: "fail", message: notReady }]);
              await shoot("not-ready", result.findings);
              return;
            }
            // Lay out with the real faces, so widths match what people see.
            const fonts = await pg.evaluate(() => Promise.race([
              Promise.all(['500 13px "DM Sans"', '500 18px "Space Grotesk"'].map((f) => document.fonts.load(f))).then(() => document.fonts.check('500 13px "DM Sans"')),
              new Promise<boolean>((r) => setTimeout(() => r(false), 5_000)),
            ]));
            if (!fonts) result.notes.push("web fonts not loaded: fallback metrics");
            fontStatus.add(fonts);
            await pg.evaluate(() => document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))));
            await pg.waitForTimeout(150);
            if (p.reduceMotion) {
              const moving = await runningMotion(pg);
              if (moving.length) add([{ check: "motion", severity: "fail", message: `animation running under reduced motion once ready: ${moving.slice(0, 3).join("; ")}` }]);
            }
            // A route that focuses a field on arrival puts a phone keyboard up
            // and the dock aside. Note it, then check the resting layout.
            const focused = await pg.evaluate(() => {
              const a = document.activeElement as HTMLElement | null;
              if (!a || !a.matches("input:not([type='checkbox'], [type='radio'], [type='range'], [type='button']), textarea, [contenteditable='true']")) return null;
              const dock = document.querySelector("[data-mobile-dock]");
              const label = `${a.tagName.toLowerCase()}${a.getAttribute("aria-label") ? ` "${a.getAttribute("aria-label")}"` : a.getAttribute("placeholder") ? ` "${a.getAttribute("placeholder")}"` : ""}`;
              const dockHidden = innerWidth < 768 && !!dock && !dock.getClientRects().length;
              a.blur();
              return { label, dockHidden };
            });
            if (focused) {
              const message = `arrives with ${focused.label} focused${focused.dockHidden ? " and the dock hidden for the keyboard" : ""}; checked after releasing focus`;
              // Only a creation form should raise a phone keyboard on arrival.
              if (p.touch && phone && !route.autofocus) add([{ check: "dock", severity: "warn", message }]);
              else result.notes.push(message);
              await pg.waitForTimeout(120);
            }
            const base: Omit<AuditOptions, "phase"> = { phone, touch: p.touch, shell: !route.bare, dockRequired: DOCK_REQUIRED && route.auth === "user", errorState: !!route.errorState, empty: !!route.empty };
            await scrollPanes(pg, "top");
            const top = await pg.evaluate(audit, { ...base, phase: "top" });
            add(top.findings); result.notes.push(...top.notes);
            await shoot("top", top.findings);
            if (!route.bare) {
              if (await scrollWide(pg, "end")) {
                await pg.waitForTimeout(120);
                const x = await pg.evaluate(audit, { ...base, phase: "scroll-x" });
                add(x.findings.map((v) => ({ ...v, message: `[scrolled to the end] ${v.message}` })));
                await shoot("scroll-x", x.findings);
                await scrollWide(pg, "start");
              }
              await scrollPanes(pg, "bottom");
              const bottom = await pg.evaluate(audit, { ...base, phase: "bottom" });
              add(bottom.findings.map((v) => ({ ...v, message: `[scrolled to the bottom] ${v.message}` })));
              await shoot("bottom", bottom.findings);
              await scrollPanes(pg, "top");
            }
            if (!route.bare && !p.mobile) {
              const keys = await keyboardSweep(pg);
              add(keys.findings);
              result.notes.push(`keyboard: ${keys.stops} tab stops in main checked`);
              await shoot("keyboard", keys.findings);
            }
            if (route.interact) {
              fresh = true;
              const found = await route.interact(pg);
              add(found);
              await shoot("interact", found);
            }
            // Errors raised while this route was on screen.
            for (const e of events.filter((e) => e.at >= since)) {
              if (route.errorState && /^http 404 /.test(e.text)) continue;
              if (route.auth === "anon" && /^http 401 GET \/api\/auth\/me$/.test(e.text)) continue;
              add([{ check: "errors", severity: "fail", message: e.text }]);
            }
          })(),
          new Promise((_, reject) => setTimeout(() => reject(new Error(`route took longer than ${ROUTE_TIMEOUT_MS / 1000}s`)), ROUTE_TIMEOUT_MS)),
        ]);
      } catch (err) {
        add([{ check: "harness", severity: "fail", message: String(err instanceof Error ? err.message : err).split("\n")[0] }]);
        await shoot("error", result.findings).catch(() => {});
      }
      events.length = 0;
      result.ms = Date.now() - started;
      // Collapse duplicates (the same control often fails in several phases).
      const seen = new Set<string>();
      result.findings = result.findings.filter((x) => { const k = x.severity + x.message.replace(/^\[[^\]]+\] /, ""); if (seen.has(k)) return false; seen.add(k); return true; });
      result.outcome = result.findings.some((x) => x.severity === "fail") ? "FAIL" : result.findings.length ? "WARN" : "PASS";
      if (result.outcome === "FAIL") fresh = true;
      else if (!route.interact) fresh = false;
      results.push(result);
      print(result);
    }
    await context.close().catch(() => {});
  }
}

function print(r: Result) {
  const head = `${r.outcome.padEnd(4)}  ${r.profile.padEnd(16)}  ${r.route.padEnd(22)}  ${r.path}  (${(r.ms / 1000).toFixed(1)}s)`;
  const lines = r.findings.map((x) => `        ${x.severity === "fail" ? "x" : "!"} ${x.check}: ${x.message}`);
  if (r.outcome === "FAIL") lines.push(`        rerun: DOCK_QUALITY_ROUTES=${r.route} DOCK_QUALITY_PROFILES=${r.profile} bun dock-quality.ts`, ...r.screenshots.map((s) => `        shot: ${s}`));
  console.log([head, ...lines].join("\n"));
}

// ── Main ──────────────────────────────────────────────────────────────────
let deadlineAt = Date.now() + DEADLINE_MS;
const fontStatus = new Set<boolean>();

async function main(): Promise<number> {
  if (!existsSync(BIN)) { console.error(`no lific binary at ${BIN}; build it or set LIFIC_BIN`); return 2; }
  if (WEB_DIST && !existsSync(join(WEB_DIST, "index.html"))) { console.error(`LIFIC_WEB_DIST has no index.html: ${WEB_DIST}`); return 2; }
  mkdirSync(OUT, { recursive: true });
  const scratch = mkdtempSync(join(tmpdir(), "lific-dock-quality-"));
  let fixture: Fixture | null = null;
  let browser: Browser | null = null;
  const hardStop = setTimeout(() => {
    console.error(`dock-quality: deadline of ${DEADLINE_MS / 1000}s exceeded`);
    void fixture?.stop();
    process.exit(2);
  }, DEADLINE_MS + 60_000);
  try {
    const t0 = Date.now();
    fixture = await startFixture(BIN, scratch);
    console.log(`dock-quality: fixture ready at ${fixture.base} in ${((Date.now() - t0) / 1000).toFixed(1)}s (web: ${WEB_DIST ?? "embedded in the binary"}, dock ${DOCK_REQUIRED ? "required" : "optional"})`);
    const all = routes(fixture).filter((r) => !ONLY_ROUTES || ONLY_ROUTES.includes(r.name) || ONLY_ROUTES.includes(r.path));
    const profiles = PROFILES.filter((p) => !ONLY_PROFILES || ONLY_PROFILES.includes(p.name));
    if (!all.length || !profiles.length) { console.error("dock-quality: no route or profile matches the filters"); return 2; }
    // A document fulfilled from LIFIC_WEB_DIST has no address space, so
    // Chromium's local network checks would block its realtime socket to the
    // loopback server. The embedded build needs no flag.
    browser = await chromium.launch({
      executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH,
      args: WEB_DIST ? ["--disable-features=LocalNetworkAccessChecks,PrivateNetworkAccessChecks"] : [],
    });
    const results: Result[] = [];
    await Promise.all(profiles.map((p) => runProfile(browser!, fixture!, p, all, results)));

    // Summary: one row per route, one column per profile.
    const order = all.map((r) => r.name);
    console.log(`\n${"route".padEnd(22)}  ${profiles.map((p) => p.name.padEnd(16)).join("  ")}`);
    for (const name of order) {
      console.log(`${name.padEnd(22)}  ${profiles.map((p) => (results.find((r) => r.route === name && r.profile === p.name)?.outcome ?? "-").padEnd(16)).join("  ")}`);
    }
    const count = (o: string) => results.filter((r) => r.outcome === o).length;
    const missing = order.length * profiles.length - results.length;
    const fonts = fontStatus.has(false) ? (fontStatus.has(true) ? "partly loaded" : "NOT loaded (fallback metrics)") : "loaded";
    writeFileSync(join(OUT, "report.json"), JSON.stringify({ binary: BIN, web: WEB_DIST ?? "embedded", dockRequired: DOCK_REQUIRED, webFonts: fonts, profiles, results }, null, 2));
    console.log(`\ndock-quality: ${count("PASS")} pass, ${count("WARN")} warn, ${count("FAIL")} fail${missing ? `, ${missing} not run (deadline)` : ""}; web fonts ${fonts}`);
    console.log(`report: ${join(OUT, "report.json")}`);
    return count("FAIL") || missing ? 1 : 0;
  } catch (err) {
    console.error(err);
    if (fixture) console.error("--- server log ---\n" + fixture.log().slice(-3000));
    return 2;
  } finally {
    clearTimeout(hardStop);
    await browser?.close().catch(() => {});
    await fixture?.stop();
    rmSync(scratch, { recursive: true, force: true });
  }
}

process.exit(await main());
