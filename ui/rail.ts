import { invoke } from "@tauri-apps/api/core";
import { answerButtons, sendAnswer, type Answer, type Asked } from "./answers";
import { preview, TONES, type Chip } from "./chips";
import { drawEvent, type CalendarEvent } from "./event-card";
import type { Invited } from "./email-day";
import { count, el, icon, size } from "./parts";
import { say } from "./toast";

/** A file, a link to one, or a video meeting. */
export interface Attachment extends Chip {
  /** Where a shared file is, or the number of a meeting. */
  note: string;
  size: number | null;
  version: number;
  /** Position of its email in the conversation. */
  message: number;
  /** A signature image, or a picture inside the text. */
  hidden: boolean;
  sender: string;
  tone: string;
  day: string;
  weekday: string;
  full: string;
}

/** The event on your calendar that an email is about. */
interface Invitation extends Asked {
  all: boolean;
  /** When it is now, if the email says something else. */
  moved: string | null;
  /** What else you have then. */
  also: string[];
  start: string;
  end: string;
}

const FILTERS = [
  { name: "All", noun: "attachments", has: (_: Attachment) => true },
  { name: "Images", noun: "images", has: (a: Attachment) => a.kind === "image" },
  { name: "Docs", noun: "docs", has: (a: Attachment) => ["pdf", "doc", "sheet", "slides"].includes(a.kind) },
  { name: "Other", noun: "other files", has: (a: Attachment) => ["zip", "event", "folder", "other"].includes(a.kind) },
];
/** Bigger pictures would take too long to fetch for a thumbnail. */
const MAX_THUMBNAIL = 5_000_000;
const MAX_EVENTS = 10;

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const isMeeting = (a: Attachment) => ["zoom", "teams", "meet"].includes(a.kind);

/** Every attachment in the conversation, on the right, with its meetings and shared files below. */
export class Rail {
  readonly element = $("rail");
  private readonly list = $("rail-list");
  /** Oldest first, with the hidden ones. */
  files: Attachment[] = [];
  private meetings: Attachment[] = [];
  /** What calendar files say. A file never changes, so this is asked once. */
  private readonly events = new Map<number, CalendarEvent | null>();
  /** By file, only the newest one about each event. */
  private invitations = new Map<number, Invitation>();
  private invitationsKey = "";
  private eventTimer = 0;
  private conversation = 0;
  private filter = FILTERS[0];
  private newestFirst = true;
  private showHidden = false;
  private active: Attachment | null = null;
  /** As listed, top to bottom. */
  private shown: Attachment[] = [];
  private drawn = "";
  private wanted = localStorage.getItem("rail") !== "hidden";

  /** Whether your day is above the attachments, which keeps this open without any. */
  private hasDay = false;
  /** An email is open, rather than a draft. Then there is something to check for AI. */
  private hasEmail = false;
  /** The invited event it is for, which is answered there. */
  private dayEvent: string | null = null;

  /** `invited` is told about the newest invitation that isn't over. */
  constructor(private readonly jump: (message: number) => void, private readonly invited: (conversation: number, invited: Invited | null) => void) {
    $("rail-sort").onclick = () => {
      this.newestFirst = !this.newestFirst;
      this.draw();
    };
    $("rail-show").onclick = () => {
      this.showHidden = !this.showHidden;
      this.draw();
      // They are listed last.
      if (this.showHidden) this.list.scrollTop = this.list.scrollHeight;
    };
  }

  private get real() {
    return this.files.filter((f) => !f.hidden);
  }

  get isOpen() {
    return !this.element.hidden;
  }

  setDay(there: boolean, event: string | null) {
    if (there === this.hasDay && event === this.dayEvent) return;
    [this.hasDay, this.dayEvent] = [there, event];
    this.draw();
  }

