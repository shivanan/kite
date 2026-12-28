import { el, kbd } from "./parts";

interface Options {
  /** Offers to take it back. */
  undo?: boolean;
  /** Milliseconds on screen. */
  time?: number;
  /** Shows how many seconds are left, and stays exactly that long. */
  countdown?: number;
}

const box = document.getElementById("toast")!;
let timer = 0;
let undo = () => {};

export const onUndo = (run: () => void) => (undo = run);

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
  if (canUndo) {
    const button = el("button", "k-toast-action", "Undo", kbd("Z"));
    button.type = "button";
    button.onclick = () => undo();
    parts.push(button);
  }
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
