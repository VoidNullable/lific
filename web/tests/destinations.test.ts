import { describe, expect, test } from "bun:test";
import { EXACT_ALIAS, EXACT_LABEL, NAME_PREFIX, projectViewHits, viewScore } from "../src/lib/dock/destinations";
import { serverHitsToShow } from "../src/lib/paletteSearch";

const board = { label: "Board", also: ["kanban"] };
const list = { label: "List", also: ["issues"] };
const plans = { label: "Plans" };
const settings = { label: "Project settings", also: ["settings"] };
const views = [board, list, plans, settings];

describe("naming a page", () => {
  test("its own name beats another word for it, which beats a beginning", () => {
    expect(viewScore("Board", board)).toBe(EXACT_LABEL);
    expect(viewScore("  go to   board ", board)).toBe(EXACT_LABEL);
    expect(viewScore("open board", board)).toBe(EXACT_LABEL);
    expect(viewScore("kanban", board)).toBe(EXACT_ALIAS);
    expect(viewScore("settings", settings)).toBe(EXACT_ALIAS);
    expect(viewScore("boa", board)).toBe(NAME_PREFIX);
    expect(EXACT_LABEL > EXACT_ALIAS && EXACT_ALIAS > 1 && 1 > NAME_PREFIX).toBe(true);
  });

  test("words that merely contain or resemble a name match nothing", () => {
    for (const q of ["", "b", "keyboard", "brd", "board meeting", "open", "go"]) {
      expect(viewScore(q, board)).toBe(0);
    }
  });

  test("'go to' alone lists every page", () => {
    expect(views.every((view) => viewScore("go to ", view) > 0)).toBe(true);
  });
});

describe("naming another project's page", () => {
  const projects = [
    { id: 1, name: "Payments", identifier: "PAY" },
    { id: 2, name: "Payments archive", identifier: "PAYA" },
    { id: 3, name: "Omni", identifier: "OMN" },
  ];
  const named = (q: string) => projectViewHits(q, projects, views).map((h) => `${h.project.identifier} ${h.view.label}`);

  test("by name or identifier, on either side of the view", () => {
    for (const q of ["omni board", "OMN board", "board omni", "go to omn board"]) expect(named(q)).toEqual(["OMN Board"]);
    expect(named("payments archive plans")).toEqual(["PAYA Plans"]);
    expect(named("omni project settings")).toEqual(["OMN Project settings"]);
  });

  test("the project named exactly comes before those that only start that way", () => {
    expect(named("payments board")).toEqual(["PAY Board", "PAYA Board"]);
  });

  test("ordinary searches name no page", () => {
    for (const q of ["board", "omni", "omni retries", "retry the board", "unknown board"]) expect(named(q)).toEqual([]);
  });

  test("a shared beginning stays short", () => {
    const many = Array.from({ length: 40 }, (_, id) => ({ id, name: `Team ${id}`, identifier: `T${id}` }));
    expect(projectViewHits("team board", many, views)).toHaveLength(5);
  });
});

describe("server hits", () => {
  const hit = (result_type: string, id: number, identifier: string) => ({ result_type, id, identifier });

  test("files stay when their issue is listed, comments don't", () => {
    const issue = hit("issue", 1, "PAY-1");
    const files = [hit("attachment", 7, "PAY-1"), hit("attachment", 8, "PAY-1")];
    expect(serverHitsToShow([hit("comment", 3, "PAY-1"), issue, ...files], [])).toEqual([issue, ...files]);
    expect(serverHitsToShow([issue, hit("comment", 3, "PAY-1"), ...files], ["pay-1"])).toEqual(files);
  });

  test("an issue found only by its comments shows one of them", () => {
    const first = hit("comment", 3, "PAY-2");
    expect(serverHitsToShow([first, hit("comment", 4, "PAY-2")], [])).toEqual([first]);
  });
});
