import { afterEach, beforeEach, expect, test } from "bun:test";
import { loadHideBlocked, onHideBlocked, saveHideBlocked } from "../src/lib/inbox/store";
import { setReadModelAccount } from "../src/lib/sync/account";

const saved = { window: globalThis.window, localStorage: globalThis.localStorage };

beforeEach(() => {
  const items = new Map<string, string>();
  Object.assign(globalThis, {
    window: new EventTarget(),
    localStorage: {
      getItem: (key: string) => items.get(key) ?? null,
      setItem: (key: string, value: string) => void items.set(key, value),
    },
  });
});

afterEach(() => {
  setReadModelAccount(undefined);
  Object.assign(globalThis, saved);
});

test("hide blocked is off until chosen and kept for each account", () => {
  setReadModelAccount(1);
  expect(loadHideBlocked()).toBe(false);
  saveHideBlocked(true);
  expect(loadHideBlocked()).toBe(true);
  setReadModelAccount(2);
  expect(loadHideBlocked()).toBe(false);
  setReadModelAccount(1);
  expect(loadHideBlocked()).toBe(true);
  saveHideBlocked(false);
  expect(loadHideBlocked()).toBe(false);
});

test("a change reaches listeners in this tab and from another one", () => {
  setReadModelAccount(1);
  const heard: boolean[] = [];
  const stop = onHideBlocked((on) => heard.push(on));
  const storage = (key: string) => window.dispatchEvent(Object.assign(new Event("storage"), { key }));
  saveHideBlocked(true);
  storage("lific_inbox_hide_blocked:private:1:");
  storage("lific_inbox_hide_blocked:private:2:");
  expect(heard).toEqual([true, true]);
  stop();
  saveHideBlocked(false);
  expect(heard).toHaveLength(2);
});

test("a full or disabled storage still switches the open page", () => {
  globalThis.localStorage.setItem = () => { throw new Error("full"); };
  const heard: boolean[] = [];
  const stop = onHideBlocked((on) => heard.push(on));
  saveHideBlocked(true);
  stop();
  expect(heard).toEqual([true]);
});
