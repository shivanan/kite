/**
 * Finds the times an email talks about, such as "can we meet Thursday at 3pm?".
 *
 * Only a day together with a time of day counts, and only if it is still ahead. To improve it, add the sentence it got wrong to
 * `mentioned-times.test.ts` with what it should find, then change the patterns below until `bun test ui/mentioned-times` passes.
 */
import { later, type Span } from "./event-times";
import { parseWhen } from "./when";

/** What somebody wrote in one email of a conversation, without what they quoted. */
export interface Said {
  /** Position of the email in the conversation. */
  message: number;
  /** When it was sent, which "tomorrow" counts from. */
  date: number;
  text: string;
}

/** On your own clock. */
export interface Mention extends Span {
  message: number;
  /** As the email has it. */
  words: string;
}

const WEEKDAY = "mon(?:day)?|tue(?:s|sday)?|wed(?:s|nesday)?|thu(?:rs?|rsday)?|fri(?:day)?|sat(?:urday)?|sun(?:day)?";
const MONTH = "jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t|tember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?";
const DATE = `(?:the )?\\d{1,2}(?:st|nd|rd|th)?(?: of)? (?:${MONTH})(?:,? \\d{4}(?!:))?|(?:${MONTH}) \\d{1,2}(?:st|nd|rd|th)?(?![:\\d])(?:,? \\d{4}(?!:))?|\\d{4}-\\d{1,2}-\\d{1,2}`;
const DAY = new RegExp(`(?<![\\w-])(?:(?:(?:${WEEKDAY}),? )?(?:the )?(${DATE})|(the day after tomorrow)|(today|tonight|this (?:morning|afternoon|evening))|(tomorrow|tmrw?)|(?:next |this |coming )?(${WEEKDAY}))(?: (morning|afternoon|evening|night))?(?![\\w-])`, "gi");
const CLOCK = "(\\d{1,2})(?:[:.](\\d\\d))? ?(am|pm)?";
const TIME = new RegExp(`(?<![\\w:./$€£+-])(?:(between )?${CLOCK} ?(-|–|—|to|until|till|and) ?${CLOCK}|(at |@ ?|around )?${CLOCK}|(noon|midday))(?![\\w:%/]|[.-]\\d)`, "gi");
/** After "at 3", what shows that 3 is a time and not a house number. */
const AFTER_HOUR = /^\s*(?:$|[,.;:?!)]|(?:on|or|and|for|if|in|to|with|work|works|would|is|suit|suits|today|tomorrow|this|next|mon|tue|wed|thu|fri|sat|sun|your|my)\b)/i;

