import { invoke } from "@tauri-apps/api/core";
import type { Account } from "./accounts";
import { addDays, addMonths, bars, blocks, clock, dayNumber, daysBetween, heading, isLong, longDay, monthName, monthOf, move, range, times, today, touches, weekdayName, type Bar, type Showing, type View } from "./calendar-layout";
import type { Command } from "./commands";
import { drawEvent, type CalendarEvent } from "./event-card";
import { count, el, icon } from "./parts";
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
  unsure: boolean;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const page = $("calendar");
const body = $("cal-body");
const card = $("cal-card");
const VIEWS: View[] = ["day", "week", "month", "year"];
/** Height of an hour, and of a line in the month, in points. Also in the style sheet. */
const HOUR = 48;
const LINE = 20;

/** The day weeks start on where you live, unless you chose another. */
function usualStart() {
  type Week = { firstDay: number };
  try {
    const locale = new Intl.Locale(navigator.language) as Intl.Locale & { getWeekInfo?: () => Week; weekInfo?: Week };
    return ((locale.getWeekInfo?.() ?? locale.weekInfo)?.firstDay ?? 7) % 7;
  } catch {
    return 0;
  }
}

/** Your calendars, over the mail, which stays just as it was underneath. */
export class CalendarScreen {
  private view: View = "week";
  private at = today();
  private starts = usualStart();
  private calendars: Calendar[] = [];
  private events: Showing[] = [];
  private accounts: Account[] = [];
  private connections: Connection[] = [];
  /** Why no calendar can be connected just now. */
  private wait: string | null = null;
  /** The account being signed in to in the browser. */
  private connecting = 0;
  /** Something changed while an event was open. */
  private stale = false;
  /** The month in the sidebar, which can be another one than you are looking at. */
  private month = monthOf(today());
  private question = 0;
  private clock = 0;
  /** What was drawn last, so a change of size can draw it again. */
  private redraw = () => {};

  constructor(private readonly back: () => void) {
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
    addEventListener("mousedown", (e) => !card.contains(e.target as Node) && this.closeCard());
    new ResizeObserver(() => this.isOpen && this.view === "month" && this.redraw()).observe(body);
  }

  get isOpen() {
    return "calendar" in document.body.dataset;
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
    delete document.body.dataset.calendar;
    this.back();
  }

  /** Something changed at Google. An event you are reading stays open until you close it. */
  refresh() {
    if (!this.isOpen) return;
    if (card.hidden) void this.load();
    else this.stale = true;
  }

