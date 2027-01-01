import { invoke } from "@tauri-apps/api/core";
import type { Account } from "./accounts";
import { addDays, addMonths, bars, blocks, clock, dayNumber, daysBetween, heading, isLong, longDay, monthName, monthOf, move, range, times, today, touches, usualStart, weekdayName, type Bar, type Showing, type View } from "./calendar-layout";
import type { Command } from "./commands";
import { drawEvent, type CalendarEvent } from "./event-card";
import { answerButtons, sendAnswer, type Answer, type Asked } from "./answers";
import { askGuests, askWhich, EventEditor, type EventForm, type Group, type Start, type Target, type Which } from "./event-form";
import { isDay, later, moveBy, startAt, stretchTo, timeOn, until, type Span } from "./event-times";
import { parseEvent, ruleInWords, type Typed } from "./event-words";
import { pick, type Item } from "./menu";
import { pop } from "./motion";
import { count, el, icon, kbd } from "./parts";
import { say } from "./toast";

interface Calendar {
  id: number;
  accountId: number;
  name: string;
  tone: string;
  yours: boolean;
  shown: boolean;
}

/** Whether an account's calendar is in Kite, and how it is doing. */
interface Connection {
  id: number;
  connected: boolean;
  status: Account["status"];
}

interface Details {
  event: CalendarEvent;
  calendars: string[];
  url: string | null;
  yours: boolean;
  /** The conversation it was made from. */
  email: { id: number; subject: string } | null;
  /** Yours, if somebody asked you. */
  answer: Asked["answer"];
  unsure: boolean;
  waiting: boolean;
}

/** An event that you and somebody else changed. */
interface Conflict {
  id: number;
  account: number;
  title: string;
  deleted: boolean;
  /** What it is about, what you made it, and what they made it. */
  fields: [string, string, string][];
}

/** Following the mouse with an event, or with a new one. */
interface Drag {
  event: Showing | null;
  /** Only its end moves. */
  stretch: boolean;
  /** Where it was picked up: the day and the minute. */
  day: string;
  minute: number;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const page = $("calendar");
const body = $("cal-body");
const card = $("cal-card");
const VIEWS: View[] = ["day", "week", "month", "year"];
/** Height of an hour, and of a line in the month, in points. Also in the style sheet. */
const HOUR = 48;
/** Room at the bottom for a message, see `.k-toast`. */
const MESSAGES = 68;
const LINE = 20;

/** Your calendars, over the mail, which stays just as it was underneath. */
export class CalendarScreen {
  private view: View = "week";
  private at = today();
  private starts = usualStart();
  private calendars: Calendar[] = [];
  private events: Showing[] = [];
  private accounts: Account[] = [];
  private connections: Connection[] = [];
  private conflicts: Conflict[] = [];
  private readonly editor: EventEditor;
  /** The mouse chose last, so it says which event a key is for. */
  private pointing = false;
  /** What is asked right now, so that a second key press can't ask it twice. */
  private asking = false;
  /** The account being signed in to in the browser. */
  private connecting = 0;
  /** Something changed while an event was open. */
  private stale = false;
  /** The month in the sidebar, which can be another one than you are looking at. */
  private month = monthOf(today());
  private question = 0;
  private clock = 0;
  /** What the keys of the open card do. */
  /** The event on the card, and what you clicked to see it. */
  private shown: { event: Showing; from: HTMLElement } | null = null;
  private acts: Record<string, () => unknown> = {};
  /** What was drawn last, so a change of size can draw it again. */
  private redraw = () => {};

  constructor(private readonly back: () => void, private readonly openEmail: (thread: number) => unknown) {
    const saved = localStorage.getItem("calendar-view") as View | null;
    if (saved && VIEWS.includes(saved)) this.view = saved;
    $("cal-views").replaceChildren(...VIEWS.map((view) => {
      const button = el("button", "", view[0].toUpperCase() + view.slice(1));
      Object.assign(button, { type: "button", role: "tab", title: `${button.textContent} · ${view[0].toUpperCase()}`, onclick: () => this.show(view) });
      button.dataset.view = view;
      return button;
    }));
    $("cal-today").onclick = () => this.go(today());
    $("cal-before").onclick = () => this.step(-1);
    $("cal-after").onclick = () => this.step(1);
    $("cal-add").onclick = () => this.add();
    this.editor = new EventEditor({
      moved: (span) => this.drawGhost(span),
      closed: () => {
        this.drawGhost(null);
        if (this.isOpen) page.focus();
        else this.back();
        if (this.stale) void this.load();
      },
      done: (what) => {
        say(what, { undo: true, time: 10_000 });
        void this.load();
      },
    });
    body.addEventListener("pointerdown", (e) => this.press(e));
    body.addEventListener("pointermove", () => (this.pointing = true));
    body.addEventListener("dblclick", (e) => {
      if (this.view === "year" || (e.target as Element).closest("button")) return;
      const at = this.placeAt(e);
      if (!at) return;
      const start = timeOn(at.day, Math.floor(at.minute / 30) * 30);
      this.add(this.view === "month" ? { start: at.day, end: addDays(at.day, 1) } : { start, end: later(start, 60) });
    });
    addEventListener("mousedown", (e) => !card.contains(e.target as Node) && this.closeCard());
    new ResizeObserver(() => this.isOpen && this.view === "month" && this.redraw()).observe(body);
  }

  get isOpen() {
    return "calendar" in document.body.dataset;
  }

  /** Whether the keys belong to the event you are writing. */
  get isTyping() {
    return this.editor.hasFocus;
  }

  setAccounts(accounts: Account[]) {
    const names = (list: Account[]) => list.map((a) => a.email).join();
    const changed = names(accounts) !== names(this.accounts);
    this.accounts = accounts;
    if (changed && this.isOpen) void this.load();
  }

  async open() {
    if (this.isOpen) return page.focus();
    document.body.dataset.calendar = "";
    // An email must not keep the keys.
    page.focus();
    const start = await invoke<number | null>("week_start");
    this.starts = start ?? usualStart();
    this.clock = window.setInterval(() => this.tick(), 60_000);
    await this.load(true);
  }

  close() {
    if (!this.isOpen) return;
    clearInterval(this.clock);
    this.closeCard();
    this.editor.close();
    delete document.body.dataset.calendar;
    this.back();
  }

