import { beforeEach, expect, test } from "bun:test";
import { getRecents, recordRecent } from "../src/lib/home/recents";

const stored = new Map<string, string>();
globalThis.localStorage = {
  getItem: (key: string) => stored.get(key) ?? null,
  setItem: (key: string, value: string) => void stored.set(key, value),
} as unknown as Storage;

const visit = (n: number, project: string | undefined = "PAY") =>
  recordRecent({ type: "issue", routeId: `PAY-${n}`, identifier: `PAY-${n}`, title: `Issue ${n}`, project: project as string });

beforeEach(() => stored.clear());

test("a visit moves to the front instead of repeating", () => {
  visit(1);
  visit(2);
  visit(1);
  expect(getRecents().map((e) => e.identifier)).toEqual(["PAY-1", "PAY-2"]);
});

test("an issue that finished loading after its page closed is not a visit", () => {
  visit(1);
  recordRecent({ type: "issue", routeId: "PAY-2", identifier: "PAY-2", title: "Late", project: undefined as unknown as string });
  expect(getRecents().map((e) => e.identifier)).toEqual(["PAY-1"]);
});

test("entries stored without a project are left out", () => {
  stored.set("lific_recents", JSON.stringify([
    { type: "issue", routeId: "PAY-2", identifier: "PAY-2", title: "Late", ts: 2 },
    null,
    { type: "issue", routeId: "PAY-1", identifier: "PAY-1", title: "Kept", project: "PAY", ts: 1 },
  ]));
  expect(getRecents().map((e) => e.identifier)).toEqual(["PAY-1"]);
});