  show(conversation: number, files: Attachment[], meetings: Attachment[], hasEmail: boolean) {
    const key = JSON.stringify([conversation, files, meetings, hasEmail]);
    if (key === this.drawn) return;
    this.drawn = key;
    this.hasEmail = hasEmail;
    if (conversation !== this.conversation) {
      this.conversation = conversation;
      this.filter = FILTERS[0];
      this.showHidden = false;
      this.active = null;
      this.list.scrollTop = 0;
    }
    this.files = files;
    this.meetings = meetings;
    this.active = [...files, ...meetings].find((f) => this.active && f.id === this.active.id && f.url === this.active.url) ?? null;
    this.draw();
    clearTimeout(this.eventTimer);
    // Wait until J/K settles before using the network.
    if (files.some((f) => f.kind === "event")) this.eventTimer = window.setTimeout(() => void this.readEvents(conversation), 150);
  }

  private unread(file: Attachment) {
    return file.kind === "event" && file.id !== null && !this.events.has(file.id);
  }

  /** Fills in the calendar files. Until then, and if it fails, they are listed like any other file. */
  private async readEvents(conversation: number) {
    // One series of invitations can have many versions; only the newest are worth fetching by themselves.
    const files = this.files.filter((f) => this.unread(f)).slice(-MAX_EVENTS);
    await Promise.all(files.map(async (file) => {
      try {
        this.events.set(file.id!, await invoke<CalendarEvent | null>("event", { id: file.id }));
      } catch (e) {
        console.warn(e);
      }
    }));
    if (conversation !== this.conversation) return;
    this.draw();
    await this.findInvitations();
  }

  /** Looks on your calendars for the events in this conversation, also when those change. */
  async findInvitations() {
    const { conversation } = this;
    const newest = new Map<string, [number, CalendarEvent]>();
    for (const { id } of this.files) {
      const event = id !== null && this.events.get(id);
      if (event && event.about.uid && event.state !== "Reply") newest.set(`${event.about.uid} ${event.about.date}`, [id as number, event]);
    }
    const found = await Promise.all([...newest.values()].filter(([, e]) => e.state !== "Cancelled").map(async ([file, { about }]) => {
      const invitation = await invoke<Invitation | null>("invitation", { file, about }).catch((e) => (console.warn(e), null));
      return [file, invitation] as const;
    }));
    if (conversation !== this.conversation) return;
    this.invited(conversation, this.newestInvited(new Map(found)));
    const key = JSON.stringify(found);
    if (key === this.invitationsKey) return;
    this.invitationsKey = key;
    this.invitations = new Map(found.filter((f): f is [number, Invitation] => !!f[1]));
    this.draw();
  }

  private newestInvited(known: Map<number, Invitation | null>): Invited | null {
    for (const file of this.files.toReversed()) {
      const event = file.id !== null && this.events.get(file.id);
      if (!event || !known.has(file.id!)) continue;
      const found = known.get(file.id!);
      // Where your calendar has it counts, because it may have moved since.
      if (found) return { title: event.title, message: file.message, start: found.start, end: found.end, event: `${found.id} ${found.key}`, answer: found.answer, reply: (answer) => this.answer(found, answer) };
      if (!event.past && !event.repeats) return { title: event.title, message: file.message, start: event.start, end: event.end, event: null, answer: "none", reply: () => {} };
    }
    return null;
  }

  private async answer(invitation: Invitation, answer: Answer) {
    if (await sendAnswer(invitation, invitation.all ? "all" : "one", answer)) await this.findInvitations();
  }

  /** Answers the latest invitation in the conversation. */
  answerLatest(answer: Answer) {
    const latest = this.files.map((f) => f.id !== null && this.invitations.get(f.id)).filter((i) => !!i).at(-1);
    if (latest) return this.answer(latest, answer);
    say("There is no invitation here that you can answer.");
  }

  private drawInvitation(invitation: Invitation) {
    const { moved, also } = invitation;
    const others = also.length > 3 ? [...also.slice(0, 2), `and ${also.length - 2} more`] : also;
    return el("div", "k-invited",
      ...(moved ? [el("p", "", `Moved since: ${moved}`)] : []),
      ...(this.hasDay && this.dayEvent === `${invitation.id} ${invitation.key}` ? [] : [answerButtons(invitation.answer, (answer) => this.answer(invitation, answer))]),
      el("p", "", also.length ? `You also have ${others.join("; ")}` : "You have nothing else then"));
  }