  /** Something changed at Google. An event you are reading stays open until you close it. */
  refresh() {
    if (!this.isOpen) return;
    if (card.hidden && !this.isBusy) void this.load();
    else this.stale = true;
  }

  /** You are in the middle of something that drawing again would spoil. */
  private get isBusy() {
    return this.editor.isOpen || this.asking || body.matches(".is-dragging, .is-stretching");
  }

  /** Reads everything again. `settle` scrolls to the time of day that matters. */
  async load(settle = false) {
    if (!this.isOpen) return;
    const mine = ++this.question;
    this.stale = false;
    const [from, to] = range(this.view, this.at, this.starts);
    const near = range("month", `${this.month}-01`, this.starts);
    try {
      const [accounts, calendars, events, busy, dots, conflicts] = await Promise.all([
        invoke<Connection[]>("calendar_accounts"),
        invoke<Calendar[]>("calendars"),
        this.view === "year" ? [] : invoke<Showing[]>("agenda", { from, to }),
        this.view === "year" ? invoke<Record<string, number>>("busy_days", { from, to }) : {},
        invoke<Record<string, number>>("busy_days", { from: near[0], to: near[1] }),
        invoke<Conflict[]>("event_conflicts"),
      ]);
      // Fast J/K presses can overtake each other; only the latest may win.
      if (mine !== this.question) return;
      this.connections = accounts;
      this.calendars = calendars;
      this.conflicts = conflicts;
      this.events = events;
      this.drawSidebar(dots);
      this.draw(busy, settle);
    } catch (e) {
      say(`Your calendar couldn't be shown: ${e}`, { time: 10_000 });
    }
  }

  private show(view: View) {
    this.view = view;
    localStorage.setItem("calendar-view", view);
    void this.load(true);
    page.focus();
  }

  private go(day: string, view = this.view) {
    const settle = view !== this.view;
    this.at = day;
    this.month = monthOf(day);
    if (settle) return this.show(view);
    void this.load();
  }

  private step(by: number) {
    this.go(move(this.view, this.at, by));
  }

  /** Time goes on: the line for now moves, and events end. */
  private tick() {
    if (!document.hidden && card.hidden && !this.isBusy) void this.load();
  }

  // The sidebar

  private drawSidebar(busy: Record<string, number>) {
    const title = el("div", "cal-mini-head", el("span", "", `${monthName(`${this.month}-01`)} ${this.month.slice(0, 4)}`));
    for (const [name, picture, by] of [["Previous month", "back", -1], ["Next month", "more", 1]] as const) {
      const button = el("button", "k-icon-btn", icon(picture, 12));
      Object.assign(button, { type: "button", title: name, ariaLabel: name });
      button.onclick = () => {
        this.month = monthOf(addMonths(`${this.month}-01`, by));
        void this.load();
      };
      title.append(button);
    }
    $("cal-mini").replaceChildren(title, this.drawMini(this.month, busy, "dots"));

    const several = this.accounts.length > 1;
    // With none at all, the page itself offers to connect them.
    const lists = this.accounts.map((account) => ({ account, own: this.calendars.filter((c) => c.accountId === account.id) })).filter(() => this.calendars.length);
    // Showing or hiding one must not lose your place among them.
    const list = $("cal-list");
    const place = [...list.querySelectorAll("button")].indexOf(document.activeElement as HTMLButtonElement);
    list.replaceChildren(...this.conflicts.map((conflict) => {
      const button = el("button", "k-btn k-btn-sm", "Choose");
      button.type = "button";
      button.onclick = () => this.askConflict(conflict);
      const note = el("div", "cal-note is-bad", el("p", "", `Somebody else changed "${conflict.title}" too.`), button);
      note.role = "status";
      return note;
    }), ...lists.flatMap(({ account, own }) => [
      el("div", "k-side-head", several ? account.email : "Calendars"),
      ...own.map((c) => {
        // Google names your main calendar after your address, which is the heading already.
        const name = c.name === account.email ? "Calendar" : c.name;
        const row = el("button", "k-side-item", el("i", `cal-swatch k-dot-${c.tone}`), el("span", "k-side-label", name));
        Object.assign(row, { type: "button", role: "checkbox", ariaChecked: String(c.shown), title: `${c.shown ? "Hide" : "Show"} ${name}${c.yours ? "" : " · you can only look at this one"}` });
        row.onclick = async () => {
          c.shown = !c.shown;
          row.ariaChecked = String(c.shown);
          await invoke("show_calendar", { id: c.id, shown: c.shown }).catch((e) => say(String(e)));
          await this.load();
        };
        return row;
      }),
      ...this.drawConnection(account, own.length > 0),
    ]));
    if (place >= 0) list.querySelectorAll("button")[place]?.focus({ preventScroll: true });
  }

  /** What an account needs from you, if anything. */
  private drawConnection(account: Account, connected: boolean): HTMLElement[] {
    if (!connected) return [this.connectButton(account, "Connect calendar")];
    const status = this.connections.find((c) => c.id === account.id)?.status;
    if (status?.state !== "stopped" && status?.state !== "retrying") return [];
    const note = el("p", "cal-note is-bad", status.state === "stopped" ? status.reason : `${status.reason} Kite will try again.`);
    note.role = "status";
    return status.state === "stopped" ? [note, this.connectButton(account, "Sign in again")] : [note];
  }

  private connectButton(account: Account, name: string) {
    const button = el("button", "k-btn k-btn-sm cal-connect", this.connecting === account.id ? "Finish in your browser…" : name);
    button.type = "button";
    button.disabled = this.connecting !== 0;
    button.onclick = async () => {
      this.connecting = account.id;
      void this.load();
      try {
        await invoke("connect_calendar", { id: account.id });
        say(`The calendar of ${account.email} is connected.`);
      } catch (e) {
        say(String(e), { time: 15_000 });
      } finally {
        this.connecting = 0;
        this.refresh();
      }
    };
    return button;
  }

