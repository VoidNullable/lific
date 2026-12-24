import type { Metadata } from "next";
import { guidePath, guides, type GuideSlug } from "@/lib/guides";
import { SiteHeader } from "../components/SiteHeader";

export function guideMetadata(path: string, title: string, description: string): Metadata {
  const images = [{ url: "/og.png", width: 2400, height: 1260, alt: "Lific, an issue tracker for you and your prolific agents" }];
  return {
    title: `${title} · Lific`,
    description,
    alternates: { canonical: path, types: { "text/markdown": `${path}.md` } },
    openGraph: {
      title,
      description,
      url: path,
      siteName: "Lific",
      type: path === "/guides" ? "website" : "article",
      images,
    },
    twitter: { card: "summary_large_image", title, description, images },
  };
}

export function GuideFrame({
  page = "guide",
  schema,
  children,
}: {
  page?: "guide" | "guides" | "benchmarks";
  schema: object;
  children: React.ReactNode;
}) {
  return (
    <div className="min-w-0 flex-1">
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(schema).replace(/</g, "\\u003c") }}
      />
      <SiteHeader page={page} />
      <main className="mx-auto w-full max-w-5xl px-6">{children}</main>
      <footer className="mx-auto flex max-w-5xl flex-wrap gap-x-6 gap-y-1 px-6 py-8 text-body text-text-muted">
        <a className="py-2 hover:text-text" href="/">Lific home</a>
        <a className="py-2 hover:text-text" href="/docs/quickstart">Quickstart</a>
        <a className="py-2 hover:text-text" href="/compare">Compare issue trackers</a>
        <a className="py-2 hover:text-text" href="https://github.com/VoidNullable/lific">GitHub</a>
      </footer>
    </div>
  );
}

export function GuideLinks({ title, slugs, id }: { title: string; slugs: GuideSlug[]; id?: string }) {
  return (
    <section id={id} className="grid scroll-mt-20 gap-3 border-t border-border py-9 md:grid-cols-[1fr_2fr] md:gap-10 md:py-12">
      <h2 className="font-display text-title md:text-display">{title}</h2>
      <ul className="divide-y divide-border/60">
        {slugs.map((slug) => (
          <li key={slug} className="py-5 first:pt-0 last:pb-0">
            <a
              className="group flex items-baseline justify-between gap-5 rounded focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent"
              href={guidePath(slug)}
            >
              <span>
                <span className="font-display text-heading font-semibold leading-snug transition-colors group-hover:text-success">
                  {guides[slug].title}
                </span>
                <span className="mt-1 block text-body-lg leading-relaxed text-text-muted">
                  {guides[slug].description}
                </span>
              </span>
              <span className="text-heading text-success motion-safe:transition-transform motion-safe:group-hover:translate-x-1" aria-hidden>→</span>
            </a>
          </li>
        ))}
      </ul>
    </section>
  );
}
