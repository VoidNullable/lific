import { notFound } from "next/navigation";
import { guidePath, guides, guideSlugs, topicId, type GuideSlug } from "@/lib/guides";
import { GuideFrame, GuideLinks, guideMetadata } from "../shared";
import { running } from "./running";
import { switching } from "./switching";
import { agents } from "./agents";
import { workflows } from "./workflows";
import type { Article } from "./article";

const articles: Record<GuideSlug, Article> = { ...running, ...switching, ...agents, ...workflows };

export const dynamicParams = false;
export function generateStaticParams() {
  return guideSlugs.map((slug) => ({ slug }));
}

type Props = { params: Promise<{ slug: string }> };

async function getSlug({ params }: Props) {
  const { slug } = await params;
  const key = guideSlugs.find((key) => key === slug);
  if (!key) notFound();
  return key;
}

export async function generateMetadata(props: Props) {
  const slug = await getSlug(props);
  const { title, description } = guides[slug];
  return guideMetadata(guidePath(slug), title, description);
}

export default async function Guide(props: Props) {
  const slug = await getSlug(props);
  const { title, description, topic } = guides[slug];
  const { lead, example, action, body, related } = articles[slug];
  const url = `https://lific.dev${guidePath(slug)}`;

  return (
    <GuideFrame
      schema={{
        "@context": "https://schema.org",
        "@type": "TechArticle",
        headline: title,
        description,
        url,
        image: "https://lific.dev/og.png",
        author: { "@type": "Organization", name: "Lific", url: "https://lific.dev" },
        isPartOf: { "@type": "CollectionPage", name: "Issue tracking guides", url: "https://lific.dev/guides" },
      }}
    >
      <article>
        <header className="grid items-center gap-10 py-[clamp(3rem,8vh,5.5rem)] lg:grid-cols-[1.08fr_1fr] lg:gap-14">
          <div>
            <p className="flex items-center gap-3 text-body-sm font-medium text-text-muted">
              <a className="text-success hover:underline" href="/guides">Guides</a>
              <span aria-hidden className="text-text-faint">/</span>
              <a className="hover:underline" href={`/guides#${topicId(topic)}`}>{topic}</a>
            </p>
            <h1 className="mt-5 max-w-[22ch] text-balance text-[clamp(2.125rem,5vw,3.125rem)] leading-[1.08] tracking-tight">
              {title}
            </h1>
            <p className="mt-5 max-w-[54ch] text-pretty text-lead leading-relaxed text-text-muted md:text-heading">
              {lead}
            </p>
            <a
              className="mt-7 inline-flex items-center gap-4 rounded-md bg-btn-success px-4 py-2.5 text-body-lg font-semibold text-btn-success-text transition-colors hover:bg-btn-success-hover focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent"
              href={action.href}
            >
              {action.label} <span aria-hidden>→</span>
            </a>
          </div>
          <div className="w-full min-w-0 max-w-xl">{example}</div>
        </header>
        {body}
      </article>
      <div className="band">
        <GuideLinks title="Related guides" slugs={related} />
      </div>
    </GuideFrame>
  );
}