  /** A month in small. The year shades its busy days; the sidebar gives them a dot. */
  private drawMini(month: string, busy: Record<string, number>, how: "dots" | "shades") {
    const [first, last] = range("month", `${month}-01`, this.starts);
    const [from, to] = range(this.view, this.at, this.starts);
    const now = today();
    const grid = el("div", `cal-mini is-${how}`);
    for (let i = 0; i < 7; i++) grid.append(el("span", "cal-mini-day", weekdayName(addDays(first, i))[0]));
    for (let day = first; day <= last; day = addDays(day, 1)) {
      const events = busy[day] ?? 0;
      const inside = monthOf(day) === month;
      const button = el("button", "", String(dayNumber(day)));
      Object.assign(button, { type: "button", title: `${longDay(day)}${events ? ` · ${count(events, "event")}` : ""}` });
      button.classList.toggle("is-out", !inside);
      button.classList.toggle("is-shown", how === "dots" && day >= from && day <= to && this.view !== "year" && (this.view !== "month" || inside));
      if (day === now && inside) button.ariaCurrent = "date";
      if (events && (inside || how === "dots")) button.dataset.busy = String(events > 5 ? 3 : events > 2 ? 2 : 1);
      button.onclick = () => this.go(day, how === "shades" ? "day" : this.view === "year" ? "week" : this.view);
      grid.append(button);
    }
    return grid;
  }

  // The views

  private draw(busy: Record<string, number>, settle: boolean) {
    this.closeCard();
    $("cal-title").textContent = heading(this.view, this.at, this.starts);
    for (const button of $("cal-views").children) (button as HTMLElement).ariaSelected = String((button as HTMLElement).dataset.view === this.view);
    body.dataset.view = this.view;
    const [first] = range(this.view, this.at, this.starts);
    this.redraw = () => {
      // Drawing again must not lose the place, or the event you are on.
      const hours = body.querySelector(".cal-hours");
      const [top, focus] = [hours?.scrollTop, (document.activeElement as HTMLElement | null)?.dataset.event];
      body.replaceChildren(!this.calendars.length ? this.drawNone() : this.view === "year" ? this.drawYear(busy) : this.view === "month" ? this.drawMonth(first) : this.drawDays(first, this.view === "day" ? 1 : 7));
      const now = body.querySelector(".cal-hours");
      if (now) now.scrollTop = settle || top === undefined ? this.usualScroll(now.clientHeight) : top;
      settle = false;
      if (this.editor.isOpen) this.drawGhost(this.editor.time);
      if (focus) this.eventButtons().find((b) => b.dataset.event === focus)?.focus({ preventScroll: true });
    };
    this.redraw();
  }

  /** The current time a third of the way down, or else the morning. */
  private usualScroll(height: number) {
    const [from, to] = range(this.view, this.at, this.starts);
    const now = new Date();
    const hour = today() >= from && today() <= to ? now.getHours() + now.getMinutes() / 60 - height / HOUR / 3 : 7;
    // Not later than the morning would be, unless it is evening.
    return Math.max(0, Math.round(Math.max(hour, 7) * HOUR - 12));
  }

  private drawNone() {
    const page = el("div", "cal-none", el("h2", "", "Your calendars aren't connected yet"));
    if (!this.accounts.length) page.append(el("p", "", "Add an account first, from the command menu."));
    else {
      page.append(el("p", "", "Google asks for this separately from your mail. Kite can then see your calendars, and see and change what is on them."));
      page.append(...this.accounts.map((account) => this.connectButton(account, `Connect ${account.email}`)));
    }
    return page;
  }

  /** One day, or a week of them, with the hours down the side. */
  private drawDays(first: string, count: number) {
    const days = Array.from({ length: count }, (_, i) => addDays(first, i));
    const now = today();
    const heads = el("div", "cal-heads", el("span"), ...days.map((day) => {
      const button = el("button", "", el("span", "", weekdayName(day)), el("b", "", String(dayNumber(day))));
      Object.assign(button, { type: "button", title: longDay(day), onclick: () => this.go(day, "day") });
      if (day === now) button.ariaCurrent = "date";
      return button;
    }));
    const long = bars(this.events.filter(isLong), first, count);
    const above = el("div", "cal-above", ...long.map((bar) => this.drawBar(bar, 1)));
    above.hidden = !long.length;

    const labels = el("div", "cal-labels", ...Array.from({ length: 23 }, (_, i) => {
      const label = el("span", "", clock(`${String(i + 1).padStart(2, "0")}:00`));
      label.style.top = `${(i + 1) * HOUR}px`;
      return label;
    }));
    const columns = days.map((day) => {
      const column = el("div", "cal-day");
      column.role = "group";
      column.dataset.day = day;
      column.ariaLabel = longDay(day);
      for (const { event, from, to, left, width } of blocks(this.events, day)) {
        const button = this.drawButton(event, "cal-block");
        const tall = ((to - from) / 60) * HOUR - 2;
        Object.assign(button.style, { top: `${(from / 60) * HOUR + 1}px`, height: `${tall}px`, left: `${left * 100}%`, width: `calc(${width * 100}% - 2px)` });
        button.append(el("b", "", event.title), el("span", "", times(event)));
        // Three lines fit from three quarters of an hour or so.
        if (tall >= 52 && event.place) button.append(el("span", "", event.place));
        if (tall < 34) {
          button.classList.add("is-short");
          button.style.lineHeight = `${tall}px`;
        }
        column.append(button);
      }
      if (day === now) {
        const at = new Date();
        const line = el("i", "cal-now");
        line.style.top = `${((at.getHours() * 60 + at.getMinutes()) / 60) * HOUR}px`;
        column.append(line);
      }
      return column;
    });
    // The top stays in view as the hours scroll, inside the same box so that a scrollbar can't shift one from the other.
    const view = el("div", "cal-hours", el("div", "cal-top", heads, above), el("div", "cal-grid", labels, ...columns));
    view.style.setProperty("--days", String(count));
    return view;
  }

