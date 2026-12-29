/** Turns "Lunch with Ann Friday 1pm for 45 min" into an event. Whatever isn't about time stays in the title. */
import { addDays } from "./calendar-layout";
import { lastDay, later, until, type Span } from "./event-times";
import { parseWhen } from "./when";

export interface Typed extends Span {
  title: string;
  place: string;
  rule: string;
  /** Neither a day nor a time was in it. */
  guessed: boolean;
}

const WEEKDAY = "mon(?:day)?|tue(?:s|sday)?|wed(?:nesday)?|thu(?:rs?|rsday)?|fri(?:day)?|sat(?:urday)?|sun(?:day)?";
const MONTH = "jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t|tember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?";
const NTH = "(?:\\d{1,2})(?:st|nd|rd|th)?";
const DATE = `(?:${NTH} (?:${MONTH})|(?:${MONTH}) ${NTH})(?:,? \\d{4})?|\\d{4}-\\d{1,2}-\\d{1,2}`;
const DAY = `today|tomorrow|tmr|(?:(?:next|this) )?(?:${WEEKDAY})|next week|next month|in (?:\\d+|a|an) (?:days?|weeks?|months?)|${DATE}`;
const CLOCK = "(\\d{1,2})(?:[:.](\\d\\d))? ?(am|pm)?";
const TO = " ?(?:-|–|to|until|till) ?";
const DAYS = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];
const PARTS: Record<string, number> = { morning: 540, noon: 720, midday: 720, afternoon: 840, evening: 1080, tonight: 1140, midnight: 1440 };
/** Minutes, when nothing is said. */
const USUAL = 60;

