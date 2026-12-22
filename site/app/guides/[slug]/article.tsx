import type { ReactNode } from "react";
import type { GuideSlug } from "@/lib/guides";
import { CopyButton } from "../../components/CopyButton";

export type Article = {
  lead: string;
  action: { label: string; href: string };
  example: ReactNode;
  body: ReactNode;
  related: [GuideSlug, GuideSlug];
};

export function Section({ title, children, id }: { title: string; children: ReactNode; id?: string }) {
  return (
    <section id={id} className="grid scroll-mt-16 gap-5 border-t border-border py-10 md:grid-cols-[1fr_2fr] md:gap-10 md:py-12">
      <h2 className="max-w-[22ch] text-balance font-display text-title md:text-display">{title}</h2>
      <div className="min-w-0 space-y-5 text-pretty text-lead leading-relaxed text-text-muted [overflow-wrap:anywhere] [&_a]:text-text [&_a]:underline [&_a]:decoration-accent [&_a]:underline-offset-4 [&_a:hover]:text-success [&_code]:text-[0.86em] [&_code]:text-text [&_strong]:font-medium [&_strong]:text-text">
        {children}
      </div>
    </section>
  );
}

export function Snippet({ label, children }: { label: string; children: string }) {
  return (
    <figure className="overflow-hidden rounded-xl border border-border bg-bg-subtle">
      <figcaption className="flex items-center justify-between gap-2 border-b border-border/60 px-4 py-2 text-body-sm font-medium text-text-muted">
        {label}{" "}
        <CopyButton text={children} label={`Copy ${label}`} />
      </figcaption>
      <pre className="whitespace-pre-wrap p-4 text-body leading-relaxed text-text [overflow-wrap:anywhere]">
        {/* Keep command flags intact when a line wraps on a phone. */}
        {children.split(/(--[\w-]+)/g).map((part, i) =>
          i % 2 ? <span className="whitespace-nowrap" key={i}>{part}</span> : part,
        )}
      </pre>
    </figure>
  );
}

export function Mapping({
  columns,
  rows,
  caption,
}: {
  columns: [string, string];
  rows: [string, string][];
  caption: string;
}) {
  return (
    <div className="overflow-hidden rounded-xl border border-border bg-bg-subtle">
      <table className="w-full text-left text-body-lg">
        <caption className="caption-bottom border-t border-border px-4 py-3 text-left text-body-sm text-text-muted">
          {caption}
        </caption>
        <thead className="bg-chrome font-display">
          <tr>
            {columns.map((column) => <th key={column} className="px-4 py-3 font-semibold" scope="col">{column}</th>)}
          </tr>
        </thead>
        <tbody>
          {rows.map(([from, to]) => (
            <tr key={from} className="border-t border-border/60">
              <th className="px-4 py-3 font-normal text-text-muted" scope="row">{from}</th>
              <td className="px-4 py-3 font-medium">{to}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