  private drawMonth(first: string) {
    const [, last] = range("month", this.at, this.starts);
    const weeks = (daysBetween(first, last) + 1) / 7;
    const now = today();
    // What fits under the number of the day.
    const room = Math.max(1, Math.floor((body.clientHeight - 28) / weeks / LINE - 1.8));
    const view = el("div", "cal-month", el("div", "cal-names", ...Array.from({ length: 7 }, (_, i) => el("span", "", weekdayName(addDays(first, i))))));
    for (let w = 0; w < weeks; w++) {
      const start = addDays(first, w * 7);
      const row = el("div", "cal-week");
      const lines = bars(this.events, start, 7);
      for (let i = 0; i < 7; i++) {
        const day = addDays(start, i);
        const here = lines.filter((bar) => bar.at <= i && bar.at + bar.days > i);
        // The last line says how many are left out.
        const most = here.some((bar) => bar.line >= room) ? room - 1 : room;
        const cell = el("div", "cal-cell");
        cell.dataset.day = day;
        // Without its end, it would go on to the edge.
        cell.style.gridColumn = `${i + 1} / ${i + 2}`;
        cell.classList.toggle("is-out", monthOf(day) !== monthOf(this.at));
        const number = el("button", "cal-number", String(dayNumber(day)));
        Object.assign(number, { type: "button", title: longDay(day), onclick: () => this.go(day, "day") });
        number.style.gridColumn = String(i + 1);
        if (day === now) number.ariaCurrent = "date";
        row.append(cell, number);
        const left = here.filter((bar) => bar.line >= most).length;
        if (left) {
          const more = el("button", "cal-more", `${left} more`);
          Object.assign(more, { type: "button", title: `Show all of ${longDay(day)}`, onclick: () => this.go(day, "day") });
          more.style.gridArea = `${room + 1} / ${i + 1}`;
          row.append(more);
        }
        // A bar over several days ends where it is left out of one.
        for (const bar of here.filter((b) => b.line < most)) {
          const starts = bar.at === i || lines.length === 0 || !fits(lines, bar, i - 1, room);
          if (!starts) continue;
          let days = 1;
          while (i + days < bar.at + bar.days && fits(lines, bar, i + days, room)) days++;
          row.append(this.drawBar({ ...bar, at: i, days, before: bar.before || i > bar.at, after: bar.after || i + days < bar.at + bar.days }, 2));
        }
      }
      view.append(row);
    }
    return view;
  }

  private drawYear(busy: Record<string, number>) {
    const year = this.at.slice(0, 4);
    return el("div", "cal-year", ...Array.from({ length: 12 }, (_, i) => {
      const month = `${year}-${String(i + 1).padStart(2, "0")}`;
      const name = el("button", "cal-month-name", monthName(`${month}-01`));
      Object.assign(name, { type: "button", title: `Open ${name.textContent}`, onclick: () => this.go(`${month}-01`, "month") });
      if (month === monthOf(today())) name.ariaCurrent = "date";
      return el("section", "", name, this.drawMini(month, busy, "shades"));
    }));
  }

  /** An event on one line: filled if it is about whole days, else a dot and the time. */
  private drawBar({ event, at, days, line, before, after }: Bar, firstLine: number) {
    const button = this.drawButton(event, "cal-bar");
    button.style.gridArea = `${line + firstLine} / ${at + 1 + (firstLine === 1 ? 1 : 0)} / auto / span ${days}`;
    button.classList.toggle("is-before", before);
    button.classList.toggle("is-after", after);
    if (isLong(event) || days > 1) return button.append(el("b", "", event.title)), button;
    button.classList.add("is-line");
    button.prepend(el("i", `k-file-dot k-dot-${this.tone(event)}`));
    button.append(el("span", "", clock(event.start).replace(" ", "").toLowerCase().replace("m", "")), el("b", "", event.title));
    return button;
  }

  private tone = (event: Showing) => this.calendars.find((c) => c.id === event.calendars[0])?.tone ?? "lilac";

  private drawButton(event: Showing, name: string) {
    const names = event.calendars.map((id) => this.calendars.find((c) => c.id === id)).filter((c) => !!c);
    const button = el("button", `cal-event ${name} k-tone-${this.tone(event)}`);
    button.type = "button";
    button.dataset.event = `${event.id} ${event.key}`;
    const answer = { no: "You declined", maybe: "You said maybe", none: "You haven't answered", yes: "", "": "" }[event.answer];
    const [first, last] = touches(event);
    const when = event.allDay ? (first === last ? "All day" : `${longDay(first)} – ${longDay(last)}`) : times(event);
    button.title = [event.title, when, event.place, answer, names.map((c) => c.name).join(", "), event.unsure ? "Kite can't work out when this repeats" : "", event.waiting ? "Waiting to reach Google Calendar" : ""].filter(Boolean).join("\n");
    if (event.past) button.classList.add("is-past");
    button.classList.toggle("is-yours", event.yours);
    button.classList.toggle("is-waiting", event.waiting);
    if (answer) button.classList.add(`is-${event.answer}`);
    // One dot for each calendar it is on.
    if (names.length > 1) button.append(el("span", "cal-dots", ...names.map((c) => el("i", `k-file-dot k-dot-${c.tone}`))));
    button.onclick = () => void this.openCard(event, button);
    return button;
  }

  // The card

  /** Also for an event outside the calendar, which has to say its tone itself. */
  async openCard(event: Showing, from: HTMLElement, tone = this.tone(event)) {
    const mine = ++this.question;
    let details: Details | null;
    try {
      details = await invoke<Details | null>("event_details", { id: event.id, key: event.key });
    } catch (e) {
      return say(String(e));
    }
    // You may have gone somewhere else meanwhile.
    if (mine !== this.question || !from.isConnected || getComputedStyle(from).visibility === "hidden") return;
    if (!details) return this.isOpen ? void this.load() : say("That event is gone.");
    if (!this.isOpen) this.closeCard();
    const { event: about, calendars, url, unsure, yours, waiting, answer, email } = details;
    const drawn = drawEvent(about);
    if (unsure) drawn.append(el("p", "k-event-notes", "Kite can't work out when this repeats, so only its first date is shown."));
    const foot = el("div", "cal-card-foot", el("i", `cal-swatch k-dot-${tone}`), el("span", "", calendars.map((name) => (this.accounts.length === 1 && name === this.accounts[0].email ? "Calendar" : name)).join(", ")));
    if (url) {
      const open = el("button", "k-btn k-btn-ghost k-btn-sm", "Open in Google Calendar");
      open.type = "button";
      open.onclick = () => void invoke("open_url", { url });
      foot.append(open);
    }
    if (waiting) drawn.append(el("p", "k-event-notes", "Waiting to reach Google Calendar."));
    if (email) {
      const from = el("button", "k-btn k-btn-ghost k-btn-sm cal-from-email", icon("mail", 12), el("span", "", email.subject || "The email it came from"));
      Object.assign(from, { type: "button", title: "Open the email this came from", onclick: () => this.openEmail(email.id) });
      drawn.append(from);
    }
    if (yours && answer) drawn.append(answerButtons(answer, (chosen) => this.answer({ ...event, answer, owner: about.organizer }, chosen)));
    const title = el("h2", "", about.title);
    const act = (name: string, key: string, run: () => unknown) => {
      const button = el("button", "k-btn k-btn-ghost k-btn-sm", name, kbd(key));
      button.type = "button";
      button.onclick = () => void run();
      return button;
    };
    const acts = el("div", "cal-card-acts");
    this.acts = { ...(event.yours && { e: () => this.edit(event) }), ...(yours && { "#": () => this.remove(event) }) };
    if (this.acts.e) acts.append(act("Edit", "E", this.acts.e));
    if (this.acts["#"]) acts.append(act("Delete", "#", this.acts["#"]));
    this.shown = { event, from };
    const copy = el("button", "k-btn k-btn-ghost k-btn-sm k-btn-icon", icon("duplicate"));
    Object.assign(copy, { type: "button", title: "Duplicate", ariaLabel: "Duplicate", onclick: () => void this.duplicate() });
    acts.append(copy);
    card.replaceChildren(title, drawn, foot, acts);
    card.ariaLabel = about.title;
    card.hidden = false;
    from.classList.add("is-open");
    this.beside(card, from.getBoundingClientRect());
  }

