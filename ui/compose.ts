import { invoke } from "@tauri-apps/api/core";
import { confirm, type Item, pick, pickTime } from "./menu";
import { count, size } from "./parts";
import { addressOf, companyOf, isOutside, mentionIn, nameOf, whoMatches } from "./people";
import { dataUrl, filesIn, isOwnPicture, NORMAL_SIZE, readPicture, toShown, toStored } from "./pictures";
import { Recipients } from "./recipients";
import { pickFreeTimes } from "./free-times";
import { chooseFiles, type Includable } from "./include";
import { fill, firstBlank, loadSnippets, selectBlank, snippetItems } from "./snippets";
import { Suggestions } from "./suggestions";
import type { say } from "./toast";
import { describeWhen } from "./when";

export interface Target {
  thread: number;
  newest: number;
}

export interface Attached {
  name: string;
  mime: string;
  size: number;
  contentId: string | null;
  source: { from: "copy"; path: string } | { from: "gmail"; message: string; attachment: string };
}

interface Content {
  from: string;
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  html: string;
  below: string;
  files: Attached[];
  thread: string | null;
  answers: number | null;
  /** The message it began from, for forwards too. Older drafts don't have it. */
  about?: number | null;
  /** Bring the conversation back then if nobody has answered. */
  remind: number | null;
}

export interface Draft {
  id: number;
  accountId: number;
  state: "editing" | "queued" | "scheduled" | "sending" | "failed" | "unconfirmed";
  content: Content;
  note: string;
  sendAt: number | null;
  updated: number;
}

interface Around {
  account: number;
  files: Includable[];
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const form = $<HTMLFormElement>("compose");
const editor = $("editor");
const from = $<HTMLSelectElement>("from");
const subject = $<HTMLInputElement>("draft-subject");
const below = $<HTMLDetailsElement>("below");
const belowPage = $<HTMLIFrameElement>("below-page");
const fileInput = $<HTMLInputElement>("attach-file");

/** The same as `MAX_FILES` in compose.rs. */
export const MOST_BYTES = 18_000_000;

const EMOJI: Record<string, string> = {
  smile: "🙂", grin: "😀", joy: "😂", wink: "😉", heart: "❤️", thumbsup: "👍", thumbsdown: "👎", clap: "👏", tada: "🎉", fire: "🔥",
  pray: "🙏", eyes: "👀", rocket: "🚀", wave: "👋", ok: "👌", muscle: "💪", thinking: "🤔", cry: "😢", sad: "🙁", sweat: "😅",
  check: "✅", x: "❌", warning: "⚠️", star: "⭐", sparkles: "✨", coffee: "☕", cake: "🎂", sun: "☀️", bulb: "💡", calendar: "📅",
};

/** The email being written. Saved on this computer as you type. */
export class Composer {
  private draft: Draft | null = null;
  private target: Target | null = null;
  private untouched = "";
  private fresh = false;
  private saveTimer = 0;
  private saving: Promise<unknown> = Promise.resolve();
  private hasSnippets = false;
  private readonly people: Record<"to" | "cc" | "bcc", Recipients>;
  /** To, Cc and Bcc before each change to them. */
  private past: string[][] = [];
  /** Every picture put in the text, by content ID. Undo can bring back one that is gone, so they are all kept until you close. */
  private readonly pictures = new Map<string, Attached>();
  /** The files of the conversation this email is part of, oldest first, and the account that has them. */
  private around: Around | null = null;
  private senders: { account: number; email: string; name: string }[] = [];
  /** You are dragging something that is already in the text. */
  private moving = false;

