import { invoke } from "@tauri-apps/api/core";
import { el, icon } from "./parts";

/** What a calendar file says, in your own time zone. */
export interface CalendarEvent {
  title: string;
  month: string;
  date: number;
  day: string;
  time: string;
  /** When it is for whoever made it, if that differs. */
  there: string;
  repeats: string;
  place: string;
  notes: string;
  organizer: string;
  guests: { name: string; answer: "yes" | "no" | "maybe" | "" }[];
  join: string | null;
  /** Such as "Zoom meeting". */
  service: string;
  state: "" | "Cancelled" | "Updated" | "Reply";
  past: boolean;
  /** As in `Showing`. */
  start: string;
  end: string;
  /** How many other events the file has. */
  more: number;
  /** Which event it is, for finding it on your calendar. */
  about: { uid: string; date: string | null; start: string | null };
}

const ANSWERS = { yes: "yes", no: "no", maybe: "maybe", "": "no answer yet" };

/** The details under a calendar file in the sidebar. */
export function drawEvent(event: CalendarEvent) {
  const line = (symbol: string, text: string, ...faint: string[]) =>
    el("div", "k-event-line", icon(symbol, 12), el("div", "", text, ...faint.filter(Boolean).map((f) => el("small", "", f))));
  const when = line("clock", event.day, event.time, event.there, event.repeats, event.past ? "This has ended" : "");
  const card = el("div", event.state === "Cancelled" ? "k-event is-off" : "k-event", when);
  if (event.place) card.append(line("place", event.place));
  const { guests } = event;
  if (event.organizer || guests.length) {
    const tally = (["yes", "no", "maybe"] as const).map((a) => [guests.filter((g) => g.answer === a).length, a]).filter(([n]) => n).map(([n, a]) => `${n} ${a}`);
    const people = line("people", event.organizer ? `${event.organizer} invited you` : "Guests",
      guests.length ? [guests.length === 1 ? "1 guest" : `${guests.length} guests`, ...tally].join(" · ") : "");
    if (event.state === "Reply" && guests.length) people.replaceChildren(icon("people", 12), el("div", "", `${guests[0].name} answered ${ANSWERS[guests[0].answer]}`));
    people.title = guests.map((g) => `${g.name}: ${ANSWERS[g.answer]}`).join("\n");
    card.append(people);
  }
  if (event.notes) {
    const notes = el("p", "k-event-notes", event.notes);
    notes.title = event.notes;
    card.append(notes);
  }
  if (event.more) card.append(el("p", "k-event-notes", `And ${event.more} more ${event.more === 1 ? "event" : "events"} in this file.`));
  if (event.join && event.state !== "Cancelled" && !event.past) {
    const join = el("button", "k-btn k-btn-sm k-join", icon("video", 12), `Join ${event.service}`);
    join.type = "button";
    join.onclick = (e) => {
      e.stopPropagation();
      void invoke("open_url", { url: event.join });
    };
    card.append(join);
  }
  return card;
}