  /** Puts a panel beside something, wherever there is room. Messages show at the bottom, so it stays above them. */
  private beside(panel: HTMLElement, box: DOMRect) {
    // Measured at its full size.
    panel.classList.remove("is-popping");
    const [own, all] = [panel.getBoundingClientRect(), { right: innerWidth, bottom: innerHeight }];
    const zoom = own.width / panel.offsetWidth || 1;
    const right = box.right + 8 + own.width <= all.right - 8;
    const left = right ? box.right + 8 : box.left - 8 - own.width >= 8 ? box.left - 8 - own.width : Math.min(Math.max(8, box.left), all.right - own.width - 8);
    const below = right || box.left - 8 - own.width >= 8 ? box.top : box.bottom + 4;
    panel.style.left = `${left / zoom}px`;
    const top = Math.max(8, Math.min(below, all.bottom - own.height - MESSAGES * zoom));
    panel.style.top = `${top / zoom}px`;
    // Out of what it is about, like a bubble.
    const inside = (at: number, size: number) => Math.max(0, Math.min(at, size)) / zoom;
    pop(panel, inside(box.left + box.width / 2 - left, own.width), inside(box.top + box.height / 2 - top, own.height));
  }

  /**
   * A key pressed while an event is open over the inbox, where E and # would otherwise be for an email.
   * Returns whether it was used, or `null` if it is for whatever is underneath.
   */
  cardKey(chord: string): boolean | null {
    if (card.hidden || this.isOpen || chord.startsWith("cmd+")) return null;
    if (chord === "escape") return this.closeCard();
    if (chord === "e" || chord === "#") return void this.acts[chord]?.(), true;
    if (chord === "tab" || chord === "shift+tab") return false;
    if (!card.contains(document.activeElement)) this.closeCard();
    return null;
  }

  /** Whether there was one to close. */
  closeCard() {
    if (card.hidden) return false;
    card.hidden = true;
    this.shown = null;
    for (const open of document.querySelectorAll(":is(.cal-event, .agenda-event).is-open")) open.classList.remove("is-open");
    if (this.stale) void this.load();
    return true;
  }

  // Adding and changing

  /** The calendars you may add to. An event can only move within its own account. */
  private groups(account?: number): Group[] {
    return this.accounts.filter((a) => account === undefined || a.id === account).map((a) => ({
      name: a.email,
      calendars: this.calendars.filter((c) => c.yours && c.accountId === a.id).map((c) => ({ id: c.id, name: c.name })),
    })).filter((g) => g.calendars.length);
  }

  /** The next half hour if today is in view, else nine in the morning. */
  private usualTime(): Span {
    const [from, to] = range(this.view, this.at, this.starts);
    const now = new Date();
    const inView = today() >= from && today() <= to;
    const start = inView ? timeOn(today(), Math.ceil((now.getHours() * 60 + now.getMinutes() + 1) / 30) * 30) : timeOn(this.at, 540);
    return { start, end: later(start, 60) };
  }

  /** Opens the calendar where a new event would be, with what is known about it filled in. */
  async addFrom({ fields, account, ...more }: Start) {
    if (this.editor.isOpen) return this.editor.focus();
    if (fields.start) [this.at, this.month] = [fields.start.slice(0, 10), monthOf(fields.start)];
    if (this.view === "year") this.view = "week";
    if (this.isOpen) await this.load();
    else await this.open();
    this.add(fields.start && fields.end ? { start: fields.start, end: fields.end } : undefined, fields, account, more);
  }

  /** The same without leaving the mail: the form opens beside `from`. Without a time it starts at the next half hour, or in the morning after a working day. */
  async addBeside({ fields, account, ...more }: Start, from: HTMLElement, span = soon()) {
    if (this.editor.isOpen) return this.editor.focus();
    this.calendars = await invoke<Calendar[]>("calendars");
    if (from.isConnected) this.add(span, fields, account, more, from);
  }

  /** From words such as "Lunch with Ann Friday 1pm for 45 min". You see it in the form before it is saved. */
  async type() {
    const shown = (typed: string): Item<Typed> => {
      const found = parseEvent(typed);
      const day = isDay(found.start) ? [longDay(found.start), ...(addDays(found.start, 1) < found.end ? [longDay(addDays(found.end, -1))] : [])].join(" – ") : `${longDay(found.start.slice(0, 10))}, ${times(found)}`;
      return { name: found.title || "New event", hint: [found.guessed ? "No time given" : day, ruleInWords(found.rule), found.place].filter(Boolean).join(" · "), value: found };
    };
    const typed = await pick<Typed>("Such as: Lunch with Ann Friday 1pm for 45 min", [], shown);
    if (!typed) return;
    const { title, start, end, place, rule, guessed } = typed;
    await this.addFrom({ fields: { title, place, rule, repeating: ruleInWords(until(rule, "")), ...(guessed ? {} : { start, end }) } });
  }

