import { SiGithub } from "@icons-pack/react-simple-icons";
import { LIZZY } from "@/lib/logo";
import { StarCount } from "./StarCount";
import { VersionChip } from "./VersionChip";

const GITHUB = "https://github.com/VoidNullable/lific";
const CRATE = "https://crates.io/crates/lific";
const DISCORD = "https://discord.gg/uWvaFC4f7D";

export function SiteHeader({ page }: { page: "home" | "compare" | "guides" | "guide" | "benchmarks" }) {
  const home = page === "home";

  return (
    /* Sticky chrome bar, borrowed from the product's brand header
        (Layout.svelte): logo + font-display wordmark + mono version
        chip on --chrome. */
    <header className="sticky top-3 z-30 mx-auto w-full max-w-5xl px-2.5 sm:px-6">
      <div className="flex items-center justify-between gap-1 rounded-xl border border-border bg-chrome px-1.5 py-2 shadow-lg sm:gap-2.5 sm:px-3">
        <a
          href={home ? GITHUB : "/"}
          className="group flex shrink-0 items-center gap-1.5 rounded-lg px-1 py-1 transition-colors hover:bg-bg-subtle focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent sm:gap-2.5"
          title={home ? "View Lific on GitHub" : "Lific home"}
        >
          {home ? (
            // At the top of the home page only Lizzy shows; the tile fades in with the bar.
            <svg viewBox="0 0 1024 1024" width={26} height={26} aria-hidden="true" className="shrink-0">
              <linearGradient id="tile" x2="1" y2="1">
                <stop stopColor="#57fa56" />
                <stop offset="1" stopColor="#4cd748" />
              </linearGradient>
              <rect className="tile" width="1024" height="1024" rx="236" fill="url(#tile)" />
              <path d={LIZZY} fill="#fff" fillRule="evenodd" />
            </svg>
          ) : (
            <img
              src="/logo.webp"
              alt=""
              width={26}
              height={26}
              className="shrink-0 rounded-md"
            />
          )}
          <span className="font-display text-heading leading-none tracking-tight text-text max-[23rem]:sr-only">
            Lific
          </span>
          <VersionChip />
        </a>
        <nav aria-label="Primary" className="flex items-center gap-0.5 sm:gap-1">
          {["Docs", "Guides", "Compare"].map((title) => {
            const section = title.toLowerCase();
            const current = page === section || (page === "guide" && section === "guides");
            return (
              <a
                key={section}
                className={`flex h-7 items-center rounded-md px-1 text-caption font-medium transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent sm:px-2 ${
                  current ? "bg-bg-subtle text-text" : "text-text-muted hover:bg-bg-subtle hover:text-text"
                }`}
                href={`/${section}`}
                aria-current={current ? (page === "guide" ? "location" : "page") : undefined}
              >
                {title}
              </a>
            );
          })}
          {home && (
            <a
              className="hidden h-7 items-center rounded-md px-2 text-caption font-medium text-text-muted transition-colors hover:bg-bg-subtle hover:text-text md:flex focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
              href={CRATE}
            >
              crates.io
            </a>
          )}
          <a
            className="hidden h-7 items-center rounded-md px-2 text-caption font-medium text-text-muted transition-colors hover:bg-bg-subtle hover:text-text sm:flex focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            href={DISCORD}
          >
            Discord
          </a>
          <a
            className="flex h-7 items-center rounded-md px-1.5 text-caption font-medium text-text-muted transition-colors hover:bg-bg-subtle hover:text-text focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent sm:px-2"
            href={GITHUB}
          >
            <SiGithub size={16} className="min-[25rem]:hidden" aria-hidden />
            <span className="max-[25rem]:sr-only">GitHub</span>
            <span className="hidden md:flex">
              <StarCount />
            </span>
          </a>
          {/* Green primary CTA. Indigo is the accent, green is the
              action color (LIF-DOC-14 §3). */}
          <a
            className="ml-1 rounded-md bg-btn-success px-2.5 py-1.5 text-body-sm font-medium text-btn-success-text transition-colors hover:bg-btn-success-hover motion-safe:active:scale-[0.97] motion-safe:transition-transform focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent sm:px-3"
            href={home ? "#install" : "/#install"}
          >
            Install
          </a>
        </nav>
      </div>
    </header>
  );
}
