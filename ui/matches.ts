/** Finds the words you typed as they read on screen: any case, and across line breaks and formatting. */
export function pattern(typed: string) {
  const words = typed.trim().split(/\s+/).filter(Boolean).map((w) => w.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&"));
  return words.length ? new RegExp(words.join("\\s+"), "giu") : null;
}

const BLOCKS = "address, article, blockquote, body, center, dd, details, div, dl, dt, figure, footer, form, h1, h2, h3, h4, h5, h6, header, li, main, ol, p, pre, section, table, tbody, td, th, tr, ul";

/** Every place `words` appear inside `root`, leaving out anything within `skip`. */
export function rangesIn(root: Element, words: RegExp, skip: string, most = Infinity, evenHidden = false): Range[] {
  const page = root.ownerDocument;
  const walker = page.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, (node) =>
    node instanceof page.defaultView!.Element && node.matches(skip) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT);
  // All the text in one piece, and where in it each node starts.
  const nodes: { node: Text; start: number }[] = [];
  let text = "";
  let block: Element | null | undefined;
  while (walker.nextNode()) {
    const node = walker.currentNode;
    if (node.nodeType !== Node.TEXT_NODE) {
      if (node.nodeName === "BR") text += "\n";
      continue;
    }
    const now = node.parentElement?.closest(BLOCKS);
    // Words in neighbouring paragraphs or table cells don't run together.
    if (now !== block) text += "\n";
    block = now;
    nodes.push({ node: node as Text, start: text.length });
    text += (node as Text).data;
  }
  // Some emails hide text for previews or tracking. Text that is only folded counts, though it has no size in WebKit either.
  const known = new Map<Element, boolean>();
  const isHidden = (element: Element | null): boolean => {
    if (!element || element === root) return false;
    let hidden = known.get(element);
    if (hidden === undefined) {
      hidden = page.defaultView!.getComputedStyle(element).display === "none" || isHidden(element.parentElement);
      known.set(element, hidden);
    }
    return hidden;
  };
  const found: Range[] = [];
  let at = 0;
  for (const match of text.matchAll(words)) {
    if (found.length >= most) break;
    const place = (index: number) => {
      while (at + 1 < nodes.length && nodes[at + 1].start <= index) at++;
      return [nodes[at].node, Math.min(index - nodes[at].start, nodes[at].node.length)] as const;
    };
    const range = page.createRange();
    range.setStart(...place(match.index));
    // The last letter, so that a match never reaches into the next node.
    const [node, offset] = place(match.index + match[0].length - 1);
    range.setEnd(node, offset + 1);
    if (evenHidden || !isHidden(range.startContainer.parentElement)) found.push(range);
  }
  return found;
}
