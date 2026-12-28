/** Turns "3pm friday" into a time, and times into words. */

const DAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
const MONTHS = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const PARTS: Record<string, number> = { morning: 8, noon: 12, midday: 12, afternoon: 13, evening: 18, tonight: 18 };
/** When only a day is given. */
const START = 8;

const startsOne = (names: string[], text: string) => (text.length >= 3 ? names.findIndex((n) => n.startsWith(text) || (text === "tues" && n === "tuesday")) : -1);

function on(now: Date, days: number, hours = START, minutes = 0) {
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, hours, minutes);
}

/** `null` if it can't be understood or has already passed. */
export function parseWhen(typed: string, now = new Date()): Date | null {
  let text = ` ${typed.toLowerCase().replace(/[,.]/g, " ")} `;
  let time: [number, number] | null = null;
  const take = (pattern: RegExp) => {
    const match = pattern.exec(text);
    if (match) text = text.replace(match[0], " ");
    return match;
  };

  const length = take(/ (?:in )?(\d+|an?) ?(minutes?|mins?|hours?|hrs?|h) /);
  if (length) {
    const minutes = (/^a/.test(length[1]) ? 1 : Number(length[1])) * (length[2].startsWith("m") ? 1 : 60);
    return text.trim() || !minutes ? null : new Date(Math.floor(now.getTime() / 60_000 + minutes) * 60_000);
  }

  const clock = take(/ (?:at )?(\d{1,2})(?::(\d\d))? ?(am|pm) /) ?? take(/ (?:at )?(\d{1,2}):(\d\d) /) ?? take(/ at (\d{1,2}) /);
  if (clock) {
    let hours = Number(clock[1]);
    if (clock[3]) {
      if (hours < 1 || hours > 12) return null;
      hours = (hours % 12) + (clock[3] === "pm" ? 12 : 0);
    }
    time = [hours, Number(clock[2] ?? 0)];
    if (time[0] > 23 || time[1] > 59) return null;
  }
  const part = take(/ (?:in the |this )?(morning|noon|midday|afternoon|evening|tonight) /);
  if (part) {
    // "8 tonight" and "9:30 in the morning" keep their own time.
    time ??= [PARTS[part[1]], 0];
    if (part[1] === "tonight" && !text.trim()) text = " today ";
  }

  const [hours, minutes] = time ?? [START, 0];
  const day = (days: number) => on(now, days, hours, minutes);
  const words = text.trim().split(/\s+/).filter((w) => w && w !== "on" && w !== "the");
  const rest = words.join(" ");
  const after = (date: Date | null) => (date && date > now ? date : null);

  if (!rest) {
    if (!time) return null;
    return day(0) > now ? day(0) : day(1);
  }
  if (rest === "today") return after(day(0));
  if (["tomorrow", "tmr", "tom", "tomorow"].includes(rest)) return day(1);
  if (["weekend", "this weekend"].includes(rest)) return day((6 - now.getDay() + 7) % 7 || 7);
  if (rest === "next week") return day((1 - now.getDay() + 7) % 7 || 7);
  if (rest === "next month") return after(new Date(now.getFullYear(), now.getMonth() + 1, 1, hours, minutes));

  const span = /^(?:in )?(\d+|an?) ?(days?|d|weeks?|w|months?)$/.exec(rest);
  if (span) {
    const count = /^a/.test(span[1]) ? 1 : Number(span[1]);
    if (span[2].startsWith("m")) return after(addMonths(now, count, hours, minutes));
    return after(day(count * (span[2].startsWith("w") ? 7 : 1)));
  }

  const weekday = startsOne(DAYS, rest.replace(/^(next|this) /, ""));
  if (weekday >= 0) {
    const days = (weekday - now.getDay() + 7) % 7;
    // On a Monday, "monday 5pm" can still mean today. "monday" alone can't.
    return days === 0 && time && !rest.startsWith("next") && day(0) > now ? day(0) : day(days || 7);
  }

  const iso = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(rest);
  if (iso) return after(exact(Number(iso[1]), Number(iso[2]) - 1, Number(iso[3]), hours, minutes));

  const named = /^(?:(\d{1,2})(?:st|nd|rd|th)? ([a-z]+)|([a-z]+) (\d{1,2})(?:st|nd|rd|th)?)(?: (\d{4}))?$/.exec(rest);
  if (named) {
    const month = startsOne(MONTHS, named[2] ?? named[3]);
    if (month < 0) return null;
    const date = Number(named[1] ?? named[4]);
    if (named[5]) return after(exact(Number(named[5]), month, date, hours, minutes));
    return after(exact(now.getFullYear(), month, date, hours, minutes)) ?? after(exact(now.getFullYear() + 1, month, date, hours, minutes));
  }
  return null;
}

/** `null` for dates that don't exist, such as 31 February. */
function exact(year: number, month: number, date: number, hours: number, minutes: number) {
  const made = new Date(year, month, date, hours, minutes);
  return made.getMonth() === month && made.getDate() === date ? made : null;
}

/** A month after 31 January is the last day of February. */
function addMonths(now: Date, count: number, hours: number, minutes: number) {
  const last = new Date(now.getFullYear(), now.getMonth() + count + 1, 0).getDate();
  return new Date(now.getFullYear(), now.getMonth() + count, Math.min(now.getDate(), last), hours, minutes);
}

/** Times to offer before anything is typed. */
export function usualTimes(now = new Date()): [string, Date][] {
  const later = new Date(now.getFullYear(), now.getMonth(), now.getDate(), now.getHours() + 3);
  const times: [string, Date][] = [];
  if (later.getDate() === now.getDate()) times.push(["Later today", later]);
  if (now.getHours() < 17) times.push(["This evening", on(now, 0, 18)]);
  times.push(["Tomorrow", on(now, 1)]);
  if (now.getDay() > 0 && now.getDay() < 5) times.push(["This weekend", on(now, 6 - now.getDay())]);
  times.push(["Next week", on(now, (1 - now.getDay() + 7) % 7 || 7)]);
  times.push(["In a month", addMonths(now, 1, START, 0)]);
  return times;
}

/** Such as "today 18:00" or "Mon 4 Jan 08:00". */
export function describeWhen(ms: number, now = new Date()): string {
  const date = new Date(ms);
  const time = date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const same = (days: number) => date.toDateString() === on(now, days).toDateString();
  if (same(0)) return `today ${time}`;
  if (same(1)) return `tomorrow ${time}`;
  const year = date.getFullYear() === now.getFullYear() ? undefined : "numeric";
  return `${date.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short", year })} ${time}`;
}
