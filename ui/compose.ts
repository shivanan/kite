import { invoke } from "@tauri-apps/api/core";
import { confirm, pick, pickTime } from "./menu";
import { addressOf, mentionIn, nameOf, splitPeople, whoMatches } from "./people";
import { fill, firstBlank, loadSnippets, selectBlank, snippetItems } from "./snippets";
import { Suggestions } from "./suggestions";
import { say } from "./toast";
import { describeWhen } from "./when";

export interface Target {
  thread: number;
  newest: number;
}

interface Attached {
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

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const form = $<HTMLFormElement>("compose");
const editor = $("editor");
const from = $<HTMLSelectElement>("from");
const fields = { to: $<HTMLInputElement>("to"), cc: $<HTMLInputElement>("cc"), bcc: $<HTMLInputElement>("bcc"), subject: $<HTMLInputElement>("draft-subject") };
const fileInput = $<HTMLInputElement>("attach-file");

const EMOJI: Record<string, string> = {
  smile: "🙂", grin: "😀", joy: "😂", wink: "😉", heart: "❤️", thumbsup: "👍", thumbsdown: "👎", clap: "👏", tada: "🎉", fire: "🔥",
  pray: "🙏", eyes: "👀", rocket: "🚀", wave: "👋", ok: "👌", muscle: "💪", thinking: "🤔", cry: "😢", sad: "🙁", sweat: "😅",
  check: "✅", x: "❌", warning: "⚠️", star: "⭐", sparkles: "✨", coffee: "☕", cake: "🎂", sun: "☀️", bulb: "💡", calendar: "📅",
};

export const size = (bytes: number) => (bytes < 1_000_000 ? `${Math.ceil(bytes / 1000)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`);

/** The email being written. Saved on this computer as you type. */
export class Composer {
  private draft: Draft | null = null;
  private target: Target | null = null;
  private original = "";
  private saveTimer = 0;
  private saving: Promise<unknown> = Promise.resolve();
  private hasSnippets = false;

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
    editor.addEventListener("paste", (e) => void this.paste(e));
    editor.addEventListener("input", () => this.replaceEmoji());
    for (const name of ["to", "cc", "bcc"] as const) this.suggestIn(fields[name]);
    this.mentionInText();
    $<HTMLDetailsElement>("below").addEventListener("toggle", () => void this.showBelow());
  }

  get isOpen() {
    return !!this.draft;
  }

  async open(draft: Draft, target: Target | null = null) {
    await this.close();
    this.draft = draft;
    this.target = target;
    const c = draft.content;
    for (const name of ["to", "cc", "bcc", "subject"] as const) fields[name].value = c[name];
    // Cleaned when it was saved, and nothing in Kite's own page runs inline scripts.
    editor.innerHTML = c.html;
    const senders = await invoke<{ account: number; email: string; name: string }[]>("senders");
    // An answer has to come from the account that holds the conversation.
    const fixed = c.thread !== null || c.files.some((f) => f.source.from === "gmail");
    from.replaceChildren(
      ...senders.filter((s) => !fixed || s.account === draft.accountId).map((s) => {
        const option = document.createElement("option");
        option.value = JSON.stringify([s.account, s.email]);
        option.textContent = s.name ? `${s.name} <${s.email}>` : s.email;
        return option;
      }),
    );
    from.value = JSON.stringify([draft.accountId, c.from]);
    $("draft-note").textContent = draft.note;
    $("draft-note").hidden = !draft.note;
    $("draft-message").textContent = "";
    $<HTMLDetailsElement>("below").open = false;
    $("below").hidden = !c.below;
    this.drawFiles();
    this.drawReminder();
    this.hasSnippets = (await loadSnippets()).length > 0;
    form.hidden = false;
    // An answer sits below its conversation. Anything else gets the window to itself.
    document.body.classList.toggle("writing-new", c.answers === null || document.body.dataset.screen !== "conversation");
    this.original = this.fingerprint();
    if (!c.to) fields.to.focus();
    else {
      editor.focus();
      getSelection()?.setPosition(editor, 0);
    }
  }

