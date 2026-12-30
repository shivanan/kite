import { invoke } from "@tauri-apps/api/core";
import { addDays } from "./calendar-layout";
import { asDays, asHours, isDay, lastDay, repeats, startAt, until, type Span } from "./event-times";
import { pick, type Item } from "./menu";
import { count, el } from "./parts";
import { addressOf, isComplete, nameOf } from "./people";
import { Recipients } from "./recipients";
import { Suggestions } from "./suggestions";

/** An event as you can edit it. */
export interface EventForm extends Span {
  calendar: number;
  title: string;
  /** Such as `FREQ=WEEKLY`. Empty for once only. */
  rule: string;
  /** The same in words. */
  repeating: string;
  place: string;
  notes: string;
  guests: string[];
  /** Whether it has a Google Meet link. `null` if it has another service's video call, which stays as it is. */
  meet: boolean | null;
  repeats: boolean;
  first: boolean;
  /** Who it belongs to, if only they can change it. */
  owner: string | null;
}

/** What to change. Whatever is missing stays as it is. */
export type Fields = Partial<Pick<EventForm, "calendar" | "title" | "start" | "end" | "rule" | "place" | "notes" | "guests" | "meet">>;
export type Which = "one" | "following" | "all";

/** One date of an event, or `null` for a new one. */
export type Target = { id: number; key: string } | null;

export interface Group {
  name: string;
  calendars: { id: number; name: string }[];
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const form = $<HTMLFormElement>("cal-form");
const field = {
  title: $<HTMLInputElement>("event-title"),
  day: $<HTMLInputElement>("event-day"),
  from: $<HTMLInputElement>("event-from"),
  to: $<HTMLInputElement>("event-to"),
  last: $<HTMLInputElement>("event-last"),
  whole: $<HTMLInputElement>("event-whole"),
  repeat: $<HTMLSelectElement>("event-repeat"),
  ends: $<HTMLSelectElement>("event-ends"),
  until: $<HTMLInputElement>("event-until"),
  meet: $<HTMLInputElement>("event-meet"),
  place: $<HTMLInputElement>("event-place"),
  notes: $<HTMLTextAreaElement>("event-notes"),
  calendar: $<HTMLSelectElement>("event-calendar"),
};
const problem = $("event-problem");

/** Which dates of a repeating event a change is for. `null` if you'd rather not. */
export async function askWhich(event: Pick<EventForm, "repeats" | "first">, what: string, least: Which = "one"): Promise<Which | null> {
  if (!event.repeats) return "one";
  const all: Item<Which>[] = [
    { name: "Only this one", value: "one" },
    { name: "This and following", value: "following" },
    { name: "All of them", value: "all" },
  ];
  const from = all.findIndex((i) => i.value === least);
  const items = all.slice(from).filter((i) => i.value !== "following" || !event.first);
  return items.length === 1 ? items[0].value : pick(`It repeats. ${what} which ones?`, items);
}

const INVITE = "Send invitation";

/** What a new event starts out with, when it comes from words or from an email. */
export interface Start {
  fields: Partial<EventForm>;
  /** People to offer as guests. Nobody is invited until you choose them. */
  suggested?: string[];
  /** The conversation it is made from. */
  email?: number;
  /** Whose calendar to use, if you may. */
  account?: number;
}

/** Whether Google emails the guests. Nobody is emailed without this. `null` means don't do it after all. */
export async function askGuests(guests: string[], owner: string | null, send = "Send update"): Promise<boolean | null> {
  const people = new Set(owner ? [...guests, owner] : guests);
  if (!people.size) return false;
  const who = people.size === 1 ? nameOf([...people][0]) : count(people.size, "guest");
  const answer = await pick<"yes" | "no" | "cancel">(`Email ${who} about this?`, [
    { name: send, hint: `Google emails ${who}`, value: "yes" },
    { name: "Don't send", hint: "Nobody is emailed", value: "no" },
    { name: "Cancel", hint: send === INVITE ? "Keep editing" : "Change nothing", value: "cancel" },
  ]);
  return answer === "yes" ? true : answer === "no" ? false : null;
}

/** Where you add an event, or change everything about one. */
export class EventEditor {
  private target: Target = null;
  private before!: EventForm;
  private span: Span = { start: "", end: "" };
  private saving = false;
  /** The way it repeated at first. */
  private repeated = 0;
  private readonly guests: Recipients;
  private suggested: string[] = [];
  private email: number | null = null;

