/** Whether an email was written by AI, as far as Pangram can tell. Below the attachments, and only when you ask. */
import { invoke } from "@tauri-apps/api/core";
import { confirm } from "./menu";
import { count, el } from "./parts";
import type { Reader } from "./reader";

interface Verdict {
  headline: string;
  /** Parts of the text, from 0 to 1. */
  ai: number;
  assisted: number;
  human: number;
  words: number;
}

interface Problem {
  reason: "key" | "credits" | "busy" | "slow" | "other";
  message: string;
}

type Checked = { kind: "done"; verdict: Verdict } | { kind: "long"; words: number } | { kind: "failed"; problem: Problem };
/** What the last check of an email said, and whether it was only about words you selected. */
type Shown = { part: boolean } & ({ verdict: Verdict } | { problem: Problem });

interface Account {
  key: boolean;
  balance: number | null;
  problem: string | null;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const CREDITS = "https://www.pangram.com/solutions/api";
/** Pangram judges these less well. */
const SHORT = 50;

/** Whole numbers that add up to 100. */
export function percents(parts: number[]) {
  const total = parts.reduce((a, b) => a + b, 0);
  if (!total) return parts.map(() => 0);
  const exact = parts.map((p) => (p / total) * 100);
  const whole = exact.map(Math.floor);
  const missing = 100 - whole.reduce((a, b) => a + b, 0);
  // The ones that lost most by rounding down get it back.
  const order = exact.map((e, i) => [e - whole[i], i]).sort((a, b) => b[0] - a[0]);
  for (const [, i] of order.slice(0, missing)) whole[i]++;
  return whole;
}

export class AiCheck {
  private readonly shown = new Map<number, Shown>();
  private thread = 0;
  /** The email being checked now. */
  private busy: number | null = null;
  private drawn = "";

  /** `open` brings the sidebar into view. */
  constructor(private readonly conversation: Reader, private readonly open: () => void) {
    $("ai-check").onclick = () => void this.check();
    // The email's page can't say that something was selected.
    setInterval(() => this.draw(), 300);
  }

  show(thread: number | null) {
    this.thread = thread ?? 0;
    $("ai").hidden = thread === null;
    this.draw();
  }

  /** The words you selected, or else the email you are reading. */
  async check() {
    const selected = this.conversation.selected;
    const message = selected?.message ?? this.conversation.message;
    if (!this.thread || message === undefined || this.busy !== null) return;
    this.open();
    const { thread } = this;
    const part = !!selected;
    const ask = (agreed: boolean) => invoke<Checked>("check_for_ai", { thread, message, selected: selected?.text ?? null, agreed });
    this.busy = message;
    this.shown.delete(message);
    this.draw();
    let wantsKey = false;
    try {
      let checked = await ask(false);
      if (checked.kind === "long") {
        if (!(await confirm(`This has ${checked.words.toLocaleString()} words, and Pangram charges by length. Check it?`, "Check"))) return;
        checked = await ask(true);
      }
      if (checked.kind === "done") this.shown.set(message, { part, verdict: checked.verdict });
      else if (checked.kind === "failed") {
        this.shown.set(message, { part, problem: checked.problem });
        wantsKey = checked.problem.reason === "key" && !(await invoke<Account>("pangram_account").catch(() => null))?.key;
      }
    } catch (e) {
      this.shown.set(message, { part, problem: { reason: "other", message: String(e) } });
    } finally {
      this.busy = null;
      this.draw();
    }
    // With a key it goes on by itself, unless you went somewhere else.
    if (wantsKey && (await askForKey()) && this.thread === thread) await this.check();
  }

  private draw() {
    if ($("ai").hidden) return;
    const message = this.conversation.message;
    const shown = message === undefined ? undefined : this.shown.get(message);
    const checking = this.busy !== null;
    const what = checking ? "Checking…" : this.conversation.hasSelection ? "Check selected text" : "Check for AI";
    const key = JSON.stringify([message, shown, what]);
    if (key === this.drawn) return;
    this.drawn = key;
    $("ai-what").textContent = what;
    $<HTMLButtonElement>("ai-check").disabled = checking;
    $("ai-result").replaceChildren(...(!shown ? [] : "verdict" in shown ? this.verdict(shown.verdict, shown.part) : this.problem(shown.problem)));
  }

