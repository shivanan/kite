import { invoke } from "@tauri-apps/api/core";
import { answerButtons, type Answer, type Asked } from "./answers";
import { blocks, clock, dayNumber, isLong, longDay, shortMonth, times, touches, weekdayName, type Showing } from "./calendar-layout";
import { isDay, later, timeOn, type Span } from "./event-times";
import { timesAhead, type Mention, type Said } from "./mentioned-times";
import { count, el } from "./parts";

/** An invitation in the conversation. */
export interface Invited extends Span {
  title: string;
  /** Position of its email in the conversation. */
  message: number;
  /** The event, once it is on your calendar. */
  event: string | null;
  /** Yours so far, and how to give it. */
  answer: Asked["answer"];
  reply: (answer: Answer) => unknown;
}

interface Actions {
  /** Starts an event at a time, beside where you clicked. */
  add: (span: Span, from: HTMLElement) => unknown;
  open: (event: Showing, from: HTMLElement, tone: string) => unknown;
  /** Whether there is a day to see, and the invited event if it is for that. */
  changed: (there: boolean, event: string | null) => void;
}

const $ = (id: string) => document.getElementById(id) as HTMLElement;
/** Height of an hour. Also in the style sheet. */
const HOUR = 40;

/** Your day beside an email that has an invitation or talks about a time. It is only there once a calendar is connected. */
export class EmailDay {
  private readonly element = $("day");
  private readonly hours = $("day-hours");
  private calendars: { id: number; tone: string }[] = [];
  private conversation = 0;
  private mentions: Mention[] = [];
  private invited: Invited | null = null;
  private chosen = 0;
  private question = 0;
  private drawn = "";

  constructor(private readonly actions: Actions) {
    // A click leaves the keys with the email.
    this.element.addEventListener("mousedown", (e) => e.preventDefault());
  }

  /** An invitation says more than words, unless a newer email talks about another time. */
  private get asked(): (Span & Partial<Mention & Invited>) | null {
    const mention = this.mentions[this.chosen];
    return this.invited && (!mention || this.invited.message >= mention.message) ? this.invited : (mention ?? null);
  }

  get isShown() {
    return !!this.calendars.length && !!this.asked;
  }

  /** The time the email talks about, which a new event can start with. */
  get mention(): Mention | undefined {
    return this.asked === this.invited ? undefined : this.mentions[this.chosen];
  }

  /** Where that is drawn. */
  get place() {
    return this.element.getClientRects().length ? this.element.querySelector<HTMLElement>(".day-asked") : null;
  }

  show(conversation: number, said: Said[]) {
    if (conversation !== this.conversation) [this.conversation, this.chosen, this.invited, this.drawn] = [conversation, 0, null, ""];
    this.mentions = timesAhead(said);
    this.chosen = Math.min(this.chosen, Math.max(0, this.mentions.length - 1));
    void this.draw();
  }

  invite(conversation: number, invited: Invited | null) {
    if (conversation !== this.conversation) return;
    this.invited = invited;
    void this.draw();
  }

  /** Something changed on your calendars, or one was connected. */
  async refresh() {
    try {
      this.calendars = await invoke("calendars");
    } catch (e) {
      // Emails don't need it.
      console.warn(e);
    }
    await this.draw();
  }

  private async draw() {
    const mine = ++this.question;
    const { asked } = this;
    this.element.hidden = !this.isShown;
    this.actions.changed(this.isShown, asked?.event ?? null);
    if (!asked || !this.isShown) return;
    const day = asked.start.slice(0, 10);
    const title = `${weekdayName(day)}, ${shortMonth(day)} ${dayNumber(day)}`;
    if ($("day-title").textContent !== title) {
      // Never another day's events under this one's name.
      this.hours.replaceChildren();
      $("day-note").textContent = "";
      $("day-above").replaceChildren();
      $("day-answer").replaceChildren();
    }
    $("day-title").textContent = title;
    $("day-title").title = longDay(day);
    let [events, taken]: [Showing[], (Span & { title: string })[]] = [[], []];
    try {
      [events, taken] = await Promise.all([invoke<Showing[]>("agenda", { from: day, to: day }), invoke<(Span & { title: string })[]>("busy_times", { from: day, to: day })]);
    } catch (e) {
      if (mine === this.question) $("day-note").textContent = `Your calendar couldn't be read: ${e}`;
      return;
    }
    if (mine !== this.question) return;
    const key = JSON.stringify([asked, this.mentions, this.chosen, events, taken, this.calendars]);
    if (key === this.drawn) return;
    const first = !this.drawn;
    this.drawn = key;

    const own = asked.event ? events.find((e) => `${e.id} ${e.key}` === asked.event) : undefined;
    const busy = taken.filter((t) => t.start < asked.end && t.end > asked.start && !(own && t.title === own.title && t.start === own.start));
    this.drawChoices();
    const free = !busy.length ? "You're free then" : `You have ${busy[0].title}${busy.length > 1 ? ` and ${count(busy.length - 1, "other")}` : ""} then`;
    $("day-note").replaceChildren(...(asked.words ? [el("span", "", `“${asked.words}”`)] : []), ...(isDay(asked.start) ? [] : [el("b", busy.length ? "" : "is-free", free)]));
    $("day-answer").replaceChildren(...(asked.event && asked.reply ? [answerButtons(asked.answer!, asked.reply)] : []));
    $("day-above").replaceChildren(...events.filter(isLong).map((e) => this.event(e, "cal-bar")));
    this.drawHours(day, events, asked, own);
    if (first) this.hours.scrollTop = ((isDay(asked.start) ? 480 : Number(asked.start.slice(11, 13)) * 60 - 90) / 60) * HOUR;
  }

