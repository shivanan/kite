import { TONES, type Kind } from "./chips";
import type { Attached } from "./compose";
import { count, el, size } from "./parts";

/** A file somewhere in the conversation, as `attachments.rs` finds it. */
export interface Includable {
  /** The email it came in. */
  message: number;
  sender: string;
  day: string;
  kind: Kind;
  /** 2 or more when an earlier email had a different file with this name. */
  version: number;
  /** A later email has the same file. */
  repeated: boolean;
  file: Attached;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const dialog = $<HTMLDialogElement>("include");

/** Asks which files to include, newest first. `room` is how many bytes still fit in the email. */
export function chooseFiles(files: Includable[], room: number): Promise<Includable[] | null> {
  const focus = document.activeElement as HTMLElement | null;
  const newest = [...files].reverse();
  const boxes = newest.map(() => {
    const box = el("input");
    box.type = "checkbox";
    return box;
  });
  $("include-list").replaceChildren(...newest.map(({ file, kind, version, sender, day }, i) => {
    const name = el("div", "", file.name);
    name.title = file.name;
    if (version > 1) name.append(el("span", "k-chip k-tone-mint", `v${version}`));
    return el("label", "", boxes[i], el("i", `k-file-dot k-dot-${TONES[kind]}`), el("div", "", name, el("small", "", `${sender} · ${day}`)), el("small", "", size(file.size)));
  }));
  const chosen = () => newest.filter((_, i) => boxes[i].checked);
  const all = $<HTMLButtonElement>("include-all");
  const yes = $<HTMLButtonElement>("include-yes");
  const draw = () => {
    const bytes = chosen().reduce((sum, { file }) => sum + file.size, 0);
    const n = chosen().length;
    all.textContent = n === files.length ? "Select none" : "Select all";
    yes.disabled = !n || bytes > room;
    $("include-note").textContent = !n ? "Nothing selected" : `${count(n, "file")}, ${size(bytes)}${bytes > room ? ". That is too big: Gmail allows about 18 MB in total." : ""}`;
  };
  const turnAll = () => {
    const on = chosen().length < files.length;
    boxes.forEach((box) => (box.checked = on));
    draw();
  };
  return new Promise((resolve) => {
    let answer: Includable[] | null = null;
    const include = () => {
      if (yes.disabled) return;
      // In the order they were sent.
      answer = chosen().reverse();
      dialog.close();
    };
    for (const box of boxes) box.onchange = draw;
    all.onclick = () => {
      turnAll();
      boxes[0].focus();
    };
    yes.onclick = include;
    $("include-no").onclick = () => dialog.close();
    dialog.onkeydown = (e) => {
      // The email must not see keys meant for this.
      e.stopPropagation();
      if (e.isComposing) return;
      const step = { ArrowDown: 1, j: 1, ArrowUp: -1, k: -1 }[e.key];
      const at = boxes.indexOf(e.target as HTMLInputElement);
      if (step) boxes[Math.max(0, Math.min(boxes.length - 1, at + step))].focus();
      else if (e.key === " " && at >= 0) {
        boxes[at].checked = !boxes[at].checked;
        draw();
      } else if (e.key === "Enter" && !(e.target as Element).closest("button")) include();
      else if (e.key === "a" && e.metaKey) turnAll();
      else return;
      e.preventDefault();
    };
    dialog.onclose = () => {
      focus?.focus();
      resolve(answer);
    };
    draw();
    dialog.showModal();
    boxes[0].focus();
  });
}