  private read(): Content {
    const [, email] = JSON.parse(from.value || "[0,\"\"]") as [number, string];
    const value = (name: keyof typeof fields) => fields[name].value;
    return { ...this.draft!.content, from: email, to: value("to"), cc: value("cc"), bcc: value("bcc"), subject: value("subject"), html: editor.innerHTML };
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

  /** Puts the composer away. The draft stays in Drafts unless you never touched it. */
  async close(message?: string) {
    const draft = this.draft;
    if (!draft) return;
    const untouched = this.fingerprint() === this.original && draft.state === "editing" && !draft.note;
    const isBlank = !editor.textContent?.trim() && !editor.querySelector("img");
    if (untouched && isBlank && !draft.content.files.some((f) => f.source.from === "copy")) {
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
    form.hidden = true;
    document.body.classList.remove("writing-new");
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
      $("draft-message").textContent = "You have no snippets yet. Close this email and press G then ; to add one.";
      return;
    }
    if (document.activeElement !== editor) editor.focus();
    const chosen = await this.keepingPlace(() => pick("Insert a snippet", snippetItems(snippets)));
    if (!chosen) {
      if (typed) this.format("insertText", typed);
      return;
    }
    const name = fields.to.value.includes("<") ? fields.to.value.split("<")[0].replace(/["']/g, "").trim() : "";
    // "Lee, Ann" is written last name first.
    const first = (name.includes(",") ? name.split(",")[1] : name).trim().split(/\s+/)[0] ?? "";
    this.format("insertHTML", fill(chosen.html, first));
    selectBlank(editor, true);
  }

  /** Tab goes to the next blank while there is one. */
  nextBlank() {
    return document.activeElement === editor && selectBlank(editor);
  }

  private async keepingPlace<T>(ask: () => Promise<T>) {
    const range = this.selection();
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
    (field === "from" ? from : fields[field]).focus();
  }

  attach() {
    fileInput.click();
  }

  private async addFiles(files: File[]) {
    const draft = this.draft;
    for (const file of files) {
      const total = draft!.content.files.reduce((sum, f) => sum + f.size, file.size);
      if (total > 18_000_000) {
        $("draft-message").textContent = `${file.name} is too big. Gmail allows about 18 MB of attachments in total.`;
        continue;
      }
      try {
        const url = await new Promise<string>((done, failed) => {
          const reader = new FileReader();
          reader.onload = () => done(reader.result as string);
          reader.onerror = () => failed(reader.error);
          reader.readAsDataURL(file);
        });
        const mime = file.type || "application/octet-stream";
        const attached = await invoke<Attached>("attach", { name: file.name, mime, data: url.slice(url.indexOf(",") + 1) });
        if (this.draft !== draft) return;
        draft!.content.files.push(attached);
        this.drawFiles();
        await this.save();
      } catch (e) {
        $("draft-message").textContent = `${file.name} could not be attached: ${e}`;
      }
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
          content.files = content.files.filter((f) => f !== file);
          this.drawFiles();
          void this.save();
        };
        return button;
      }),
    );
  }

  private async showBelow() {
    if (!$<HTMLDetailsElement>("below").open || !this.draft) return;
    $<HTMLIFrameElement>("below-page").srcdoc = await invoke<string>("preview", { html: this.draft.content.below });
  }

  private async changeSender() {
    const draft = this.draft!;
    const [newAccount, email] = JSON.parse(from.value) as [number, string];
    draft.content.below = await invoke<string>("change_sender", { below: draft.content.below, old: draft.content.from, newAccount, new: email });
    $("below").hidden = !draft.content.below;
    await this.save();
    await this.showBelow();
  }

  /** Moves whoever introduced you to Bcc. */
  intro() {
    const [first, ...rest] = splitPeople(fields.to.value);
    if (!first) return;
    const join = (...parts: string[]) => parts.filter(Boolean).join(", ");
    fields.bcc.value = join(fields.bcc.value.trim(), first);
    fields.to.value = join(...rest, fields.cc.value.trim());
    fields.cc.value = "";
    this.changed();
  }

  // Formatting

  format(command: string, value?: string) {
    editor.focus();
    document.execCommand(command, false, value);
    this.changed();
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

  /** Pasted HTML comes from anywhere, so it is cleaned before it touches Kite's own page. */
  private async paste(e: ClipboardEvent) {
    e.preventDefault();
    const files = [...(e.clipboardData?.files ?? [])];
    if (files.length) return this.addFiles(files);
    const html = e.clipboardData?.getData("text/html");
    const text = e.clipboardData?.getData("text/plain") ?? "";
    if (!html) return this.format("insertText", text);
    const range = this.selection();
    const clean = await invoke<string>("clean_html", { html });
    this.restore(range);
    this.format("insertHTML", clean);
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

  private suggestIn(input: HTMLInputElement) {
    const start = () => input.value.slice(0, input.selectionStart ?? 0).search(/[^,]*$/);
    const typed = () => input.value.slice(start(), input.selectionStart ?? 0).trim();
    const list = new Suggestions(input, typed, (person) => {
      const before = input.value.slice(0, start()).trimEnd();
      const after = input.value.slice(input.selectionStart ?? 0).replace(/^\s*,?\s*/, "");
      input.value = `${before}${before ? " " : ""}${person}, `;
      const caret = input.value.length;
      input.value += after;
      input.setSelectionRange(caret, caret);
      this.changed();
    });
    input.addEventListener("input", async () => {
      const asked = typed();
      if (!asked) return list.hide();
      const found = await invoke<string[]>("people", { typed: asked });
      if (document.activeElement === input && asked === typed()) list.show(found, input.getBoundingClientRect());
    });
    input.addEventListener("keydown", (e) => {
      // Enter in a field must not send the email.
      if (e.key === "Enter" && !e.metaKey) e.preventDefault();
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
    return [fields.to, fields.cc, fields.bcc].flatMap((field) => splitPeople(field.value));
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
    const [field, name] = splitPeople(fields.to.value).length ? [fields.cc, "Cc"] : [fields.to, "To"];
    field.value = [...splitPeople(field.value), person].join(", ");
    message.textContent = `${nameOf(person)} added to ${name}.`;
    this.changed();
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
