import { expect, test } from "bun:test";
import { asDays, asHours, lastDay, moveBy, repeats, startAt, stretchTo, until } from "./event-times";

const at = (start: string, end: string) => ({ start: `2026-12-29T${start}`, end: `2026-12-29T${end}` });

test("moving keeps the length and lands on a quarter of an hour", () => {
  expect(moveBy(at("10:00", "10:50"), 67)).toEqual(at("11:00", "11:50"));
  expect(moveBy(at("10:05", "11:00"), 60)).toEqual(at("11:00", "11:55"));
  expect(moveBy(at("10:05", "11:00"), 1440)).toEqual({ start: "2026-12-30T10:05", end: "2026-12-30T11:00" });
  expect(moveBy(at("23:00", "23:30"), 60)).toEqual({ start: "2026-12-30T00:00", end: "2026-12-30T00:30" });
  expect(moveBy({ start: "2026-12-29", end: "2027-01-01" }, 2 * 1440)).toEqual({ start: "2026-12-31", end: "2027-01-03" });
  expect(startAt(at("10:00", "12:00"), "2026-12-31T23:00").end).toBe("2027-01-01T01:00");
});

test("stretching never ends before it starts", () => {
  expect(stretchTo(at("10:00", "11:00"), "2026-12-29T12:30").end).toBe("2026-12-29T12:30");
  expect(stretchTo(at("10:00", "11:00"), "2026-12-29T09:00").end).toBe("2026-12-29T10:15");
});

test("hours turn into whole days and back", () => {
  expect(asDays(at("10:00", "11:00"))).toEqual({ start: "2026-12-29", end: "2026-12-30" });
  expect(asDays({ start: "2026-12-29T22:00", end: "2026-12-30T00:00" })).toEqual({ start: "2026-12-29", end: "2026-12-30" });
  expect(asDays({ start: "2026-12-29T22:00", end: "2026-12-30T07:00" })).toEqual({ start: "2026-12-29", end: "2026-12-31" });
  expect(asHours({ start: "2026-12-29", end: "2026-12-31" })).toEqual(at("09:00", "10:00"));
});

test("the ways to repeat fit the day, and know Google's words for the same", () => {
  const names = (day: string) => repeats(day).map((r) => r.name);
  expect(names("2026-12-08")).toContain("Every month on the second Tuesday");
  expect(names("2026-12-29")).toContain("Every month on the last Tuesday");
  const known = (rule: string) => repeats("2026-12-29", rule, "words").filter((r) => r.rule === rule || r.name === "words").map((r) => r.name);
  expect(known("FREQ=WEEKLY;BYDAY=TU")).toEqual(["Every week"]);
  expect(known("FREQ=WEEKLY;WKST=SU;INTERVAL=2;BYDAY=TU")).toEqual(["Every 2 weeks"]);
  expect(known("FREQ=MONTHLY;BYMONTHDAY=29")).toEqual(["Every month"]);
  expect(known("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")).toEqual(["Every weekday"]);
  expect(known("FREQ=WEEKLY;BYDAY=MO,WE")).toEqual(["words"]);
  expect(known("FREQ=DAILY;COUNT=5")).toEqual(["words"]);
  // Moving it to a Wednesday keeps each choice in its place.
  const moved = (rule: string) => repeats("2026-12-30", rule, "words", "2026-12-29");
  expect(moved("FREQ=WEEKLY;BYDAY=TU")[3]).toEqual({ name: "Every week", rule: "FREQ=WEEKLY;BYDAY=TU" });
  expect(moved("FREQ=MONTHLY;BYDAY=-1TU")[6]).toEqual({ name: "Every month on the last Wednesday", rule: "FREQ=MONTHLY;BYDAY=-1WE" });
  expect(moved("FREQ=WEEKLY;BYDAY=MO,WE")[1]).toEqual({ name: "words", rule: "FREQ=WEEKLY;BYDAY=MO,WE" });
  // Nothing chosen, nothing changed.
  const google = "FREQ=WEEKLY;UNTIL=20270301T155959Z;BYDAY=TU";
  expect(repeats("2026-12-29", google)[3].rule).toBe("FREQ=WEEKLY;BYDAY=TU");
});

test("the last day comes off and goes on", () => {
  expect(lastDay("FREQ=DAILY;UNTIL=20270301")).toBe("2027-03-01");
  expect(until("FREQ=DAILY", "2027-03-01")).toBe("FREQ=DAILY;UNTIL=20270301");
  expect(until("FREQ=DAILY;COUNT=3", "2027-03-01")).toBe("FREQ=DAILY;UNTIL=20270301");
  expect(until("FREQ=DAILY;UNTIL=20270301", "")).toBe("FREQ=DAILY");
  expect(until("", "2027-03-01")).toBe("");
});
