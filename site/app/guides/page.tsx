import { guidePath, guides, guideSlugs, guideTopics, topicId } from "@/lib/guides";
import { GuideFrame, GuideLinks, guideMetadata } from "./shared";

const title = "Issue tracking guides for developers and coding agents";
const description =
  "Coordinate parallel coding agents in a shared issue tracker. Try atomic claims, recover after a crash or hand a task from Claude Code to Codex.";
export const metadata = guideMetadata("/guides", title, description);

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
      <div className="flex items-center justify-between gap-6 pt-[clamp(3rem,8vh,5rem)]">
        <div>
          <h1 className="text-balance text-[clamp(2.25rem,5vw,3.75rem)] leading-[1.08] tracking-tight">
            Issue tracking <span className="text-success">guides</span>
          </h1>
          <p className="mt-5 max-w-[51ch] text-lead leading-relaxed text-text-muted md:text-heading">
            Give Claude Code and Codex a shared backlog. Try two workers on
            the same issue or{" "}
            <a className="text-text underline decoration-accent underline-offset-4 hover:text-success" href="/benchmarks">
              see what happened when four tried to claim it
            </a>.
          </p>
        </div>
        <img className="hidden w-24 opacity-85 sm:block sm:mr-12" src="/LizzyReading.png" width={487} height={714} alt="" />
      </div>
      <nav aria-label="Guide topics" className="my-7 flex flex-wrap gap-x-6 gap-y-1 text-body-lg text-text-muted">
        {guideTopics.map((topic) => (
          <a key={topic} href={`#${topicId(topic)}`} className="py-2 hover:text-text focus-visible:outline-accent">
            {topic} <span aria-hidden className="text-success">↓</span>
          </a>
        ))}
      </nav>
      {guideTopics.map((topic) => (
        <GuideLinks key={topic} id={topicId(topic)} title={topic} slugs={guideSlugs.filter((slug) => guides[slug].topic === topic)} />
      ))}
    </GuideFrame>
  );
}
