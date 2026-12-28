import { describeWhen, parseWhen, usualTimes } from "./when";

export interface Item<T> {
  name: string;
  hint?: string;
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
    let at = 0;
    let chosen: T | null = null;
    const focus = document.activeElement as HTMLElement | null;

    const mark = () => {
      [...list.children].forEach((li, i) => (li.ariaSelected = String(i === at)));
      list.children[at]?.scrollIntoView({ block: "nearest" });
    };
    const draw = () => {
      const typed = input.value.trim();
      const lower = typed.toLowerCase();
      shown = lower
        ? items.map((item) => ({ item, score: score(item.name, lower) })).filter((x) => x.score >= 0).sort((a, b) => b.score - a.score).map((x) => x.item)
        : [...items];
      const extra = typed && !items.some((i) => i.name.toLowerCase() === lower) ? create?.(typed) : null;
      if (extra && createFirst) shown.unshift(extra);
      else if (extra) shown.push(extra);
      at = 0;
      list.replaceChildren(...shown.map((item, i) => {
        const li = document.createElement("li");
        li.role = "option";
        const name = document.createElement("span");
        name.textContent = item.name;
        const hint = document.createElement("kbd");
        hint.textContent = item.hint ?? "";
        li.append(name, hint);
        li.onclick = () => finish(i);
        return li;
      }));
      mark();
    };
    const finish = (i: number) => {
      if (shown[i]) chosen = shown[i].value;
      menu.close();
    };
    input.oninput = draw;
    menu.onkeydown = (e) => {
      // The rest of Kite must not see keys meant for this menu.
      e.stopPropagation();
      if (e.isComposing) return;
      const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (step) at = Math.max(0, Math.min(shown.length - 1, at + step));
      else if (e.key === "Enter") finish(at);
      else return;
      e.preventDefault();
      mark();
    };
    menu.onclick = (e) => e.target === menu && menu.close();
    menu.onclose = () => {
      focus?.focus();
      resolve(chosen);
    };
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
