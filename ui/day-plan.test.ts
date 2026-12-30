import { expect, test } from "bun:test";

// The modules look their places up as they load.
(globalThis as { document?: unknown }).document ??= { getElementById: () => null };
const { gaps, long, planOf, waysToFit } = await import("./day-plan");
type Planned = Parameters<typeof planOf>[0][number];

const at = (time: string) => (time.length === 5 ? `2026-12-30T${time}` : time);
const span = (start: string, end: string) => ({ start: at(start), end: at(end) });
const event = (title: string, start: string, end: string, block = false) => ({ title, ...span(start, end), allDay: at(start).length === 10, block }) as Planned;
const block = (start: string, end: string) => event("Blocked time", start, end, true);
const short = (spans: { start: string; end: string }[]) => spans.map((s) => `${s.start.slice(11)}-${s.end.slice(11)}`);
const early = at("06:00");

test("finds what is free between the first meeting and the last", () => {
  const plan = planOf([event("c", "15:00", "16:00"), event("a", "09:30", "10:00"), event("b", "11:00", "12:30"), event("inside b", "11:30", "12:00")], early);
  expect(plan.between).toEqual(span("09:30", "16:00"));
  expect(short(plan.free)).toEqual(["10:00-11:00", "12:30-15:00"]);
  expect(plan.free.map(long)).toEqual(["1 h", "2 h 30 min"]);
});

test("the last meeting to end isn't always the last to start", () => {
  expect(planOf([event("long", "09:00", "17:00"), event("short", "10:00", "11:00")], early)).toEqual({ between: span("09:00", "17:00"), free: [], blocked: [] });
});

test("offers only what is still ahead, from the next quarter of an hour", () => {
  const day = [event("a", "09:00", "10:00"), event("b", "12:00", "13:00"), event("c", "14:00", "15:00")];
  expect(short(planOf(day, at("10:07")).free)).toEqual(["10:15-12:00", "13:00-14:00"]);
  expect(short(planOf(day, at("11:50")).free)).toEqual(["13:00-14:00"]);
  expect(short(planOf(day, at("13:46")).free)).toEqual([]);
  expect(planOf(day, at("23:59")).free).toEqual([]);
  expect(planOf(day, at("23:59")).between).toEqual(span("09:00", "15:00"));
});

test("leaves out whole days, notes without a length and gaps too short to use", () => {
  const plan = planOf([event("trip", "2026-12-30", "2026-12-31"), event("note", "08:00", "08:00"), event("a", "09:00", "10:00"), event("b", "10:10", "11:00")], early);
  expect([plan.between, plan.free]).toEqual([span("09:00", "11:00"), []]);
  expect(planOf([], early)).toEqual({ between: null, free: [], blocked: [] });
});

test("what runs over from yesterday takes time but isn't the first meeting", () => {
  const plan = planOf([event("night", "2026-12-29T22:00", "09:30"), event("a", "09:00", "10:00"), event("late", "23:00", "2026-12-31T01:00")], early);
  expect(plan.between).toEqual(span("09:00", "2026-12-31T01:00"));
  expect(short(plan.free)).toEqual(["10:00-23:00"]);
});

test("blocked time isn't free, and isn't a meeting", () => {
  const plan = planOf([block("07:00", "08:00"), event("a", "09:00", "10:00"), block("10:00", "11:00"), event("b", "12:00", "13:00"), block("18:00", "19:00")], early);
  expect(plan.between).toEqual(span("09:00", "13:00"));
  expect(short(plan.free)).toEqual(["11:00-12:00"]);
  expect(plan.blocked.map((b) => b.over.length)).toEqual([0, 0, 0]);
});

test("a meeting in blocked time is a conflict until it is over", () => {
  const day = [event("a", "09:00", "10:00"), block("10:00", "12:00"), event("new", "10:30", "11:00"), event("touching", "12:00", "13:00")];
  const over = (now: string) => planOf(day, at(now)).blocked.map((b) => b.over.map((o) => o.title));
  expect(over("09:00")).toEqual([["new"]]);
  expect(over("11:00")).toEqual([[]]);
  expect(over("12:00")).toEqual([]);
});

test("offers to split, shorten, move or remove blocked time", () => {
  const ways = (day: Planned[]) => {
    const plan = planOf(day, early);
    return waysToFit(plan.blocked[0], plan.free).map((w) => `${w.name} = ${short(w.to)}`);
  };
  const [first, last] = [event("a", "09:00", "10:00"), event("z", "16:00", "17:00")];
  expect(ways([first, block("10:00", "12:00"), event("new", "10:30", "11:00"), last])).toEqual([
    "Split it: 10 – 10:30 AM and 11 AM – 12 PM = 10:00-10:30,11:00-12:00",
    "Keep only 11 AM – 12 PM = 11:00-12:00",
    "Move it to 12 – 2 PM = 12:00-14:00",
    "Remove it = ",
  ]);
  expect(ways([first, block("10:00", "12:00"), event("new", "11:00", "16:00"), last])).toEqual(["Shorten it: 10 – 11 AM = 10:00-11:00", "Remove it = "]);
  expect(ways([first, block("14:00", "16:00"), event("new", "14:00", "16:00"), last])).toEqual(["Move it to 10 AM – 12 PM = 10:00-12:00", "Remove it = "]);
});

test("gaps keep to their edges", () => {
  expect(short(gaps(span("10:00", "12:00"), [span("09:00", "10:30"), span("11:30", "13:00")]))).toEqual(["10:30-11:30"]);
  expect(gaps(span("10:00", "12:00"), [span("09:00", "13:00")])).toEqual([]);
});
