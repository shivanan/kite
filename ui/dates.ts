/** When emails came, the way the list says it. */

const short = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });
const long = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric" });
const clock = new Intl.DateTimeFormat("en-US", { hour: "numeric", minute: "2-digit" });
const month = new Intl.DateTimeFormat("en-US", { month: "long" });

const sameDay = (a: Date, b: Date) => a.toDateString() === b.toDateString();
const daysLater = (date: Date, days: number) => new Date(date.getFullYear(), date.getMonth(), date.getDate() + days);

/** `10:03 AM`, `Yesterday`, `Mar 3`, or `Mar 3, 2025` in another year. */
export function rowTime(ms: number, now = new Date()) {
  const date = new Date(ms);
  // Some versions of macOS put a narrow space before AM.
  if (sameDay(date, now)) return clock.format(date).replace(/\s/g, " ");
  if (sameDay(date, daysLater(now, -1))) return "Yesterday";
  return (date.getFullYear() === now.getFullYear() ? short : long).format(date);
}

/** The heading an email is listed under: today, this and the two months before by name, the rest of the year, then years. */
export function heading(ms: number, now = new Date()) {
  const date = new Date(ms);
  if (sameDay(date, now)) return "Today";
  if (date.getFullYear() !== now.getFullYear()) return String(date.getFullYear());
  const back = now.getMonth() - date.getMonth();
  return back <= 2 ? month.format(date) : "Earlier this year";
}

/** The same for what comes back later. */
export function headingAhead(ms: number, now = new Date()) {
  const date = new Date(ms);
  // Overdue ones come back any moment.
  if (date <= now || sameDay(date, now)) return "Today";
  if (sameDay(date, daysLater(now, 1))) return "Tomorrow";
  const name = month.format(date);
  return date.getFullYear() === now.getFullYear() ? name : `${name} ${date.getFullYear()}`;
}
