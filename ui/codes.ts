import { invoke } from "@tauri-apps/api/core";
import { grouped, inShort, timeLeft, type CodeCard } from "./code-words";
import { confirm } from "./menu";
import { avatar, el, icon, kbd } from "./parts";
import { say } from "./toast";

/** Side by side above the inbox. */
const MOST = 3;
/** Seconds until a copied code leaves the clipboard. The app does that. */
const KEEP = 90;

interface Actions {
  /** Which cards belong above the list now. */
  shows: (card: CodeCard) => boolean;
  open: (card: CodeCard) => unknown;
  done: (card: CodeCard) => unknown;
  spam: (card: CodeCard) => unknown;
  /** One has expired. */
  expired: () => unknown;
}

/** Codes and sign-in links: the cards above the inbox, and the panel in the email itself. */
export class Codes {
  private cards: CodeCard[] = [];
  private everywhere = false;
  /** The one in the open conversation. */
  private open: CodeCard | null = null;
  private drawn = "";
  private copied = { secret: "", at: 0 };
  private expiring = false;

  constructor(private readonly box: HTMLElement, private readonly list: HTMLElement, private readonly reader: HTMLIFrameElement, private readonly actions: Actions) {
    // The list keeps the keyboard.
    box.onmousedown = (e) => e.preventDefault();
    setInterval(() => (this.cards.length || this.open) && this.tick(), 1000);
  }

  async load() {
    try {
      const { cards, everywhere } = await invoke<{ cards: CodeCard[]; everywhere: boolean }>("recent_codes");
      this.cards = cards;
      this.everywhere = everywhere;
      this.expiring = false;
    } catch (e) {
      // The inbox works without them.
      console.warn(e);
    }
  }

  /** For the row of an email with one. */
  about(newest: number) {
    const card = this.cards.find((c) => c.message === newest);
    return card && inShort(card);
  }

  draw() {
    const cards = this.cards.filter((c) => c.until > Date.now() && this.actions.shows(c)).slice(0, MOST);
    const key = JSON.stringify([cards, this.everywhere]);
    if (key !== this.drawn) {
      this.drawn = key;
      const before = this.box.offsetHeight;
      this.box.hidden = !cards.length;
      const hint = el("span", "codes-hint", kbd("⇧", "⌘", "C"), " copies the newest code from any app");
      hint.hidden = !this.everywhere || !cards.some((c) => c.kind === "code");
      const newest = cards.find((c) => c.kind === "code");
      this.box.replaceChildren(el("div", "codes-head", el("span", "", "Codes"), hint), el("div", "codes-cards", ...cards.map((c) => this.card(c, c === newest))));
      // What you are looking at further down stays where it is.
      if (this.list.scrollTop > 0) this.list.scrollTop += this.box.offsetHeight - before;
    }
    this.tick();
  }

  private card(card: CodeCard, newest: boolean) {
    const button = (name: string, words: (Node | string)[], run: () => unknown) => {
      const b = el("button", name, ...words);
      b.type = "button";
      b.tabIndex = -1;
      b.onclick = () => void run();
      return b;
    };
    const head = el("div", "code-head", avatar(card.initials, card.tone), el("b", "", card.sender), el("span", "code-name", card.name), el("span", "code-left"));
    const copy = (name: string, words: string, ...more: Node[]) => button(name, [el("span", "code-copy", words), ...more], () => this.copy(card));
    let main: HTMLElement;
    let buttons: HTMLElement[];
    if (card.kind === "code") {
      main = button("code-value", [grouped(card.value!)], () => this.actions.open(card));
      main.title = "Open the email";
      const done = button("k-btn k-btn-ghost", ["Done"], () => this.actions.done(card));
      done.title = "Archive the email";
      buttons = [copy("k-btn k-btn-primary", "Copy code", ...(newest ? [kbd("⇧", "⌘", "C")] : [])), done];
    } else {
      const title = button("code-title", [card.title!], () => this.actions.open(card));
      title.title = "Open the email";
      main = el("div", "code-link", title, el("span", card.own ? "code-good" : "code-bad", card.own ? `✓ Opens ${card.site}, which matches the sender` : `Opens ${card.site}, which isn't the sender's own site`));
      buttons = [button("k-btn k-btn-primary", [icon("jump"), "Open link"], () => this.openLink(card)), copy("k-btn k-btn-ghost", "Copy link")];
    }
    const element = el("div", "code-card", head, el("div", "code-main", main, el("span", "code-buttons", ...buttons)));
    element.dataset.message = String(card.message);
    return element;
  }

