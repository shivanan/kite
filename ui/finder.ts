import { invoke } from "@tauri-apps/api/core";
import { pattern, rangesIn } from "./matches";
import { count, el } from "./parts";
import type { Reader } from "./reader";
import type { Strip } from "./strip";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const box = $<HTMLInputElement>("find");
const note = $("find-note");
const toggle = $("find-quoted");
/** More than anyone steps through, and few enough to draw at once. */
const MOST = 2000;

interface Match {
  range: Range;
  /** Its email's position, or -1 in the subject above them. */
  email: number;
}

/** Search inside the open conversation. */
export class Finder {
  private matches: Match[] = [];
  private at = -1;
  private quoted = false;
  /** Quotes and emails that were folded before the search. */
  private unfolded: HTMLDetailsElement[] = [];
  /** Where you were when you started, so that typing on doesn't wander off. */
  private from = 0;
  private turn = 0;
  private timer = 0;

  constructor(private readonly reader: Reader, private readonly strip: Strip, private readonly thread: () => number) {
    box.addEventListener("input", () => {
      clearTimeout(this.timer);
      // Quotes are most of a long conversation, so wait for a pause.
      this.timer = window.setTimeout(() => void this.search(), this.quoted ? 200 : 0);
    });
    toggle.onclick = () => this.setQuoted(!this.quoted);
    $("find-up").onclick = () => this.step(-1);
    $("find-down").onclick = () => this.step(1);
    $("find-close").onclick = () => this.close();
    // They leave the cursor where it is.
    for (const button of $("finding").querySelectorAll("button")) button.onmousedown = (e) => e.preventDefault();
  }

  get isOpen() {
    return !$("finding").hidden;
  }

  open() {
    if (!this.isOpen) {
      this.from = this.reader.top;
      $("finding").hidden = false;
      document.body.dataset.finding = "";
    }
    box.focus();
    box.select();
  }

  /** `stay` leaves the focus alone, as when another conversation opens. */
  close(stay = false) {
    if (!this.isOpen) return;
    this.turn++;
    clearTimeout(this.timer);
    this.reader.keepingPlace(() => {
      this.clear();
      this.fold();
    });
    box.value = "";
    toggle.ariaChecked = "false";
    this.quoted = false;
    $("finding").hidden = true;
    delete document.body.dataset.finding;
    if (!stay) this.reader.frame.focus();
  }

  /** The page was loaded again, so everything in it is new. */
  again() {
    this.unfolded = [];
    this.refresh();
  }

  /** Something in the page changed. */
  refresh() {
    if (this.isOpen) void this.search(true);
  }

  key(chord: string) {
    if (chord === "enter" || chord === "arrowdown") this.step(1);
    else if (chord === "shift+enter" || chord === "arrowup") this.step(-1);
    else if (chord === "escape") this.close();
    else return false;
    return true;
  }

  private setQuoted(on: boolean) {
    this.quoted = on;
    toggle.ariaChecked = String(on);
    if (!on) this.reader.keepingPlace(() => this.fold());
    void this.search();
    box.focus();
  }

  private step(by: number) {
    if (!this.matches.length) return;
    this.show((this.at + by + this.matches.length) % this.matches.length);
  }