  /** Reads everything again. `settle` scrolls to the time of day that matters. */
  async load(settle = false) {
    const mine = ++this.question;
    this.stale = false;
    const [from, to] = range(this.view, this.at, this.starts);
    const near = range("month", `${this.month}-01`, this.starts);
    try {
      const [{ accounts, wait }, calendars, events, busy, dots] = await Promise.all([
        invoke<{ accounts: Connection[]; wait: string | null }>("calendar_accounts"),
        invoke<Calendar[]>("calendars"),
        this.view === "year" ? [] : invoke<Showing[]>("agenda", { from, to }),
        this.view === "year" ? invoke<Record<string, number>>("busy_days", { from, to }) : {},
        invoke<Record<string, number>>("busy_days", { from: near[0], to: near[1] }),
      ]);
      // Fast J/K presses can overtake each other; only the latest may win.
      if (mine !== this.question) return;
      this.connections = accounts;
      this.wait = wait;
      this.calendars = calendars;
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
    if (!document.hidden && card.hidden) void this.load();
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
    list.replaceChildren(...lists.flatMap(({ account, own }) => [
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
    if (!connected) return this.wait ? [el("p", "cal-note", this.wait)] : [this.connectButton(account, "Connect calendar")];
    const status = this.connections.find((c) => c.id === account.id)?.status;
    if (status?.state !== "stopped" && status?.state !== "retrying") return [];
    const note = el("p", "cal-note is-bad", status.state === "stopped" ? status.reason : `${status.reason} Kite will try again.`);
    note.role = "status";
    return status.state === "stopped" && !this.wait ? [note, this.connectButton(account, "Sign in again")] : [note];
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
    else if (this.wait) page.append(el("p", "", this.wait));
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
    button.title = [event.title, when, event.place, answer, names.map((c) => c.name).join(", "), event.unsure ? "Kite can't work out when this repeats" : ""].filter(Boolean).join("\n");
    if (event.past) button.classList.add("is-past");
    if (answer) button.classList.add(`is-${event.answer}`);
    // One dot for each calendar it is on.
    if (names.length > 1) button.append(el("span", "cal-dots", ...names.map((c) => el("i", `k-file-dot k-dot-${c.tone}`))));
    button.onclick = () => void this.openCard(event, button);
    return button;
  }

  // The card

  private async openCard(event: Showing, from: HTMLElement) {
    const mine = ++this.question;
    let details: Details | null;
    try {
      details = await invoke<Details | null>("event_details", { id: event.id, key: event.key });
    } catch (e) {
      return say(String(e));
    }
    if (mine !== this.question || !from.isConnected) return;
    if (!details) return void this.load();
    const { event: about, calendars, url, unsure } = details;
    const drawn = drawEvent(about);
    if (unsure) drawn.append(el("p", "k-event-notes", "Kite can't work out when this repeats, so only its first date is shown."));
    const foot = el("div", "cal-card-foot", el("i", `cal-swatch k-dot-${this.tone(event)}`), el("span", "", calendars.map((name) => (this.accounts.length === 1 && name === this.accounts[0].email ? "Calendar" : name)).join(", ")));
    if (url) {
      const open = el("button", "k-btn k-btn-ghost k-btn-sm", "Open in Google Calendar");
      open.type = "button";
      open.onclick = () => void invoke("open_url", { url });
      foot.append(open);
    }
    const title = el("h2", "", about.title);
    card.replaceChildren(title, drawn, foot);
    card.ariaLabel = about.title;
    card.hidden = false;
    from.classList.add("is-open");
    // Beside the event, wherever there is room.
    const [box, own, all] = [from.getBoundingClientRect(), card.getBoundingClientRect(), page.getBoundingClientRect()];
    const zoom = own.width / card.offsetWidth || 1;
    const right = box.right + 8 + own.width <= all.right - 8;
    const left = right ? box.right + 8 : box.left - 8 - own.width >= 8 ? box.left - 8 - own.width : Math.min(Math.max(8, box.left), all.right - own.width - 8);
    const below = right || box.left - 8 - own.width >= 8 ? box.top : box.bottom + 4;
    card.style.left = `${left / zoom}px`;
    card.style.top = `${Math.max(8, Math.min(below, all.bottom - own.height - 8)) / zoom}px`;
  }

  /** Whether there was one to close. */
  private closeCard() {
    if (card.hidden) return false;
    card.hidden = true;
    body.querySelector(".is-open")?.classList.remove("is-open");
    if (this.stale) void this.load();
    return true;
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
    to.focus();
    to.scrollIntoView({ block: "nearest" });
    if (wasOpen) to.click();
  }

  private async setStart(day: number) {
    this.starts = day;
    await invoke("set_week_start", { day });
    await this.load();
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
      { name: "Close the event", keys: ["escape"], where, run: () => this.closeCard(), hidden: true },
      { name: "Start weeks on Monday", keys: [], where, run: () => this.setStart(1) },
      { name: "Start weeks on Sunday", keys: [], where, run: () => this.setStart(0) },
      { name: "Back to mail", keys: ["g i", "u"], where, run: () => this.close() },
    ];
  }
}

/** Whether a line is shown on a day of the month, which may need its last line to say how many are left out. */
function fits(lines: Bar[], bar: Bar, day: number, room: number) {
  const full = lines.some((b) => b.at <= day && b.at + b.days > day && b.line >= room);
  return bar.line < (full ? room - 1 : room);
}
