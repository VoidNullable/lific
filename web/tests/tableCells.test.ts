import { describe, expect, test } from "bun:test";
import { decorateTableCell } from "../src/lib/tableCells";

describe("decorateTableCell", () => {
  test("leaves short text and ordinary commands alone", () => {
    for (const cell of ["<td>Ada</td>\n", "<td><code>ledger audit</code></td>\n", '<td align="right">12</td>\n'])
      expect(decorateTableCell(cell)).toBe(cell);
  });

  test("marks a cell with a sentence in it, keeping its alignment", () => {
    expect(decorateTableCell('<td align="right">No request ID with two credits</td>\n')).toBe(
      '<td class="cell-text" align="right">No request ID with two credits</td>\n',
    );
  });

  test("measures the text shown, not the markup around it", () => {
    const link = '<td><a href="https://example.test/a/very/long/address">Read</a></td>\n';
    expect(decorateTableCell(link)).toBe(link);
    const quotes = `<td>${"&quot;".repeat(10)}</td>\n`;
    expect(decorateTableCell(quotes)).toBe(quotes);
  });

  test("lets very long code wrap between words only", () => {
    const code = `replay ${"--store=northgate ".repeat(6)}&lt;id&gt;`;
    const out = decorateTableCell(`<td><code>${code}</code></td>\n`);
    expect(out).toContain('<code class="code-long"><span>replay</span> <span>--store=northgate</span>');
    expect(out).toContain("<span>&lt;id&gt;</span></code>");
    expect(out.replace(/<\/?span>| class="[^"]*"/g, "")).toBe(`<td><code>${code}</code></td>\n`);
  });
});
