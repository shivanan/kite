/** A one-time code or a sign-in link, and the email it came in. */
export interface CodeCard {
  thread: number;
  message: number;
  accountId: number;
  sender: string;
  initials: string;
  tone: string;
  date: number;
  kind: "code" | "link";
  /** For a code. */
  value?: string;
  /** For a link: `own` is whether it opens the sender's own site. */
  url?: string;
  title?: string;
  site?: string;
  own?: boolean;
  /** Such as `verification code`. */
  name: string;
  /** Only if the email says when. */
  expires: number | null;
  /** When the inbox stops showing it. */
  until: number;
  /** The sender's domain if Gmail confirmed it, `""` if it couldn't. */
  verified: string | null;
}

/** `482913` as `482 913`. */
export function grouped(code: string) {
  const half = code.length / 2;
  return /^\d+$/.test(code) && (code.length === 6 || code.length === 8) ? `${code.slice(0, half)} ${code.slice(half)}` : code;
}

/** How long it still works, or when it came if the email doesn't say. */
export function timeLeft({ expires, date }: Pick<CodeCard, "expires" | "date">, now: number) {
  if (expires === null) {
    const minutes = Math.floor((now - date) / 60_000);
    return { words: minutes < 1 ? "just arrived" : minutes < 60 ? `arrived ${minutes} min ago` : "", urgent: false, over: false };
  }
  const seconds = Math.ceil((expires - now) / 1000);
  if (seconds <= 0) return { words: "expired", urgent: true, over: true };
  if (seconds >= 172_800) return { words: `expires in ${Math.floor(seconds / 86_400)} days`, urgent: false, over: false };
  if (seconds >= 3600) return { words: `expires in ${Math.floor(seconds / 3600)} h`, urgent: false, over: false };
  return { words: `expires in ${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`, urgent: seconds <= 60, over: false };
}

/** What an email's row says instead of its first words. */
export function inShort(card: CodeCard) {
  const minutes = card.expires === null ? 0 : Math.round((card.expires - card.date) / 60_000);
  const [n, unit] = minutes >= 120 ? [Math.round(minutes / 60), "hour"] : [minutes, "minute"];
  const what = card.kind === "code" ? `Code ${grouped(card.value!)}` : card.name[0].toUpperCase() + card.name.slice(1);
  return what + (n ? ` · expires in ${n} ${unit}${n === 1 ? "" : "s"}` : "");
}
