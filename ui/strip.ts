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

  constructor(private readonly go: (index: number) => void) {}

  /** `files` is the number of attachments on each email. */
  show(messages: Message[], files: number[]) {
    const key = JSON.stringify([messages, files]);
    if (key === this.drawn) return;
    this.drawn = key;
    this.head.textContent = count(messages.length, "email");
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
