import { describe, expect, test } from "bun:test";
import { homeActivityText } from "../src/lib/home/activity";
import { parse, read, row, ROWS, triggerRows } from "./activityRows";

/** Rows whose sentence names no record of the project, as Home says them. */
const WITHOUT_RECORD: Record<string, string[]> = {
  "module create": ["created module Billing in PAY"],
  "module delete": ["deleted module Billing in PAY"],
  "module update name": ["renamed module Billing from “Money” in PAY"],
  "module update description": ["edited the description of module Billing in PAY"],
  "module update status": ["marked module Billing as paused in PAY"],
  "module update emoji": ["changed the icon of module Billing in PAY"],
  "label create": ["created label bug in PAY"],
  "label delete": ["deleted label bug in PAY"],
  "folder create": ["created folder Runbooks in PAY"],
  "folder delete": ["deleted folder Runbooks in PAY"],
  "folder update name": ["renamed folder Runbooks from “Docs” in PAY"],
  "project create": ["created the project in PAY"],
  "project delete": ["deleted the project in PAY"],
  "project update name": ["renamed the project to “Payments” in PAY"],
  "project update identifier": ["changed the project identifier from PMT to PAY"],
  "project update description": ["edited the project description in PAY"],
  "project update emoji": ["changed the project icon in PAY"],
  "project update lead": ["made @max the project lead in PAY", "removed @max as project lead in PAY"],
  "project update is_public": ["published the project in PAY", "unpublished the project in PAY"],
  "member create": ["added @max to the project as a maintainer in PAY"],
  "member delete": ["removed @max from the project in PAY"],
  "member update role": ["made @max a lead in PAY"],
  "repo_binding create": ["bound a repository to PAY"],
  "repo_binding delete": ["unbound a repository from PAY"],
  "repo_binding update project": ["moved a repository binding to PAY from OPS"],
  "repo_identity create": ["added the repository remote github.com/ada/pay in PAY"],
  "repo_identity delete": ["removed the repository root commit github.com/ada/pay in PAY"],
};

const NO_IDENTIFIER = /^(module|label|folder|project|member|repo_\w+) /;

describe("Home activity wording", () => {
  test("every row the audit triggers write is a whole sentence that says which project", () => {
    const said: Record<string, string[]> = {};
    for (const entry of ROWS) {
      const text = read(homeActivityText(parse(entry), "PAY"));
      if (NO_IDENTIFIER.test(entry[0])) (said[entry[0]] ??= []).push(text);
      // An identifier already says it: the project feed's sentence, unchanged.
      else expect(text).toBe(entry[3]);
      expect(text).toMatch(/\bPAY\b/);
    }
    expect(said).toEqual(WITHOUT_RECORD);
    const covered = new Set(ROWS.map(([key]) => key));
    expect([...triggerRows()].filter((key) => !covered.has(key))).toEqual([]);
  });

  test("a record without this project's identifier gets the project too", () => {
    const say = (over: Parameters<typeof row>[0], project = "PAY") => read(homeActivityText(row(over), project));
    // Written before the project's identifier changed.
    expect(say({ action: "delete", entity_label: "PMT-7" })).toBe("deleted PMT-7 in PAY");
    // A module named like an identifier is still a name.
    expect(say({ entity_type: "module", action: "create", entity_label: "PAY-2" })).toBe("created module PAY-2 in PAY");
    // A project the reader's list does not hold.
    expect(say({ entity_type: "project", field: "emoji" }, "")).toBe("changed the project icon");
  });
});
