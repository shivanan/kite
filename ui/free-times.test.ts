import { expect, test } from "bun:test";
import { inWords, join } from "./free-times";

const words = (cells: string[], zone = "Asia/Kolkata") => inWords(join(cells), zone);

test("cells next to each other become one time", () => {
  expect(join(["2027-01-04T10:30", "2027-01-04T10:00", "2027-01-04T14:00", "2027-01-05T10:00"])).toEqual([
    { start: "2027-01-04T10:00", end: "2027-01-04T11:00" },
    { start: "2027-01-04T14:00", end: "2027-01-04T14:30" },
    { start: "2027-01-05T10:00", end: "2027-01-05T10:30" },
  ]);
});

test("one line for each day, then the time zone", () => {
  expect(words([])).toEqual([]);
  expect(words(["2027-01-05T15:00", "2027-01-04T10:00", "2027-01-04T10:30", "2027-01-04T11:30"])).toEqual([
    "Mon, Jan 4: 10 – 11 AM, 11:30 AM – 12 PM", "Tue, Jan 5: 3 – 3:30 PM", "Times are in Kolkata time (GMT+5:30).",
  ]);
  expect(words(["2027-01-04T10:00"], "UTC").at(-1)).toBe("Times are in UTC (GMT).");
  expect(inWords(join(["2027-01-04T10:00"]), "UTC", () => "GMT+0").at(-1)).toBe("Times are in UTC (GMT).");
});

test("when the clocks change in between, every day says its own", () => {
  expect(words(["2027-03-13T10:00", "2027-03-15T10:00"], "America/New_York")).toEqual([
    "Sat, Mar 13: 10 – 10:30 AM (GMT-5)", "Mon, Mar 15: 10 – 10:30 AM (GMT-4)", "Times are in New York time.",
  ]);
});
