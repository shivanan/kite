import { expect, test } from "bun:test";
import { addMonths, bars, blocks, heading, move, range, times, touches, type Showing } from "./calendar-layout";

const event = (title: string, start: string, end: string): Showing =>
  ({ id: 1, key: "", calendars: [1], title, start, end, allDay: start.length === 10, place: "", answer: "", repeats: false, unsure: false, past: false, yours: true, waiting: false });
const at = (title: string, from: string, to: string) => event(title, `2026-12-29T${from}`, `2026-12-29T${to}`);

test("views cover whole weeks, whichever day they start on", () => {
  expect(range("week", "2026-12-29", 1)).toEqual(["2026-12-28", "2027-01-03"]);
  expect(range("week", "2026-12-27", 0)).toEqual(["2026-12-27", "2027-01-02"]);
  expect(range("month", "2026-02-10", 0)).toEqual(["2026-02-01", "2026-02-28"]);
  expect(range("month", "2026-12-29", 1)).toEqual(["2026-11-30", "2027-01-03"]);
  expect(range("year", "2026-12-29", 1)).toEqual(["2026-01-01", "2026-12-31"]);
});

test("moving on never skips a month", () => {
  expect(addMonths("2026-01-31", 1)).toBe("2026-02-28");
  expect(move("month", "2026-12-31", 2)).toBe("2027-02-28");
  expect(move("year", "2028-02-29", -1)).toBe("2027-02-28");
  // Clocks change on this one in New York.
  expect(move("day", "2027-03-14", 1)).toBe("2027-03-15");
});

test("headings and times are as short as they can be", () => {
  expect(heading("week", "2026-12-29", 1)).toBe("Dec 2026 – Jan 2027");
  expect(heading("week", "2026-12-01", 1)).toBe("Nov – Dec 2026");
  expect(heading("week", "2026-12-15", 1)).toBe("December 2026");
  expect(times(at("", "10:00", "11:30"))).toBe("10 – 11:30 AM");
  expect(times(at("", "11:30", "12:15"))).toBe("11:30 AM – 12:15 PM");
  expect(times(at("", "00:00", "00:00"))).toBe("12 AM");
});

test("something that ends at midnight stays on its own day", () => {
  expect(touches(event("", "2026-12-29T22:00", "2026-12-30T00:00"))).toEqual(["2026-12-29", "2026-12-29"]);
  expect(touches(event("", "2026-12-29T22:00", "2026-12-30T07:00"))).toEqual(["2026-12-29", "2026-12-30"]);
  expect(touches(event("", "2026-12-29", "2026-12-31"))).toEqual(["2026-12-29", "2026-12-30"]);
  expect(touches(event("", "2026-12-29T00:00", "2026-12-29T00:00"))).toEqual(["2026-12-29", "2026-12-29"]);
});

test("overlapping events share the width, and the others keep all of it", () => {
  const found = blocks([at("alone", "08:00", "09:00"), at("a", "10:00", "12:00"), at("b", "10:30", "11:00"), at("c", "10:45", "11:30"), at("after b", "11:30", "11:45"), at("next", "12:00", "13:00")], "2026-12-29");
  const thirds = (n: number) => Math.round(n * 3);
  expect(found.map((b) => [b.event.title, thirds(b.left), thirds(b.width)])).toEqual([["alone", 0, 3], ["a", 0, 1], ["b", 1, 1], ["c", 2, 1], ["after b", 1, 2], ["next", 0, 3]]);
  for (const a of found) for (const b of found) if (a !== b && a.from < b.to && b.from < a.to) expect(a.left + a.width <= b.left + 1e-9 || b.left + b.width <= a.left + 1e-9).toBe(true);
});

test("a night is drawn on both of its days, and short events can still be read", () => {
  const night = event("night", "2026-12-29T22:00", "2026-12-30T07:00");
  expect(blocks([night], "2026-12-29").map((b) => [b.from, b.to])).toEqual([[1320, 1440]]);
  expect(blocks([night], "2026-12-30").map((b) => [b.from, b.to])).toEqual([[0, 420]]);
  expect(blocks([at("late", "23:55", "23:59"), at("moment", "10:00", "10:00")], "2026-12-29").map((b) => [b.from, b.to])).toEqual([[600, 625], [1415, 1440]]);
  expect(blocks([event("two days", "2026-12-28T09:00", "2026-12-29T18:00")], "2026-12-29")).toEqual([]);
});

test("lines across days never cross", () => {
  const found = bars([event("trip", "2026-12-26", "2026-12-31"), event("day", "2026-12-28", "2026-12-29"), event("new year", "2027-01-01", "2027-01-05"), at("lunch", "12:00", "13:00"), event("gone", "2026-12-01", "2026-12-28")], "2026-12-28", 7);
  expect(found.map((b) => [b.event.title, b.at, b.days, b.line, b.before, b.after])).toEqual([
    ["trip", 0, 3, 0, true, false], ["day", 0, 1, 1, false, false], ["lunch", 1, 1, 1, false, false], ["new year", 4, 3, 0, false, true],
  ]);
});
