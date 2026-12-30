import { expect, test } from "bun:test";

// The module looks its places up as it loads.
(globalThis as { document?: unknown }).document ??= { getElementById: () => null };
const { soon, when } = await import("./agenda");
type Coming = Parameters<typeof when>[0];

const event = (start: string, end: string) => ({ start, end, allDay: start.length === 10 }) as Coming;
const day = "2026-12-30";

test("says when, for today alone", () => {
  expect(when(event("2026-12-30T10:00", "2026-12-30T11:30"), day)).toBe("10 – 11:30 AM");
  expect(when(event("2026-12-30", "2026-12-31"), day)).toBe("All day");
  expect(when(event("2026-12-29T22:00", "2026-12-30T07:00"), day)).toBe("Until 7 AM");
  expect(when(event("2026-12-30T22:00", "2026-12-31T07:00"), day)).toBe("10 PM – 7 AM");
  expect(when(event("2026-12-29T09:00", "2026-12-31T17:00"), day)).toBe("All day");
  expect(when(event("2026-12-30T09:00", "2027-01-01T17:00"), day)).toBe("From 9 AM");
});

test("says how close it is only within the hour", () => {
  const now = new Date(2026, 11, 30, 9, 47, 30);
  const at = (start: string) => soon(event(start, "2026-12-30T12:00"), now);
  expect(["2026-12-30T09:30", "2026-12-30T09:48", "2026-12-30T10:00", "2026-12-30T11:00"].map(at)).toEqual(["Now", "In 1 min", "In 13 min", ""]);
  expect(soon(event("2026-12-30", "2026-12-31"), now)).toBe("");
});
