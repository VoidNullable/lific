import { source } from "@/lib/source";

// scripts/export-markdown.mjs splits this static corpus at the title/URL headers.
export const revalidate = false;

export async function GET() {
  const sections = await Promise.all(
    source.getPages().map(async (page) => {
      const url = `https://lific.dev${page.url}`;
      const markdown = await page.data.getText("processed");
      return [
        `# ${page.data.title}`,
        `URL: ${url}`,
        "",
        page.data.description ?? "",
        "",
        markdown.trim().replace(/lific-relative:([^\s)]+)/g, (_, path) =>
          new URL(decodeURIComponent(path), url).href,
        ),
      ].join("\n");
    }),
  );

  return new Response(sections.join("\n\n---\n\n"), {
    headers: { "Content-Type": "text/plain; charset=utf-8" },
  });
}
