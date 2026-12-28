import { invoke } from "@tauri-apps/api/core";
import { size } from "./compose";
import { count, el, icon } from "./parts";
import { hush, say } from "./toast";

export interface Attachment {
  /** `null` for Drive links, which have a `url` instead. */
  id: number | null;
  url: string | null;
  name: string;
  kind: "pdf" | "image" | "doc" | "sheet" | "slides" | "zip" | "other";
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

const TONES: Record<Attachment["kind"], string> = { pdf: "rose", image: "sky", doc: "lilac", sheet: "mint", slides: "peach", zip: "butter", other: "butter" };
const FILTERS = [
  { name: "All", noun: "attachments", has: (_: Attachment) => true },
  { name: "Images", noun: "images", has: (a: Attachment) => a.kind === "image" },
  { name: "Docs", noun: "docs", has: (a: Attachment) => ["pdf", "doc", "sheet", "slides"].includes(a.kind) },
  { name: "Other", noun: "other files", has: (a: Attachment) => ["zip", "other"].includes(a.kind) },
];
/** Bigger pictures would take too long to fetch for a thumbnail. */
const MAX_THUMBNAIL = 5_000_000;

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/** Every attachment in the conversation, on the right. */
export class Rail {
  readonly element = $("rail");
  private readonly list = $("rail-list");
  /** Oldest first, with the hidden ones. */
  files: Attachment[] = [];
  private conversation = 0;
  private filter = FILTERS[0];
  private newestFirst = true;
  private showHidden = false;
  private active: Attachment | null = null;
  /** As listed, top to bottom. */
  private shown: Attachment[] = [];
  private drawn = "";
  private wanted = localStorage.getItem("rail") !== "hidden";

  constructor(private readonly jump: (message: number) => void) {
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

  show(conversation: number, files: Attachment[]) {
    const key = JSON.stringify([conversation, files]);
    if (key === this.drawn) return;
    this.drawn = key;
    if (conversation !== this.conversation) {
      this.conversation = conversation;
      this.filter = FILTERS[0];
      this.showHidden = false;
      this.active = null;
      this.list.scrollTop = 0;
    }
    this.files = files;
    this.active = files.find((f) => this.active && f.id === this.active.id && f.url === this.active.url) ?? null;
    this.draw();
  }

  private draw() {
    const { real } = this;
    const hidden = this.files.length - real.length;
    this.element.hidden = !this.wanted || !real.length;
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
    this.shown = [...listed, ...extra];
    const groups: [string, Attachment[]][] = [];
    for (const file of listed) {
      if (groups.at(-1)?.[0] !== file.weekday) groups.push([file.weekday, []]);
      groups.at(-1)![1].push(file);
    }
    if (extra.length) groups.push(["Signature images", extra]);
    this.list.replaceChildren(...groups.map(([name, files]) => el("div", "", el("div", "k-rail-day", name), ...files.map((f) => this.item(f)))));
    if (!listed.length) this.list.prepend(el("div", "k-rail-empty", `No ${this.filter.noun} in this conversation`));
    $("rail-hidden").hidden = !hidden;
    $("rail-hidden-count").textContent = `${count(hidden, "signature image")} ${this.showHidden ? "shown" : "hidden"}`;
    $("rail-show").textContent = this.showHidden ? "Hide" : "Show";
  }

  private item(file: Attachment) {
    const extension = /\.([a-z0-9]{1,4})[a-z0-9]*$/i.exec(file.name)?.[1] ?? (file.url ? "link" : "file");
    const tile = el("span", `k-att-tile k-tone-${TONES[file.kind]}`, extension);
    if (file.kind === "image" && file.id !== null && (file.size ?? 0) <= MAX_THUMBNAIL) {
      const picture = el("img");
      picture.loading = "lazy";
      picture.alt = "";
      picture.src = `kite-image://localhost/${file.id}`;
      picture.onerror = () => picture.remove();
      tile.append(picture);
    }
    const name = el("div", "k-att-name", el("span", "k-att-name-text", file.name));
    if (file.version > 1) {
      const badge = el("span", "k-att-ver", `v${file.version}`);
      badge.title = "A changed version of a file sent earlier in this conversation";
      name.append(badge);
    }
    const meta = el("div", "k-att-meta", el("i", `k-file-dot k-dot-${file.tone}`), el("span", "k-att-sender", file.sender), "·", el("span", "k-att-date", file.day));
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
    const row = el("div", "k-att", tile, el("div", "k-att-main", name, meta), el("span", "k-att-size", file.size === null ? "" : size(file.size)), actions);
    row.role = "option";
    row.title = `${file.name} · ${file.sender} · ${file.full}`;
    row.ariaSelected = String(file === this.active);
    row.onclick = () => {
      this.activate(file);
      this.list.focus();
    };
    row.ondblclick = () => this.jump(file.message);
    return row;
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
    if (!this.real.length) return say("There are no attachments in this conversation.");
    if (!this.isOpen) this.toggle();
    if (!this.active || !this.shown.includes(this.active)) this.activate(this.shown[0]);
    this.list.focus();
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

  async preview(file: Attachment) {
    if (file.url) return invoke("open_url", { url: file.url });
    // Only worth saying if it takes a while.
    let told = false;
    const slow = setTimeout(() => {
      told = true;
      say(`Getting ${file.name}…`, { time: 60_000 });
    }, 300);
    try {
      await invoke("quick_look", { id: file.id });
      clearTimeout(slow);
      if (told) hush();
    } catch (e) {
      clearTimeout(slow);
      say(`Couldn't open ${file.name}: ${e}`, { time: 10_000 });
    }
  }

  async save(file: Attachment) {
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