  /** The conversation now open, if it has one. */
  show(card: CodeCard | null) {
    this.open = card;
  }

  /** Everything that changes with time. */
  tick() {
    const now = Date.now();
    const kept = Math.ceil((this.copied.at + KEEP * 1000 - now) / 1000);
    const justCopied = (card: CodeCard) => this.copied.secret === secret(card) && now - this.copied.at < 2000;
    for (const element of this.box.querySelectorAll<HTMLElement>(".code-card")) {
      const card = this.cards.find((c) => String(c.message) === element.dataset.message);
      if (!card) continue;
      const { words, urgent } = timeLeft(card, now);
      const left = element.querySelector(".code-left")!;
      left.textContent = words;
      left.classList.toggle("code-bad", urgent);
      element.querySelector(".code-copy")!.textContent = justCopied(card) ? "Copied" : card.kind === "code" ? "Copy code" : "Copy link";
      if (card.until <= now) element.classList.add("is-over");
    }
    if (!this.expiring && this.cards.some((c) => c.until <= now)) {
      this.expiring = true;
      // After it has faded out.
      setTimeout(() => void this.actions.expired(), 500);
    }
    const panel = this.open && this.reader.contentDocument?.querySelector(".kite-code-panel");
    if (!panel || !this.open) return;
    const { words, urgent } = timeLeft(this.open, now);
    const left = panel.querySelector(".kite-left")!;
    left.textContent = words && words[0].toUpperCase() + words.slice(1);
    left.classList.toggle("kite-bad", urgent);
    const code = this.open.kind === "code";
    panel.querySelector(".kite-copy")!.textContent = justCopied(this.open) ? "Copied" : code ? "Copy code" : "Copy link";
    panel.querySelector(".kite-code-note")!.textContent = this.copied.secret === secret(this.open) && kept > 0 ? `Clipboard clears in ${kept} s`
      : code && grouped(this.open.value!).includes(" ") ? `Copies ${this.open.value}, without the space` : "";
  }

  async copy(card: CodeCard) {
    await invoke("copy_secret", { secret: secret(card) });
    this.copied = { secret: secret(card), at: Date.now() };
    this.tick();
    setTimeout(() => this.tick(), 2000);
    const over = timeLeft(card, Date.now()).over ? " It has expired, though." : "";
    say(`Copied the ${card.kind} from ${card.sender}.${over} The clipboard clears in ${KEEP} seconds.`);
  }

  /** The code in the email you are reading, or else the newest one. */
  copyNewest() {
    const card = this.open?.kind === "code" ? this.open : this.cards.find((c) => c.kind === "code" && c.until > Date.now());
    return card ? this.copy(card) : say("No code has arrived in the last half hour.");
  }

  openNewestLink() {
    const card = this.open?.kind === "link" ? this.open : this.cards.find((c) => c.kind === "link" && c.until > Date.now());
    return card ? this.openLink(card) : say("No sign-in link has arrived in the last half hour.");
  }

  private async openLink(card: CodeCard) {
    if (!card.own && !(await confirm(`This opens ${card.site}, which isn't the sender's own site. Open it only if you asked for this email.`, "Open"))) return;
    await invoke("open_url", { url: card.url });
  }

  /** A button in the panel. */
  async press(what: string) {
    const card = this.open;
    if (!card) return;
    if (what === "copy") await this.copy(card);
    else if (what === "open") await this.openLink(card);
    else if (what === "done") await this.actions.done(card);
    else if (what === "help") await this.help(card);
  }

  private async help(card: CodeCard) {
    if (card.verified) {
      const words = `Someone may have tried to get into your account at ${card.verified}, or mistyped their address. Don't give this ${card.kind} to anyone, even if they say they work there.\n\nIf it happens again, change your password there.`;
      if (await confirm(words, `Open ${card.verified}`)) await invoke("open_url", { url: `https://${card.verified}` });
    } else if (await confirm(`Don't use this ${card.kind}, and don't give it to anyone. Kite can't tell whether the email really came from ${card.sender}.`, "Mark as spam")) await this.actions.spam(card);
  }
}

const secret = (card: CodeCard) => card.value ?? card.url!;
