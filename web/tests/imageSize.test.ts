import { describe, expect, test } from "bun:test";
import { marked } from "marked";
import {
  groupCommentImages,
  imageOnlyParagraph,
  joinImageAlt,
  splitImageAlt,
  withImageParagraphs,
  withImageWidths,
} from "../src/lib/imageSize";
import { applyAltText, applyImageWidth } from "../src/lib/attachments/altText";

function render(markdown: string): string {
  const renderer = new marked.Renderer();
  renderer.image = withImageWidths(renderer.image.bind(renderer));
  renderer.paragraph = withImageParagraphs(renderer.paragraph.bind(renderer), () => renderer.parser);
  return marked.parse(markdown, { breaks: true, gfm: true, renderer }) as string;
}

function renderDefault(markdown: string): string {
  return marked.parse(markdown, { breaks: true, gfm: true }) as string;
}

describe("screenshots in comments", () => {
  function comment(text: string) {
    const renderer = new marked.Renderer();
    renderer.image = withImageWidths(renderer.image.bind(renderer));
    renderer.paragraph = withImageParagraphs(renderer.paragraph.bind(renderer), () => renderer.parser, true);
    const options = { renderer, gfm: true, breaks: true };
    const tokens = marked.lexer(text, options);
    const original = JSON.stringify(tokens);
    const html = marked.parser(groupCommentImages(tokens), options);
    expect(JSON.stringify(tokens)).toBe(original);
    return html;
  }
  const first = "![Home](/api/attachments/1)";
  const second = '![Menu](/api/attachments/2 "Choose a view")';

  test("joins adjacent image paragraphs and line breaks, preferring authored captions", () => {
    const text = `Two views:\n\n${first}\n\n${second}\n${first}\n\nBusiness as usual.`;
    const html = comment(text);
    expect(html.match(/class="comment-pictures"/g)).toHaveLength(1);
    expect(html.match(/<figure/g)).toHaveLength(3);
    expect(html).toContain("<figcaption>Home</figcaption>");
    expect(html).toContain("<figcaption>Choose a view</figcaption>");
    expect(html).toMatch(/Two views:[\s\S]*<figure[\s\S]*Business as usual/);
    expect(render(text)).not.toContain("comment-pictures");
  });

  test("stops at text, code, lists, external images and explicit sizes", () => {
    for (const divider of [
      `In between: ${first}`, `\`\`\`\n${second}\n\`\`\``, `- ${first}`,
      "![Remote](https://example.org/api/attachments/5)", "![Menu|200](/api/attachments/2)",
    ]) {
      const text = `${first}\n\n${divider}\n\n${second}`;
      expect(comment(text)).toBe(render(text));
    }
  });

  test("escapes captions even if alt text or titles contain markup", () => {
    const html = comment('![<b>alt</b>](/api/attachments/10)\n\n![X](/api/attachments/11 "<i>caption</i>")');
    expect(html).toContain("<figcaption>&lt;b&gt;alt&lt;/b&gt;</figcaption>");
    expect(html).toContain("<figcaption>&lt;i&gt;caption&lt;/i&gt;</figcaption>");
  });
});

describe("splitImageAlt", () => {
  test("reads a trailing pipe and number as the width", () => {
    expect(splitImageAlt("login screen|320")).toEqual({ alt: "login screen", width: 320 });
    expect(splitImageAlt("login screen | 320 ")).toEqual({ alt: "login screen", width: 320 });
    expect(splitImageAlt("|240")).toEqual({ alt: "", width: 240 });
  });

  test("leaves alt text without a width alone", () => {
    expect(splitImageAlt("a | b")).toEqual({ alt: "a | b", width: null });
    expect(splitImageAlt("v2|beta")).toEqual({ alt: "v2|beta", width: null });
    expect(splitImageAlt("plain")).toEqual({ alt: "plain", width: null });
  });

  test("an out-of-range width stays part of the alt", () => {
    expect(splitImageAlt("tiny|8")).toEqual({ alt: "tiny|8", width: null });
    expect(splitImageAlt("huge|99999")).toEqual({ alt: "huge|99999", width: null });
  });

  test("joins back to the written form", () => {
    expect(joinImageAlt("shot", 320)).toBe("shot|320");
    expect(joinImageAlt("shot", null)).toBe("shot");
  });
});

