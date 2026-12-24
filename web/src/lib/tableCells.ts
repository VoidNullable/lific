// How a rendered Markdown table shares its width (`.prose table` in app.css).
//
// Inline code in a cell stays on one line and the table scrolls. Two things
// CSS can't know from the markup alone are marked here: a sentence that the
// columns beside it would squeeze to a word per line, and code so long that
// one line of it would push the next column out of reach.

const SENTENCE = 22;
const LONG_CODE = 72;

/** Characters that fit across a 390px phone, and across a 320px one with
 *  large text; what a column's padding costs; and the least a sentence can
 *  read in. Estimates: they only decide whether a table wraps or scrolls. */
const PHONE = 46;
const SMALL_PHONE = 33;
const PADDING = 3;
const READABLE = 12;

const CELL = /<(t[dh])\b([^>]*)>([\s\S]*?)<\/\1>/g;

/** `html` is one `<table>` as marked renders it. */
export function decorateTable(html: string): string {
  const rows = html.split("</tr>").map((row) => [...row.matchAll(CELL)].map((cell) => cell[3]));
  const columns = rows[0].map((_, i) => rows.flatMap((row) => row[i] ?? []));
  const sentences = columns.filter((cells) => cells.some(isSentence));
  const fixed = columns
    .filter((cells) => !cells.some(isSentence))
    .reduce((sum, cells) => sum + Math.max(...cells.map(widestPart)), 0);
  const squeezed = (room: number) =>
    (room - fixed - PADDING * columns.length) / sentences.length < READABLE;
  const mark = squeezed(PHONE) ? "cell-text" : squeezed(SMALL_PHONE) ? "cell-text-small" : "";

  return html.replace(CELL, (_, tag: string, attrs: string, content: string) => {
    const cls = mark && isSentence(content) ? ` class="${mark}"` : "";
    return `<${tag}${cls}${attrs}>${wrapLongCode(content)}</${tag}>`;
  });
}

function isSentence(content: string): boolean {
  const text = shown(content.replace(/<code>[^<]*<\/code>/g, ""));
  return text.length > SENTENCE && /\s/.test(text);
}

/** The longest run a cell keeps on one line: a word, or a whole command. */
function widestPart(content: string): number {
  const code = [...content.matchAll(/<code>([^<]*)<\/code>/g)].map((m) => Math.min(shown(m[1]).length, LONG_CODE));
  const words = shown(content.replace(/<code>[^<]*<\/code>/g, " ")).split(/\s+/).map((word) => word.length);
  return Math.max(...code, ...words);
}

function wrapLongCode(content: string): string {
  return content.replace(/<code>([^<]*)<\/code>/g, (full, text: string) => {
    if (shown(text).length <= LONG_CODE) return full;
    // Each word stays whole, so a wrapped command never splits `--since`.
    const words = text.replace(/\S+/g, (word) => `<span>${word}</span>`);
    return `<code class="code-long">${words}</code>`;
  });
}

/** The text as read: no tags, and an entity is one character. */
function shown(html: string): string {
  return html.replace(/<[^>]+>/g, "").replace(/&[#\w]+;/g, "_").trim();
}
