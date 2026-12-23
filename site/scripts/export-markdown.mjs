import { guidePath, guideSlugs } from "../lib/guides.ts";

// The website and the repository distribute the same reviewed instructions.
await Bun.write("out/skills/lific/SKILL.md", Bun.file("../skills/lific/SKILL.md"));

// Fumadocs already emitted the corpus. Split only at a complete page header,
// never at a horizontal rule or a heading inside a command example.
const corpus = await Bun.file("out/llms-full.txt").text();
for (const page of corpus.split(/\n\n---\n\n(?=# .+\nURL: https:\/\/lific\.dev\/docs)/)) {
  const [, path] = page.match(/^# .+\nURL: https:\/\/lific\.dev(\/docs(?:\/[\w-]+)*)\n/);
  await Bun.write(`out${path}.md`, `${page.trimEnd()}\n`);
}

// React escapes text and attributes in the static HTML. Decode once, even
// for shell redirections and quoted strings in command examples.
function decode(text) {
  const entities = { amp: "&", quot: '"', lt: "<", gt: ">", "#x27": "'" };
  return text.replace(/&(amp|quot|lt|gt|#x27);/g, (_, key) => entities[key]);
}

function render(tag, attributes, body, url) {
  const attr = (key) => decode(attributes[key] ?? "");
  const text = body.trim();
  if (attr("aria-hidden") === "true") return text === "·" ? " · " : "";
  if (tag === "button" || tag === "script" || tag === "svg" || tag === "nav") return "";
  if (attr("role") === "img") return attr("aria-label");
  if (/^h[1-6]$/.test(tag)) return `${"#".repeat(Number(tag[1]))} ${text}\n\n`;
  switch (tag) {
    case "img": return attr("alt") ? `![${attr("alt")}](${new URL(attr("src"), url)})\n\n` : "";
    case "a": return body.replace(text, () => `[${text}](${new URL(attr("href"), url)})`);
    case "span": return /\b(block|tabular-nums)\b/.test(attr("class")) ? `: ${text}` : body;
    case "sup": return ` ${text}`;
    case "strong": return `**${text}**`;
    case "code": return body.replace(text, () => `\`${text}\``);
    case "pre": return `\`\`\`\n${body.trimEnd()}\n\`\`\`\n\n`;
    case "blockquote": return `${text.replace(/^/gm, "> ")}\n\n`;
    case "li": return `${/^\d+\. /.test(text) ? "" : "- "}${text.replaceAll("\n\n", " ")}\n`;
    case "td":
    case "th": return ` ${text.replaceAll("|", "\\|")} |`;
    case "tr": return `|${body}\n`;
    case "thead": return `${body}|${" --- |".repeat(body.split(" |").length - 1)}\n`;
    case "br": return "\n";
    case "caption": case "figcaption": case "p": case "div":
    case "section": case "ul": case "ol": case "table":
      return text ? `${text}\n\n` : "";
    default: return body;
  }
}

function article(html, url) {
  // Use only <main>, without the navigation, footer or Next payload.
  const stack = [""];
  new HTMLRewriter().on("main *", {
    element(element) {
      const tag = element.tagName;
      const attributes = Object.fromEntries(element.attributes);
      if (!element.canHaveContent) {
        stack[stack.length - 1] += render(tag, attributes, "", url);
        return;
      }
      stack.push("");
      element.onEndTag(() => {
        const body = stack.pop();
        stack[stack.length - 1] += render(tag, attributes, body, url);
      });
    },
    text(chunk) {
      stack[stack.length - 1] += decode(chunk.text);
    },
  }).transform(html);
  return stack[0].slice(stack[0].indexOf("# ")).replace(/^# .+/, `$&\nURL: ${url}`).trimEnd() + "\n";
}

for (const path of ["/compare", "/benchmarks", "/guides", ...guideSlugs.map(guidePath)]) {
  const html = await Bun.file(`out${path}.html`).text();
  await Bun.write(`out${path}.md`, article(html, `https://lific.dev${path}`));
}
