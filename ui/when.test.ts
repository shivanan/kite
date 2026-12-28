import { expect, test } from "bun:test";
import { describeWhen, parseWhen, usualTimes } from "./when";

// Monday 28 December 2026, 10:20.
const now = new Date(2026, 11, 28, 10, 20);
const show = (d: Date | null) => d && `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()} ${d.getHours()}:${String(d.getMinutes()).padStart(2, "0")}`;

test("times people type", () => {
  const cases: Record<string, string | null> = {
    "3pm friday": "2027-1-1 15:00",
    "Friday 3pm": "2027-1-1 15:00",
    "fri at 15": "2027-1-1 15:00",
    "friday 9:30": "2027-1-1 9:30",
    tomorrow: "2026-12-29 8:00",
    "tomorrow evening": "2026-12-29 18:00",
    "tomorrow 12am": "2026-12-29 0:00",
    "12pm": "2026-12-28 12:00",
    "9am": "2026-12-29 9:00",
    "at 16": "2026-12-28 16:00",
    tonight: "2026-12-28 18:00",
    "8:30pm tonight": "2026-12-28 20:30",
    monday: "2027-1-4 8:00",
    "monday 5pm": "2026-12-28 17:00",
    "monday 9am": "2027-1-4 9:00",
    "next monday 5pm": "2027-1-4 17:00",
    "next week": "2027-1-4 8:00",
    weekend: "2027-1-2 8:00",
    "in 2 hours": "2026-12-28 12:20",
    "2h": "2026-12-28 12:20",
    "an hour": "2026-12-28 11:20",
    "45 min": "2026-12-28 11:05",
    "3 days": "2026-12-31 8:00",
    "in 2 weeks 2pm": "2027-1-11 14:00",
    "a month": "2027-1-28 8:00",
    "5 jan": "2027-1-5 8:00",
    "Jan 5th, 2pm": "2027-1-5 14:00",
    "december 1": "2027-12-1 8:00",
    "2027-02-03 07:15": "2027-2-3 7:15",
    // Not understood, impossible, or already gone.
    "": null,
    friyay: null,
    "31 feb": null,
    "25:00": null,
    "13pm": null,
    "today 9am": null,
    "2020-01-01": null,
    "0 days": null,
    "3": null,
    "2 hours friday": null,
  };
  for (const [typed, expected] of Object.entries(cases)) expect([typed, show(parseWhen(typed, now))]).toEqual([typed, expected]);
});

test("a month never skips a short one", () => {
  expect(show(parseWhen("1 month", new Date(2027, 0, 31, 9)))).toBe("2027-2-28 8:00");
});

test("the usual times are always ahead", () => {
  for (let hour = 0; hour < 24 * 8; hour++) {
    const at = new Date(2026, 11, 28, hour, 59, 59);
    const times = usualTimes(at);
    for (const [, time] of times) expect(time.getTime()).toBeGreaterThan(at.getTime());
  }
  expect(usualTimes(now).map(([name, time]) => `${name} ${show(time)}`)).toEqual(["Later today 2026-12-28 13:00", "This evening 2026-12-28 18:00",
    "Tomorrow 2026-12-29 8:00", "This weekend 2027-1-2 8:00", "Next week 2027-1-4 8:00", "In a month 2027-1-28 8:00"]);
  expect(describeWhen(new Date(2026, 11, 29, 8).getTime(), now)).toStartWith("tomorrow ");
});
