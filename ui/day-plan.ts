/** What today leaves free between your meetings, and what became of the time you blocked. */
import { invoke } from "@tauri-apps/api/core";
import { clock, isLong, times, today, type Showing } from "./calendar-layout";
import { later, length, timeOn, type Span } from "./event-times";
import { pick, type Item } from "./menu";
import { el } from "./parts";
import { say } from "./toast";

/** Something that takes up your time today. */
export interface Planned extends Showing {
  tone: string;
  /** You blocked this time in Kite. */
  block: boolean;
}

export interface Blocked {
  event: Planned;
  /** The meetings in it that aren't over. */
  over: Planned[];
}

export interface Plan {
  /** When the first meeting starts and the last one ends. `null` without any. */
  between: Span | null;
  /** What is still free in between. */
  free: Span[];
  /** What you blocked and isn't over. */
  blocked: Blocked[];
}

/** Anything shorter isn't worth planning, in minutes. */
const SHORTEST = 15;

const overlap = (a: Span, b: Span) => a.start < b.end && a.end > b.start;

/** What is left of some time without what is taken. */
export function gaps(within: Span, taken: Span[]): Span[] {
  const left: Span[] = [];
  let from = within.start;
  for (const { start, end } of taken.filter((t) => overlap(t, within)).sort((a, b) => (a.start < b.start ? -1 : 1))) {
    if (start > from) left.push({ start: from, end: start });
    if (end > from) from = end;
  }
  if (from < within.end) left.push({ start: from, end: within.end });
  return left.filter((s) => length(s) >= SHORTEST);
}

/** `now` is on your own clock, such as `2026-12-30T10:07`. */
export function planOf(events: Planned[], now: string): Plan {
  const day = now.slice(0, 10);
  // Something without any length is a note, not a meeting.
  const taking = events.filter((e) => !e.allDay && e.start < e.end);
  const others = taking.filter((e) => !e.block);
  const meetings = others.filter((e) => !isLong(e) && e.start.startsWith(day));
  const between = meetings.length ? { start: meetings.map((e) => e.start).sort()[0], end: meetings.map((e) => e.end).sort().at(-1)! } : null;
  // From the next quarter of an hour, so that what is on offer doesn't change every minute.
  const soon = timeOn(day, Math.ceil((Number(now.slice(11, 13)) * 60 + Number(now.slice(14, 16))) / 15) * 15);
  const rest = between && { start: between.start > soon ? between.start : soon, end: between.end };
  return {
    between,
    free: rest && rest.start < rest.end ? gaps(rest, taking) : [],
    blocked: taking.filter((e) => e.block && e.end > now).map((event) => ({ event, over: others.filter((o) => o.end > now && overlap(o, event)) })),
  };
}

/** Ways to make blocked time fit around the meetings in it. Each says which times it gets; none remove it. */
export function waysToFit({ event, over }: Blocked, free: Span[]): { name: string; to: Span[] }[] {
  const parts = gaps(event, over);
  const words = (spans: Span[]) => spans.map(times).join(" and ");
  const longest = parts.reduce<Span | null>((best, s) => (best && length(best) >= length(s) ? best : s), null);
  // The next free time that is long enough, or else one before it.
  const room = free.filter((s) => length(s) >= length(event));
  const place = room.find((s) => s.start >= event.start) ?? room.at(-1);
  const moved = place && { start: place.start, end: later(place.start, length(event)) };
  return [
    ...(parts.length ? [{ name: `${parts.length > 1 ? "Split it" : "Shorten it"}: ${words(parts)}`, to: parts }] : []),
    ...(longest && parts.length > 1 ? [{ name: `Keep only ${times(longest)}`, to: [longest] }] : []),
    ...(moved ? [{ name: `Move it to ${times(moved)}`, to: [moved] }] : []),
    { name: "Remove it", to: [] },
  ];
}

/** `1 h 30 min` */
export function long(span: Span) {
  const minutes = length(span);
  return [minutes >= 60 ? `${Math.floor(minutes / 60)} h` : "", minutes % 60 ? `${minutes % 60} min` : ""].filter(Boolean).join(" ");
}

const now = () => {
  const at = new Date();
  return timeOn(today(at), at.getHours() * 60 + at.getMinutes());
};

interface Calendar {
  id: number;
  accountId: number;
  name: string;
  yours: boolean;
  shown: boolean;
}

