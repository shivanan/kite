/** Where things go on the calendar. Days are written `2026-12-29` and counted in UTC, so no day is ever 23 hours long. */

export interface Showing {
  id: number;
  key: string;
  /** The first is the one it is shown for. */
  calendars: number[];
  title: string;
  /** `2026-12-29T10:00`, or `2026-12-29` for whole days. The end is the first day after it. */
  start: string;
  end: string;
  allDay: boolean;
  place: string;
  answer: "yes" | "no" | "maybe" | "none" | "";
  repeats: boolean;
  /** Kite can't work out its other dates. */
  unsure: boolean;
  past: boolean;
  /** You may change it. */
  yours: boolean;
  /** Something you did to it hasn't reached Google. */
  waiting: boolean;
}

export type View = "day" | "week" | "month" | "year";

const utc = (day: string) => new Date(`${day}T00:00Z`);
const iso = (date: Date) => date.toISOString().slice(0, 10);
const two = (n: number) => String(n).padStart(2, "0");

export const today = (now = new Date()) => `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
export const addDays = (day: string, n: number) => iso(new Date(utc(day).getTime() + n * 864e5));
export const daysBetween = (a: string, b: string) => Math.round((utc(b).getTime() - utc(a).getTime()) / 864e5);
export const dayNumber = (day: string) => Number(day.slice(8));
export const monthOf = (day: string) => day.slice(0, 7);

/** The same day of another month, or its last one. */
export function addMonths(day: string, n: number) {
  const date = utc(day);
  const last = new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth() + n + 1, 0));
  return iso(new Date(Date.UTC(last.getUTCFullYear(), last.getUTCMonth(), Math.min(date.getUTCDate(), last.getUTCDate()))));
}

const format = (options: Intl.DateTimeFormatOptions) => {
  const formatter = new Intl.DateTimeFormat("en-US", { ...options, timeZone: "UTC" });
  return (day: string) => formatter.format(utc(day));
};
export const weekdayName = format({ weekday: "short" });
export const monthName = format({ month: "long" });
export const shortMonth = format({ month: "short" });
export const longDay = format({ weekday: "long", month: "long", day: "numeric", year: "numeric" });

/** The first day of its week. 0 is Sunday. */
export const weekOf = (day: string, starts: number) => addDays(day, -((utc(day).getUTCDay() - starts + 7) % 7));

/** The days a view shows, from the first up to and including the last. */
export function range(view: View, at: string, starts: number): [string, string] {
  if (view === "day") return [at, at];
  if (view === "week") return [weekOf(at, starts), addDays(weekOf(at, starts), 6)];
  if (view === "year") return [`${at.slice(0, 4)}-01-01`, `${at.slice(0, 4)}-12-31`];
  const first = `${monthOf(at)}-01`;
  return [weekOf(first, starts), addDays(weekOf(addDays(addMonths(first, 1), -1), starts), 6)];
}

export const move = (view: View, at: string, step: number) =>
  view === "day" ? addDays(at, step) : view === "week" ? addDays(at, step * 7) : addMonths(at, step * (view === "month" ? 1 : 12));

export function heading(view: View, at: string, starts: number) {
  if (view === "day") return longDay(at);
  if (view === "year") return at.slice(0, 4);
  if (view === "month") return `${monthName(at)} ${at.slice(0, 4)}`;
  const [a, b] = range("week", at, starts);
  if (monthOf(a) === monthOf(b)) return `${monthName(a)} ${a.slice(0, 4)}`;
  return `${shortMonth(a)}${a.slice(0, 4) === b.slice(0, 4) ? "" : ` ${a.slice(0, 4)}`} – ${shortMonth(b)} ${b.slice(0, 4)}`;
}

/** `10 AM`, `10:30 AM` */
export function clock(time: string) {
  const [hours, minutes] = time.slice(-5).split(":").map(Number);
  return `${hours % 12 || 12}${minutes ? `:${two(minutes)}` : ""} ${hours < 12 ? "AM" : "PM"}`;
}

/** `10 – 11:30 AM` */
export function times({ start, end }: Pick<Showing, "start" | "end">) {
  const [a, b] = [clock(start), clock(end)];
  if (start === end) return a;
  return `${a.slice(-2) === b.slice(-2) ? a.slice(0, -3) : a} – ${b}`;
}

/** The first and last day it touches. Ending at midnight isn't the next day. */
export function touches({ start, end, allDay }: Pick<Showing, "start" | "end" | "allDay">): [string, string] {
  const first = start.slice(0, 10);
  const last = allDay || (end.endsWith("T00:00") && end > start) ? addDays(end.slice(0, 10), -1) : end.slice(0, 10);
  return [first, last < first ? first : last];
}

/** Whether it goes above the hours: whole days, and anything of a day or longer. */
export const isLong = (e: Showing) => e.allDay || Date.parse(`${e.end}Z`) - Date.parse(`${e.start}Z`) >= 864e5;

const minutes = (time: string) => Number(time.slice(11, 13)) * 60 + Number(time.slice(14, 16));

export interface Block {
  event: Showing;
  /** Minutes from midnight. */
  from: number;
  to: number;
  /** Parts of the width of the day. */
  left: number;
  width: number;
}

/** So that even a short one has room for its name. */
const SHORTEST = 25;

/** The events of one day beside each other where they overlap, each as wide as there is room for. */
export function blocks(events: Showing[], day: string): Block[] {
  const all = events.filter((e) => !isLong(e) && touches(e)[0] <= day && touches(e)[1] >= day).map((event) => {
    const from = event.start.slice(0, 10) < day ? 0 : minutes(event.start);
    const to = event.end.slice(0, 10) > day ? 1440 : minutes(event.end);
    return { event, from: Math.min(from, 1440 - SHORTEST), to: Math.min(1440, Math.max(to, from + SHORTEST)), left: 0, width: 1 };
  }).sort((a, b) => a.from - b.from || b.to - a.to);
  let group: Block[] = [];
  let ends = 0;
  const place = () => {
    const columns: Block[][] = [];
    for (const block of group) {
      let at = columns.findIndex((column) => column[column.length - 1].to <= block.from);
      if (at < 0) at = columns.push([]) - 1;
      columns[at].push(block);
      block.left = at;
    }
    for (const block of group) {
      const free = columns.findIndex((column, i) => i > block.left && column.some((other) => other.from < block.to && other.to > block.from));
      block.width = ((free < 0 ? columns.length : free) - block.left) / columns.length;
      block.left /= columns.length;
    }
    group = [];
  };
  for (const block of all) {
    if (block.from >= ends) place();
    group.push(block);
    ends = Math.max(group.length > 1 ? ends : 0, block.to);
  }
  place();
  return all;
}

export interface Bar {
  event: Showing;
  /** Which of the days shown it starts on, how many it covers, and which line it is on. */
  at: number;
  days: number;
  line: number;
  /** It began before the first day, or goes on after the last. */
  before: boolean;
  after: boolean;
}

/** Events as lines across a row of days, each on the first line with room. */
export function bars(events: Showing[], first: string, count: number): Bar[] {
  const last = addDays(first, count - 1);
  const lines: number[] = [];
  return events.map((event) => ({ event, days: touches(event) }))
    .filter(({ days: [a, b] }) => a <= last && b >= first)
    .map(({ event, days: [a, b] }) => {
      const at = Math.max(0, daysBetween(first, a));
      return { event, at, days: Math.min(count - 1, daysBetween(first, b)) - at + 1, line: 0, before: a < first, after: b > last };
    })
    .sort((a, b) => a.at - b.at || Number(isLong(b.event)) - Number(isLong(a.event)) || b.days - a.days || (a.event.start < b.event.start ? -1 : 1))
    .map((bar) => {
      const free = lines.findIndex((until) => until <= bar.at);
      bar.line = free < 0 ? lines.length : free;
      lines[bar.line] = bar.at + bar.days;
      return bar;
    });
}

/** The day weeks start on where you live, unless you chose another. */
export function usualStart() {
  type Week = { firstDay: number };
  try {
    const locale = new Intl.Locale(navigator.language) as Intl.Locale & { getWeekInfo?: () => Week; weekInfo?: Week };
    return ((locale.getWeekInfo?.() ?? locale.weekInfo)?.firstDay ?? 7) % 7;
  } catch {
    return 0;
  }
}