  /** `moved` is told whenever the time changes, `closed` when it is over, and `done` what was saved. */
  constructor(private readonly on: { moved: (span: Span) => void; closed: () => void; done: (what: string) => void }) {
    this.guests = new Recipients($<HTMLInputElement>("event-guests"), () => {}, () => this.drawSuggested());
    const { input } = this.guests;
    const typed = () => input.value.trim();
    const list = new Suggestions(input, typed, (person) => this.guests.complete(person));
    input.addEventListener("input", async () => {
      const asked = typed();
      if (!asked) return list.hide();
      const found = await invoke<string[]>("people", { typed: asked });
      if (document.activeElement === input && asked === typed()) list.show(found, input.getBoundingClientRect());
    });

    field.day.onchange = () => field.day.value && this.move(startAt(this.span, field.day.value + this.span.start.slice(10)));
    field.from.onchange = () => field.from.value && this.move(startAt(this.span, `${this.span.start.slice(0, 10)}T${field.from.value}`));
    // Ending before it starts means the next day.
    field.to.onchange = () => {
      const { start } = this.span;
      if (field.to.value && field.last.value === start.slice(0, 10) && field.to.value < start.slice(11)) field.last.value = addDays(start.slice(0, 10), 1);
      field.last.onchange!(new Event("change"));
    };
    field.last.onchange = () => {
      if (!field.last.value || (!this.whole && !field.to.value)) return;
      const end = this.whole ? addDays(field.last.value, 1) : `${field.last.value}T${field.to.value}`;
      this.move({ start: this.span.start, end });
    };
    field.whole.onchange = () => {
      const had = isDay(this.before.start) ? 540 : Number(this.before.start.slice(11, 13)) * 60 + Number(this.before.start.slice(14));
      this.move(field.whole.checked ? asDays(this.span) : asHours(this.span, had));
    };
    field.repeat.onchange = () => this.drawEnd();
    field.ends.onchange = () => {
      field.until.value ||= addDays(this.span.start.slice(0, 10), 28);
      this.drawEnd();
    };
    form.onsubmit = (e) => {
      e.preventDefault();
      void this.save();
    };
    $("event-cancel").onclick = () => void this.cancel();
    form.addEventListener("keydown", (e) => {
      if (e.isComposing) return;
      if (e.key === "Escape") void this.cancel();
      else if (e.key === "Enter" && e.metaKey) void this.save();
      else return;
      e.preventDefault();
      e.stopPropagation();
    });
  }

  get isOpen() {
    return !form.hidden;
  }

  /** Whether it has the keys. */
  get hasFocus() {
    return form.contains(document.activeElement);
  }

  get time(): Span {
    return this.span;
  }

  private get whole() {
    return isDay(this.span.start);
  }

  open(target: Target, event: EventForm, groups: Group[], { suggested = [], email = null }: { suggested?: string[]; email?: number | null } = {}) {
    this.target = target;
    // What a new event starts out with is worth asking about before it is dropped.
    this.before = target ? event : { ...event, title: "", place: "", notes: "", guests: [], meet: false };
    this.suggested = suggested;
    this.email = email;
    problem.textContent = "";
    field.title.value = event.title;
    field.place.value = event.place;
    field.meet.checked = event.meet === true;
    $("event-video").hidden = event.meet === null;
    field.notes.value = event.notes;
    field.until.value = lastDay(event.rule);
    field.ends.value = field.until.value ? "day" : "";
    this.guests.value = event.guests.join(", ");
    this.drawSuggested();
    const options = (calendars: Group["calendars"]) => calendars.map((c) => new Option(c.name, String(c.id)));
    field.calendar.replaceChildren(...groups.flatMap((g) => {
      if (groups.length === 1) return options(g.calendars);
      const group = document.createElement("optgroup");
      group.label = g.name;
      group.append(...options(g.calendars));
      return [group];
    }));
    field.calendar.value = String(event.calendar);
    $("event-save").textContent = target ? "Save" : "Add";
    form.ariaLabel = target ? "Edit event" : "New event";
    form.hidden = false;
    this.span = { start: event.start, end: event.end };
    this.repeated = Math.max(0, repeats(event.start.slice(0, 10), event.rule, event.repeating).findIndex((r) => r.rule === until(event.rule, "")));
    this.drawRepeats(this.repeated);
    this.draw();
    field.title.focus();
    if (!target) field.title.select();
  }

  focus() {
    field.title.focus();
  }

  close() {
    if (!this.isOpen) return;
    form.hidden = true;
    this.on.closed();
  }

  /** Asks first if that would lose something. */
  async cancel() {
    if (!this.isOpen) return;
    if (Object.keys(this.changes()).length) {
      const answer = await pick<"stay" | "go">("Leave without saving?", [{ name: "Keep editing", value: "stay" }, { name: this.target ? "Drop the changes" : "Drop the event", value: "go" }]);
      if (answer !== "go") return this.focus();
    }
    this.close();
  }

  private drawSuggested() {
    const chosen = this.guests.people.map(addressOf);
    const left = this.suggested.filter((p) => !chosen.includes(addressOf(p)));
    const offer = (name: string, title: string, people: string[]) => {
      const button = el("button", "k-btn k-btn-ghost k-btn-sm", name);
      Object.assign(button, { type: "button", title, onclick: () => this.guests.add(people) });
      return button;
    };
    $("event-suggested").replaceChildren(...left.map((p) => offer(`+ ${nameOf(p)}`, `Add ${p}`, [p])), ...(left.length > 2 ? [offer("Add all", "Add everyone in the conversation", left)] : []));
    $("event-suggested").hidden = !left.length;
  }

