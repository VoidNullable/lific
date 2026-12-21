import { expect, test } from "bun:test";
import type { DockPinChange, RequestResult } from "../src/lib/api";
import { DockPins, type PinView } from "../src/lib/dock/pins";
import { replayPins } from "../src/lib/dock/projects";

type Answer = RequestResult<{ dock_pins: number[] }>;
const ok = (dock_pins: number[]): Answer => ({ ok: true, data: { dock_pins } });
const failed = (error: string): Answer => ({ ok: false, error, status: null });
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
const order = [1, 2, 3, 4, 5, 6];

/** A dock whose requests wait until the test answers them. */
function dock(legacy: (account: number) => number[] | null = () => null, account = 1) {
  const sent: { account: number; change: DockPinChange; answer: (res: Answer) => void }[] = [];
  let view: PinView = { base: null, changes: [] };
  const importErrors: string[] = [];
  let publishes = 0;
  let session: string | null = "session:1";
  const pins = new DockPins({
    account,
    save: (account, change) => new Promise((answer) => sent.push({ account, change, answer })),
    session: () => session,
    legacy,
    importFailed: (error) => importErrors.push(error),
    publish: (next) => { view = next; publishes++; },
  });
  return {
    pins,
    sent,
    importErrors,
    changes: () => sent.map((s) => s.change),
    shown: () => replayPins(view.base, view.changes, order),
    publishes: () => publishes,
    signInAs: (next: string | null) => { session = next; },
  };
}

test("edits show at once and reach the server one at a time, in order", async () => {
  const d = dock();
  d.pins.read([2, 1], d.pins.epoch);
  const pin = d.pins.edit({ project_id: 3, pinned: true });
  const unpin = d.pins.edit({ project_id: 2, pinned: false });
  expect(d.shown()).toEqual([3, 1]);
  expect(d.changes()).toEqual([{ project_id: 3, pinned: true }]);

  d.sent[0].answer(ok([3, 2, 1]));
  expect(await pin).toEqual({ ok: true });
  await settled();
  expect(d.changes()).toEqual([{ project_id: 3, pinned: true }, { project_id: 2, pinned: false }]);
  expect(d.shown()).toEqual([3, 1]);
  d.sent[1].answer(ok([3, 1]));
  expect(await unpin).toEqual({ ok: true });
  expect(d.shown()).toEqual([3, 1]);
});

test("a read begun before an edit was saved cannot undo it", async () => {
  const d = dock();
  d.pins.read([1], d.pins.epoch);
  const readStarted = d.pins.epoch;
  const pin = d.pins.edit({ project_id: 4, pinned: true });
  d.sent[0].answer(ok([4, 1]));
  await pin;
  d.pins.read([1], readStarted);
  expect(d.shown()).toEqual([4, 1]);
  // A later read, here with a pin made on another device, is used.
  d.pins.read([5, 4, 1], d.pins.epoch);
  expect(d.shown()).toEqual([5, 4, 1]);
});

test("a change from another device arriving mid-edit keeps the edit on top", async () => {
  const d = dock();
  d.pins.read([1, 2], d.pins.epoch);
  const unpin = d.pins.edit({ project_id: 2, pinned: false });
  d.pins.read([5, 1, 2], d.pins.epoch);
  expect(d.shown()).toEqual([5, 1]);
  d.sent[0].answer(ok([5, 1]));
  await unpin;
  expect(d.shown()).toEqual([5, 1]);
});

test("a failed edit is put back and reported, and later edits still go", async () => {
  const d = dock();
  d.pins.read([1], d.pins.epoch);
  const first = d.pins.edit({ project_id: 2, pinned: true });
  const second = d.pins.edit({ project_id: 3, pinned: true });
  expect(d.shown()).toEqual([3, 2, 1]);
  d.sent[0].answer(failed("Project not found"));
  expect(await first).toEqual({ ok: false, error: "Project not found" });
  expect(d.shown()).toEqual([3, 1]);
  await settled();
  d.sent[1].answer(ok([3, 1]));
  expect(await second).toEqual({ ok: true });
  expect(d.shown()).toEqual([3, 1]);
});

test("first use shows the first four projects, and the first edit starts from them", () => {
  const d = dock();
  d.pins.read(null, d.pins.epoch);
  expect(d.shown()).toBeNull();
  void d.pins.edit({ project_id: 6, pinned: true });
  expect(d.shown()).toEqual([6, 1, 2, 3, 4]);
  expect(d.changes()).toEqual([{ project_id: 6, pinned: true }]);
});

