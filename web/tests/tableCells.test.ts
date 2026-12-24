import { describe, expect, test } from "bun:test";
import { decorateTable } from "../src/lib/tableCells";

const table = (...rows: string[][]) =>
  `<table>\n${rows.map((row, i) => `<tr>\n${row.map((c) => (i ? `<td>${c}</td>\n` : `<th>${c}</th>\n`)).join("")}</tr>\n`).join("")}</table>\n`;
const NOTE = "the second credit appears after 41 seconds";
const ID = "req_01HZX4A9F3K2M7Q8R1T6V0W5Y";

describe("decorateTable", () => {
  test("leaves tables that fit a phone alone", () => {
    for (const html of [
      table(["Key", "Value"], ["Fits", "yes"]),
      table(["Command", "Result"], ["<code>cargo test</code>", NOTE]),
      table(["Before", "After"], [NOTE, NOTE]),
      table(["Request", "Status"], [ID, "accepted"]),
    ]) expect(decorateTable(html)).toBe(html);
  });

  test("keeps a sentence readable beside any wide value", () => {
    for (const wide of [ID, `https://ci.example.test/${"a".repeat(20)}`, "<code>ledger audit --since 1h --group-by id</code>"]) {
      const out = decorateTable(table(["Value", "Notes"], [wide, NOTE]));
      expect(out).toContain(`<td class="cell-text">${NOTE}</td>`);
      expect(out).toContain(`<td>${wide}</td>`);
    }
  });

  test("counts several short columns together", () => {
    const row = ["2026-12-22", "2026-12-23", "Northgate", "accepted"];
    expect(decorateTable(table(["From", "To", "Store", "Retry", "Notes"], [...row, NOTE]))).toContain('<td class="cell-text">the');
  });

  test("marks a table that only a small phone squeezes separately", () => {
    expect(decorateTable(table(["Date", "Store", "Notes"], ["2026-12-22", "Northgate", NOTE]))).toContain('<td class="cell-text-small">the');
  });

  test("measures the text shown, not the markup around it", () => {
    const link = '<a href="https://example.test/a/very/long/address">Read</a>';
    const html = table(["Link", "Notes"], [link, NOTE], ["&quot;".repeat(10), NOTE]);
    expect(decorateTable(html)).toBe(html);
  });

  test("keeps a cell's alignment", () => {
    const html = `<table><tr><th>${ID}</th><td align="right">${NOTE}</td></tr></table>`;
    expect(decorateTable(html)).toContain('<td class="cell-text" align="right">');
  });

  test("lets very long code wrap between words only", () => {
    const code = `replay ${"--store=northgate ".repeat(6)}&lt;id&gt;`;
    const html = table(["Command"], [`<code>${code}</code>`]);
    const out = decorateTable(html);
    expect(out).toContain('<code class="code-long"><span>replay</span> <span>--store=northgate</span>');
    expect(out).toContain("<span>&lt;id&gt;</span></code>");
    expect(out.replace(/<\/?span>| class="[^"]*"/g, "")).toBe(html);
  });
});
