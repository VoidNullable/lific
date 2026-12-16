/**
 * Issue identifiers are never truncated in issue lists.
 *
 * The identifier column used to be a fixed 52 to 72px with `truncate`, so
 * past 99 issues `ACME-312` showed as `ACME-3…` and issues could no longer
 * be told apart by id. Lists now size the column to their longest
 * identifier. This checks the overview's Work tab and the issue list
 * against the ACME project the smoke seed gives ids of one, three and four
 * digits, and that a list of short ids (DEMO) keeps a narrower column.
 */
import { strict as assert } from "node:assert";
import type { BrowserContext, Page } from "playwright";

const ACME_IDS = ["ACME-1", "ACME-312", "ACME-1234"];

type IdCell = { text: string; textWidth: number; boxWidth: number };

/** Every identifier cell matching `selector`, with the width its text needs
 *  and the width its box got. */
async function idCells(page: Page, selector: string): Promise<IdCell[]> {
  return page.locator(selector).evaluateAll((els) =>
    els.map((el) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      return {
        text: (el.textContent ?? "").trim(),
        textWidth: range.getBoundingClientRect().width,
        boxWidth: el.getBoundingClientRect().width,
      };
    }),
  );
}

function assertWhole(where: string, cells: IdCell[], ids: string[]) {
  for (const id of ids) {
    const cell = cells.find((c) => c.text === id);
    assert.ok(cell, `${where}: no row shows the whole identifier ${id} (saw ${cells.map((c) => c.text).join(", ")})`);
    assert.ok(
      cell.textWidth <= cell.boxWidth + 0.5,
      `${where}: ${id} needs ${cell.textWidth}px but its column is ${cell.boxWidth}px`,
    );
  }
  const widths = new Set(cells.map((c) => Math.round(c.boxWidth)));
  assert.equal(widths.size, 1, `${where}: identifier columns differ between rows: ${[...widths].join(", ")}px`);
}

export async function checkIdentifierWidth(context: BrowserContext, base: string) {
  const page = await context.newPage();
  try {
    await page.setViewportSize({ width: 1280, height: 900 });

    // Overview, Work tab ("Needs attention" by default).
    const work = "[data-testid=overview-work] a[data-identifier] span.font-mono";
    await page.goto(`${base}/ACME/overview`);
    await page.locator(`${work}:text-is("ACME-1234")`).waitFor();
    assertWhole("overview Work tab", await idCells(page, work), ACME_IDS);

    // The issue list ("All open issues").
    const row = "[data-issue-id] button.font-mono";
    await page.goto(`${base}/ACME/issues`);
    await page.locator(`${row}:text-is("ACME-1234")`).waitFor();
    const acme = await idCells(page, row);
    assertWhole("issue list", acme, ACME_IDS);

    // A project of short ids keeps a narrower column.
    await page.goto(`${base}/DEMO/issues`);
    await page.locator(`${row}:text-is("DEMO-1")`).waitFor();
    const demo = await idCells(page, row);
    assert.ok(
      demo[0].boxWidth < acme[0].boxWidth,
      `issue list: DEMO's column (${demo[0].boxWidth}px) is not narrower than ACME's (${acme[0].boxWidth}px)`,
    );
    console.log("ok   identifier width");
  } finally {
    await page.close();
  }
}
