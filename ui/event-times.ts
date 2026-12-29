/** Moving events by the clock, and the ways they can repeat. Times are as in `Showing`: your own clock, with the end just after it. */
import { addDays, daysBetween } from "./calendar-layout";

export interface Span {
  start: string;
  end: string;
}

const DAY = 1440;
const NTH = ["first", "second", "third", "fourth"];
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

export const isDay = (time: string) => time.length === 10;

/** Moves a time by the clock, so an hour stays an hour even when clocks change. */
export const later = (time: string, minutes: number) =>
  isDay(time) ? addDays(time, Math.round(minutes / DAY)) : new Date(Date.parse(`${time}Z`) + minutes * 60_000).toISOString().slice(0, 16);

/** `clock` is in minutes since midnight. */
export const timeOn = (day: string, clock: number) => later(`${day}T00:00`, clock);
const clockOf = (time: string) => Number(time.slice(11, 13)) * 60 + Number(time.slice(14, 16));

/** In minutes. */
export const length = ({ start, end }: Span) => (isDay(start) ? daysBetween(start, end) * DAY : (Date.parse(`${end}Z`) - Date.parse(`${start}Z`)) / 60_000);

/** Another start, and still as long. */
export const startAt = (span: Span, start: string): Span => ({ start, end: later(start, length(span)) });

/** Moves it by some minutes, to the nearest quarter of an hour. Whole days move by days. */
export function moveBy(span: Span, minutes: number): Span {
  if (isDay(span.start)) return startAt(span, later(span.start, minutes));
  const days = Math.round(minutes / DAY) * DAY === minutes;
  if (days) return startAt(span, later(span.start, minutes));
  const midnight = `${span.start.slice(0, 10)}T00:00`;
  return startAt(span, later(midnight, Math.round((clockOf(span.start) + minutes) / 15) * 15));
}

/** Another end, a quarter of an hour after the start at least. */
export function stretchTo(span: Span, end: string): Span {
  const least = later(span.start, 15);
  return { start: span.start, end: end > least ? end : least };
}

export function asDays({ start, end }: Span): Span {
  if (isDay(start)) return { start, end };
  const first = start.slice(0, 10);
  const last = end.endsWith("T00:00") && end > start ? addDays(end.slice(0, 10), -1) : end.slice(0, 10);
  return { start: first, end: addDays(last < first ? first : last, 1) };
}

/** At `clock`, for an hour. */
export const asHours = ({ start, end }: Span, clock = 540): Span => (isDay(start) ? { start: timeOn(start, clock), end: timeOn(start, clock + 60) } : { start, end });

// Repeating

export interface Repeat {
  name: string;
  /** Without its last day. */
  rule: string;
}

const parts = (rule: string) => rule.split(";").filter(Boolean);
const without = (rule: string, name: string) => parts(rule).filter((p) => !p.startsWith(`${name}=`)).join(";");

/** The day after which it stops, if there is one. */
export function lastDay(rule: string) {
  const until = parts(rule).find((p) => p.startsWith("UNTIL="))?.slice(6);
  if (!until) return "";
  const [y, m, d] = [until.slice(0, 4), until.slice(4, 6), until.slice(6, 8)];
  if (!until.endsWith("Z")) return `${y}-${m}-${d}`;
  const at = new Date(`${y}-${m}-${d}T${until.slice(9, 11)}:${until.slice(11, 13)}:${until.slice(13, 15)}Z`);
  return `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
}

/** A rule that stops after a day, or goes on forever if that is empty. */
export function until(rule: string, day: string) {
  if (!rule || lastDay(rule) === day) return rule;
  const open = without(rule, "UNTIL");
  // It can't stop after some times and on a day too.
  return day ? `${without(open, "COUNT")};UNTIL=${day.replaceAll("-", "")}` : open;
}

/** The usual ways something on this day can repeat. `now` is how it does so far, `words` says that, and `was` is the day it was on. */
export function repeats(day: string, now = "", words = "", was = day): Repeat[] {
  const [date, before] = [day, was].map((d) => new Date(`${d}T00:00Z`));
  const [weekday, nth] = [date.getUTCDay(), Math.ceil(date.getUTCDate() / 7)];
  const short = DAYS[weekday].slice(0, 2).toUpperCase();
  const all: Repeat[] = [
    { name: "Doesn't repeat", rule: "" },
    { name: "Every day", rule: "FREQ=DAILY" },
    { name: "Every weekday", rule: "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR" },
    { name: "Every week", rule: "FREQ=WEEKLY" },
    { name: "Every 2 weeks", rule: "FREQ=WEEKLY;INTERVAL=2" },
    { name: "Every month", rule: "FREQ=MONTHLY" },
    nth > 4 ? { name: `Every month on the last ${DAYS[weekday]}`, rule: `FREQ=MONTHLY;BYDAY=-1${short}` } : { name: `Every month on the ${NTH[nth - 1]} ${DAYS[weekday]}`, rule: `FREQ=MONTHLY;BYDAY=${nth}${short}` },
    { name: "Every year", rule: "FREQ=YEARLY" },
  ];
  const usual = day === was ? all : repeats(was);
  const old = DAYS[before.getUTCDay()].slice(0, 2).toUpperCase();
  // Google writes the same thing in more words.
  const plain = (rule: string) => {
    let left = without(without(rule, "UNTIL"), "WKST").replace(";INTERVAL=1", "");
    if (left.startsWith("FREQ=WEEKLY")) left = left.replace(new RegExp(`;BYDAY=${old}$`), "").replace(new RegExp(`;BYDAY=${old};`), ";");
    if (left.startsWith("FREQ=MONTHLY")) left = left.replace(new RegExp(`;BYMONTHDAY=${before.getUTCDate()}$`), "");
    return parts(left).sort().join(";");
  };
  const base = without(now, "UNTIL");
  const same = usual.findIndex((r) => plain(r.rule) === plain(now));
  // The day of the month moves along with the event. A day of the week does so by itself.
  if (same >= 0 && (day === was || !base.startsWith("FREQ=MONTHLY"))) all[same].rule = base;
  else if (same < 0) all.splice(1, 0, { name: words || "As it is now", rule: base });
  return all;
}
