import { invoke } from "@tauri-apps/api/core";
import type { Item } from "./menu";

export interface Snippet {
  id: number;
  name: string;
  html: string;
}

const plain = (html: string) => new DOMParser().parseFromString(html, "text/html").body.textContent ?? "";

export const loadSnippets = () => invoke<Snippet[]>("snippets");

export const snippetItems = (snippets: Snippet[]): Item<Snippet>[] =>
  snippets.map((s) => ({ name: s.name, hint: plain(s.html).slice(0, 40), value: s }));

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