  private verdict({ headline, ai, assisted, human, words }: Verdict, part: boolean) {
    const [a, b, c] = percents([ai, assisted, human]);
    const kinds = [["AI", a, "rose"], ["AI-assisted", b, "butter"], ["Human", c, "mint"]] as const;
    const bar = el("div", "ai-bar", ...kinds.filter(([, n]) => n > 0).map(([, n, tone]) => {
      const piece = el("i", `k-dot-${tone}`);
      piece.style.flexGrow = String(n);
      return piece;
    }));
    return [
      el("strong", "", headline),
      bar,
      el("dl", "", ...kinds.flatMap(([name, n, tone]) => [el("dt", "", el("i", `k-file-dot k-dot-${tone}`), name), el("dd", "", `${n}%`)])),
      el("p", "", `${count(words, "word")} ${part ? "you selected" : "of this email"}, checked by Pangram. ${words < SHORT ? "That is very little to go by." : "It can be wrong."}`),
    ];
  }

  private problem({ reason, message }: Problem) {
    const text = el("p", "", message);
    const button = (name: string, run: () => unknown) => {
      const b = el("button", "k-btn k-btn-sm", name);
      b.type = "button";
      b.onclick = () => void run();
      return b;
    };
    if (reason === "key") return [text, button("Enter a key", async () => (await askForKey()) && this.check())];
    if (reason === "credits") return [text, button("Add credits", () => invoke("open_url", { url: CREDITS }))];
    return [text];
  }
}

/** Asks for the key, or lets you change or remove it. Returns whether there is a new one. */
export async function askForKey(): Promise<boolean> {
  const dialog = $<HTMLDialogElement>("pangram");
  if (dialog.open) return false;
  const focus = document.activeElement as HTMLElement | null;
  const input = $<HTMLInputElement>("pangram-key");
  const message = $("pangram-message");
  const remove = $<HTMLButtonElement>("pangram-remove");
  const save = $<HTMLButtonElement>("pangram-save");
  input.value = "";
  input.placeholder = "";
  message.textContent = "";
  remove.hidden = true;
  let saved = false;
  /** Says how the key in the Keychain is doing. */
  const look = async () => {
    const account = await invoke<Account>("pangram_account");
    remove.hidden = !account.key;
    input.placeholder = account.key ? "Saved. Type another to replace it" : "";
    const left = account.balance === null ? "Your key works." : `Your key works. $${account.balance.toFixed(2)} of credits left.`;
    message.textContent = account.problem ?? (account.key ? left : "");
    return account;
  };
  const attempt = async (work: () => Promise<unknown>) => {
    save.disabled = remove.disabled = true;
    try {
      await work();
    } catch (e) {
      message.textContent = String(e);
    } finally {
      save.disabled = remove.disabled = false;
    }
  };
  $("pangram-form").onsubmit = (e) => {
    e.preventDefault();
    if (!input.value.trim()) return void (message.textContent = "Paste your key first.");
    void attempt(async () => {
      message.textContent = "Trying the key…";
      await invoke("set_pangram_key", { key: input.value });
      saved = true;
      input.value = "";
      // A key that doesn't work stays here, where you can correct it.
      if (!(await look()).problem) dialog.close();
      else input.focus();
    });
  };
  remove.onclick = () => void attempt(async () => {
    await invoke("set_pangram_key", { key: null });
    saved = false;
    await look();
    message.textContent = "The key is removed.";
    input.focus();
  });
  $("pangram-cancel").onclick = () => dialog.close();
  for (const link of dialog.querySelectorAll("a")) link.onclick = (e) => {
    e.preventDefault();
    void invoke("open_url", { url: link.href });
  };
  dialog.onkeydown = (e) => e.stopPropagation();
  return new Promise((resolve) => {
    dialog.onclose = () => {
      input.value = "";
      focus?.focus();
      resolve(saved);
    };
    dialog.showModal();
    input.focus();
    void look().catch((e) => (message.textContent = String(e)));
  });
}
