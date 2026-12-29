import { invoke } from "@tauri-apps/api/core";
import { el, icon } from "./parts";
import { hush, say } from "./toast";

export type Kind = "pdf" | "image" | "doc" | "sheet" | "slides" | "zip" | "event" | "folder" | "other" | "zoom" | "teams" | "meet";

/** Something you can look at: a file, or a link to one. */
export interface Chip {
  /** `null` for links, which have a `url` instead. */
  id: number | null;
  url: string | null;
  name: string;
  kind: Kind;
}

export const TONES: Record<Kind, string> = {
  pdf: "rose", image: "sky", doc: "lilac", sheet: "mint", slides: "peach", zip: "butter", event: "sky", folder: "butter", other: "butter",
  zoom: "sky", teams: "lilac", meet: "mint",
};

/** An attachment in the list of conversations. The list keeps the keyboard, so Command-O opens these too. */
export function chip(file: Chip) {
  const link = file.url !== null;
  const mark = file.kind === "event" ? icon("calendar", 12) : file.kind === "folder" ? icon("folder", 12) : link ? icon("link", 12) : el("i", `k-file-dot k-dot-${TONES[file.kind]}`);
  const element = el("button", "k-file", mark, el("span", "", file.name));
  element.type = "button";
  element.tabIndex = -1;
  element.title = `${file.name} · ${link ? "Open in the browser" : "Quick Look"}`;
  element.onmousedown = (e) => e.preventDefault();
  element.onclick = (e) => {
    // With Shift or Command you are selecting conversations.
    if (e.shiftKey || e.metaKey) return;
    // The row itself would open.
    e.stopPropagation();
    void preview(file);
  };
  return element;
}

/** Quick Look for a file, and the browser for a link. */
export async function preview(file: Chip) {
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
