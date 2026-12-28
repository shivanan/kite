import { invoke } from "@tauri-apps/api/core";

/** Moves around inside the open conversation. Its page runs no scripts, so Kite does this from outside. */
export class Reader {
  /** Database IDs, in the order shown. */
  messages: number[] = [];
  private at = 0;
  private link = -1;

  constructor(readonly frame: HTMLIFrameElement) {
    frame.addEventListener("load", () => {
      this.at = this.parts().length - 1;
      this.link = -1;
      if (this.parts().length > 1) this.mark(false);
      // Start at the first message you haven't read, not at the top of a long history.
      this.parts().find((p) => p.open)?.scrollIntoView({ block: "start" });
    });
  }

  private get page() {
    return this.frame.contentDocument;
  }

  private parts() {
    return [...(this.page?.querySelectorAll<HTMLDetailsElement>("body > details") ?? [])];
  }

  /** The message that reply and forward apply to. */
  get message(): number | undefined {
    return this.messages[this.at] ?? this.messages.at(-1);
  }

  private mark(scroll: boolean) {
    this.parts().forEach((p, i) => p.classList.toggle("kite-now", i === this.at));
    if (scroll) this.parts()[this.at]?.scrollIntoView({ block: "start" });
  }

  move(step: number) {
    const last = this.parts().length - 1;
    this.at = Math.max(0, Math.min(last, this.at + step));
    const part = this.parts()[this.at];
    if (part) part.open = true;
    this.mark(true);
  }

  toggle() {
    const part = this.parts()[this.at];
    if (part) part.open = !part.open;
  }

  openAll() {
    const parts = this.parts();
    const open = parts.some((p) => !p.open);
    parts.forEach((p, i) => (p.open = open || i === this.at));
    this.mark(true);
  }

  toggleHeaders() {
    this.page?.documentElement.classList.toggle("kite-heads");
  }

  scroll(pages: number) {
    this.frame.contentWindow?.scrollBy({ top: pages * this.frame.clientHeight * 0.85 });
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

  find(text: string, backwards = false) {
    // Not in the standard, but WebKit has it.
    const page = this.frame.contentWindow as unknown as { find(t: string, matchCase: boolean, back: boolean, wrap: boolean): boolean };
    return !!text && page.find(text, false, backwards, true);
  }
}
