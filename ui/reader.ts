import { invoke } from "@tauri-apps/api/core";

/** How far below the top an email stops when you jump to it. */
const INSET = 16;
/** An email counts as the current one once its top is above this. */
const LINE = 80;

/** How big the text of emails can be, next to the rest of Kite. */
export const SIZES = [0.85, 1, 1.15, 1.3, 1.5, 1.75, 2];

const calm = matchMedia("(prefers-reduced-motion: reduce)");

/** Moves around inside the open conversation. Its page runs no scripts, so Kite does this from outside. */
export class Reader {
  /** Database IDs, in the order shown. */
  messages: number[] = [];
  private at = 0;
  private link = -1;
  private seenAt = 0;
  private waitUntil = 0;
  /** Where the last jump ends. Arriving there isn't you scrolling. */
  private goal: number | null = null;
  /** Puts a new page in the right place, again once its pictures have loaded unless you've moved. */
  private place: (() => void) | null = null;
  private placedAt = -1;
  /** Emails whose details are open, and what Gmail said about each. */
  private detailed = new Set<number>();
  private heads = new Map<number, string>();

  /** Emails use sizes of every kind, so they are enlarged as a whole. Their pictures too. */
  private size = SIZES.find((s) => s === Number(localStorage.getItem("mail-size"))) ?? 1;

  /** `moved` hears which email you're reading. `quote` fetches one that was folded away, and `headers` the details of every email. */
  constructor(
    readonly frame: HTMLIFrameElement,
    private readonly moved: (index: number) => void,
    private readonly quote: (message: number) => Promise<string | null>,
    private readonly headers: () => Promise<[number, string][]>,
  ) {
    frame.addEventListener("load", () => {
      if (this.placedAt < 0 || this.placedAt === this.top) this.place?.();
      this.place = null;
    });
    // The page can't report scrolling: nothing in it may run scripts, not even Kite's.
    setInterval(() => {
      this.fillOpened();
      this.watch();
    }, 100);
  }

  /** Shows a page. The same conversation keeps your place; a new one starts at email `start`. `ready` runs once it is in place. */
  open(html: string, messages: number[], start: number, same: boolean, ready: () => void) {
    this.watch();
    const before = this.page;
    const parts = this.parts;
    const reading = this.messages[this.at];
    const offset = parts[this.at]?.getBoundingClientRect().top ?? INSET;
    const closed = new Set(this.messages.filter((_, i) => parts[i] && !parts[i].open));
    this.messages = messages;
    this.link = -1;
    this.placedAt = -1;
    this.goal = null;
    if (!same) {
      this.detailed.clear();
      this.heads.clear();
    }
    const kept = same ? messages.indexOf(reading) : -1;
    this.setCurrent(kept >= 0 ? kept : start);
    this.place = () => {
      const now = this.parts;
      this.applySize();
      if (kept >= 0) now.forEach((p, i) => closed.has(messages[i]) && (p.open = false));
      this.showDetails();
      // The first email starts with the subject in view.
      const part = kept >= 0 || start > 0 ? now[this.at] : undefined;
      if (part) this.scrollTo(part, kept >= 0 ? offset : INSET, false);
      this.placedAt = this.top;
      this.seenAt = this.top;
      ready();
    };
    this.frame.srcdoc = html;
    // Don't wait for pictures.
    const check = () => {
      if (!this.place || this.placedAt >= 0) return;
      if (this.page !== before && this.page?.getElementById("kite-end")) this.place();
      else requestAnimationFrame(check);
    };
    requestAnimationFrame(check);
  }

  private get page() {
    return this.frame.contentDocument;
  }

  get top() {
    return this.frame.contentWindow?.scrollY ?? 0;
  }

  get parts() {
    return [...(this.page?.querySelectorAll<HTMLDetailsElement>("body > main > details, body > main > .kite-last > details") ?? [])];
  }

  /** The email that reply and forward apply to. */
  get message(): number | undefined {
    this.watch();
    return this.messages[this.at] ?? this.messages.at(-1);
  }

  private setCurrent(index: number) {
    this.at = index;
    this.moved(index);
  }

  private scrollTo(part: HTMLElement, inset: number, smoothly: boolean) {
    this.frame.contentWindow?.scrollTo({ top: this.top + part.getBoundingClientRect().top - inset, behavior: smoothly && !calm.matches ? "smooth" : "instant" });
  }

  private watch() {
    const { top } = this;
    if (this.placedAt < 0 || performance.now() < this.waitUntil) return;
    const arrived = this.goal !== null && Math.abs(top - this.goal) <= 2;
    this.goal = null;
    if (top === this.seenAt) return;
    this.seenAt = top;
    if (arrived) return;
    const root = this.page!.documentElement;
    const parts = this.parts;
    let now = parts.findLastIndex((p) => p.getBoundingClientRect().top <= LINE);
    if (top + root.clientHeight >= root.scrollHeight - 4) now = parts.length - 1;
    if (Math.max(0, now) !== this.at) this.setCurrent(Math.max(0, now));
  }