  /** A new event, in the calendar you used last. */
  add(span = this.usualTime(), known: Partial<EventForm> = {}, account = 0, more: Pick<Start, "suggested" | "email"> = {}, from?: HTMLElement) {
    if (this.editor.isOpen) return this.editor.focus();
    const groups = this.groups();
    const own = groups.flatMap((g) => g.calendars);
    if (!own.length) return say(this.calendars.length ? "There is no calendar here that you may change." : "Connect a calendar first.");
    this.closeCard();
    const last = Number(localStorage.getItem("calendar-add"));
    const theirs = this.calendars.filter((c) => c.accountId === account).map((c) => c.id);
    const calendar = own.find((c) => c.id === known.calendar) ?? ((account && (own.find((c) => c.id === last && theirs.includes(c.id)) ?? own.find((c) => theirs.includes(c.id)))) || (own.find((c) => c.id === last) ?? own[0]));
    this.openEditor(null, { title: "", rule: "", repeating: "", place: "", notes: "", guests: [], meet: false, ...known, ...span, calendar: calendar.id, repeats: false, first: true, owner: null }, groups, more, from);
  }

  private openEditor(target: Target, event: EventForm, groups: Group[], more: Pick<Start, "suggested" | "email"> = {}, from?: HTMLElement) {
    this.editor.open(target, event, groups, more);
    this.drawGhost(event);
    const near = from ?? body.querySelector(".cal-ghost") ?? (target && this.buttonOf(target)) ?? [...body.querySelectorAll(".is-target")].at(-1);
    const box = near?.getBoundingClientRect() ?? body.getBoundingClientRect();
    // Not over the rest of that day.
    const column = from?.closest("aside")?.getBoundingClientRect();
    this.beside($("cal-form"), column ? new DOMRect(column.left, box.top, column.width, box.height) : box);
  }

  private buttonOf = ({ id, key }: { id: number; key: string }) => this.eventButtons().find((b) => b.dataset.event === `${id} ${key}`);

  /** The event a key is for: the open one, else the one under the mouse, else the one you moved to. */
  private get chosen() {
    const button = body.querySelector<HTMLElement>(".cal-event.is-open") ?? (this.pointing ? body.querySelector<HTMLElement>("[data-event]:hover") : null) ?? (document.activeElement as HTMLElement | null);
    return this.events.find((e) => `${e.id} ${e.key}` === button?.dataset.event);
  }

  /** What there is to know before changing an event. `null` if you can't, which it says. */
  private async formOf(event: Showing, deleting = false) {
    try {
      const form = await invoke<EventForm>("event_form", { id: event.id, key: event.key });
      if (!form.owner || deleting) return form;
      say(`Only ${form.owner} can change this event.`);
    } catch (e) {
      say(String(e));
    }
    return null;
  }

  private async edit(event = this.chosen) {
    if (this.editor.isOpen) return this.editor.focus();
    if (!event) return say("Point at an event first, or go to one with N.");
    const form = await this.formOf(event);
    if (!form || this.editor.isOpen) return;
    this.closeCard();
    // The form is on the calendar, where you can see what else is on.
    if (!this.isOpen) {
      [this.at, this.month] = [event.start.slice(0, 10), monthOf(event.start)];
      if (this.view === "year") this.view = "week";
      await this.open();
    }
    this.openEditor({ id: event.id, key: event.key }, form, this.groups(this.calendars.find((c) => c.id === form.calendar)?.accountId));
  }

  /** Opens the form for a new event that is just like this one. Nothing is added until you save it. */
  private async duplicate() {
    if (this.editor.isOpen) return this.editor.focus();
    const from = this.shown?.from;
    const event = this.shown?.event ?? (this.isOpen ? this.chosen : undefined);
    if (!event) return say(this.isOpen ? "Point at an event first, or go to one with N." : "Open an event first.");
    try {
      const { start, end, ...fields } = await invoke<EventForm>("event_copy", { id: event.id, key: event.key });
      if (this.editor.isOpen) return;
      const account = this.calendars.find((c) => c.id === fields.calendar)?.accountId;
      // Over the mail it stays there, beside what you clicked.
      if (this.isOpen || !from) this.add({ start, end }, fields, account);
      else await this.addBeside({ fields, account }, from, { start, end });
    } catch (e) {
      say(String(e));
    }
  }

  /** Asks which dates and whether to tell the guests, then does it. Returns whether it was done. */
  private async settle(form: EventForm, what: string, run: (which: Which, notify: boolean) => Promise<unknown>, done: (notify: boolean) => string) {
    const which = await askWhich(form, what);
    if (!which) return false;
    const notify = await askGuests(form.guests, form.owner);
    if (notify === null) return false;
    await run(which, notify);
    say(done(notify), { undo: true, time: 10_000 });
    return true;
  }

  private async answer(event: Asked & Pick<Showing, "repeats">, answer: Answer) {
    if (this.asking || answer === event.answer) return;
    this.asking = true;
    try {
      const which = event.repeats ? await pick<"one" | "all">("It repeats. Answer for which ones?", [{ name: "Only this one", value: "one" }, { name: "All of them", value: "all" }]) : "one";
      if (which && (await sendAnswer(event, which, answer))) this.closeCard();
    } finally {
      this.asking = false;
      if (card.hidden) void this.load();
    }
  }

  private async answerChosen(answer: Answer) {
    const event = this.chosen;
    if (!event) return say("Point at an event first, or go to one with N.");
    const details = await invoke<Details | null>("event_details", { id: event.id, key: event.key });
    if (!details?.yours || !details.answer) return say("Nobody asked you to this one.");
    await this.answer({ ...event, answer: details.answer, owner: details.event.organizer }, answer);
  }

  private async remove(event = this.chosen) {
    if (this.asking || this.editor.isOpen) return;
    if (!event) return say("Point at an event first, or go to one with N.");
    this.asking = true;
    try {
      const form = await this.formOf(event, true);
      if (!form) return;
      const { id, key } = event;
      const done = await this.settle(form, "Delete", (which, notify) => invoke("delete_event", { id, key, which, notify }),
        (notify) => `Deleted "${event.title}".${notify ? " The guests are told in 10 seconds." : ""}`);
      if (done) this.closeCard();
    } catch (e) {
      say(String(e));
    } finally {
      this.asking = false;
      if (card.hidden) void this.load();
    }
  }

