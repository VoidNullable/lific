// How a rendered Markdown table cell holds its text (`.prose td` in app.css).
//
// Inline code in a cell stays on one line and the table scrolls. Two things
// CSS can't know from the markup alone are marked here: a cell with enough
// text that wide code beside it would squeeze it to a word per line, and code
// so long that one line of it would push the next column out of reach.

const TEXT_CELL = 22;
const LONG_CODE = 72;

/** `html` is one `<td>` or `<th>` as marked renders it. */
export function decorateTableCell(html: string): string {
  const out = html.replace(/<code>([^<]*)<\/code>/g, (full, text: string) => {
    if (textLength(text) <= LONG_CODE) return full;
    // Each word stays whole, so a wrapped command never splits `--since`.
    const words = text.replace(/\S+/g, (word) => `<span>${word}</span>`);
    return `<code class="code-long">${words}</code>`;
  });
  if (textLength(html.replace(/<[^>]+>/g, "").trim()) <= TEXT_CELL) return out;
  return out.replace(/^<(td|th)\b/, '<$1 class="cell-text"');
}

/** Length as read: an entity is one character. */
function textLength(html: string): number {
  return html.replace(/&[#\w]+;/g, " ").length;
}