  /** Brings an email to the top, open, and points it out. */
  go(index: number) {
    const part = this.parts[index];
    if (!part) return;
    part.open = true;
    this.waitUntil = performance.now() + 600;
    this.setCurrent(index);
    const root = this.page!.documentElement;
    this.goal = Math.max(0, Math.min(root.scrollHeight - root.clientHeight, this.top + part.getBoundingClientRect().top - INSET));
    this.scrollTo(part, INSET, true);
    part.classList.add("kite-flash");
    setTimeout(() => part.classList.remove("kite-flash"), 900);
  }

  move(step: number) {
    // You may have scrolled since the last look.
    this.watch();
    this.go(Math.max(0, Math.min(this.parts.length - 1, this.at + step)));
  }

  /** Quotes aren't in the page until they're opened, or long conversations would take seconds. */
  private fillOpened() {
    for (const quote of this.page?.querySelectorAll<HTMLDetailsElement>("details[data-quote][open]") ?? []) {
      const message = this.messages[Number(quote.dataset.quote)];
      // Taken first, so that it is fetched only once.
      const place = quote.dataset.quote!;
      delete quote.dataset.quote;
      this.quote(message).then((html) => this.fill(quote, html ?? ""), () => {
        quote.dataset.quote = place;
        quote.open = false;
      });
    }
  }

  /** Kite cleaned this like the rest of the page, whose policy applies to it too. */
  private fill(quote: HTMLDetailsElement, html: string) {
    if (quote.isConnected && quote.childElementCount === 1) quote.insertAdjacentHTML("beforeend", html);
  }

  private waiting(message: number) {
    return this.page?.querySelector<HTMLDetailsElement>(`details[data-quote="${this.messages.indexOf(message)}"]`);
  }

  /** Whether an email's quote is still left out of the page. */
  isWaiting(message: number) {
    return !!this.waiting(message);
  }

  /** Puts in several quotes, still folded. */
  fillQuotes(quotes: [number, string][]) {
    for (const [message, html] of quotes) {
      const quote = this.waiting(message);
      if (!quote) continue;
      delete quote.dataset.quote;
      this.fill(quote, html);
    }
  }

  get textSize() {
    return this.size;
  }

  /** Kite remembers it. */
  set textSize(size: number) {
    this.size = size;
    localStorage.setItem("mail-size", String(size));
    this.keepingPlace(() => this.applySize());
  }

  private applySize() {
    this.page?.documentElement.style.setProperty("--mail-size", String(this.size));
  }

  /** Where some text in an email is on screen. Older versions of macOS answer as if it weren't enlarged. */
  private placeOf(range: Range) {
    const { top, bottom } = range.getBoundingClientRect();
    // The names and addresses above an email keep their size.
    const enlarged = range.startContainer.parentElement?.closest(".kite-mail");
    if (this.size === 1 || !this.page || !enlarged) return { top, bottom };
    const probe = this.page.createElement("div");
    probe.style.cssText = "position: absolute; width: 10px; zoom: 2";
    this.page.body.append(probe);
    const scale = probe.getBoundingClientRect().width < 15 ? this.size : 1;
    probe.remove();
    // They divide the place in the whole page, and take off how far it is scrolled only then.
    const real = (y: number) => (y + this.top) * scale - this.top;
    return { top: real(top), bottom: real(bottom) };
  }

  /** How far down the whole page something ends. */
  bottomOf(range: Range) {
    return this.top + this.placeOf(range).bottom;
  }