  private draw() {
    const { real } = this;
    const hidden = this.files.length - real.length;
    const some = !!real.length || !!this.meetings.length;
    this.element.hidden = !this.wanted || (!some && !this.hasDay && !this.hasEmail);
    this.element.classList.toggle("is-bare", !some);
    $("rail-filters").hidden = !real.length;
    $("rail-count").textContent = String(real.length);
    $("rail-order").textContent = this.newestFirst ? "Newest" : "Oldest";
    $("rail-filters").replaceChildren(...FILTERS.map((f) => {
      const n = real.filter(f.has).length;
      const button = el("button", "", f.name, el("span", "k-seg-n", String(n)));
      button.type = "button";
      button.role = "tab";
      button.ariaSelected = String(f === this.filter);
      button.disabled = !n && f !== FILTERS[0];
      button.onclick = () => {
        this.filter = f;
        this.draw();
      };
      return button;
    }));
    const order = (files: Attachment[]) => (this.newestFirst ? files.toReversed() : files);
    const listed = order(real.filter(this.filter.has));
    const extra = this.showHidden ? order(this.files.filter((f) => f.hidden)) : [];
    const links = listed.filter((f) => f.url);
    const meetings = this.filter === FILTERS[0] ? order(this.meetings) : [];
    const groups: [string, Attachment[]][] = [];
    for (const file of listed.filter((f) => !f.url)) {
      if (groups.at(-1)?.[0] !== file.weekday) groups.push([file.weekday, []]);
      groups.at(-1)![1].push(file);
    }
    if (meetings.length) groups.push(["Meetings", meetings]);
    if (links.length) groups.push(["Shared files", links]);
    if (extra.length) groups.push(["Signature images", extra]);
    this.shown = groups.flatMap(([, files]) => files);
    this.list.replaceChildren(...groups.map(([name, files]) => el("div", "", el("div", "k-rail-day", name), ...files.map((f) => this.item(f)))));
    if (!listed.length && !meetings.length) this.list.prepend(el("div", "k-rail-empty", `No ${this.filter.noun} in this conversation`));
    $("rail-hidden").hidden = !hidden;
    $("rail-hidden-count").textContent = `${count(hidden, "signature image")} ${this.showHidden ? "shown" : "hidden"}`;
    $("rail-show").textContent = this.showHidden ? "Hide" : "Show";
  }

  private item(file: Attachment) {
    const event = file.id !== null && this.events.get(file.id);
    const extension = /\.([a-z0-9]{1,4})[a-z0-9]*$/i.exec(file.name)?.[1] ?? (file.url ? "link" : "file");
    const tile = el("span", `k-att-tile k-tone-${TONES[file.kind]}`, extension);
    if (isMeeting(file)) tile.replaceChildren(icon("video", 16));
    else if (file.kind === "folder") tile.replaceChildren(icon("folder", 16));
    // A page from a calendar
    else if (event) tile.replaceChildren(event.month, el("b", "", String(event.date)));
    if (tile.firstElementChild) tile.classList.add("has-icon");
    if (file.kind === "image" && file.id !== null && (file.size ?? 0) <= MAX_THUMBNAIL) {
      const picture = el("img");
      picture.loading = "lazy";
      picture.alt = "";
      picture.src = `kite-image://localhost/${file.id}`;
      picture.onerror = () => picture.remove();
      tile.append(picture);
    }
    const name = el("div", "k-att-name", el("span", "k-att-name-text", event ? event.title : file.name));
    if (file.version > 1) {
      const badge = el("span", "k-att-ver", `v${file.version}`);
      badge.title = "A changed version of a file sent earlier in this conversation";
      name.append(badge);
    }
    if (event && event.state) name.append(el("span", event.state === "Cancelled" ? "k-att-ver is-off" : "k-att-ver", event.state));
    const meta = el("div", "k-att-meta", ...(file.note ? [el("span", "k-att-note", file.note)] : [el("i", `k-file-dot k-dot-${file.tone}`), el("span", "k-att-sender", file.sender)]), "·", el("span", "k-att-date", file.day));
    const action = (symbol: string, title: string, run: () => unknown) => {
      const button = el("button", "k-icon-btn", icon(symbol));
      button.type = "button";
      button.title = title;
      button.ariaLabel = title;
      button.onclick = (e) => {
        e.stopPropagation();
        this.activate(file);
        void run();
      };
      return button;
    };
    const actions = el("span", "k-att-actions",
      file.url ? action("link", "Open in the browser · Space", () => this.preview(file)) : action("eye", "Quick Look · Space", () => this.preview(file)),
      action("jump", "Jump to email · Return", () => this.jump(file.message)),
      ...(file.url ? [] : [action("download", "Save to Downloads · ⌘S", () => this.save(file))]));
    const right = isMeeting(file) ? this.join(file) : el("span", "k-att-size", file.size === null ? "" : size(file.size));
    const row = el("div", "k-att", tile, el("div", "k-att-main", name, meta), right, actions);
    if (event) {
      const drawn = drawEvent(event);
      const invitation = this.invitations.get(file.id!);
      if (invitation) drawn.append(this.drawInvitation(invitation));
      row.append(drawn);
    }
    row.role = "option";
    row.title = `${event ? event.title : file.name} · ${file.sender} · ${file.full}`;
    row.ariaSelected = String(file === this.active);
    row.onclick = () => {
      this.activate(file);
      this.list.focus();
    };
    row.ondblclick = () => this.jump(file.message);
    return row;
  }