  private async moveTo(event: Showing, span: Span) {
    this.asking = true;
    try {
      const form = await this.formOf(event);
      if (!form) return;
      const { id, key } = event;
      await this.settle(form, "Move", (which, notify) => invoke("change_event", { id, key, which, fields: span, notify }),
        (notify) => `Moved "${event.title}".${notify ? " The guests are told in 10 seconds." : ""}`);
    } catch (e) {
      say(String(e));
    } finally {
      this.asking = false;
      this.drawGhost(null);
      void this.load();
    }
  }

  /** Shows where an event will be. `null` takes that away. */
  private drawGhost(span: Span | null, event: Showing | null = null) {
    for (const ghost of body.querySelectorAll(".cal-ghost")) ghost.remove();
    for (const day of body.querySelectorAll(".is-target")) day.classList.remove("is-target");
    if (!span) return;
    const shown: Showing = { id: 0, key: "", calendars: event?.calendars ?? [], title: event?.title ?? "", ...span, allDay: isDay(span.start), place: "", answer: "", repeats: false, unsure: false, past: false, yours: true, waiting: false };
    const [first, last] = touches(shown);
    for (const day of body.querySelectorAll<HTMLElement>("[data-day]")) {
      if (day.dataset.day! < first || day.dataset.day! > last) continue;
      if (this.view === "month" || isLong(shown)) {
        day.classList.add("is-target");
        continue;
      }
      for (const { from, to } of blocks([shown], day.dataset.day!)) {
        const tall = ((to - from) / 60) * HOUR - 2;
        const ghost = el("div", `cal-event cal-block cal-ghost k-tone-${event ? this.tone(event) : "sky"}`, el("b", "", shown.title || "New event"), el("span", "", times(shown)));
        Object.assign(ghost.style, { top: `${(from / 60) * HOUR + 1}px`, height: `${tall}px`, left: "0", width: "calc(100% - 2px)" });
        if (tall < 34) {
          ghost.classList.add("is-short");
          ghost.style.lineHeight = `${tall}px`;
        }
        day.append(ghost);
      }
    }
  }

  // The mouse

  /** The day and the minute under the mouse, or nearest to it. */
  private placeAt({ clientX: x, clientY: y }: { clientX: number; clientY: number }) {
    let best: { day: string; minute: number; far: number } | null = null;
    for (const day of body.querySelectorAll<HTMLElement>("[data-day]")) {
      const box = day.getBoundingClientRect();
      const across = Math.max(box.left - x, x - box.right, 0);
      const down = this.view === "month" ? Math.max(box.top - y, y - box.bottom, 0) : 0;
      const far = across + down;
      if (!best || far < best.far) best = { day: day.dataset.day!, minute: Math.max(0, Math.min(1440, ((y - box.top) / box.height) * 1440)), far };
    }
    return best;
  }

  private press(e: PointerEvent) {
    const target = e.target as Element;
    if (e.button || this.view === "year" || this.isBusy) return;
    const button = target.closest<HTMLElement>("[data-event]");
    if (!button && (target.closest("button") || !target.closest(".cal-day, .cal-week"))) return;
    const event = button ? this.events.find((x) => `${x.id} ${x.key}` === button.dataset.event) : null;
    const at = this.placeAt(e);
    if (event === undefined || !at) return;
    const box = button?.getBoundingClientRect();
    // Only where it really ends.
    const stretch = !!box && button!.matches(".cal-block") && !!event?.yours && e.clientY > box.bottom - 7 && box.height > 14 && touches(event)[1] === at.day;
    this.drag(e, { event, stretch, day: at.day, minute: at.minute }, button);
  }

  private drag(start: PointerEvent, from: Drag, button: HTMLElement | null) {
    const { event, stretch } = from;
    const days = this.view === "month" || (!!event && isLong(event));
    let last: { clientX: number; clientY: number } = start;
    let span: Span | null = null;
    let scrolling = 0;
    const hours = body.querySelector<HTMLElement>(".cal-hours");
    const listening = new AbortController();
    const on = { signal: listening.signal, capture: true };
    const stop = () => {
      listening.abort();
      clearInterval(scrolling);
      body.classList.remove("is-dragging", "is-stretching");
      button?.classList.remove("is-moving");
    };
    const update = () => {
      const at = this.placeAt(last);
      if (!at) return;
      const over = daysBetween(from.day, at.day) * 1440;
      if (event) {
        const by = over + (days ? 0 : at.minute - from.minute);
        span = stretch ? stretchTo(event, timeOn(at.day, Math.round(at.minute / 15) * 15)) : days ? startAt(event, later(event.start, over)) : moveBy(event, by);
      } else if (days) {
        const [a, b] = [from.day, at.day].sort();
        span = { start: a, end: addDays(b, 1) };
      } else {
        // Within the day it started on.
        const [a, b] = [from.minute, at.day === from.day ? at.minute : over > 0 ? 1440 : 0].sort((x, y) => x - y);
        const first = Math.floor(a / 15) * 15;
        span = { start: timeOn(from.day, first), end: timeOn(from.day, Math.max(first + 15, Math.ceil(b / 15) * 15)) };
      }
      this.drawGhost(span, event);
    };
    const begin = () => {
      if (event && !event.yours) {
        stop();
        this.swallowClick();
        return void this.formOf(event);
      }
      this.closeCard();
      body.classList.add(stretch ? "is-stretching" : "is-dragging");
      button?.classList.add("is-moving");
      // The hours scroll by themselves near their edges.
      if (hours && !days) scrolling = window.setInterval(() => {
        const box = hours.getBoundingClientRect();
        const top = box.top + (hours.querySelector<HTMLElement>(".cal-top")?.offsetHeight ?? 0);
        const by = last.clientY < top + 16 ? -8 : last.clientY > box.bottom - 16 ? 8 : 0;
        if (!by) return;
        hours.scrollTop += by;
        update();
      }, 16);
    };
    window.addEventListener("pointermove", (e) => {
      last = e;
      if (!span) {
        if (Math.hypot(e.clientX - start.clientX, e.clientY - start.clientY) < 4) return;
        begin();
        if (listening.signal.aborted) return;
      }
      update();
    }, on);
    window.addEventListener("pointerup", () => {
      stop();
      if (!span) return;
      this.swallowClick();
      if (!event) return this.add(span);
      if (span.start === event.start && span.end === event.end) return this.drawGhost(null);
      void this.moveTo(event, span);
    }, on);
    const cancel = () => {
      stop();
      if (span) this.drawGhost(null);
    };
    window.addEventListener("pointercancel", cancel, on);
    window.addEventListener("blur", (e) => e.target === window && cancel(), on);
    window.addEventListener("keydown", (e) => {
      if (e.key !== "Escape" || !span) return;
      e.preventDefault();
      e.stopPropagation();
      cancel();
      this.swallowClick();
    }, on);
  }

