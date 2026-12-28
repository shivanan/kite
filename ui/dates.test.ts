import { expect, test } from "bun:test";
import { heading, headingAhead, rowTime } from "./dates";

const now = new Date(2026, 11, 28, 16, 0);
const at = (...parts: [number, number, number, number?, number?]) => new Date(...parts).getTime();

test("times are short when they are close", () => {
  expect(rowTime(at(2026, 11, 28, 10, 3), now)).toBe("10:03 AM");
  expect(rowTime(at(2026, 11, 27, 23, 59), now)).toBe("Yesterday");
  expect(rowTime(at(2026, 2, 3), now)).toBe("Mar 3");
  expect(rowTime(at(2025, 2, 3), now)).toBe("Mar 3, 2025");
  expect(rowTime(at(2025, 11, 31), new Date(2026, 0, 1, 9))).toBe("Yesterday");
});

test("headings follow the design", () => {
  const days = [[2026, 11, 28], [2026, 11, 27], [2026, 10, 30], [2026, 9, 1], [2026, 8, 30], [2026, 0, 1], [2025, 11, 31]] as [number, number, number][];
  expect(days.map((d) => heading(at(...d), now))).toEqual(["Today", "December", "November", "October", "Earlier this year", "Earlier this year", "2025"]);
  expect(heading(at(2025, 11, 31), new Date(2026, 0, 1, 9))).toBe("2025");
});

test("snoozed mail is listed by when it comes back", () => {
  const days = [[2026, 11, 28, 9], [2026, 11, 28, 20], [2026, 11, 29, 8], [2026, 11, 31, 8], [2027, 0, 4, 8]] as [number, number, number, number][];
  expect(days.map((d) => headingAhead(at(...d), now))).toEqual(["Today", "Today", "Tomorrow", "December", "January 2027"]);
});
