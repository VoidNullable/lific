import { guidePath, guideSlugs, guides, guideTopics } from "@/lib/guides";
import { source } from "@/lib/source";

// Static export: rendered once at build time, served as /llms.txt.
// An index of the documentation for LLM consumption (llmstxt.org).
export const revalidate = false;

export function GET() {
  const tasks = new Map([
    ["/docs/agent-setup", "Set up a coding agent"],
    ["/docs/quickstart", "Start Lific and create a project"],
    ["/docs/parallel-agents", "Run agents in parallel"],
    ["/docs/mcp/tools", "Look up an MCP tool"],
    ["/docs/cli", "Find a CLI command"],
    ["/docs/rest-api", "Call the REST API"],
    ["/compare", "Compare issue trackers"],
    ["/benchmarks", "Compare memory, download size and MCP tokens with other trackers, and see the claim test"],
  ]);
  const entry = (path: string, title: string) =>
    `- [${title}](https://lific.dev${path}.md) ([HTML](https://lific.dev${path}))`;
  const body = [
    "# Lific",
    "",
    "> Lific is a self-hosted issue tracker. Coding agents and people share one SQLite database through MCP, the web UI, the CLI or the REST API.",
    "",
    "## Start here",
    "",
    ...Array.from(tasks, ([path, title]) => entry(path, title)),
    "- [Lific skill: choose an issue, claim work and hand it off](https://lific.dev/skills/lific/SKILL.md)",
    "- [Read all documentation in one file](https://lific.dev/llms-full.txt)",
    "",
    "## Guides",
    "",
    entry("/guides", "Browse guides"),
    ...guideTopics.flatMap((topic) => [
      "",
      `### ${topic}`,
      "",
      ...guideSlugs.filter((slug) => guides[slug].topic === topic)
        .map((slug) => entry(guidePath(slug), guides[slug].title)),
    ]),
    "",
    "## Documentation",
    "",
    ...source.getPages()
      .filter((page) => !tasks.has(page.url))
      .map((page) => entry(page.url, page.data.title)),
    "",
  ].join("\n");

  return new Response(body, {
    headers: { "Content-Type": "text/plain; charset=utf-8" },
  });
}
