import { caps, el } from "./parts";
import { describeWhen, parseWhen, usualTimes } from "./when";

export interface Item<T> {
  name: string;
  /** Other names, shown instead when they fit what you typed better. */
  also?: string[];
  hint?: string;
  /** Shown as keycaps. */
  keys?: string;
  /** Items of one group come after each other, under this heading. */
  group?: string;
  value: T;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const menu = $<HTMLDialogElement>("menu");
const input = $<HTMLInputElement>("menu-search");
const list = $("menu-list");

/** Higher is better; -1 is no match. Letters may be spread out, but starts of words count most. */
function score(name: string, typed: string) {
  const text = name.toLowerCase();
  const at = text.indexOf(typed);
  if (at >= 0) return 1000 - at - (at && text[at - 1] !== " " ? 200 : 0);
  let from = 0;
  for (const c of typed) {
    from = text.indexOf(c, from) + 1;
    if (!from) return -1;
  }
  return 100 - from;
}

/** Asks you to choose something. `create` offers what you typed as a new choice, first in the list if `createFirst`. */
export function pick<T>(title: string, items: Item<T>[], create?: (typed: string) => Item<T> | null, createFirst = false): Promise<T | null> {
  return new Promise((resolve) => {
    let shown: Item<T>[] = [];
    let options: HTMLElement[] = [];
    let at = 0;
    let chosen: T | null = null;
    const focus = document.activeElement as HTMLElement | null;

    const mark = () => {
      options.forEach((li, i) => (li.ariaSelected = String(i === at)));
      if (at === 0) list.scrollTop = 0;
      else options[at]?.scrollIntoView({ block: "nearest" });
    };
    const draw = () => {
      const typed = input.value.trim();
      const lower = typed.toLowerCase();
      shown = lower
        ? items.flatMap((item) => [item.name, ...(item.also ?? [])].map((name) => ({ item: { ...item, name }, score: score(name, lower) })).sort((a, b) => b.score - a.score).slice(0, 1)).filter((x) => x.score >= 0).sort((a, b) => b.score - a.score).map((x) => x.item)
        : [...items];
      const extra = typed && !items.some((i) => [i.name, ...(i.also ?? [])].some((n) => n.toLowerCase() === lower)) ? create?.(typed) : null;
      if (extra && createFirst) shown.unshift(extra);
      else if (extra) shown.push(extra);
      at = 0;
      options = shown.map((item, i) => {
        const li = el("li", "k-pal-item", el("span", "", item.name));
        if (item.hint) li.append(el("span", "k-pal-hint", item.hint));
        if (item.keys) li.append(caps(item.keys));
        li.role = "option";
        li.onclick = () => finish(i);
        return li;
      });
      // Once you type, the best match comes first, whatever its group.
      list.replaceChildren(...options.flatMap((li, i) => {
        const { group } = shown[i];
        if (typed || !group || group === shown[i - 1]?.group) return [li];
        const heading = el("li", "k-pal-group", group);
        heading.role = "presentation";
        return [heading, li];
      }));
      mark();
    };
    const finish = (i: number) => {
      if (shown[i]) chosen = shown[i].value;
      menu.close();
      // At once, while this still counts as your key press: choosing a file needs that.
      done();
    };
    input.oninput = draw;
    menu.onkeydown = (e) => {
      // The rest of Kite must not see keys meant for this menu.
      e.stopPropagation();
      if (e.isComposing) return;
      // Ctrl+N and Ctrl+P too, as in a terminal.
      const ctrl = e.ctrlKey && !e.metaKey && !e.altKey;
      const step = { ArrowDown: 1, ArrowUp: -1 }[e.key] ?? (ctrl ? { n: 1, p: -1 }[e.key.toLowerCase()] : undefined);
      if (step) at = Math.max(0, Math.min(shown.length - 1, at + step));
      else if (e.key === "Enter") finish(at);
      else return;
      e.preventDefault();
      mark();
    };
    menu.onclick = (e) => e.target === menu && menu.close();
    const done = () => {
      menu.onclose = null;
      focus?.focus();
      resolve(chosen);
    };
    // This event comes late, when the next question may already be open.
    menu.onclose = () => !menu.open && done();
    input.value = "";
    input.placeholder = title;
    draw();
    menu.showModal();
    input.focus();
  });
}

/** `yes` is the only button when there is nothing to decide. */
export function confirm(question: string, yes: string, canCancel = true): Promise<boolean> {
  return new Promise((resolve) => {
    const dialog = $<HTMLDialogElement>("confirm");
    const focus = document.activeElement as HTMLElement | null;
    let answer = false;
    $("confirm-text").textContent = question;
    $("confirm-yes").textContent = yes;
    $("confirm-yes").onclick = () => {
      answer = true;
      dialog.close();
    };
    $("confirm-no").hidden = !canCancel;
    $("confirm-no").onclick = () => dialog.close();
    dialog.onkeydown = (e) => e.stopPropagation();
    dialog.onclose = () => {
      focus?.focus();
      resolve(answer);
    };
    dialog.showModal();
  });
}

/** Asks for a time. `extra` adds other choices, such as removing the one that is set. */
export async function pickTime<T extends string = never>(title: string, extra: Item<T>[] = []): Promise<number | T | null> {
  const usual = usualTimes().map(([name, time]) => ({ name, hint: describeWhen(time.getTime()), value: time.getTime() }));
  return pick<number | T>(`${title}: 3pm friday, 2 days…`, [...extra, ...usual], (typed) => {
    const time = parseWhen(typed)?.getTime();
    return time ? { name: describeWhen(time), hint: "", value: time } : null;
  }, true);
}