  /** `still` marks what is there without moving. */
  private async search(still = false) {
    const turn = ++this.turn;
    const words = pattern(box.value);
    const typed = box.value;
    if (!words) return this.clear();
    if (this.quoted) {
      const waiting = await this.inQuotes(typed);
      if (turn !== this.turn) return;
      if (waiting.some(([message]) => this.reader.isWaiting(message))) {
        const quotes = await invoke<[number, string][]>("quotes_with", { thread: this.thread(), words: typed });
        if (turn !== this.turn) return;
        this.reader.fillQuotes(quotes);
      }
    }
    const { parts } = this.reader;
    const skip = `style, summary${this.quoted ? "" : ", .kite-quote"}`;
    this.clear();
    const add = (root: Element | null, email: number, evenHidden = false) => {
      if (!root) return 0;
      const found = rangesIn(root, words, skip, MOST - this.matches.length, evenHidden);
      this.matches.push(...found.map((range) => ({ range, email })));
      return found.length;
    };
    const inSubject = add($("subject"), -1);
    const hits = parts.map((part, email) => {
      // Folded away until it has a match.
      const to = [...part.querySelectorAll(":scope > .kite-head > .kite-to")].reduce((sum, list) => sum + add(list, email, true), 0);
      part.classList.toggle("kite-to-found", to > 0);
      return to + add(part.querySelector(":scope > .k-card-body"), email);
    });
    const emails = hits.filter(Boolean).length;
    parts.forEach((part, i) => {
      part.classList.toggle("kite-miss", emails > 0 && !hits[i]);
      part.querySelector(":scope > summary > .k-card-hits")!.textContent = hits[i] ? count(hits[i], "match", "matches") : "";
    });
    // Emails and quotes with a match unfold until you're done.
    for (const { range } of this.matches) {
      const folded = () => range.startContainer.parentElement?.closest<HTMLDetailsElement>("details:not([open])");
      for (let part = folded(); part; part = folded()) {
        part.open = true;
        this.unfolded.push(part);
      }
    }
    this.strip.showHits(hits);
    this.describe(this.matches.length - inSubject, emails, inSubject);
    this.paint("kite-hit", this.matches);
    // The first one from where you started.
    const next = this.matches.findIndex((m) => m.email >= 0 && this.reader.bottomOf(m.range) >= this.from);
    if (this.matches.length) this.show(Math.max(0, next), still);
    else $("find-count").textContent = "0 of 0";
    if (this.quoted) return;
    const more = (await this.inQuotes(typed)).reduce((sum, [, hits]) => sum + hits, 0);
    if (turn !== this.turn || !more) return;
    const button = el("button", "", `+${more.toLocaleString()} in quoted text`);
    button.type = "button";
    button.title = "Search quoted text too";
    button.onclick = () => this.setQuoted(true);
    note.append(" · ", button);
  }

  private inQuotes(words: string) {
    return invoke<[number, number][]>("quote_hits", { thread: this.thread(), messages: this.reader.messages, words });
  }

  private describe(inEmails: number, emails: number, inSubject: number) {
    const total = inEmails + inSubject;
    const found = !total ? "No matches" : !inEmails ? `${count(inSubject, "match", "matches")} in the subject`
      : `${count(inEmails, "match", "matches")}${total >= MOST ? " or more" : ""} in ${count(emails, "email")}${inSubject ? " and the subject" : ""}`;
    note.replaceChildren(`${found} · To, Cc, Subject${this.quoted ? ", body and quoted text" : " and body"}`);
    note.hidden = false;
  }

  private show(index: number, still = false) {
    this.at = index;
    const match = this.matches[index];
    $("find-count").textContent = `${(index + 1).toLocaleString()} of ${this.matches.length.toLocaleString()}${this.matches.length >= MOST ? "+" : ""}`;
    this.paint("kite-hit-now", [match]);
    // The subject is always in view.
    if (!still && match.email >= 0) this.reader.reveal(match.range, match.email);
  }

  /** Colours text without touching the page itself. */
  private paint(name: string, matches: Match[]) {
    for (const view of [window, this.reader.frame.contentWindow as unknown as typeof window]) {
      const here = matches.filter((m) => (m.email < 0) === (view === window)).map((m) => m.range);
      if (here.length) view.CSS.highlights.set(name, new view.Highlight(...here));
      else view.CSS.highlights.delete(name);
    }
  }

  private clear() {
    this.matches = [];
    this.at = -1;
    this.paint("kite-hit", []);
    this.paint("kite-hit-now", []);
    for (const part of this.reader.parts) {
      part.classList.remove("kite-miss", "kite-to-found");
      part.querySelector(":scope > summary > .k-card-hits")!.textContent = "";
    }
    this.strip.showHits(null);
    note.hidden = true;
    $("find-count").textContent = "";
  }

  private fold() {
    for (const quote of this.unfolded.splice(0)) quote.open = false;
  }
}
