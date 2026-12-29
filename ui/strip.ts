import { avatar, count, el, icon } from "./parts";

export interface Message {
  id: number;
  sender: string;
  initials: string;
  tone: string;
  /** "Today" or "Dec 22". */
  day: string;
  full: string;
  unread: boolean;
}

/** One stop per email, down the left of a conversation. */
export class Strip {
  private readonly head = document.getElementById("strip-count")!;
  private readonly stops = document.getElementById("stops")!;
  private drawn = "";
  private at = -1;
  private hits: number[] | null = null;

  constructor(private readonly go: (index: number) => void) {}

  /** `files` is the number of attachments on each email. */
  show(messages: Message[], files: number[]) {
    const key = JSON.stringify([messages, files]);
    if (key === this.drawn) return;
    this.drawn = key;
    this.stops.replaceChildren(...messages.map((message, i) => {
      const face = el("span", "stop-face", avatar(message.initials, message.tone));
      if (message.unread) face.append(el("span", "stop-unread"));
      const clip = el("span", "stop-files", ...(files[i] ? [icon("clip", 12), String(files[i])] : []));
      const stop = el("button", "stop", face, el("span", message.day.length > 6 ? "stop-day with-year" : "stop-day", message.day), clip);
      stop.type = "button";
      stop.title = [message.sender, message.full, files[i] ? count(files[i], "attachment") : "", message.unread ? "unread" : ""].filter(Boolean).join(", ");
      stop.ariaLabel = stop.title;
      stop.onclick = () => this.go(i);
      return stop;
    }));
    const at = this.at;
    this.at = -1;
    this.mark(at);
    this.showHits(this.hits?.length === messages.length ? this.hits : null);
  }

  /** While you search: how many matches each email has. */
  showHits(hits: number[] | null) {
    this.hits = hits;
    const stops = [...this.stops.children];
    const found = hits?.filter(Boolean).length ?? 0;
    this.head.textContent = hits ? `${found} of ${stops.length}` : count(stops.length, "email");
    stops.forEach((stop, i) => {
      stop.classList.toggle("stop-miss", found > 0 && !hits![i]);
      stop.querySelector(".stop-hits")?.remove();
      if (hits?.[i]) stop.querySelector(".stop-face")!.append(el("span", "stop-hits", hits[i] > 99 ? "99+" : String(hits[i])));
    });
  }

  mark(index: number) {
    if (index === this.at) return;
    this.stops.children[this.at]?.removeAttribute("aria-current");
    this.at = index;
    const stop = this.stops.children[index];
    stop?.setAttribute("aria-current", "true");
    stop?.scrollIntoView({ block: "nearest" });
  }
}