  /** Brings some text into view, with room around it. */
  reveal(range: Range, index: number) {
    const part = this.parts[index];
    if (!part) return;
    part.open = true;
    this.waitUntil = performance.now() + 600;
    this.setCurrent(index);
    const height = this.frame.clientHeight;
    const { top, bottom } = this.placeOf(range);
    if (top < 40 || bottom > height - 40) this.frame.contentWindow?.scrollTo({ top: this.top + top - height / 3, behavior: "instant" });
    // A wide table may scroll sideways by itself.
    range.startContainer.parentElement?.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "instant" });
    this.goal = this.top;
  }

  /** Runs something that may change heights, without moving the email you're reading. */
  keepingPlace(change: () => void) {
    const part = this.parts[this.at];
    const before = part?.getBoundingClientRect().top ?? 0;
    change();
    if (part) this.frame.contentWindow?.scrollBy({ top: part.getBoundingClientRect().top - before, behavior: "instant" });
  }

  toggle() {
    this.watch();
    const part = this.parts[this.at];
    if (part) part.open = !part.open;
  }

  setAll(open: boolean) {
    const parts = this.parts;
    parts.forEach((p) => (p.open = open));
    if (open && parts[this.at]) this.scrollTo(parts[this.at], INSET, false);
  }

  /** Shows or hides who exactly an email is from and to, when, and its subject. A collapsed one just opens. */
  details(index: number) {
    const part = this.parts[index];
    if (!part) return;
    this.setCurrent(index);
    if (!part.open) {
      part.open = true;
      return;
    }
    const message = this.messages[index];
    if (!this.detailed.delete(message)) this.detailed.add(message);
    return this.changeDetails();
  }

  toggleHeaders() {
    if (this.detailed.size) this.detailed.clear();
    else this.detailed = new Set(this.messages);
    return this.changeDetails();
  }

  /** What Kite has shows at once, and Gmail fills in the rest. Returns whether it did. */
  private async changeDetails() {
    this.keepingPlace(() => this.showDetails());
    if ([...this.detailed].every((m) => this.heads.has(m))) return false;
    const heads = await this.headers();
    // Another conversation is open by now.
    if (!heads.some(([message]) => this.messages.includes(message))) return false;
    this.heads = new Map(heads);
    this.keepingPlace(() => this.showDetails());
    return true;
  }

  private showDetails() {
    this.parts.forEach((part, i) => {
      const message = this.messages[i];
      part.classList.toggle("kite-detailed", this.detailed.has(message));
      const head = this.heads.get(message);
      const place = part.querySelector(":scope > .kite-head");
      // Kite escaped this, and the page's policy applies to it too.
      if (head && place && place.innerHTML !== head) place.innerHTML = head;
    });
  }

  get hasSelection() {
    const selection = this.page?.getSelection();
    return !!selection?.rangeCount && !selection.isCollapsed;
  }

  /** The words you selected in an email. If they go on into the next one, only those of the first. */
  get selected(): { message: number; html: string; text: string } | null {
    const selection = this.page?.getSelection();
    if (!selection?.rangeCount || selection.isCollapsed) return null;
    const range = selection.getRangeAt(0).cloneRange();
    const mail = [...this.page!.querySelectorAll<HTMLElement>(".kite-mail")].find((m) => range.intersectsNode(m));
    const index = this.parts.findIndex((p) => p.contains(mail ?? null));
    if (!mail || index < 0) return null;
    if (!mail.contains(range.startContainer)) range.setStart(mail, 0);
    if (!mail.contains(range.endContainer)) range.setEnd(mail, mail.childNodes.length);
    let part: HTMLElement = this.page!.createElement("div");
    part.append(range.cloneContents());
    // What Kite put there, folded quotes, and pictures that only this page can show.
    for (const extra of part.querySelectorAll("summary, style, img, .kite-quote:not([open])")) extra.remove();
    const lines = part.cloneNode(true) as HTMLElement;
    for (const end of lines.querySelectorAll("p, div, li, br, tr, pre, blockquote, h1, h2, h3, h4, h5, h6")) end.after("\n");
    const text = lines.textContent!.replace(/\n{3,}/g, "\n\n").trim();
    if (!text) return null;
    // A few items of a list, or cells of a table, need the rest of it around them.
    const inside = range.commonAncestorContainer;
    for (let e = inside.nodeType === Node.ELEMENT_NODE ? (inside as Element) : inside.parentElement; e && e !== mail; e = e.parentElement) {
      if (!/^(UL|OL|TABLE|THEAD|TBODY|TR|PRE)$/.test(e.tagName)) continue;
      const around = this.page!.createElement(e.tagName);
      around.append(...part.childNodes);
      part = this.page!.createElement("div");
      part.append(around);
    }
    if (mail.classList.contains("kite-text")) part.style.whiteSpace = "pre-wrap";
    return { message: this.messages[index], html: part.outerHTML, text };
  }

  links() {
    const visible = [...(this.page?.querySelectorAll<HTMLAnchorElement>("a[href]:not(.k-card-who)") ?? [])].filter((a) => a.getClientRects().length);
    return visible.map((element) => ({ element, url: element.href, name: element.textContent?.trim() || element.href }));
  }

  nextLink(step: number) {
    const links = this.links();
    if (!links.length) return;
    links[this.link]?.element.classList.remove("kite-link");
    this.link = (this.link + step + links.length + (this.link < 0 && step < 0 ? 1 : 0)) % links.length;
    links[this.link].element.classList.add("kite-link");
    links[this.link].element.scrollIntoView({ block: "nearest" });
  }

  /** Opens the link Tab stopped at. Returns `false` if there isn't one. */
  openLink() {
    const link = this.links()[this.link];
    if (link) void invoke("open_url", { url: link.url });
    return !!link;
  }
}