  private move(span: Span) {
    this.span = span;
    this.drawRepeats(field.repeat.selectedIndex);
    this.draw();
    this.on.moved(span);
  }

  private drawRepeats(chosen: number) {
    const { rule, repeating, start } = this.before;
    field.repeat.replaceChildren(...repeats(this.span.start.slice(0, 10), rule, repeating, start.slice(0, 10)).map((r) => new Option(r.name, r.rule)));
    field.repeat.selectedIndex = chosen;
    this.drawEnd();
  }

  /** An empty date would look like today, so it isn't shown. */
  private drawEnd() {
    $("event-ending").hidden = !field.repeat.value;
    field.until.hidden = !field.ends.value;
  }

  /** The last day you chose, if any. */
  private get lastDay() {
    return field.ends.value ? field.until.value : "";
  }

  private draw() {
    const { start, end } = this.span;
    field.whole.checked = this.whole;
    field.from.hidden = field.to.hidden = this.whole;
    field.day.value = start.slice(0, 10);
    field.last.value = this.whole ? addDays(end, -1) : end.slice(0, 10);
    // Most events end on the day they start.
    $("event-end").classList.toggle("is-same", !this.whole && field.last.value === field.day.value);
    field.from.value = start.slice(11);
    field.to.value = end.slice(11);
  }

  /** Only what is different, or everything about a new event. */
  private changes(): Fields {
    const now: Required<Fields> = {
      calendar: Number(field.calendar.value), title: field.title.value.trim(), ...this.span,
      rule: until(field.repeat.value, this.lastDay), place: field.place.value.trim(), notes: field.notes.value.trim(), guests: this.guests.people, meet: field.meet.checked,
    };
    const { before } = this;
    // Kept just as Google wrote it, unless you chose something else.
    if (field.repeat.selectedIndex === this.repeated && this.lastDay === lastDay(before.rule)) now.rule = before.rule;
    const changed: Fields = {};
    if (now.calendar !== before.calendar) changed.calendar = now.calendar;
    if (now.start !== before.start || now.end !== before.end) Object.assign(changed, this.span);
    for (const name of ["title", "rule", "place", "notes"] as const) if (now[name] !== before[name].trim()) changed[name] = now[name];
    if (before.meet !== null && now.meet !== before.meet) changed.meet = now.meet;
    if (now.guests.join() !== before.guests.join()) changed.guests = now.guests;
    return changed;
  }

  private async save() {
    if (this.saving) return;
    const changes = this.changes();
    const guests = this.guests.people;
    const wrong = guests.find((g) => !isComplete(g));
    problem.textContent = wrong ? `"${wrong}" isn't an email address.` : this.span.end < this.span.start || (this.whole && this.span.end <= this.span.start) ? "It has to end after it starts." : "";
    if (problem.textContent) return;
    if (this.target && !Object.keys(changes).length) return this.close();
    this.saving = true;
    try {
      const what = this.target ? await this.change(this.target, changes, guests) : await this.add(guests);
      if (!what) return this.focus();
      this.close();
      this.on.done(what);
    } catch (e) {
      problem.textContent = String(e);
    } finally {
      this.saving = false;
    }
  }

  private async add(guests: string[]) {
    const notify = await askGuests(guests, null, INVITE);
    if (notify === null) return "";
    const fields: Fields = {
      calendar: Number(field.calendar.value), title: field.title.value, ...this.span, rule: until(field.repeat.value, this.lastDay),
      place: field.place.value, notes: field.notes.value, guests, meet: field.meet.checked,
    };
    await invoke("add_event", { fields, notify, email: this.email });
    localStorage.setItem("calendar-add", field.calendar.value);
    const link = field.meet.checked ? "Added. Google makes the Meet link in 10 seconds." : "Added.";
    return notify ? "Added. The invitation goes out in 10 seconds." : link;
  }

  private async change(target: NonNullable<Target>, fields: Fields, guests: string[]) {
    // A rule, or a calendar, is never about one date.
    const which = await askWhich(this.before, "Change", fields.calendar !== undefined ? "all" : fields.rule !== undefined ? "following" : "one");
    if (!which) return "";
    // The second Tuesday becomes the second Wednesday when all of them move.
    if (which !== "one" && this.before.rule && field.repeat.value !== until(this.before.rule, "")) fields.rule ??= until(field.repeat.value, this.lastDay);
    const notify = await askGuests([...this.before.guests, ...guests.filter((g) => !this.before.guests.includes(g))], this.before.owner);
    if (notify === null) return "";
    await invoke("change_event", { ...target, which, fields, notify });
    return notify ? "Saved. The guests are told in 10 seconds." : "Saved.";
  }
}