  /** Letting go of something you dragged isn't a click on it. */
  private swallowClick() {
    const stop = (e: Event) => {
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("click", stop, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", stop, { capture: true }), 0);
  }

  // Two versions

  private askConflict({ id, title, deleted, fields }: Conflict) {
    const dialog = $<HTMLDialogElement>("conflict");
    $("conflict-title").textContent = deleted ? `You deleted "${title}", but somebody else has changed it` : `You and somebody else changed "${title}"`;
    $("conflict-fields").replaceChildren(...(deleted || !fields.length ? [] : [["", "Yours", "Theirs"], ...fields].flatMap(([name, mine, theirs]) => [el("dt", "", name), el("dd", "", mine), el("dd", "", theirs)])));
    const answer = (button: string, name: string, mine: boolean) => {
      $(button).textContent = name;
      $(button).onclick = async () => {
        dialog.close();
        await invoke("resolve_conflict", { id, mine }).catch((e) => say(String(e)));
        await this.load();
      };
    };
    answer("conflict-mine", deleted ? "Delete it" : "Keep yours", true);
    answer("conflict-theirs", deleted ? "Keep it" : "Keep theirs", false);
    $("conflict-later").onclick = () => dialog.close();
    dialog.onkeydown = (e) => e.stopPropagation();
    dialog.onclose = () => page.focus();
    dialog.showModal();
  }

  // Keys

  private eventButtons = () => [...body.querySelectorAll<HTMLElement>("[data-event]")];

  /** To the next or previous event in view, by time. */
  private nextEvent(by: 1 | -1) {
    const order = new Map(this.events.map((e, i) => [`${e.id} ${e.key}`, i]));
    const all = this.eventButtons().sort((a, b) => order.get(a.dataset.event!)! - order.get(b.dataset.event!)!);
    if (!all.length) return;
    const at = all.indexOf(document.activeElement as HTMLElement);
    // Start with what comes next today.
    const soon = this.events.findIndex((e) => !e.past && !e.allDay);
    const start = all.findIndex((b) => order.get(b.dataset.event!)! >= soon);
    const to = at < 0 ? all[Math.max(0, start)] : all[Math.max(0, Math.min(all.length - 1, at + by))];
    const wasOpen = this.closeCard();
    this.pointing = false;
    to.focus();
    to.scrollIntoView({ block: "nearest" });
    if (wasOpen) to.click();
  }

  private async setStart(day: number) {
    this.starts = day;
    await invoke("set_week_start", { day });
    await this.load();
  }

  private async toggleReminders() {
    const { on } = await invoke<{ on: boolean }>("reminders");
    await invoke("set_reminders", { on: !on });
    say(on ? "Reminders are off." : "Reminders are on, while Kite is running.");
  }

  /** From a reminder. */
  async openDay(day: string) {
    this.at = day;
    this.month = monthOf(day);
    if (this.isOpen) return this.go(day);
    await this.open();
  }

  commands(): Omit<Command, "group">[] {
    const where: Command["where"] = ["calendar"];
    return [
      { name: "Day", keys: ["d"], where, run: () => this.show("day") },
      { name: "Week", keys: ["w"], where, run: () => this.show("week") },
      { name: "Month", keys: ["m"], where, run: () => this.show("month") },
      { name: "Year", keys: ["y"], where, run: () => this.show("year") },
      { name: "Today", keys: ["t"], where, run: () => this.go(today()) },
      { name: "Later", keys: ["j", "arrowright"], where, run: () => this.step(1) },
      { name: "Earlier", keys: ["k", "arrowleft"], where, run: () => this.step(-1) },
      { name: "Next event", keys: ["n"], where, run: () => this.nextEvent(1) },
      { name: "Previous event", keys: ["p"], where, run: () => this.nextEvent(-1) },
      { name: "New event", keys: ["c"], where, run: () => this.add() },
      { name: "Type an event", keys: ["q"], where, run: () => this.type() },
      { name: "Edit event", keys: ["e"], where, run: () => this.edit() },
      { name: "Delete event", keys: ["#"], where, run: () => this.remove() },
      { name: "Duplicate event", also: ["Copy event"], keys: [], where: ["calendar", "list", "reader", "rail", "agenda"], run: () => this.duplicate() },
      { name: "Answer yes", keys: [], where, run: () => this.answerChosen("yes") },
      { name: "Answer maybe", keys: [], where, run: () => this.answerChosen("maybe") },
      { name: "Answer no", keys: [], where, run: () => this.answerChosen("no") },
      { name: "Close the event", keys: ["escape"], where, run: () => this.closeCard() || void this.editor.cancel(), hidden: true },
      { name: "Turn reminders on or off", keys: [], where, run: () => this.toggleReminders() },
      { name: "Start weeks on Monday", keys: [], where, run: () => this.setStart(1) },
      { name: "Start weeks on Sunday", keys: [], where, run: () => this.setStart(0) },
      { name: "Back to mail", keys: ["g i", "u"], where, run: () => this.close() },
    ];
  }
}

/** An hour at a time people meet, not too long from now. */
function soon(now = new Date()): Span {
  const next = Math.ceil((now.getHours() * 60 + now.getMinutes() + 1) / 30) * 30;
  const start = next < 540 ? timeOn(today(now), 540) : next > 1080 ? timeOn(addDays(today(now), 1), 540) : timeOn(today(now), next);
  return { start, end: later(start, 60) };
}

/** Whether a line is shown on a day of the month, which may need its last line to say how many are left out. */
function fits(lines: Bar[], bar: Bar, day: number, room: number) {
  const full = lines.some((b) => b.at <= day && b.at + b.days > day && b.line >= room);
  return bar.line < (full ? room - 1 : room);
}
