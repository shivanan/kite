import { invoke } from "@tauri-apps/api/core";
import { confirm, pick, type Item } from "./menu";

export interface Snippet {
  id: number;
  name: string;
  html: string;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const dialog = $<HTMLDialogElement>("snippet");
const text = $("snippet-text");
const name = $<HTMLInputElement>("snippet-name");

const plain = (html: string) => new DOMParser().parseFromString(html, "text/html").body.textContent ?? "";

export const loadSnippets = () => invoke<Snippet[]>("snippets");

export const snippetItems = (snippets: Snippet[]): Item<Snippet>[] =>
  snippets.map((s) => ({ name: s.name, hint: plain(s.html).slice(0, 40), value: s }));

/** Lists your snippets, to change one or add another. */
export async function manageSnippets() {
  const items: Item<Snippet | "new">[] = [...snippetItems(await loadSnippets()), { name: "New snippet", value: "new" }];
  const chosen = await pick("Edit a snippet, or type a name for a new one", items, (typed) => ({
    name: `Create "${typed}"`,
    value: { id: 0, name: typed, html: "" },
  }));
  if (chosen) await edit(chosen === "new" ? { id: 0, name: "", html: "" } : chosen);
}

function edit(snippet: Snippet): Promise<void> {
  const id = snippet.id || null;
  name.value = snippet.name;
  // Cleaned when it was saved.
  text.innerHTML = snippet.html;
  $("snippet-delete").hidden = !id;
  $("snippet-message").textContent = "";
  const attempt = async (work: () => Promise<unknown>) => {
    try {
      await work();
      dialog.close();
    } catch (e) {
      $("snippet-message").textContent = String(e);
    }
  };
  return new Promise((resolve) => {
    dialog.onkeydown = (e) => e.stopPropagation();
    dialog.onclose = () => {
      text.replaceChildren();
      resolve();
    };
    $<HTMLFormElement>("snippet-form").onsubmit = (e) => {
      e.preventDefault();
      void attempt(() => invoke("save_snippet", { id, name: name.value, html: text.innerHTML }));
    };
    $("snippet-cancel").onclick = () => dialog.close();
    $("snippet-delete").onclick = async () => {
      if (await confirm(`Delete the snippet "${snippet.name}"?`, "Delete")) await attempt(() => invoke("delete_snippet", { id }));
    };
    dialog.showModal();
    (snippet.name ? text : name).focus();
  });
}

// Pasted formatting comes from anywhere, and here only the words matter.
text.addEventListener("paste", (e) => {
  e.preventDefault();
  document.execCommand("insertText", false, e.clipboardData?.getData("text/plain") ?? "");
});

const BLANK = /\{[^{}\n]{1,40}\}/;

function texts(root: Node) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);
  return nodes;
}

/** Puts in the blanks Kite can fill by itself. */
export function fill(html: string, firstName: string) {
  const { body } = new DOMParser().parseFromString(html, "text/html");
  if (firstName) for (const node of texts(body)) node.data = node.data.replace(/\{first[ _]?name\}/gi, firstName);
  return body.innerHTML;
}

export const firstBlank = (root: Node) => BLANK.exec(root.textContent ?? "")?.[0];

/** Selects the next blank after the cursor, starting over at the end. Returns `false` if there are none. */
export function selectBlank(root: Node, fromStart = false) {
  const selection = getSelection();
  const ranges = texts(root).flatMap((node) =>
    [...node.data.matchAll(new RegExp(BLANK, "g"))].map((match) => {
      const range = document.createRange();
      range.setStart(node, match.index);
      range.setEnd(node, match.index + match[0].length);
      return range;
    }));
  if (!ranges.length || !selection) return false;
  const cursor = !fromStart && selection.rangeCount ? selection.getRangeAt(0) : null;
  const next = cursor && ranges.find((r) => r.compareBoundaryPoints(Range.START_TO_START, cursor) > 0);
  selection.removeAllRanges();
  selection.addRange(next ?? ranges[0]);
  return true;
}