test("browser pins stand in until saved and are offered once, including an empty dock", async () => {
  const d = dock(() => [3, 2]);
  d.pins.read(null, d.pins.epoch);
  expect(d.shown()).toEqual([3, 2]);
  d.pins.read(null, d.pins.epoch);
  expect(d.changes()).toEqual([{ import_ids: [3, 2] }]);
  d.sent[0].answer(ok([3, 2]));
  await settled();
  expect(d.shown()).toEqual([3, 2]);

  const empty = dock(() => []);
  empty.pins.read(null, empty.pins.epoch);
  expect(empty.shown()).toEqual([]);
  expect(empty.changes()).toEqual([{ import_ids: [] }]);
});

test("saved pins win, so browser pins are never read or sent", () => {
  let reads = 0;
  const d = dock(() => { reads++; return [3]; });
  d.pins.read([], d.pins.epoch);
  expect(d.shown()).toEqual([]);
  void d.pins.edit({ project_id: 1, pinned: true });
  expect(d.shown()).toEqual([1]);
  expect(d.changes()).toEqual([{ project_id: 1, pinned: true }]);

  // An older server reports nothing: the first four, and no import.
  const older = dock(() => { reads++; return [3]; });
  older.pins.read(undefined, older.pins.epoch);
  expect(older.shown()).toBeNull();
  expect(older.changes()).toEqual([]);
  expect(reads).toBe(0);
});

test("a failed import belongs to the account that read it, even across a new login", async () => {
  const legacy = (id: number) => id === 1 ? [11, 12] : [];
  const old = dock(legacy, 1);
  old.pins.read(null, old.pins.epoch);
  old.sent[0].answer({ ok: false, status: 409, error: "Account changed" });
  await settled();
  const next = dock(legacy, 2);
  next.pins.read(null, next.pins.epoch);
  expect(next.changes()).toEqual([{ import_ids: [] }]);
  expect(next.sent[0].account).toBe(2);
  void old.pins.edit({ project_id: 5, pinned: true });
  expect(old.sent[1].account).toBe(1);
  expect(old.sent[1].change).toEqual({ import_ids: [11, 12] });
});

test("an edit cannot replace the browser's pins if the initial layout failed", async () => {
  const d = dock(() => [4]);
  const result = await d.pins.edit({ project_id: 1, pinned: true });
  expect(result?.ok).toBe(false);
  expect(d.changes()).toEqual([]);
  d.pins.read(null, d.pins.epoch);
  expect(d.changes()).toEqual([{ import_ids: [4] }]);
});

test("an automatic import failure reports that the previous pins are still local", async () => {
  const d = dock(() => [3, 2]);
  d.pins.read(null, d.pins.epoch);
  d.sent[0].answer(failed("Offline"));
  await settled();
  expect(d.shown()).toEqual([3, 2]);
  expect(d.importErrors).toEqual(["Offline"]);
});

test("edits behind a failed import aren't sent, and the next edit offers the pins again", async () => {
  const d = dock(() => [3, 2]);
  d.pins.read(null, d.pins.epoch);
  const queued = d.pins.edit({ project_id: 1, pinned: true });
  expect(d.shown()).toEqual([1, 3, 2]);
  d.sent[0].answer(failed("Couldn't reach the server."));
  expect(await queued).toEqual({ ok: false, error: "Couldn't reach the server." });
  expect(d.importErrors).toEqual([]);
  expect(d.sent.length).toBe(1);
  expect(d.shown()).toEqual([3, 2]);

  const retry = d.pins.edit({ project_id: 1, pinned: true });
  expect(d.changes().slice(1)).toEqual([{ import_ids: [3, 2] }]);
  d.sent[1].answer(ok([3, 2]));
  await settled();
  expect(d.changes().slice(2)).toEqual([{ project_id: 1, pinned: true }]);
  d.sent[2].answer(ok([1, 3, 2]));
  expect(await retry).toEqual({ ok: true });
  expect(d.shown()).toEqual([1, 3, 2]);
});

test("a session change abandons edits, and nothing lands after the dock stops", async () => {
  const d = dock();
  d.pins.read([1], d.pins.epoch);
  const sentEdit = d.pins.edit({ project_id: 2, pinned: true });
  const waiting = d.pins.edit({ project_id: 3, pinned: true });
  d.signInAs("session:2");
  d.sent[0].answer(ok([2, 1]));
  expect(await sentEdit).toBeNull();
  expect(await waiting).toBeNull();
  expect(d.sent.length).toBe(1);
  expect(d.shown()).toEqual([1]);

  const s = dock();
  s.pins.read([1], s.pins.epoch);
  const edit = s.pins.edit({ project_id: 2, pinned: true });
  s.pins.stop();
  expect(await edit).toBeNull();
  const publishes = s.publishes();
  s.sent[0].answer(ok([2, 1]));
  await settled();
  expect(s.publishes()).toBe(publishes);
  expect(await s.pins.edit({ project_id: 3, pinned: true })).toBeNull();
  s.pins.read([4], s.pins.epoch);
  expect(s.sent.length).toBe(1);
  expect(s.publishes()).toBe(publishes);
});
