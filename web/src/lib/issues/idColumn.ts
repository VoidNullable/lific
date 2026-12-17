// Width of an issue-identifier column: as wide as the longest identifier the
// list shows, in `ch`. Identifier columns use the monospace font, so every
// character is exactly one `ch` and the column never truncates, while a list
// of short ids (`ABC-7`) keeps a narrow gutter. Apply it to the identifier
// element itself, so `ch` resolves against that element's font.
export function idColumnWidth(identifiers: Iterable<string>): string {
  let longest = 0;
  for (const id of identifiers) longest = Math.max(longest, id.length);
  return `${longest}ch`;
}