const pad = (n: number) => String(n).padStart(2, "0");
const dayOf = (date: Date) => `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;

/** Minutes since midnight. A bare hour is in the working day. `null` if there is no such time. */
function minutes(hours: string, rest = "", half = ""): number | null {
  let h = Number(hours);
  const m = Number(rest || 0);
  if (half ? h < 1 || h > 12 : h > 23) return null;
  if (m > 59) return null;
  if (half) h = (h % 12) + (half === "pm" ? 12 : 0);
  else if (!rest && h >= 1 && h <= 7) h += 12;
  return h * 60 + m;
}

/** Such as "Every 2 weeks on Mon, Thu until 2027-03-01". */
export function ruleInWords(rule: string) {
  const part = (name: string) => new RegExp(`(?:^|;)${name}=([^;]+)`).exec(rule)?.[1] ?? "";
  if (!rule) return "";
  const unit = { DAILY: "day", WEEKLY: "week", MONTHLY: "month", YEARLY: "year" }[part("FREQ")] ?? "time";
  const gap = Number(part("INTERVAL") || 1);
  const days = part("BYDAY") === "MO,TU,WE,TH,FR" ? "weekdays" : part("BYDAY").split(",").filter(Boolean).map((d) => ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][DAYS.indexOf(d)]).join(", ");
  const last = lastDay(rule);
  return `Every ${gap > 1 ? `${gap} ${unit}s` : unit}${days && ` on ${days}`}${last && ` until ${last}`}`;
}

export function parseEvent(typed: string, now = new Date()): Typed {
  let text = ` ${typed.replace(/\s+/g, " ").trim()} `;
  /** Takes the first part that matches out of the text. */
  const take = (pattern: string, good: (found: RegExpExecArray) => boolean = () => true) => {
    const all = new RegExp(`(?<=[\\s,(])(?:${pattern})(?=[\\s,.)])`, "gi");
    for (let found = all.exec(text); found; found = all.exec(text)) {
      const parts = found.map((p) => p?.toLowerCase()) as unknown as RegExpExecArray;
      if (!good(parts)) continue;
      text = `${text.slice(0, found.index)}${text.slice(found.index + found[0].length)}`.replace(/\s+/g, " ");
      return parts;
    }
    return null;
  };
  const today = dayOf(now);
  const clock = now.getHours() * 60 + now.getMinutes();
  /** Days as they are meant at some time of day. Today is today, even if that time has passed. */
  const day = (words: string, at: number | null) => {
    if (words === "today") return today;
    const time = at === null ? "23:59" : `${pad(Math.floor((at % 1440) / 60))}:${pad(at % 60)}`;
    const found = parseWhen(`${words.replace(/^(\d+)(?:st|nd|rd|th)\b/, "$1").replace(/,/g, "")} ${time}`, now);
    return found && dayOf(found);
  };

  // How often. "until" can only be taken after it, because "1pm until 2pm" says something else.
  let rule = "";
  let first: number[] = [];
  const every = take(`every (?:(other|2nd|second|\\d+) )?(day|weekday|week|month|year)s?|(daily|weekly|monthly|yearly)|every ((?:${WEEKDAY})(?:(?:, | and |, and )(?:${WEEKDAY}))*)`);
  let stop = "";
  if (every) {
    const [, gap, unit, short, names] = every;
    const times = gap ? (Number.isNaN(Number(gap)) ? 2 : Number(gap)) : 1;
    const often = { day: "DAILY", week: "WEEKLY", month: "MONTHLY", year: "YEARLY" }[unit ?? ""] ?? short?.toUpperCase() ?? "WEEKLY";
    rule = `FREQ=${often}${times > 1 ? `;INTERVAL=${times}` : ""}`;
    if (unit === "weekday") first = [1, 2, 3, 4, 5];
    if (names) first = [...new Set(names.split(/, and |, | and /).map((n) => DAYS.findIndex((d) => n.startsWith(d.toLowerCase()))))].sort((a, b) => ((a + 6) % 7) - ((b + 6) % 7));
    if (first.length > 1) rule += `;BYDAY=${first.map((d) => DAYS[d]).join()}`;
    const last = take(`until (${DATE})`, (f) => !!day(f[1], null));
    if (last) stop = day(last[1], null)!;
  }

  // How long
  let long: number | null = null;
  let days = 0;
  const lasts = take("for (?:(half an hour)|(an?|\\d+(?:[.,]\\d+)?) ?(minutes?|mins?|m|hours?|hrs?|h|days?|weeks?)(?:(?: and)? ?(\\d{1,2}|a half) ?(?:minutes?|mins?|m)?)?)");
  if (lasts) {
    const [, half, count, unit, more] = lasts;
    const n = /^a/.test(count ?? "") ? 1 : Number((count ?? "").replace(",", "."));
    if (half) long = 30;
    else if (unit.startsWith("d") || unit.startsWith("w")) days = Math.max(1, Math.round(n * (unit.startsWith("w") ? 7 : 1)));
    else long = Math.max(1, Math.round(n * (unit.startsWith("h") ? 60 : 1)) + (unit.startsWith("h") && more ? (more === "a half" ? 30 : Number(more)) : 0));
  }

  // When
  let at: number | null = null;
  const between = take(`(from |at )?${CLOCK}${TO}${CLOCK}`, (f) => {
    if (!f[1] && !f[3] && !f[4] && !f[6] && !f[7]) return false;
    return minutes(f[2], f[3], f[4] ?? f[7]) !== null && minutes(f[5], f[6], f[7] ?? f[4]) !== null;
  });
  if (between) {
    const [, , h, m, half, h2, m2, half2] = between;
    let from = minutes(h, m, half ?? half2)!;
    let to = minutes(h2, m2, half2 ?? half)!;
    // "11-1pm" starts in the morning, and "11am-1" ends after noon.
    if (from >= to && !half && half2 === "pm") from -= 720;
    if (from >= to && !half2) to += 720;
    if (to <= from) to += 1440;
    if (to - from > 1440) to -= 1440;
    [at, long] = [from, to - from];
  } else {
    const time = take(`(?:at |@ ?|from )?${CLOCK.replace("(am|pm)?", "(am|pm)")}`, (f) => minutes(f[1], f[2], f[3]) !== null)
      ?? take("(?:at |@ ?|from )?(\\d{1,2}):(\\d\\d)", (f) => minutes(f[1], f[2]) !== null)
      ?? take("(?:at |@ ?)(\\d{1,2})", (f) => minutes(f[1]) !== null);
    if (time) at = minutes(time[1], time[2], time[3]);
  }
  const part = take(`(?:at )?(noon|midday|midnight|tonight)|(?:in the |this )(morning|afternoon|evening)`) ?? take(`(?<=(?:${DAY}) )(morning|afternoon|evening)`);
  if (part) at ??= PARTS[part[1] ?? part[2]];

  // Which day
  let start = "";
  let end = "";
  const good = (words: string) => !!day(words, at);
  const span = take(`(?:on |from )?(${DAY})${TO}(${DAY})`, (f) => good(f[1]) && good(f[2])) ?? null;
  const shortSpan = span ? null : take(`(?:on |from )?(?:(${MONTH}) (\\d{1,2})${TO}(\\d{1,2})|(\\d{1,2})${TO}(\\d{1,2}) (${MONTH}))`, (f) => good(`${f[1] ?? f[6]} ${f[2] ?? f[4]}`) && good(`${f[1] ?? f[6]} ${f[3] ?? f[5]}`));
  if (span) [start, end] = [day(span[1], at)!, day(span[2], at)!];
  else if (shortSpan) {
    const [, m, a, b, c, d, m2] = shortSpan;
    [start, end] = [day(`${m ?? m2} ${a ?? c}`, at)!, day(`${m ?? m2} ${b ?? d}`, at)!];
  } else {
    const one = take(`(?:on |this coming )?(${DAY})`, (f) => good(f[1]));
    if (one) start = day(one[1], at)!;
  }
  const known = !!start || at !== null || !!every || !!days;
  // Monday to Wednesday, on a Tuesday.
  if (end && end < start) end = addDays(end, 7) > start && span && /^[a-z]+$/.test(span[2]) ? addDays(end, 7) : "";
  if (!start) {
    start = at !== null && at <= clock && !/^(?:this|tonight)/.test(part?.[0] ?? "") ? addDays(today, 1) : today;
    // The first of the days it is on.
    if (first.length) while (!first.includes(new Date(`${start}T00:00Z`).getUTCDay())) start = addDays(start, 1);
  }

  let place = "";
  const where = / (?:at|@) ?(?=[A-Z0-9])(?=[^,]*[A-Za-z])([^,]+?)[ ,.]*$/.exec(text);
  if (where) {
    place = where[1].trim();
    text = text.slice(0, where.index);
  }
  const title = text.replace(/\s+([,.)])/g, "$1").replace(/(?:^[\s,]+|[\s,]+$)/g, "").replace(/ (?:on|at|from|for)$/i, "").trim();

  const whole = known && at === null && long === null;
  let time: Span;
  if (whole || days || (end && at === null)) time = { start, end: end ? addDays(end, 1) : addDays(start, days || 1) };
  else {
    const from = later(`${start}T00:00`, at ?? (start === today ? Math.ceil((clock + 1) / 30) * 30 : 540));
    time = { start: from, end: end && end > start ? later(`${end}T00:00`, (at ?? 0) + (long ?? USUAL)) : later(from, long ?? USUAL) };
  }
  return { title, place, rule: until(rule, stop), guessed: !known, ...time };
}
