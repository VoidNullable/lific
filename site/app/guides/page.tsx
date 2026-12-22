import { guidePath, guides, guideSlugs } from "@/lib/guides";
import { GuideFrame, GuideLinks, guideMetadata } from "./shared";

const title = "Issue tracking guides for developers and coding agents";
const description =
  "Choose a self-hosted issue tracker, try an import or give two coding agents a shared backlog. Includes terminal commands and prompts you can copy.";
export const metadata = guideMetadata("/guides", title, description);
const topics = [...new Set(guideSlugs.map((slug) => guides[slug].topic))];

export default function Guides() {
  return (
    <GuideFrame
      page="guides"
      schema={{
        "@context": "https://schema.org",
        "@type": "CollectionPage",
        name: title,
        description,
        url: "https://lific.dev/guides",
        mainEntity: {
          "@type": "ItemList",
          itemListElement: guideSlugs.map((slug, i) => ({
            "@type": "ListItem",
            position: i + 1,
            name: guides[slug].title,
            url: `https://lific.dev${guidePath(slug)}`,
          })),
        },
      }}
    >
      <div className="flex items-center justify-between gap-6 py-[clamp(3.5rem,9vh,6rem)]">
        <div>
          <h1 className="text-balance text-[clamp(2.25rem,5vw,3.75rem)] leading-[1.08] tracking-tight">
            Issue tracking <span className="text-success">guides</span>
          </h1>
          <p className="mt-5 max-w-[51ch] text-lead leading-relaxed text-text-muted md:text-heading">
            Try Lific on a project you already have, or{" "}
            <a className="text-text underline decoration-accent underline-offset-4 hover:text-success" href="/benchmarks">
              repeat our benchmarks
            </a>{" "}
            for token costs and concurrent claims.
          </p>
        </div>
        <img className="hidden w-24 opacity-85 sm:block sm:mr-12" src="/LizzyReading.png" width={487} height={714} alt="" />
      </div>
      {topics.map((topic) => (
        <GuideLinks key={topic} title={topic} slugs={guideSlugs.filter((slug) => guides[slug].topic === topic)} />
      ))}
    </GuideFrame>
  );
}
