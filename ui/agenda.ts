import { invoke } from "@tauri-apps/api/core";
import type { Account } from "./accounts";
import { clock, dayNumber, isLong, shortMonth, times, today, touches, weekdayName, type Showing } from "./calendar-layout";
import { DayPlan, planOf, type Plan, type Planned } from "./day-plan";
import { timeOn } from "./event-times";
import { el, icon } from "./parts";
import { say } from "./toast";

/** An event that isn't over yet today. */
export interface Coming extends Showing {
  tone: string;
  join: string | null;
  /** Such as "Google Meet". */
  service: string;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/** How close it is, if that matters yet. Times are on your own clock. */
export function soon(event: Coming, now: Date) {
  if (isLong(event)) return "";
  const minutes = Math.ceil((new Date(event.start).getTime() - now.getTime()) / 60_000);
  return minutes <= 0 ? "Now" : minutes <= 60 ? `In ${minutes} min` : "";
}

export function when(event: Coming, day: string) {
  const [first, last] = touches(event);
  if (event.allDay || (first < day && last > day)) return "All day";
  if (first < day) return `Until ${clock(event.end)}`;
  return last > day && isLong(event) ? `From ${clock(event.start)}` : times(event);
}

/** What is left of today and how to plan it, beside the inbox. It is only there once a calendar is connected. */
export class Agenda {
  readonly element = $("agenda");
  private readonly list = $("agenda-list");
  private readonly plan = $("agenda-plan");
  private readonly planner: DayPlan;
  private events: Coming[] = [];
  private connected = false;
  private wanted = localStorage.getItem("agenda") !== "hidden";
  private question = 0;
  /** What is on screen, so that nothing is drawn again for no reason. */
  private drawn = "";

  constructor(private readonly open: (event: Coming | Planned, from: HTMLElement) => unknown, private readonly toCalendar: () => unknown) {
    // A click leaves the keys with the emails.
    for (const part of [this.list, this.plan]) part.addEventListener("mousedown", (e) => e.preventDefault());
    this.planner = new DayPlan(open);
    // Events end, and "In 12 min" goes on.
    setInterval(() => !document.hidden && void this.refresh(), 20_000);
    addEventListener("focus", () => void this.refresh());
  }

  /** Reads today again. */
  async refresh() {
    const mine = ++this.question;
    let [coming, trouble]: [Coming[] | null, string] = [null, ""];
    let planned: Planned[] | null = null;
    try {
      const [events, accounts, taking] = await Promise.all([invoke<Coming[] | null>("coming_up"), invoke<Pick<Account, "status">[]>("calendar_accounts"), invoke<Planned[]>("day_plan")]);
      [coming, planned] = [events, taking];
      if (accounts.some((a) => a.status?.state === "stopped")) trouble = "A calendar needs you to sign in again.";
    } catch (e) {
      // What was there may be old by now.
      if (this.connected) [coming, trouble] = [[], `Today couldn't be shown: ${e}`];
    }
    if (mine !== this.question) return;
    this.connected = coming !== null;
    this.events = coming ?? [];
    const now = new Date();
    // Without knowing what you have, everything would look free.
    this.draw(trouble, planned && planOf(planned, timeOn(today(now), now.getHours() * 60 + now.getMinutes())));
  }

  private draw(trouble: string, plan: Plan | null) {
    this.element.hidden = !this.connected || !this.wanted;
    const day = today();
    const now = new Date();
    const rows = this.events.map((event) => ({ event, when: when(event, day), soon: soon(event, now) }));
    const next = JSON.stringify([rows, trouble, day, plan]);
    if (next === this.drawn) return;
    this.drawn = next;
    $("agenda-day").textContent = `${weekdayName(day)}, ${shortMonth(day)} ${dayNumber(day)}`;
    // Blocked time is in the list and in the plan.
    const name = (b?: HTMLElement | null) => b && (b.dataset.plan ? `plan ${b.dataset.plan}` : b.dataset.event);
    const [focus, opened] = [name(document.activeElement as HTMLElement | null), name(this.element.querySelector<HTMLElement>(".is-open"))];
    const inside = this.list.contains(document.activeElement) || this.plan.contains(document.activeElement);
    this.list.replaceChildren(...(trouble ? [this.drawTrouble(trouble)] : []), ...rows.map((row) => this.drawRow(row)));
    if (!rows.length && !trouble) this.list.append(el("p", "k-rail-empty", "Nothing else today."));
    this.plan.replaceChildren(...(plan ? this.planner.draw(plan) : []));
    for (const button of this.buttons()) button.classList.toggle("is-open", !!opened && name(button) === opened);
    if (inside) (this.buttons().find((b) => name(b) === focus) ?? this.buttons()[0] ?? $("list")).focus({ preventScroll: true });
  }