  /** The other times in the same email. */
  private drawChoices() {
    const many = this.asked !== this.invited && this.mentions.length > 1;
    $("day-choices").hidden = !many;
    $("day-choices").replaceChildren(...(many ? this.mentions : []).map((m, i) => {
      const button = el("button", "", `${weekdayName(m.start.slice(0, 10))} ${clock(m.start)}`);
      Object.assign(button, { type: "button", role: "tab", ariaSelected: String(i === this.chosen), onclick: () => {
        [this.chosen, this.drawn] = [i, ""];
        void this.draw();
      } });
      return button;
    }));
  }

  private tone = (event: Showing) => this.calendars.find((c) => c.id === event.calendars[0])?.tone ?? "sky";

  private event(event: Showing, name: string) {
    const button = el("button", `cal-event ${name} k-tone-${this.tone(event)}`, el("b", "", event.title));
    const when = event.allDay ? "All day" : times(event);
    Object.assign(button, { type: "button", title: [event.title, when, event.place].filter(Boolean).join("\n"), onclick: () => void this.actions.open(event, button, this.tone(event)) });
    button.classList.toggle("is-past", event.past);
    if (event.answer === "no" || event.answer === "maybe" || event.answer === "none") button.classList.add(`is-${event.answer}`);
    return button;
  }

  private drawHours(day: string, events: Showing[], asked: Span & Partial<Mention & Invited>, own?: Showing) {
    const labels = el("div", "day-labels", ...Array.from({ length: 23 }, (_, i) => {
      const label = el("span", "", clock(timeOn(day, (i + 1) * 60)));
      label.style.top = `${(i + 1) * HOUR}px`;
      return label;
    }));
    // Every half hour can start an event as long as the one asked for.
    const long = isDay(asked.start) ? 60 : Math.max(15, (Date.parse(`${asked.end}Z`) - Date.parse(`${asked.start}Z`)) / 60_000);
    const grid = el("div", "day-grid", ...Array.from({ length: 48 }, (_, i) => {
      const start = timeOn(day, i * 30);
      const cell = el("div", "day-half");
      cell.dataset.time = `+ ${clock(start)}`;
      cell.title = `New event at ${clock(start)}`;
      cell.onclick = () => void this.actions.add({ start, end: later(start, long) }, cell);
      return cell;
    }));
    const wanted: Showing = { id: -1, key: "", calendars: [], title: "", start: asked.start, end: asked.end, allDay: false, place: "", answer: "", repeats: false, unsure: false, past: false, yours: false, waiting: false };
    const shown = [...events, ...(own || isDay(asked.start) ? [] : [wanted])].filter((e) => touches(e)[0] <= day);
    for (const { event, from, to, left, width } of blocks(shown, day)) {
      let block: HTMLElement;
      if (event !== wanted) block = this.event(event, "cal-block");
      else if (asked.title !== undefined) block = el("div", "cal-event cal-block day-asked", el("b", "", asked.title));
      else {
        block = el("button", "cal-event cal-block day-asked", el("b", "", "Create event"));
        Object.assign(block, { type: "button", title: `New event, ${times(asked)}`, onclick: () => void this.actions.add({ start: asked.start, end: asked.end }, block) });
      }
      block.append(el("span", "", times(event)));
      if (event === own) block.classList.add("is-asked");
      const tall = ((to - from) / 60) * HOUR - 2;
      Object.assign(block.style, { top: `${(from / 60) * HOUR + 1}px`, height: `${tall}px`, left: `${left * 100}%`, width: `calc(${width * 100}% - 2px)` });
      if (tall < 34) {
        block.classList.add("is-short");
        block.style.lineHeight = `${tall}px`;
      }
      grid.append(block);
    }
    const { scrollTop } = this.hours;
    this.hours.replaceChildren(labels, grid);
    this.hours.scrollTop = scrollTop;
  }
}
