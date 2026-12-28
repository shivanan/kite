import { listen } from "@tauri-apps/api/event";

export interface Key {
  key: string;
  meta: boolean;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  repeat: boolean;
}

/**
 * One stream of key presses, wherever focus is. Presses inside the email frame never
 * reach this page, so they arrive from the native side (see reader_keys.rs) instead.
 * Exactly one source is live at a time, so nothing fires twice.
 */
export async function onKey(reader: HTMLIFrameElement, handle: (key: Key) => boolean) {
  window.addEventListener("keydown", (e) => {
    const handled = handle({
      key: e.key, meta: e.metaKey, ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey, repeat: e.repeat,
    });
    if (handled) e.preventDefault();
  });
  await listen<Key>("reader-key", ({ payload }) => {
    if (document.activeElement === reader) handle(payload);
  });
}
