// Control styles shared by the Instance settings sections. They match the
// Account and Project settings pages, with full-size targets on touch. The
// buttons need `!` to beat app.css's smaller touch minimum for the dock area.
export const inputClass =
  "w-full text-body-sm rounded-md border border-[var(--border)] bg-[var(--bg)] text-[var(--text)] " +
  "px-2.5 py-1.5 pointer-coarse:min-h-11 outline-none transition-colors placeholder:text-[var(--text-faint)] " +
  "focus:border-[var(--accent)] focus-visible:ring-2 focus-visible:ring-[var(--accent-subtle)] disabled:opacity-60";

const button =
  "text-body-sm px-3 py-1.5 pointer-coarse:min-h-11! rounded-md transition-colors outline-none " +
  "focus-visible:ring-2 focus-visible:ring-[var(--accent)] focus-visible:ring-offset-2 focus-visible:ring-offset-[var(--surface)] " +
  "disabled:opacity-40 disabled:cursor-not-allowed ";

export const primaryButton = button + "font-medium text-[var(--accent-text)] bg-[var(--accent)] hover:bg-[var(--accent-hover)]";
export const dangerButton = button + "font-medium text-[var(--error-text)] bg-[var(--error)] hover:opacity-90";
export const quietButton = button + "text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]";
export const outlineButton =
  button + "inline-flex items-center gap-1.5 font-medium text-[var(--text)] border border-[var(--border)] hover:bg-[var(--bg-subtle)]";

/** A question or prompt that opens inside a row: clear of the pinned section
 *  picker when it is scrolled into view. */
export const openedClass = "scroll-mt-20 scroll-mb-4 mt-3 flex flex-col rounded-lg px-3.5 py-3 ";

export const cardClass = "@container rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)]";