/** Something that happened, ends or is due then isn't a meeting. */
const NOT_BEFORE = /\b(?:by|before|until|till|last|past|previous|since|due|deadline(?: is)?:?|ends?|ending|expires?|closes?|closed|sent:?|moved from|instead of|rather than|(?<!why )not|cancel(?:led)?|can'?t (?:do|make)|cannot (?:do|make)|unable to (?:do|make)|no longer) *(?:on |at |is |for )?$/i;
const NOT_BETWEEN = /\b(?:by|before|until|till|deadline)\b/i;
const NOT_AFTER = /^[^,;.?!]{0,20}\b(?:doesn'?t|does not|won'?t|isn'?t|is not|no longer|is cancelled)\b/i;
const NOT_ABOUT = /\b(?:office|opening|business|working) hours\b/i;

/** The ways people write a time zone. Where one can mean several, the most likely in work email. */
const ZONES: Record<string, string> = {
  UTC: "UTC", GMT: "UTC", ET: "America/New_York", EST: "America/New_York", EDT: "America/New_York", CT: "America/Chicago", CST: "America/Chicago", CDT: "America/Chicago",
  MT: "America/Denver", MST: "America/Denver", MDT: "America/Denver", PT: "America/Los_Angeles", PST: "America/Los_Angeles", PDT: "America/Los_Angeles",
  BST: "Europe/London", CET: "Europe/Paris", CEST: "Europe/Paris", IST: "Asia/Kolkata", GST: "Asia/Dubai", SGT: "Asia/Singapore", MYT: "Asia/Kuala_Lumpur", HKT: "Asia/Hong_Kong",
  JST: "Asia/Tokyo", KST: "Asia/Seoul", AEST: "Australia/Sydney", AEDT: "Australia/Sydney", AWST: "Australia/Perth", NZST: "Pacific/Auckland", NZDT: "Pacific/Auckland",
};
const ZONE = new RegExp(`^ ?\\(?(?:(?:UTC|GMT) ?([+-]\\d{1,2})(?::?(\\d\\d))?|(${Object.keys(ZONES).join("|")})|((?:[A-Z][a-z]+ )?[A-Z][a-z]+) time)\\b\\)?`);

/** Most that is worth offering. */
const MOST = 4;
/** Minutes, when nothing is said. */
const USUAL = 60;
/** Characters between a day and its time. */
const FAR = 30;
/** Further ahead than this, a date without a year was probably meant to be past. */
const AHEAD = 150 * 864e5;

const pad = (n: number) => String(n).padStart(2, "0");
const wall = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;

/** What clocks in a zone show at some moment, as if that were UTC. */
function shownIn(zone: string, at: number) {
  const parts = new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric" }).formatToParts(at);
  const part = (type: string) => Number(parts.find((p) => p.type === type)?.value);
  return Date.UTC(part("year"), part("month") - 1, part("day"), part("hour"), part("minute"));
}

/** The moment clocks in a zone show this. */
function momentIn(zone: string, time: string) {
  const wanted = Date.parse(`${time}Z`);
  const guess = wanted - (shownIn(zone, wanted) - wanted);
  return guess + wanted - shownIn(zone, guess);
}

/** `null` if none is given, or Kite doesn't know it. The words around the time are shown, so you can tell. */
function zoneOf(after: string): { length: number; moment: (time: string) => number } | null {
  const found = ZONE.exec(after);
  if (!found) return null;
  const [{ length }, hours, minutes, short, city] = found;
  if (hours) return { length, moment: (time) => Date.parse(`${time}Z`) - (Number(hours) * 60 + Math.sign(Number(hours) || 1) * Number(minutes ?? 0)) * 60_000 };
  const place = city?.replace(" ", "_");
  const zone = short ? ZONES[short] : Intl.supportedValuesOf("timeZone").find((z) => z.endsWith(`/${place}`));
  return zone ? { length, moment: (time) => momentIn(zone, time) } : null;
}

/** Minutes since midnight. A bare hour is in the working day, unless the email says which part of it. */
function minutes(hours: string, rest: string | undefined, half: string | undefined, part: string): number | null {
  let h = Number(hours);
  const m = Number(rest ?? 0);
  if (m > 59 || (half ? h < 1 || h > 12 : h > 23)) return null;
  if (half) h = (h % 12) + (half.toLowerCase() === "pm" ? 12 : 0);
  else if (hours.length === 1 && (h < 7 || (h < 12 && /noon|evening|night/i.test(part)) || (h === 7 && !/morning/i.test(part)))) h += h ? 12 : 0;
  else if (h < 12 && /afternoon|evening|night/i.test(part)) h += 12;
  return h * 60 + m;
}

interface Piece {
  from: number;
  to: number;
}
interface DayPiece extends Piece {
  /** In words that `parseWhen` knows. */
  day: string;
  part: string;
}
interface TimePiece extends Piece {
  span: (part: string) => [number, number | null] | null;
  zone: ReturnType<typeof zoneOf>;
}

function daysIn(text: string): DayPiece[] {
  return [...text.matchAll(DAY)].map((f) => {
    const [all, date, after, today, tomorrow, weekday, part = ""] = f;
    const day = date ? date.replace(/^the /i, "").replace(/(\d)(?:st|nd|rd|th)\b/i, "$1").replace(/ of /i, " ") : after ? "in 2 days" : today ? "today" : tomorrow ? "tomorrow" : weekday.replace(/^weds$/i, "wed");
    return { from: f.index, to: f.index + all.length, day, part: `${today ?? ""} ${part}` };
  });
}

function timesOf(text: string, days: DayPiece[]): TimePiece[] {
  return [...text.matchAll(TIME)].flatMap((f): TimePiece[] => {
    const [all, between, h, m, half, to, h2, m2, half2, at, h3, m3, half3, noon] = f;
    const [from, end] = [f.index, f.index + all.trimEnd().length];
    // The 8 in "8 January".
    if (days.some((d) => d.from < end && d.to > from)) return [];
    const zone = zoneOf(text.slice(end));
    const piece = { from, to: end + (zone?.length ?? 0), zone };
    if (noon) return [{ ...piece, span: () => [720, null] }];
    if (h3) {
      if (!half3 && !(m3 && all.includes(":")) && !(at && AFTER_HOUR.test(text.slice(end)))) return [];
      return [{ ...piece, span: (part) => ((a) => (a === null ? null : [a, null]))(minutes(h3, m3, half3, part)) }];
    }
    if (!half && !half2 && !(m && m2) && !between) return [];
    // "3pm and 4pm" are two times.
    const both = to.toLowerCase() === "and" && !between;
    return [{ ...piece, span: (part) => {
      let a = minutes(h, m, half ?? half2, part);
      let b = minutes(h2, m2, half2 ?? half, part);
      if (a === null || b === null) return null;
      if (both) return [a, null];
      // "11-1pm" starts in the morning, and "11am-1" ends after noon.
      if (a >= b && !half) a -= 720;
      if (a >= b && !half2) b += 720;
      return a < 0 || b <= a ? null : [a, b];
    } }];
  });
}

/** How long a meeting is, if the email says so anywhere. */
function lasting(text: string) {
  const found = /\b(?:for|about) (?:(half an hour)|(an hour)|(\d{1,3})(?:[.,](5))? ?(min(?:ute)?s?|hours?|hrs?))\b|\b(\d{1,3})[- ]?(min(?:ute)?s?|hours?|hrs?)[- ](?:\w+ )?(?:call|meeting|chat|session|catch-?up|slot|demo|sync)\b/i.exec(text);
  if (!found) return USUAL;
  const [, half, hour, n, point, unit, n2, unit2] = found;
  if (half) return 30;
  if (hour) return 60;
  const long = (Number(n ?? n2) + (point ? 0.5 : 0)) * (/^h/i.test(unit ?? unit2) ? 60 : 1);
  return long >= 5 && long <= 720 ? long : USUAL;
}

/** Every time in one email, in the order they are written. */
export function timesIn({ text, date, message }: Said): Mention[] {
  const sent = new Date(date);
  const usual = lasting(text);
  const found: Mention[] = [];
  const plain = text.replace(/[\u00a0\u202f\t]/g, " ").replace(/’/g, "'").replace(/\b([ap])\. ?m\b\.?/gi, "$1m")
    .replace(new RegExp(`\\b(${WEEKDAY}|${MONTH})\\. (?=\\d|at )`, "gi"), "$1 ").replace(/ {2,}/g, " ")
    // Invitations often have the day and the time on lines of their own.
    .replace(/\s*\n\s*(?=time ?:)/gi, " ");
  for (const part of plain.split(/\n+|(?<=[.!?]) (?=[A-Z])/)) {
    if (NOT_ABOUT.test(part)) continue;
    const days = daysIn(part);
    const times = days.length ? timesOf(part, days) : [];
    const gap = (d: Piece, t: Piece) => (d.to <= t.from ? t.from - d.to : d.from - t.to);
    const pairs: [DayPiece, TimePiece][] = [];
    for (const time of times) {
      // The nearest day, or the one before it if two are as near.
      const [day] = [...days].sort((a, b) => gap(a, time) - gap(b, time) || a.from - b.from);
      if (gap(day, time) <= FAR || (day.to <= time.from && times.some((t) => t.from >= day.to && t.to <= time.from && /^,? ?(?:or|and|,) ?(?:at )?$/i.test(part.slice(t.to, time.from))))) pairs.push([day, time]);
    }
    // "Thursday or Friday at 3pm" is about both.
    for (const [i, day] of days.entries()) {
      const next = days[i + 1];
      const known = next && pairs.find(([d]) => d === next);
      if (known && !pairs.some(([d]) => d === day) && /^,? ?(?:or|and|,|\/) ?(?:on )?$/i.test(part.slice(day.to, next.from))) pairs.push([day, known[1]]);
    }
    pairs.sort((a, b) => a[0].from - b[0].from || a[1].from - b[1].from);
    for (const [day, time] of pairs) {
      const [from, to] = [Math.min(day.from, time.from), Math.max(day.to, time.to)];
      const between = part.slice(Math.min(day.to, time.to), Math.max(day.from, time.from));
      // From Monday to Friday, 9 to 5.
      const several = days.some((d) => d !== day && /^ ?(?:-|–|to|through) ?$/.test(part.slice(Math.min(d.to, day.to), Math.max(d.from, day.from))));
      if (several || NOT_BEFORE.test(part.slice(0, from)) || NOT_BETWEEN.test(between) || NOT_AFTER.test(part.slice(to))) continue;
      const span = time.span(day.part);
      if (!span) continue;
      const [start, end] = span;
      // Any day it was sent on counts, even if the time had passed: whether it is still ahead is decided later.
      const at = day.day === "today" ? sent : parseWhen(`${day.day} ${pad(Math.floor(start / 60))}:${pad(start % 60)}`, sent);
      if (!at || (day.day !== "today" && at.getTime() - date > AHEAD && !/\d{4}/.test(day.day))) continue;
      const local = later(`${wall(at).slice(0, 10)}T00:00`, start);
      const began = time.zone ? wall(new Date(time.zone.moment(local))) : local;
      if (!found.some((m) => m.start === began)) found.push({ message, start: began, end: later(began, end === null ? usual : end - start), words: part.slice(from, to).trim() });
    }
  }
  return found;
}

/** The times still ahead in the newest email that has any. */
export function timesAhead(said: Said[], now = new Date()): Mention[] {
  for (const one of [...said].sort((a, b) => b.message - a.message)) {
    const ahead = timesIn(one).filter((m) => m.end > wall(now));
    if (ahead.length) return ahead.slice(0, MOST);
  }
  return [];
}
