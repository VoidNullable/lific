import assert from "node:assert/strict";
import { existsSync, readFileSync, statSync } from "node:fs";
import { guidePath, guideSlugs } from "../lib/guides.ts";

const origin = "https://lific.dev";
const read = (path) => readFileSync(`out${path}`, "utf8");
const index = read("/llms.txt");
const corpus = read("/llms-full.txt");
const pages = new Set(["/docs", "/compare", "/benchmarks", "/guides", ...guideSlugs.map(guidePath)]);
for (const file of new Bun.Glob("docs/**/*.html").scanSync("out")) {
  pages.add(`/${file.slice(0, -5)}`);
}

// Parse rendered links, not link-shaped examples in inline code or fences.
const checked = new Set();
const errors = [];
function checkLinks(path, markdown) {
  function check(target) {
    if (checked.has(target)) return;
    checked.add(target);
    if (!URL.canParse(target)) {
      errors.push(`${path}: relative URL ${target}`);
      return;
    }
    const url = new URL(target);
    if (url.origin !== origin) return;
    const file = url.pathname === "/" ? "/index.html" : url.pathname;
    const asset = existsSync(`out${file}.html`) ? `${file}.html` : file;
    if (!statSync(`out${asset}`, { throwIfNoEntry: false })?.isFile()) {
      errors.push(`${path}: missing ${target}`);
    } else if (url.hash && !read(asset).includes(`id="${decodeURIComponent(url.hash.slice(1))}"`)) {
      errors.push(`${path}: missing anchor ${target}`);
    }
  }
  Bun.markdown.render(markdown, {
    link: (_, { href }) => { check(href); return ""; },
    image: (_, { src }) => { check(src); return ""; },
  });
}

checkLinks("/llms.txt", index);
assert.ok(index.includes(`](${origin}/benchmarks)`));
assert.ok(index.includes(`](${origin}/docs/agent-setup.md)`));
assert.ok(index.includes(`](${origin}/llms-full.txt)`));
assert.equal(read("/skills/lific/SKILL.md"), readFileSync("../skills/lific/SKILL.md", "utf8"));
const bodies = new Set();
for (const path of pages) {
  const md = read(`${path}.md`);
  const html = read(`${path}.html`);
  const url = `${origin}${path}`;
  assert.ok(index.includes(`](${url}.md)`) && index.includes(`](${url})`), `Not indexed: ${path}`);
  assert.ok(md.startsWith("# ") && md.includes(`\nURL: ${url}\n\n`), `Bad header: ${path}`);
  assert.doesNotMatch(md, /<script\b|self\.__next_f|lific-relative:|<Callout\b|^\s*import .+ from ['"]|&#x2A;\*|\*&#x2A;|&#x60;/m);
  const body = md.split("\n").slice(3).join("\n").trim();
  assert.ok(body && !bodies.has(body), `Missing or duplicate content: ${path}`);
  bodies.add(body);
  assert.ok(html.includes(`href="${url}.md"`), `Missing alternate: ${path}`);
  if (path.startsWith("/docs")) {
    assert.ok(corpus.includes(md.trimEnd()), `Missing from llms-full: ${path}`);
  } else {
    new HTMLRewriter().on("main img[alt]", {
      element(image) {
        if (!image.getAttribute("alt")) return;
        const src = new URL(image.getAttribute("src"), url);
        assert.ok(md.includes(`](${src})`), `Missing image: ${src}`);
      },
    }).transform(html);
    assert.ok(md.includes("\n## "), `Missing sections: ${path}`);
  }
  checkLinks(path, md);
}
assert.equal(errors.length, 0, errors.join("\n"));
console.log(`Checked ${pages.size} Markdown pages and ${checked.size} distinct links.`);
