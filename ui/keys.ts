import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface Key {
  key: string;
  code?: string;
  meta: boolean;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  repeat: boolean;
}

/** What Shift turns each key into on a US keyboard, reversed. */
const UNSHIFTED: Record<string, string> = {
  "!": "1", "@": "2", "#": "3", $: "4", "%": "5", "^": "6", "&": "7", "*": "8", "(": "9", ")": "0",
  "<": ",", ">": ".", "{": "[", "}": "]", "+": "=", _: "-", ":": ";", "?": "/", '"': "'", "|": "\\",
};

/** One name per combination, such as `cmd+shift+a`, `shift+e`, `#` or `enter`. */
export function chord({ key, code, meta, ctrl, alt, shift }: Key): string {
  let name = key === " " ? "space" : key.toLowerCase();
  if (meta || ctrl) {
    if (code?.startsWith("Digit")) name = code.slice(5);
    else name = UNSHIFTED[name] ?? name;
  }
  // Shift is already part of a symbol like "#", unless Cmd or Ctrl is held.
  const showShift = shift && (meta || ctrl || name.length > 1 || /[a-z]/.test(name));
  return [meta && "cmd", ctrl && "ctrl", alt && "alt", showShift && "shift", name].filter(Boolean).join("+");
}

/** Focus has just left the email, but this key was still caught there. Give it to whatever has focus now. */
function replay({ key, meta, ctrl, alt, shift, repeat }: Key) {
  const target = document.activeElement ?? document.body;
  const event = new KeyboardEvent("keydown", { key, metaKey: meta, ctrlKey: ctrl, altKey: alt, shiftKey: shift, repeat, bubbles: true, cancelable: true });
  // Made-up key presses don't type anything by themselves.
  if (target.dispatchEvent(event) && key.length === 1 && !meta && !ctrl) document.execCommand("insertText", false, key);
}

/** Key presses in Kite's own page. `handle` says whether it used one. */
export function onPageKey(handle: (chord: string, typed: Key) => boolean) {
  window.addEventListener("keydown", (e) => {
    // Half-typed characters from an input method aren't shortcuts.
    if (e.isComposing) return;
    const key = { key: e.key, code: e.code, meta: e.metaKey, ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey, repeat: e.repeat };
    if (handle(chord(key), key)) e.preventDefault();
  });
}

/**
 * One stream of key presses, wherever focus is. Presses inside the email frame never
 * reach this page, so they arrive from the native side (see reader_keys.rs) instead.
 * Exactly one source is live at a time, so nothing fires twice.
 */
export async function onKey(reader: HTMLIFrameElement, handle: (chord: string, typed: Key) => boolean) {
  onPageKey(handle);
  const reading = () => document.activeElement === reader;
  await listen<Key & { caught: boolean }>("reader-key", ({ payload }) => {
    if (reading()) handle(chord(payload), payload);
    else if (payload.caught) replay(payload);
  });
  // Moving into the email frame looks like the window losing focus.
  const tell = () => setTimeout(() => void invoke("set_reading", { reading: reading() }));
  window.addEventListener("blur", tell);
  window.addEventListener("focus", tell);
  document.addEventListener("focusin", tell);
}