  /** The latest video meeting in the conversation. */
  joinLatest() {
    const invited = this.files.map((f) => f.id !== null && this.events.get(f.id)).filter((e) => !!e && !!e.join && !e.past && e.state !== "Cancelled");
    const url = this.meetings.at(-1)?.url ?? (invited.at(-1) || null)?.join;
    if (!url) return say("There is no meeting in this conversation.");
    return invoke("open_url", { url });
  }

  private join(file: Attachment) {
    const button = el("button", "k-btn k-btn-sm k-join", "Join");
    button.type = "button";
    button.title = `Join in ${file.name.replace(/ (meeting|webinar)$/, "")} · Space`;
    button.onclick = (e) => {
      e.stopPropagation();
      void this.preview(file);
    };
    return button;
  }

  private rows() {
    return [...this.list.querySelectorAll<HTMLElement>(".k-att")];
  }

  activate(file: Attachment | undefined) {
    if (!file) return;
    this.active = file;
    this.rows().forEach((row, i) => (row.ariaSelected = String(this.shown[i] === file)));
    this.rows()[this.shown.indexOf(file)]?.scrollIntoView({ block: "nearest" });
  }

  focus() {
    if (!this.real.length && !this.meetings.length) return say("There are no attachments in this conversation.");
    if (!this.isOpen) this.toggle();
    if (!this.active || !this.shown.includes(this.active)) this.activate(this.shown[0]);
    this.list.focus();
  }

  reveal() {
    if (!this.wanted) this.toggle();
  }

  /** Kite remembers the choice. */
  toggle() {
    this.wanted = !this.wanted;
    localStorage.setItem("rail", this.wanted ? "shown" : "hidden");
    this.draw();
  }

  move(step: number) {
    const at = this.active ? this.shown.indexOf(this.active) : -1;
    this.activate(this.shown[Math.max(0, Math.min(this.shown.length - 1, at + step))]);
  }

  jumpToActive() {
    if (this.active) this.jump(this.active.message);
  }

  previewActive() {
    if (this.active) void this.preview(this.active);
  }

  saveActive() {
    if (this.active) void this.save(this.active);
  }

  preview(file: Attachment) {
    return preview(file);
  }

  async save(file: Attachment) {
    if (isMeeting(file)) return say("A meeting can't be saved. Space joins it.");
    if (file.url) return invoke("open_url", { url: file.url });
    say(`Saving ${file.name}…`, { time: 60_000 });
    try {
      await invoke("save_attachment", { id: file.id });
      say(`Saved ${file.name} to Downloads`);
    } catch (e) {
      say(`Couldn't save ${file.name}: ${e}`, { time: 10_000 });
    }
  }
}