  constructor(private readonly closed: (message?: string, options?: Parameters<typeof say>[1]) => void) {
    document.execCommand("defaultParagraphSeparator", false, "div");
    form.addEventListener("input", (e) => {
      if (e.target !== fileInput) this.changed();
    });
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      void this.send(false, false);
    });
    from.addEventListener("change", () => void this.changeSender());
    $("attach").onclick = () => this.attach();
    $("later").onclick = () => void this.sendLater();
    $("remind").onclick = () => void this.remind();
    $("discard").onclick = () => void this.discard();
    fileInput.onchange = () => {
      void this.addFiles([...(fileInput.files ?? [])]);
      fileInput.value = "";
    };
    form.addEventListener("paste", (e) => void this.paste(e));
    this.takeDrops();
    editor.addEventListener("input", () => this.replaceEmoji());
    const line = (id: string) => new Recipients($<HTMLInputElement>(id), () => this.past.push(this.lines.map((l) => l.value)), () => this.changed());
    this.people = { to: line("to"), cc: line("cc"), bcc: line("bcc") };
    for (const each of this.lines) this.suggestIn(each);
    this.mentionInText();
    this.drawFormats();
    below.addEventListener("toggle", () => void this.showBelow());
    // As tall as what is in it, so there is one thing to scroll.
    const fit = new ResizeObserver(([{ target }]) => (belowPage.style.height = `${Math.min(20_000, Math.ceil(target.getBoundingClientRect().height))}px`));
    belowPage.onload = () => {
      fit.disconnect();
      if (belowPage.contentDocument) fit.observe(belowPage.contentDocument.documentElement);
    };
  }

  private get lines() {
    return Object.values(this.people);
  }

  get isOpen() {
    return !!this.draft;
  }

  /** `fresh` means you have only just started it, so it can go if you never touch it. */
  async open(draft: Draft, target: Target | null = null, fresh = false) {
    this.draft = draft;
    this.target = target;
    this.fresh = fresh;
    const c = draft.content;
    for (const name of ["to", "cc", "bcc"] as const) this.people[name].value = c[name];
    this.past = [];
    subject.value = c.subject;
    // Cleaned when it was saved, and nothing in Kite's own page runs inline scripts.
    editor.innerHTML = toShown(c.html);
    this.pictures.clear();
    for (const file of c.files) if (isOwnPicture(file.contentId)) this.pictures.set(file.contentId!, file);
    void this.lookAround();
    this.senders = await invoke("senders");
    this.drawSenders(c.from);
    $("draft-note").textContent = draft.note;
    $("draft-note").hidden = !draft.note;
    $("draft-message").textContent = "";
    below.open = false;
    below.hidden = !c.below;
    this.drawFiles();
    this.drawReminder();
    this.hasSnippets = (await loadSnippets()).length > 0;
    form.hidden = false;
    this.untouched = this.fingerprint();
    if (!c.to) this.people.to.focus();
    else {
      editor.focus();
      const last = editor.lastElementChild;
      // Below the words you selected in the email.
      if (fresh && last) getSelection()?.setPosition(last, 0);
      else getSelection()?.setPosition(editor, 0);
    }
  }

  private drawSenders(chosen: string) {
    const { accountId, content } = this.draft!;
    // An answer has to come from the account that holds the conversation, and so do its files.
    const fixed = content.thread !== null || content.files.some((f) => f.source.from === "gmail");
    from.replaceChildren(
      ...this.senders.filter((s) => !fixed || s.account === accountId).map((s) => {
        const option = document.createElement("option");
        option.value = JSON.stringify([s.account, s.email]);
        option.textContent = s.name ? `${s.name} <${s.email}>` : s.email;
        return option;
      }),
    );
    from.value = JSON.stringify([accountId, chosen]);
  }

  private read(): Content {
    const [, email] = JSON.parse(from.value || "[0,\"\"]") as [number, string];
    const { to, cc, bcc } = this.people;
    const html = toStored(editor.innerHTML);
    const files = this.draft!.content.files.filter((f) => !isOwnPicture(f.contentId));
    files.push(...[...this.pictures].filter(([id]) => html.includes(`src="cid:${id}"`)).map(([, file]) => file));
    return { ...this.draft!.content, from: email, to: to.value, cc: cc.value, bcc: bcc.value, subject: subject.value, html, files };
  }

  private fingerprint() {
    return JSON.stringify(this.read());
  }

  private changed() {
    clearTimeout(this.saveTimer);
    this.saveTimer = window.setTimeout(() => void this.save(), 400);
  }

  /** One save at a time, so an older one can't land last. */
  private save() {
    clearTimeout(this.saveTimer);
    const draft = this.draft;
    if (!draft) return this.saving;
    draft.content = this.read();
    [draft.accountId] = JSON.parse(from.value || `[${draft.accountId}]`) as [number];
    const { id, accountId: account } = draft;
    const content = structuredClone(draft.content);
    this.saving = this.saving
      .catch(() => {})
      .then(() => invoke("save_draft", { id, account, content }))
      .catch((e) => {
        $("draft-message").textContent = `This draft could not be saved: ${e}`;
        throw e;
      });
    return this.saving;
  }

  /** Puts the composer away. It stays in Drafts, unless you just started it and never touched it. */
  async close(message?: string) {
    const draft = this.draft;
    if (!draft) return;
    if (this.fresh && this.fingerprint() === this.untouched && !draft.content.files.some((f) => f.source.from === "copy")) {
      await invoke("discard_draft", { id: draft.id, undoable: false });
    } else {
      await this.save();
      message ??= "Saved in Drafts (G then D).";
    }
    this.hide(message);
  }

  private hide(message?: string, options?: Parameters<typeof say>[1]) {
    clearTimeout(this.saveTimer);
    this.draft = null;
    this.closed(message, options);
  }

  async sendLater() {
    const at = await this.keepingPlace(() => pickTime("Send"));
    if (at) await this.send(false, false, at);
  }

  async remind() {
    const draft = this.draft;
    if (!draft) return;
    const remove = draft.content.remind ? [{ name: "No reminder", value: "none" as const }] : [];
    const at = await this.keepingPlace(() => pickTime("Remind me if nobody replies", remove));
    if (!at || this.draft !== draft) return;
    draft.content.remind = at === "none" ? null : at;
    this.drawReminder();
    await this.save();
  }

  private drawReminder() {
    const at = this.draft!.content.remind;
    $("remind").textContent = at ? `Reminder ${describeWhen(at)}` : "Remind me";
  }

  /** Whether ";" here would start a snippet rather than be punctuation. */
  get canStartSnippet() {
    const selection = getSelection();
    const node = selection?.anchorNode;
    if (!this.hasSnippets || document.activeElement !== editor || !selection?.isCollapsed) return false;
    return !(node instanceof Text) || /(^|\s)$/.test(node.data.slice(0, selection.anchorOffset));
  }

  /** `typed` is what to leave behind if you change your mind. */
  async snippet(typed = "") {
    const snippets = await loadSnippets();
    if (!snippets.length) {
      $("draft-message").textContent = "You have no snippets yet. Press G then ; in the main window to add one.";
      return;
    }
    if (document.activeElement !== editor) editor.focus();
    const chosen = await this.keepingPlace(() => pick("Insert a snippet", snippetItems(snippets)));
    if (!chosen) {
      if (typed) this.format("insertText", typed);
      return;
    }
    const [person = ""] = this.people.to.people;
    const name = person.includes("<") ? nameOf(person) : "";
    // "Lee, Ann" is written last name first.
    const first = (name.includes(",") ? name.split(",")[1] : name).trim().split(/\s+/)[0] ?? "";
    this.format("insertHTML", fill(chosen.html, first));
    selectBlank(editor, true);
  }

  /** Times you are free, chosen from your week, as text. */
  async freeTimes() {
    if (document.activeElement !== editor) editor.focus();
    const lines = await this.keepingPlace(pickFreeTimes);
    // Every line is made here, from numbers and names of days.
    if (lines) this.format("insertHTML", `${lines.join("<br>")}<br>`);
  }

  /** Tab goes to the next blank while there is one. */
  nextBlank() {
    return document.activeElement === editor && selectBlank(editor);
  }

  /** The cursor is back where it was after the question, unless it was in another field. */
  async keepingPlace<T>(ask: () => Promise<T>) {
    const range = document.activeElement?.closest(".field") ? null : this.selection();
    const answer = await ask();
    if (range) this.restore(range);
    return answer;
  }

  async send(instantly: boolean, markDone: boolean, at: number | null = null) {
    const draft = this.draft;
    if (!draft) return;
    const problem = $("draft-message");
    try {
      await this.save();
      if (!draft.content.subject.trim() && !(await confirm("Send this without a subject?", "Send"))) return;
      const blank = firstBlank(editor);
      if (blank && !(await confirm(`This still has a blank: ${blank}. Send it anyway?`, "Send"))) return;
      if (draft.state === "unconfirmed" && !(await confirm("This may already have been sent. Send it again?", "Send again"))) return;
      await invoke("send_draft", { id: draft.id, instantly, at, done: markDone ? this.target : null });
    } catch (e) {
      problem.textContent = String(e);
      return;
    }
    if (at) return this.hide(`Will be sent ${describeWhen(at)}`, { undo: true });
    if (instantly) this.hide("Sending…");
    else this.hide("Sending", { undo: true, countdown: 10 });
  }

  async discard() {
    if (!this.draft) return;
    const { id } = this.draft;
    try {
      await this.save();
      await invoke("discard_draft", { id, undoable: true });
      this.hide("Draft discarded", { undo: true });
    } catch (e) {
      $("draft-message").textContent = String(e);
    }
  }

  focus(field: "to" | "cc" | "bcc" | "subject" | "from") {
    (field === "from" ? from : field === "subject" ? subject : this.people[field]).focus();
  }

  private async lookAround() {
    const { draft } = this;
    this.around = null;
    const message = draft!.content.about ?? draft!.content.answers;
    if (message === null) return;
    // Without them, the commands that include files just aren't offered.
    const around = await invoke<Around | null>("files_around", { message }).catch(() => null);
    if (this.draft === draft) this.around = around;
  }

  /** Files of the conversation that aren't on this email yet. */
  private get notIncluded() {
    const here = this.draft!.content.files.filter((f) => !f.contentId);
    const same = (a: Attached, b: Attached) => a.source.from === "gmail" && b.source.from === "gmail" && a.source.message === b.source.message && a.name === b.name && a.size === b.size;
    return (this.around?.files ?? []).filter(({ file }) => !here.some((f) => same(f, file)));
  }

  /** Those of the email you're answering. */
  private get original() {
    const { about, answers } = this.draft!.content;
    return this.notIncluded.filter((f) => f.message === (about ?? answers));
  }

  /** Lets you choose from every file in the conversation, each version once. */
  private async includeFrom(files: Includable[]) {
    const { draft } = this;
    const chosen = await this.keepingPlace(() => chooseFiles(files, MOST_BYTES - this.bytes));
    if (chosen && this.draft === draft) await this.include(chosen);
  }

  /** Attaches files that Gmail already has. All of them, or none if they don't fit. */
  private async include(files: Includable[]) {
    const draft = this.draft!;
    const problem = $("draft-message");
    if (this.around!.account !== draft.accountId) {
      const owner = this.senders.find((s) => s.account === this.around!.account)?.email;
      problem.textContent = `These files are in another account. Choose ${owner ?? "its address"} under From to include them.`;
      return;
    }
    if (this.bytes + files.reduce((sum, { file }) => sum + file.size, 0) > MOST_BYTES) {
      problem.textContent = `${files.length === 1 ? "This file is" : "These files are"} too big together with the rest. Gmail allows about 18 MB of attachments in total.`;
      return;
    }
    draft.content.files.push(...files.map((f) => f.file));
    problem.textContent = `${count(files.length, "attachment")} included.`;
    this.drawFiles();
    this.drawSenders(this.read().from);
    await this.save();
  }

  private get bytes() {
    return this.read().files.reduce((sum, f) => sum + f.size, 0);
  }

  attach() {
    fileInput.click();
  }

  private async addFiles(files: File[]) {
    const draft = this.draft;
    for (const file of files) {
      const attached = await this.store(file, false);
      if (this.draft !== draft) return;
      if (!attached) continue;
      draft!.content.files.push(attached);
      this.drawFiles();
      await this.save();
    }
  }

  /** Keeps a copy of a file until the email is sent. Says why if it can't. */
  private async store(file: File, inline: boolean) {
    const problem = $("draft-message");
    if (this.bytes + file.size > MOST_BYTES) {
      problem.textContent = `${file.name} is too big. Gmail allows about 18 MB of attachments in total.`;
      return;
    }
    try {
      const url = await dataUrl(file);
      return await invoke<Attached>("attach", { name: file.name, mime: file.type || "application/octet-stream", data: url.slice(url.indexOf(",") + 1), inline });
    } catch (e) {
      problem.textContent = `${file.name} could not be attached: ${e}`;
    }
  }

  private drawFiles() {
    const content = this.draft!.content;
    $("draft-files").replaceChildren(
      // Images inside the quoted email belong to it, so they aren't listed.
      ...content.files.filter((f) => !f.contentId).map((file) => {
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = `${file.name} (${size(file.size)}) ×`;
        button.title = "Remove";
        button.onclick = () => {
          // Saving replaces the content, so this may not be the one from above.
          const now = this.draft!.content;
          now.files = now.files.filter((f) => f !== file);
          this.drawFiles();
          void this.save();
        };
        return button;
      }),
    );
  }

  private async showBelow() {
    if (!below.open || !this.draft) return;
    belowPage.srcdoc = await invoke<string>("preview", { html: this.draft.content.below });
  }

  private async changeSender() {
    const draft = this.draft!;
    const [newAccount, email] = JSON.parse(from.value) as [number, string];
    draft.content.below = await invoke<string>("change_sender", { below: draft.content.below, old: draft.content.from, newAccount, new: email });
    below.hidden = !draft.content.below;
    await this.save();
    await this.showBelow();
  }

  /** Moves whoever introduced you to Bcc. */
  intro() {
    const { to, cc, bcc } = this.people;
    const [first, ...rest] = to.people;
    if (!first) return;
    bcc.add([first]);
    to.value = [...rest, ...cc.people].join(", ");
    cc.value = "";
    this.changed();
  }

  /** Takes back the last change to To, Cc and Bcc. Returns `false` if they aren't what you are working on. */
  undoPeople() {
    const line = this.lines.find((l) => l.input.parentElement!.contains(document.activeElement));
    if (!line || (document.activeElement === line.input && line.input.value)) return false;
    const before = this.past.pop();
    if (!before) return false;
    this.lines.forEach((l, i) => (l.value = before[i]));
    line.focus();
    this.changed();
    return true;
  }

  private get company() {
    return companyOf(this.read().from);
  }

  private removeOutside() {
    const company = this.company;
    if (!company) return;
    const found = this.lines.map((line) => line.people.filter((p) => isOutside(p, company)));
    const names = [...new Set(found.flat().map(nameOf))];
    const message = $("draft-message");
    if (!names.length) {
      message.textContent = `Everyone on this email is at ${company}.`;
      return;
    }
    this.lines.forEach((line, i) => found[i].length && line.remove(found[i]));
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = "Undo";
    button.onclick = () => {
      this.lines.forEach((line, i) => found[i].length && line.add(found[i]));
      message.textContent = "";
    };
    message.replaceChildren(`Removed ${names.length > 3 ? `${names.slice(0, 2).join(", ")} and ${names.length - 2} others` : names.join(", ")}. `, button);
  }

  /** Commands that depend on what is in the email, for its command menu. */
  menuItems(): Item<{ run: () => unknown }>[] {
    const items: Item<{ run: () => unknown }>[] = [];
    const add = (group: string, name: string, run: () => unknown, hint?: string) => items.push({ group, name, hint, value: { run } });
    const line = this.lines.find((l) => l.chosen.length);
    if (line) {
      const who = line.chosen.length > 1 ? count(line.chosen.length, "person", "people") : nameOf(line.chosen[0]);
      for (const [name, to] of [["To", this.people.to], ["Cc", this.people.cc], ["Bcc", this.people.bcc]] as const) {
        if (to !== line) add("People", `Move to ${name}`, () => line.moveTo(to), who);
      }
    }
    const company = this.company;
    if (company) {
      const outside = this.recipients().filter((p) => isOutside(p, company)).length;
      add("People", "Remove external contacts", () => this.removeOutside(), outside ? `${outside} outside ${company}` : `nobody outside ${company}`);
    }
    const { original } = this;
    if (original.length) add("Email", "Include original attachments", () => this.include(original), count(original.length, "file"));
    const files = this.notIncluded.filter((f) => !f.repeated);
    if (files.length) add("Email", "Include attachments from conversation", () => this.includeFrom(files), count(files.length, "file"));
    if (!below.hidden) add("Email", `${below.open ? "Collapse" : "Expand"} quoted text and signature`, () => this.toggleBelow());
    return items;
  }

  private toggleBelow() {
    below.open = !below.open;
    if (below.open) below.scrollIntoView({ block: "center" });
  }

  get answersEmail() {
    return !!this.target;
  }

  // Formatting

  format(command: string, value?: string) {
    editor.focus();
    document.execCommand(command, false, value);
    this.changed();
  }

  /** The quote the cursor is in. Indenting makes them too, without the line beside it. */
  private get inQuote() {
    const range = this.selection();
    const at = range && (range.startContainer instanceof Element ? range.startContainer : range.startContainer.parentElement);
    const quote = at?.closest<HTMLElement>("#editor blockquote");
    return !!quote && quote.style.borderStyle !== "none";
  }

  /** Once more takes it out again. */
  quote() {
    if (this.inQuote) this.format("outdent");
    else this.format("formatBlock", "blockquote");
  }

  async textSize() {
    const range = this.selection();
    // As Gmail has them. Normal is whatever the reader uses, see `toStored`.
    const size = await pick("Text size", Object.entries({ Small: "1", Normal: NORMAL_SIZE, Large: "4", Huge: "6" }).map(([name, value]) => ({ name, value })));
    this.restore(range);
    if (size) this.format("fontSize", size);
  }

  /** The buttons below the text. They show what the cursor is in, and never take it out of the text. */
  private drawFormats() {
    const own: Record<string, () => unknown> = { size: () => this.textSize(), colour: () => this.colour(), link: () => this.link(), quote: () => this.quote() };
    const bar = $("format");
    const buttons = [...bar.querySelectorAll<HTMLButtonElement>("button")];
    const states = ["bold", "italic", "underline", "strikeThrough", "insertUnorderedList", "insertOrderedList"];
    for (const button of buttons) {
      const name = button.dataset.format!;
      button.tabIndex = button === buttons[0] ? 0 : -1;
      button.onmousedown = (e) => e.preventDefault();
      button.onclick = () => void (own[name] ?? (() => this.format(name)))();
      if (name === "quote" || states.includes(name)) button.ariaPressed = "false";
    }
    // Tab reaches them as one, and the arrows go along them.
    bar.onkeydown = (e) => {
      const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      const at = buttons.indexOf(e.target as HTMLButtonElement);
      if (!step || at < 0) return;
      e.preventDefault();
      const next = buttons[(at + step + buttons.length) % buttons.length];
      for (const button of buttons) button.tabIndex = button === next ? 0 : -1;
      next.focus();
    };
    const mark = () => {
      if (!this.selection()) return;
      for (const button of buttons) {
        const name = button.dataset.format!;
        if (button.ariaPressed !== null) button.ariaPressed = String(name === "quote" ? this.inQuote : document.queryCommandState(name));
      }
    };
    document.addEventListener("selectionchange", mark);
    editor.addEventListener("input", mark);
  }

  async link() {
    const range = this.selection();
    const address = await pick<string>("Paste or type a web address", [], (typed) => {
      const url = /^(https?:|mailto:)/i.test(typed) ? typed : `https://${typed}`;
      return { name: `Link to ${url}`, value: url };
    });
    this.restore(range);
    if (!address) return;
    if (range?.collapsed) {
      const a = document.createElement("a");
      a.href = address;
      a.textContent = address;
      this.format("insertHTML", a.outerHTML);
    } else this.format("createLink", address);
  }

  async colour() {
    const range = this.selection();
    const colours = { Default: "inherit", Red: "#c62828", Orange: "#d9730d", Green: "#2e7d32", Blue: "#1f5fd0", Purple: "#6a3fb5", Grey: "#777777" };
    const colour = await pick("Text colour", Object.entries(colours).map(([name, value]) => ({ name, value })));
    this.restore(range);
    if (colour) this.format("foreColor", colour);
  }

  private selection() {
    const selection = getSelection();
    return selection?.rangeCount && editor.contains(selection.anchorNode) ? selection.getRangeAt(0).cloneRange() : null;
  }

  private restore(range: Range | null) {
    editor.focus();
    if (!range) return;
    getSelection()?.removeAllRanges();
    getSelection()?.addRange(range);
  }

  get inList() {
    const node = getSelection()?.anchorNode;
    const element = node instanceof Element ? node : node?.parentElement;
    return document.activeElement === editor && !!element?.closest("li");
  }

  private async paste(e: ClipboardEvent) {
    const files = filesIn(e.clipboardData);
    if (!editor.contains(e.target as Node)) {
      if (!files.length) return;
      e.preventDefault();
      return this.addFiles(files);
    }
    e.preventDefault();
    if (files.length) return this.addPictures(files, this.selection());
    return this.insert(e.clipboardData, this.selection());
  }

  /** HTML comes from anywhere, so it is cleaned before it touches Kite's own page. */
  private async insert(data: DataTransfer | null, range: Range | null) {
    const html = data?.getData("text/html");
    const text = data?.getData("text/plain") ?? "";
    const clean = html && toShown(await invoke<string>("clean_html", { html: toStored(html) }));
    this.restore(range);
    if (clean) this.format("insertHTML", clean);
    else this.format("insertText", text);
  }

  /** Dropped on the text, pictures go into it. Anywhere else, and for other files, a drop attaches. */
  private takeDrops() {
    const inText = (e: DragEvent) => editor.contains(e.target as Node);
    const show = (where?: "text" | "attach") => (where ? (form.dataset.drop = where) : delete form.dataset.drop);
    editor.addEventListener("dragstart", () => (this.moving = true));
    addEventListener("dragend", () => (this.moving = false));
    addEventListener("dragover", (e) => {
      const files = !!e.dataTransfer?.types.includes("Files");
      if (this.moving || (!files && !inText(e))) return;
      e.preventDefault();
      e.dataTransfer!.dropEffect = "copy";
      if (files) show(inText(e) ? "text" : "attach");
    });
    addEventListener("dragleave", (e) => !e.relatedTarget && show());
    addEventListener("drop", (e) => {
      show();
      const files = filesIn(e.dataTransfer);
      if (this.moving || (!files.length && !inText(e))) return void (this.moving = false);
      e.preventDefault();
      if (!inText(e)) return void this.addFiles(files);
      const range = document.caretRangeFromPoint(e.clientX, e.clientY);
      const at = range && editor.contains(range.startContainer) ? range : null;
      void (files.length ? this.addPictures(files, at) : this.insert(e.dataTransfer, at));
    });
  }

  /** Puts pictures in the text. Files that can't go there are attached. */
  private async addPictures(files: File[], range: Range | null) {
    const draft = this.draft;
    const others: File[] = [];
    const found: string[] = [];
    for (const file of files) {
      const picture = await readPicture(file);
      if (!picture) {
        others.push(file);
        continue;
      }
      const stored = await this.store(picture.file, true);
      if (this.draft !== draft) return;
      if (!stored) continue;
      this.pictures.set(stored.contentId!, stored);
      const image = document.createElement("img");
      image.alt = stored.name;
      image.width = picture.width;
      image.style.cssText = "max-width: 100%; height: auto";
      image.setAttribute("src", `cid:${stored.contentId}`);
      found.push(toShown(image.outerHTML));
    }
    if (found.length) {
      this.restore(range);
      this.format("insertHTML", found.join("<br>"));
      await this.save();
    }
    if (others.length) await this.addFiles(others);
  }

  /** `:tada:` becomes 🎉. */
  private replaceEmoji() {
    const selection = getSelection();
    const node = selection?.anchorNode;
    if (!(node instanceof Text) || !selection) return;
    const end = selection.anchorOffset;
    const match = /:([a-z]+):$/.exec(node.data.slice(0, end));
    const emoji = match && EMOJI[match[1]];
    if (!emoji) return;
    selection.setBaseAndExtent(node, end - match[0].length, node, end);
    document.execCommand("insertText", false, emoji);
  }

  // Suggestions for people

  private suggestIn(line: Recipients) {
    const { input } = line;
    const typed = () => input.value.trim();
    const list = new Suggestions(input, typed, (person) => line.complete(person));
    input.addEventListener("input", async () => {
      const asked = typed();
      if (!asked) return list.hide();
      const found = await invoke<string[]>("people", { typed: asked });
      if (document.activeElement === input && asked === typed()) list.show(found, input.getBoundingClientRect(), (person) => (this.isOnEmail(person) ? "already added" : ""));
    });
  }

  /** `@ann` names someone in the text. `+ann` also puts them on the email, unless they already are. */
  private mentionInText() {
    const find = () => {
      const selection = getSelection();
      const node = selection?.anchorNode;
      if (!(node instanceof Text) || !selection?.isCollapsed || !editor.contains(node) || node.parentElement?.closest("a")) return null;
      const end = selection.anchorOffset;
      const mention = mentionIn(node.data.slice(0, end));
      return mention && { ...mention, node, end };
    };
    const typed = () => {
      const mention = find();
      return mention && mention.sign + mention.typed;
    };
    let dismissed: { node: Text; start: number } | null = null;
    const list = new Suggestions(editor, typed, (person) => {
      const mention = find();
      if (!mention) return;
      const { node, start, end, sign } = mention;
      // One space afterwards, not two.
      getSelection()!.setBaseAndExtent(node, start, node, /\s/.test(node.data[end] ?? "") ? end + 1 : end);
      const words = sign + nameOf(person);
      if (sign === "@") {
        const link = document.createElement("a");
        link.href = `mailto:${encodeURIComponent(addressOf(person)).replace("%40", "@")}`;
        link.textContent = words;
        this.format("insertHTML", `${link.outerHTML}&nbsp;`);
        this.offerToAdd(person);
      } else {
        this.format("insertText", `${words} `);
        this.add(person);
      }
    });
    editor.addEventListener("dismissed", () => (dismissed = find()));
    editor.addEventListener("input", async () => {
      const mention = find();
      if (!mention) return list.hide();
      if (dismissed?.node === mention.node && dismissed.start === mention.start) return;
      dismissed = null;
      const asked = typed();
      const known = await invoke<string[]>("people", { typed: mention.typed });
      if (document.activeElement !== editor || asked !== typed()) return;
      const range = document.createRange();
      range.setStart(mention.node, mention.start);
      range.setEnd(mention.node, mention.end);
      const hint = (person: string) => (this.isOnEmail(person) ? (mention.sign === "+" ? "already added" : "") : mention.sign === "@" ? "not on this email" : "");
      list.show(whoMatches(mention.typed, this.recipients(), known), range.getBoundingClientRect(), hint);
    });
  }

  private recipients() {
    return this.lines.flatMap((line) => line.people);
  }

  private isOnEmail(person: string) {
    return [this.read().from, ...this.recipients()].some((p) => addressOf(p) === addressOf(person));
  }

  /** To Cc, or to To if the email isn't for anyone yet. */
  private add(person: string) {
    const message = $("draft-message");
    if (this.isOnEmail(person)) {
      message.textContent = `${nameOf(person)} is already on this email.`;
      return;
    }
    const { to, cc } = this.people;
    const [line, name] = to.people.length ? [cc, "Cc"] : [to, "To"];
    line.add([person]);
    message.textContent = `${nameOf(person)} added to ${name}.`;
  }

  /** Naming someone doesn't send them the email, so say when they won't get it. */
  private offerToAdd(person: string) {
    const message = $("draft-message");
    message.textContent = "";
    if (this.isOnEmail(person)) return;
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = "Add";
    button.onclick = () => {
      this.add(person);
      editor.focus();
    };
    message.append(`${nameOf(person)} won't get this email. `, button);
  }
}
