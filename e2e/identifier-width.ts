/**
 * Issue identifiers are never truncated in issue lists.
 *
 * The identifier column used to be a fixed 52 to 72px with `truncate`, so
 * past 99 issues `ACME-312` showed as `ACME-3…` and issues could no longer
 * be told apart by id. Lists now size the column to their longest
 * identifier. This checks the overview's Work tab and the issue list
 * against the ACME project the smoke seed gives ids of one, three and four
 * digits, and that a list of short ids (DEMO) keeps a narrower column.
 *
 * The issue list's label and module columns are fixed too, so they line up
 * down the list even though only one ACME row has an assignee marker.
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
    // Wide enough for the issue list to show its label and module columns.
    await page.setViewportSize({ width: 1600, height: 900 });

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
    await page.locator("[data-issue-id] .assignee-marker").first().waitFor();
    for (const column of ["labels", "module"]) {
      const lefts = await page
        .locator(`[data-issue-id] [data-column=${column}]`)
        .evaluateAll((els) =>
          els.filter((el) => el.getBoundingClientRect().width > 0).map((el) => Math.round(el.getBoundingClientRect().left)),
        );
      assert.equal(lefts.length, ACME_IDS.length, `issue list: ${column} column not shown on every row`);
      assert.equal(new Set(lefts).size, 1, `issue list: ${column} column starts at ${lefts.join(", ")}px`);
    }

    // The module column disappears in a narrow list, but M still handles
    // keyboard input. Its choices must stay visible, even across a resize.
    const first = page.locator("[data-issue-index='0']");
    const choice = first.getByRole("menuitemradio", { name: "No module", exact: true });
    await page.setViewportSize({ width: 768, height: 900 });
    assert.ok(await first.locator("[data-column=module]").isHidden());
    await page.keyboard.press("Home");
    await page.keyboard.press("m");
    await choice.waitFor({ state: "visible" });
    await page.setViewportSize({ width: 1600, height: 900 });
    await choice.waitFor({ state: "visible" });
    await page.keyboard.press("Escape");
    await choice.waitFor({ state: "hidden" });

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