/** The calendar blocked time goes on. Kite asks once if there are several accounts, and `again` if you want another. */
async function whereTo(again = false): Promise<number | null> {
  const all = (await invoke<Calendar[]>("calendars")).filter((c) => c.yours && c.shown);
  if (!all.length) {
    say("Show a calendar of your own first, so that the blocked time has a place.");
    return null;
  }
  // The first of each account is its main one, which is where others look whether you are free.
  const main = all.filter((c, i) => all.findIndex((o) => o.accountId === c.accountId) === i);
  const known = Number(localStorage.getItem("calendar-block"));
  if (!again && main.length === 1) return main[0].id;
  if (!again && all.some((c) => c.id === known)) return known;
  const id = await pick("Which calendar does blocked time go on?", (again ? all : main).map((c): Item<number> => ({ name: c.name, value: c.id })));
  if (id !== null) localStorage.setItem("calendar-block", String(id));
  return id;
}

export async function chooseWhere() {
  if (await whereTo(true)) say("Time you block goes there from now on.");
}

/** Under today's agenda: when your meetings start and end, and what to do with the time in between. */
export class DayPlan {
  private busy = false;

  constructor(private readonly open: (event: Planned, from: HTMLElement) => unknown) {}

  draw({ between, free, blocked }: Plan): HTMLElement[] {
    const line = (name: string, value: string) => el("div", "plan-line", el("span", "", name), el("b", "", value));
    const rows = [...free.map((span) => ({ at: span.start, row: this.drawFree(span) })), ...blocked.map((b) => ({ at: b.event.start, row: this.drawBlocked(b, free) }))];
    const note = !between ? "No meetings today." : between.end <= now() ? "Your meetings are over." : !free.length ? `Nothing ${blocked.length ? "else " : ""}is free in between.` : "";
    return [
      el("h2", "k-rail-day", "Plan your day"),
      ...(between ? [line("First meeting", clock(between.start)), line("Last one ends", clock(between.end))] : []),
      ...(note ? [el("p", "plan-note", note)] : []),
      ...rows.sort((a, b) => (a.at < b.at ? -1 : 1)).map(({ row }) => row),
    ];
  }

  private drawFree(span: Span) {
    const row = el("div", "agenda-row plan-free", el("div", "", el("b", "", times(span)), el("span", "", `${long(span)} free`)), this.action("Block", `Block ${times(span)}`, `+ ${span.start}`, () => this.block(span)));
    row.role = "group";
    return row;
  }

  private drawBlocked(blocked: Blocked, free: Span[]) {
    const { event, over } = blocked;
    const button = el("button", "agenda-event", el("i", `k-file-dot k-dot-${event.tone}`), el("b", "", event.title), el("span", "", `${times(event)} · ${long(event)}`));
    if (over.length) button.append(el("small", "is-bad", `Overlaps ${over.map((o) => o.title).join(", ")}`));
    Object.assign(button, { type: "button", ariaHasPopup: "dialog", title: [event.title, times(event), ...over.map((o) => `Overlaps ${o.title}, ${times(o)}`)].join("\n"), onclick: () => void this.open(event, button) });
    button.dataset.event = `${event.id} ${event.key}`;
    button.dataset.plan = button.dataset.event;
    const row = el("div", "agenda-row", button);
    row.role = "group";
    if (over.length && event.yours) row.append(this.action("Adjust", `Adjust ${event.title}, ${times(event)}`, `~ ${button.dataset.event}`, () => this.fit(blocked, free)));
    return row;
  }

  private action(name: string, label: string, id: string, run: () => Promise<unknown>) {
    const button = el("button", "k-btn k-btn-sm plan-act", name);
    Object.assign(button, { type: "button", title: label, ariaLabel: label });
    button.dataset.plan = id;
    button.onclick = async () => {
      // A second click must not block it twice.
      if (this.busy) return;
      this.busy = true;
      try {
        await run();
      } catch (e) {
        say(String(e));
      } finally {
        this.busy = false;
      }
    };
    return button;
  }

  private async block(span: Span) {
    const calendar = await whereTo();
    if (calendar === null) return;
    await invoke("block_time", { calendar, ...span });
    say(`Blocked ${times(span)}.`, { undo: true, time: 10_000 });
  }

  private async fit(blocked: Blocked, free: Span[]) {
    const { event, over } = blocked;
    const to = await pick(`${over[0].title} is at ${times(over[0])}. What about your blocked time?`, waysToFit(blocked, free).map(({ name, to }): Item<Span[]> => ({ name, value: to })));
    if (!to) return;
    await invoke("fit_block", { id: event.id, key: event.key, times: to.map((s) => [s.start, s.end]) });
    say(to.length ? `Blocked ${to.map(times).join(" and ")} instead.` : "Removed the blocked time.", { undo: true, time: 10_000 });
  }
}
