import { invoke } from "@tauri-apps/api/core";

/** How far below the top an email stops when you jump to it. */
const INSET = 16;
/** An email counts as the current one once its top is above this. */
const LINE = 80;

const calm = matchMedia("(prefers-reduced-motion: reduce)");

/** Moves around inside the open conversation. Its page runs no scripts, so Kite does this from outside. */
export class Reader {
  /** Database IDs, in the order shown. */
  messages: number[] = [];
  private at = 0;
  private link = -1;
  private seenAt = 0;
  private waitUntil = 0;
  /** Puts a new page in the right place, again once its pictures have loaded unless you've moved. */
  private place: (() => void) | null = null;
  private placedAt = -1;

  /** `moved` hears which email you're reading. `quotes` fetches folded quotes: one message's, or those with some words. */
  constructor(
    readonly frame: HTMLIFrameElement,
    private readonly moved: (index: number) => void,
    private readonly quotes: { of(message: number): Promise<string | null>; containing(words: string): Promise<[number, string][]> },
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
    const before = this.page;
    const parts = this.parts();
    const reading = this.messages[this.at];
    const offset = parts[this.at]?.getBoundingClientRect().top ?? INSET;
    const closed = new Set(this.messages.filter((_, i) => parts[i] && !parts[i].open));
    this.messages = messages;
    this.link = -1;
    this.placedAt = -1;
    const kept = same ? messages.indexOf(reading) : -1;
    this.setCurrent(kept >= 0 ? kept : start);
    this.place = () => {
      const now = this.parts();
      if (kept >= 0) now.forEach((p, i) => closed.has(messages[i]) && (p.open = false));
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

  private get top() {
    return this.frame.contentWindow?.scrollY ?? 0;
  }

  private parts() {
    return [...(this.page?.querySelectorAll<HTMLDetailsElement>("body > main > details, body > main > .kite-last > details") ?? [])];
  }

  /** The email that reply and forward apply to. */
  get message(): number | undefined {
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
    if (top === this.seenAt || this.placedAt < 0) return;
    this.seenAt = top;
    if (performance.now() < this.waitUntil) return;
    const root = this.page!.documentElement;
    const parts = this.parts();
    let now = parts.findLastIndex((p) => p.getBoundingClientRect().top <= LINE);
    if (top + root.clientHeight >= root.scrollHeight - 4) now = parts.length - 1;
    if (Math.max(0, now) !== this.at) this.setCurrent(Math.max(0, now));
  }

  /** Brings an email to the top, open, and points it out. */
  go(index: number) {
    const part = this.parts()[index];
    if (!part) return;
    part.open = true;
    this.waitUntil = performance.now() + 600;
    this.setCurrent(index);
    this.scrollTo(part, INSET, true);
    part.classList.add("kite-flash");
    setTimeout(() => part.classList.remove("kite-flash"), 900);
  }

  move(step: number) {
    this.go(Math.max(0, Math.min(this.parts().length - 1, this.at + step)));
  }

  /** Quotes aren't in the page until they're opened, or long conversations would take seconds. */
  private fillOpened() {
    for (const quote of this.page?.querySelectorAll<HTMLDetailsElement>("details[data-quote][open]") ?? []) {
      const message = this.messages[Number(quote.dataset.quote)];
      // Taken first, so that it is fetched only once.
      const place = quote.dataset.quote!;
      delete quote.dataset.quote;
      this.quotes.of(message).then((html) => this.fill(quote, html ?? ""), () => {
        quote.dataset.quote = place;
        quote.open = false;
      });
    }
  }

  /** Kite cleaned this like the rest of the page, whose policy applies to it too. */
  private fill(quote: HTMLDetailsElement, html: string) {
    if (quote.isConnected && quote.childElementCount === 1) quote.insertAdjacentHTML("beforeend", html);
  }

  toggle() {
    const part = this.parts()[this.at];
    if (part) part.open = !part.open;
  }

  setAll(open: boolean) {
    const parts = this.parts();
    parts.forEach((p) => (p.open = open));
    if (open && parts[this.at]) this.scrollTo(parts[this.at], INSET, false);
  }

  toggleHeaders() {
    this.page?.documentElement.classList.toggle("kite-heads");
  }

  links() {
    const visible = [...(this.page?.querySelectorAll<HTMLAnchorElement>("a[href]") ?? [])].filter((a) => a.getClientRects().length);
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

  async find(text: string, backwards = false) {
    // Not in the standard, but WebKit has it.
    const page = this.frame.contentWindow as unknown as { find(t: string, matchCase: boolean, back: boolean, wrap: boolean): boolean };
    if (!text || page.find(text, false, backwards, true)) return !!text;
    // It may be in a folded email or quote.
    const before = this.page;
    const found = await this.quotes.containing(text);
    if (this.page !== before) return false;
    for (const [message, html] of found) {
      const quote = before?.querySelector<HTMLDetailsElement>(`details[data-quote="${this.messages.indexOf(message)}"]`);
      if (!quote) continue;
      delete quote.dataset.quote;
      this.fill(quote, html);
    }
    const folded = [...(this.page?.querySelectorAll<HTMLDetailsElement>("details:not([open])") ?? [])].filter((d) => d.textContent?.toLowerCase().includes(text.toLowerCase()));
    folded.forEach((d) => (d.open = true));
    return folded.length > 0 && page.find(text, false, backwards, true);
  }
}
