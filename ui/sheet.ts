import type { Command } from "./commands";
import { caps, el } from "./parts";

const dialog = document.getElementById("sheet") as HTMLDialogElement;

/** Every shortcut on one page. */
export function showSheet(commands: Command[]) {
  const groups = new Map<string, Map<string, string[]>>();
  for (const c of commands) {
    if (!c.keys.length || c.offSheet) continue;
    const group = groups.get(c.group) ?? new Map<string, string[]>();
    groups.set(c.group, group.set(c.name, [...new Set([...(group.get(c.name) ?? []), ...c.keys])]));
  }
  document.getElementById("sheet-groups")!.replaceChildren(...[...groups].map(([name, rows]) =>
    el("section", "", el("h2", "", name), ...[...rows].map(([what, keys]) =>
      el("div", "sheet-row", el("span", "", what), el("span", "sheet-keys", ...keys.flatMap((k, i) => (i ? [" or ", caps(k)] : [caps(k)]))))))));
  const focus = document.activeElement as HTMLElement | null;
  dialog.onkeydown = (e) => {
    // The rest of Kite must not see these.
    e.stopPropagation();
    if (e.key !== "?") return;
    e.preventDefault();
    dialog.close();
  };
  dialog.onclick = (e) => e.target === dialog && dialog.close();
  dialog.onclose = () => focus?.focus({ preventScroll: true });
  document.getElementById("sheet-close")!.onclick = () => dialog.close();
  dialog.showModal();
  dialog.scrollTop = 0;
  // The dialog scrolls, so the arrow keys and Space work from here. Focusing anything inside would scroll it.
  dialog.focus();
}
