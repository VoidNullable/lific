import { defineConfig, defineDocs } from "fumadocs-mdx/config";
import lastModified from "fumadocs-mdx/plugins/last-modified";
import { remarkGfm } from "fumadocs-core/mdx-plugins";

export const docs = defineDocs({
  dir: "content/docs",
  docs: {
    postprocess: {
      includeProcessedMarkdown: {
        headingIds: false,
        stringify(node, _parent, state, info) {
          // Wrapped emphasis handlers can escape an adjacent marker or a
          // closing backtick when a UI label begins with punctuation.
          if (node.type === "strong") return `**${state.containerPhrasing(node, info)}**`;
          if (node.type === "mdxJsxFlowElement") {
            const body = state.containerFlow(node, info);
            return node.name === "Callout" ? `**Warning:** ${body}` : body;
          }
          // Resolve against the page URL in llms-full, not a source file path.
          // Mark only Markdown destinations, never examples inside code.
          if (node.type === "link" || node.type === "image") {
            const label = node.type === "image"
              ? `![${node.alt ?? ""}]`
              : `[${state.containerPhrasing(node, info)}]`;
            const title = node.title ? ` ${JSON.stringify(node.title)}` : "";
            return `${label}(lific-relative:${encodeURIComponent(node.url).replaceAll(")", "%29")}${title})`;
          }
        },
      },
    },
  },
});

export default defineConfig({
  mdxOptions: {
    // One long API description otherwise pads every row to the same width.
    remarkPlugins: [[remarkGfm, { tablePipeAlign: false }]],
  },
  // Git-derived last-modified dates, surfaced in the sitemap.
  plugins: [lastModified()],
});