  private drawTrouble(words: string) {
    const button = el("button", "k-btn k-btn-sm", "Show");
    button.type = "button";
    button.onclick = () => void this.toCalendar();
    const note = el("div", "cal-note is-bad", el("p", "", words), button);
    note.role = "status";
    return note;
  }

  private drawRow({ event, when, soon }: { event: Coming; when: string; soon: string }) {
    const answer = { none: "Not answered", maybe: "Maybe", yes: "", no: "", "": "" }[event.answer];
    const button = el("button", "agenda-event", el("i", `k-file-dot k-dot-${event.tone}`), el("b", "", event.title),
      el("span", "", [when, event.place].filter(Boolean).join(" · ")));
    if (soon || answer) button.append(el("small", soon ? "is-soon" : "", [soon, answer].filter(Boolean).join(" · ")));
    button.type = "button";
    button.dataset.event = `${event.id} ${event.key}`;
    button.title = [event.title, when, event.place].filter(Boolean).join("\n");
    button.ariaHasPopup = "dialog";
    button.onclick = () => void this.open(event, button);
    const row = el("div", "agenda-row", button);
    row.role = "listitem";
    if (event.join) {
      const join = el("button", "k-btn k-btn-sm k-join", icon("video", 12), "Join");
      Object.assign(join, { type: "button", title: `Join ${event.service}`, ariaLabel: `Join ${event.title}` });
      join.onclick = () => this.join(event);
      row.append(join);
    }
    return row;
  }

  private join({ join }: Coming) {
    invoke("open_url", { url: join }).catch((e) => say(String(e)));
  }

  /** The meeting you are in, or else the next one. */
  joinNext() {
    const now = new Date();
    const meetings = this.events.filter((e) => e.join && !isLong(e));
    // One that has only just begun matters more than one that is about to end.
    const event = meetings.filter((e) => new Date(e.start) <= now).at(-1) ?? meetings[0];
    if (event) this.join(event);
    else say("There are no more meetings with a link today.");
  }

  private buttons = () => [...this.element.querySelectorAll<HTMLElement>(".agenda-event, .plan-act")];

  /** Whether it can be seen. A narrow window has no room for it. */
  private isThere() {
    if (!this.connected) say("Connect a calendar first. G then C opens the calendar.");
    else if (this.wanted && !this.element.offsetWidth) say("Make the window wider to see today's agenda.");
    else return true;
    return false;
  }

  focus() {
    if (!this.isThere()) return;
    if (!this.wanted) this.toggle();
    const [first] = this.buttons();
    if (first) first.focus();
    else say("Nothing else today.");
  }

  move(step: number) {
    const all = this.buttons();
    const focus = document.activeElement as HTMLElement | null;
    // Join isn't one of them, so from there it goes on from the event.
    const at = all.includes(focus!) ? all.indexOf(focus!) : all.findIndex((b) => b.parentElement === focus?.closest(".agenda-row"));
    all[Math.max(0, Math.min(all.length - 1, at + step))]?.focus();
  }

  /** Kite remembers the choice. */
  toggle() {
    if (!this.isThere()) return;
    this.wanted = !this.wanted;
    localStorage.setItem("agenda", this.wanted ? "shown" : "hidden");
    if (!this.wanted && this.element.contains(document.activeElement)) $("list").focus();
    this.element.hidden = !this.wanted;
  }
}
