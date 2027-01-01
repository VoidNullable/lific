import { afterEach, beforeEach, describe, expect, setSystemTime, test } from "bun:test";
import { formatRelative, shortSpan } from "../src/lib/format";
import { ageLabel, stampMs } from "../src/lib/issues/importance";

const MIN = 60_000;
const HOUR = 60 * MIN;
const NOW = Date.UTC(2026, 11, 30, 12);
const stamp = (ago: number) => new Date(NOW - ago).toISOString().replace("T", " ").slice(0, 19);

describe("times under a day old", () => {
  beforeEach(() => void setSystemTime(new Date(NOW)));
  afterEach(() => void setSystemTime());

  test("a span reads in compact minutes or hours", () => {
    expect([0, MIN, 4 * MIN, 59 * MIN, HOUR, 23.9 * HOUR].map(shortSpan)).toEqual([
      "1m", "1m", "4m", "59m", "1h", "23h",
    ]);
  });

  test("a relative timestamp stays compact under a day", () => {
    const relative = (ago: number) => formatRelative(stamp(ago).replace(" ", "T"));
    expect(relative(20_000)).toBe("just now");
    expect(relative(4 * MIN)).toBe("4m ago");
    expect(relative(HOUR)).toBe("1h ago");
    expect(relative(25 * HOUR)).toBe("1d ago");
  });

  test("an issue's age never says only today", () => {
    expect(ageLabel(new Date(NOW - 4 * MIN).toISOString(), NOW)).toBe("4m");
    expect(ageLabel(stamp(4 * MIN), NOW)).toBe("4m");
    expect(ageLabel(stamp(23 * HOUR), NOW)).toBe("23h");
    expect(ageLabel(stamp(24 * HOUR), NOW)).toBe("1d");
    expect(ageLabel(stamp(12 * 24 * HOUR), NOW)).toBe("12d");
    expect(ageLabel(stamp(90 * 24 * HOUR), NOW)).toBe("3mo");
  });

  test("sub-day timestamps sort newest first by exact time", () => {
    const older = stamp(5 * HOUR);
    const newer = stamp(4 * MIN);
    expect(stampMs(newer)).toBeGreaterThan(stampMs(older));
  });
});