describe("image renderer", () => {
  test("a width suffix becomes a width attribute and leaves the alt", () => {
    const html = render("![login screen|320](/api/attachments/4)");
    expect(html).toContain('<img width="320" src="/api/attachments/4" alt="login screen">');
  });

  test("an image without a width or caption renders exactly as marked's default", () => {
    for (const md of [
      "![shot](/api/attachments/4)",
      'text ![shot](/api/attachments/4 "Inline title") more',
      "![a | b](x.png)",
      "text ![*em*](x.png) more",
    ]) {
      expect(render(md)).toBe(renderDefault(md));
    }
  });

  test("the title is kept beside the width", () => {
    const html = render('text ![shot|240](/api/attachments/4 "Login")');
    expect(html).toContain('<img width="240" src="/api/attachments/4" alt="shot" title="Login">');
  });

  test("alt text is escaped", () => {
    const html = render('![a "quoted" <b>|240](x.png)');
    expect(html).toContain('alt="a &quot;quoted&quot; &lt;b&gt;"');
  });

  test("an escaped pipe inside a table cell still sets the width", () => {
    const html = render("| a |\n| - |\n| ![shot\\|240](x.png) |");
    expect(html).toContain('<img width="240" src="x.png" alt="shot">');
  });
});

describe("rewriting the width in a draft", () => {
  const draft = "intro\n![shot.png](/api/attachments/9)\noutro";

  test("sets, changes and removes the width", () => {
    const small = applyImageWidth(draft, 6, 240);
    expect(small).toBe("intro\n![shot.png|240](/api/attachments/9)\noutro");
    expect(applyImageWidth(small, 6, 480)).toBe(
      "intro\n![shot.png|480](/api/attachments/9)\noutro",
    );
    expect(applyImageWidth(small, 6, null)).toBe(draft);
  });

  test("alt text applied after a size keeps the size", () => {
    const small = applyImageWidth(draft, 6, 240);
    expect(applyAltText(small, 6, "the login dialog")).toBe(
      "intro\n![the login dialog|240](/api/attachments/9)\noutro",
    );
  });

  test("a draft without an image is unchanged", () => {
    expect(applyImageWidth("no image here", 0, 240)).toBe("no image here");
  });
});

describe("captions", () => {
  test("a lone titled image renders as a figure with the title as caption", () => {
    expect(render('![a](/api/attachments/1 "Login screen")')).toBe(
      '<figure class="md-figure"><img src="/api/attachments/1" alt="a" title="Login screen"><figcaption>Login screen</figcaption></figure>\n',
    );
  });

  test("a caption keeps the image's width", () => {
    expect(render('![a|240](/api/attachments/1 "Small")')).toContain(
      '<figure class="md-figure"><img width="240" src="/api/attachments/1" alt="a" title="Small"><figcaption>Small</figcaption></figure>',
    );
  });

  test("the caption is escaped", () => {
    expect(render('![a](x.png "<b>bold</b> & co")')).toContain(
      "<figcaption>&lt;b&gt;bold&lt;/b&gt; &amp; co</figcaption>",
    );
  });

  test("an image with text around it keeps its title as a tooltip only", () => {
    const md = 'See ![a](x.png "Login") here';
    expect(render(md)).toBe(renderDefault(md));
  });

  test("paragraphs made only of images are recognised", () => {
    const tokens = (md: string) => (marked.lexer(md, { breaks: true, gfm: true })[0] as any).tokens;
    expect(imageOnlyParagraph(tokens("![a](x.png)\n![b](y.png)"))?.length).toBe(2);
    expect(imageOnlyParagraph(tokens("![a](x.png) ![b](y.png)"))?.length).toBe(2);
    expect(imageOnlyParagraph(tokens("![a](x.png) and text"))).toBeNull();
    expect(imageOnlyParagraph(tokens("just text"))).toBeNull();
  });
});

describe("image rows", () => {
  test("two or more images alone in a paragraph render as a row", () => {
    expect(render("![a](/api/attachments/1)\n![b](/api/attachments/2)")).toBe(
      '<div class="md-image-row"><img src="/api/attachments/1" alt="a"><img src="/api/attachments/2" alt="b"></div>\n',
    );
  });

  test("titled images in a row are captioned", () => {
    expect(render('![a](x.png "First") ![b](y.png)')).toBe(
      '<div class="md-image-row"><figure class="md-figure"><img src="x.png" alt="a" title="First"><figcaption>First</figcaption></figure><img src="y.png" alt="b"></div>\n',
    );
  });

  test("a paragraph mixing text and images renders as before", () => {
    const md = "Look:\n![a](x.png)\n![b](y.png)";
    expect(render(md)).toBe(renderDefault(md));
  });

  test("a single untitled image renders as before", () => {
    expect(render("![a](x.png)")).toBe(renderDefault("![a](x.png)"));
  });
});
