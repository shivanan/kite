import { el, kbd } from "./parts";

interface Options {
  /** Offers to take it back. */
  undo?: boolean;
  /** Milliseconds on screen. */
  time?: number;
  /** For an email about to go: shows how many seconds are left, stays exactly that long, and offers to skip the wait. */
  countdown?: number;
}

const box = document.getElementById("toast")!;
let timer = 0;
let undo = () => {};
let sendNow = () => {};

export const onUndo = (run: () => void) => (undo = run);
export const onSendNow = (run: () => void) => (sendNow = run);

/** Takes the message away early. */
export function hush() {
  clearTimeout(timer);
  box.hidden = true;
}

/** Says what just happened. A new message replaces the old one. */
export function say(text: string, { undo: canUndo = false, time = 6000, countdown = 0 }: Options = {}) {
  clearTimeout(timer);
  const words = el("span", "", text);
  const parts: HTMLElement[] = [words];
  const offer = (name: string, run: () => void, ...keys: string[]) => {
    const button = el("button", "k-toast-action", name, ...keys.map((k) => kbd(k)));
    button.type = "button";
    button.onclick = run;
    parts.push(button);
  };
  if (canUndo) offer("Undo", () => undo(), "Z");
  if (countdown) offer("Send now", () => sendNow(), "⇧", "⌘", "Z");
  box.replaceChildren(...parts);
  box.hidden = false;
  if (countdown) {
    const until = Date.now() + countdown * 1000;
    const tick = () => {
      const left = Math.ceil((until - Date.now()) / 1000);
      if (left <= 0) return hush();
      words.textContent = `${text} in ${left} ${left === 1 ? "second" : "seconds"}`;
      timer = window.setTimeout(tick, 250);
    };
    box.onmouseenter = box.onmouseleave = null;
    return tick();
  }
  const start = () => (timer = window.setTimeout(hush, time));
  // Pointing at it leaves time to read it.
  box.onmouseenter = () => clearTimeout(timer);
  box.onmouseleave = start;
  start();
}
