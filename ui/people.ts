/** Splits a To, Cc or Bcc line. Names in quotes may have commas in them. */
export const splitPeople = (line: string) => line.split(/,(?=(?:[^"]*"[^"]*")*[^"]*$)/).map((s) => s.trim()).filter(Boolean);

/** The address in `Ann Lee <ann@x.test>`, for comparing. */
export const addressOf = (person: string) => (/<([^<>]+)>\s*$/.exec(person)?.[1] ?? person).trim().toLowerCase();

/** The name in `Ann Lee <ann@x.test>`, or the address if there is none. */
export const nameOf = (person: string) => person.replace(/<[^<>]*>\s*$/, "").replaceAll('"', "").trim() || addressOf(person);

const EMAIL = /^[^\s@<>,"]+@[^\s@<>,"]+\.[^\s@<>,".]{2,}$/;

/** `@ann` or `+ann` at the end of what's written, with where it starts. */
export function mentionIn(before: string): { sign: "@" | "+"; typed: string; start: number } | null {
  const match = /(?:^|[\s(])([@+])([^\s@+]\S*(?:\s[^\s@+]\S*){0,2})$/.exec(before);
  if (!match) return null;
  const typed = match[2].replace(/\s/g, " ");
  // "+94 77 123" and "+1" are not people.
  if (!/^\p{L}/u.test(typed) && !EMAIL.test(typed)) return null;
  return { sign: match[1] as "@" | "+", typed, start: before.length - match[2].length - 1 };
}

/** Whom `typed` may mean: a complete address first, then people already on the email, then everyone else. */
export function whoMatches(typed: string, onEmail: string[], known: string[]) {
  const wanted = typed.toLowerCase();
  const all = [...onEmail.filter((p) => p.toLowerCase().includes(wanted)), ...known];
  if (EMAIL.test(typed)) all.unshift(all.find((p) => addressOf(p) === wanted) ?? typed);
  const seen = new Set<string>();
  return all.filter((p) => !seen.has(addressOf(p)) && seen.add(addressOf(p))).slice(0, 8);
}
