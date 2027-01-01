import type { Draft } from "./compose";
import { chip, type Chip } from "./chips";
import { heading, headingAhead, rowTime } from "./dates";
import { isClutter, labelChip, type Label } from "./labels";
import { avatar, count, el, icon } from "./parts";
import { describeWhen } from "./when";

export interface Row {
  id: number;
  accountId: number;
  senders: string;
  subject: string;
  snippet: string;
  date: number;
  unread: boolean;
  count: number;
  starred: boolean;
  newest: number;
  /** When it came back to the inbox by itself, and when it will. */
  returned: number | null;
  due: number | null;
  initials: string;
  tone: string;
  /** How many attachments it has, without signature images. */
  files: number;
  /** The newest of them first, each file once, and how many more there are. */
  shown: Chip[];
  more: number;
  labels: Label[];
  /** Set for emails you are still writing, which have negative IDs. */
  draft?: Draft;
}

const DRAFT_STATES = { editing: "Draft", queued: "Sending soon", scheduled: "Scheduled", sending: "Sending", failed: "Not sent", unconfirmed: "Maybe sent" };

export function draftRow(draft: Draft): Row {
  const text = new DOMParser().parseFromString(draft.content.html, "text/html").body.textContent ?? "";
  return {
    id: -draft.id, accountId: draft.accountId, senders: `${DRAFT_STATES[draft.state]}: ${draft.content.to || "nobody yet"}`,
    subject: draft.content.subject, snippet: draft.note || text.slice(0, 120), date: draft.updated, unread: draft.state === "failed" || draft.state === "unconfirmed",
    count: 1, starred: false, newest: 0, returned: null, due: draft.state === "scheduled" ? draft.sendAt : null,
    initials: "", tone: "peach", files: 0, shown: [], more: 0, labels: [], draft,
  };
}

/** The heading a row belongs under. `place` is the label being listed. */
export function headingFor(row: Row, place: string) {
  if (row.draft) return "Written in Kite";
  if (place === "REMINDERS" && row.due) return headingAhead(row.due);
  // The inbox lists what came back by when it did.
  return heading(place === "INBOX" ? Math.max(row.date, row.returned ?? 0) : row.date);
}

/** One conversation: who, what and when, in two lines, with its attachments below. `place` is the label being listed, which needs no chip. */
export function drawRow(row: Row, place: string) {
  const face = avatar(row.initials, row.tone);
  if (row.draft) face.append(icon("draft"));
  const sender = el("div", "k-msg-line", el("span", "k-msg-sender", row.senders));
  if (row.count > 1) sender.append(el("span", "k-msg-count", String(row.count)));

  const words = el("span", "k-msg-sub", row.subject || "(no subject)");
  if (row.snippet) words.append(el("span", "k-msg-snip", ` — ${row.snippet}`));
  const about = el("div", "k-msg-line", words);
  const labels = row.labels.filter((l) => l.id !== place && !isClutter(l.name));
  about.append(...labels.slice(0, 2).map(labelChip));
  if (labels.length > 2) {
    const more = el("span", "k-msg-count", `+${labels.length - 2}`);
    more.title = labels.slice(2).map((l) => l.name).join(", ");
    about.append(more);
  }

  const time = el("time");
  if (row.due) time.append(icon("clock", 12), describeWhen(row.due));
  else time.append(row.returned ? `Back ${rowTime(row.returned)}` : rowTime(row.date));
  const flags = el("span", "k-msg-flags");
  if (row.files) {
    const clip = el("span", "k-msg-att", icon("clip", 12), String(row.files));
    clip.title = count(row.files, "attachment");
    flags.append(clip);
  }
  if (row.starred) {
    const star = el("span", "k-star", icon("starred", 12));
    star.title = "Starred";
    flags.append(star);
  }

  const dot = el("span", "k-msg-dot");
  if (row.unread) dot.ariaLabel = "Unread";
  const element = el("li", row.unread ? "k-msg is-unread" : "k-msg", dot, face, el("div", "k-msg-main", sender, about), el("div", "k-msg-meta", time, flags));
  if (row.shown.length) {
    element.classList.add("has-files");
    const files = el("div", "k-msg-files", ...row.shown.map(chip));
    if (row.more) files.append(el("span", "k-msg-count", `+${row.more}`));
    element.append(files);
  }
  element.role = "option";
  element.dataset.id = String(row.id);
  element.ariaSelected = "false";
  return element;
}

export interface RowActions {
  archive: (id: number) => unknown;
  snooze: (id: number) => unknown;
  star: (id: number) => unknown;
}

/**
 * Shows quick actions on the row under the pointer, in place of its time. One set serves every row.
 * Call `follow` after rows change, since the pointer may now be on another one without having moved.
 */
export function quickActions(list: HTMLElement, actions: RowActions) {
  const button = (name: string, title: string, run: (id: number) => unknown) => {
    const b = el("button", "k-icon-btn", icon(name, 16));
    b.type = "button";
    b.tabIndex = -1;
    b.title = title;
    b.ariaLabel = title.split(" · ")[0];
    b.onclick = (e) => {
      // The row itself would open.
      e.stopPropagation();
      const id = box.parentElement?.dataset.id;
      box.remove();
      if (id) void run(Number(id));
    };
    return b;
  };
  const box = el("div", "k-msg-actions", button("archive", "Archive · E", actions.archive), button("clock", "Snooze · B", actions.snooze), button("star", "Star · S", actions.star));
  // The list keeps the keyboard.
  box.onmousedown = (e) => e.preventDefault();
  const attach = (under: Element | null) => {
    const row = under?.closest<HTMLElement>("li[data-id]");
    if (!row || !list.contains(row) || Number(row.dataset.id) < 0) box.remove();
    else if (box.parentElement !== row) row.append(box);
  };
  let pointer: { x: number; y: number } | null = null;
  const move = (e: MouseEvent) => (pointer = { x: e.clientX, y: e.clientY });
  list.addEventListener("mousemove", move);
  list.addEventListener("mouseover", (e) => {
    move(e);
    attach(e.target as Element);
  });
  list.addEventListener("mouseleave", () => {
    pointer = null;
    box.remove();
  });
  return {
    follow: () => pointer && attach(document.elementFromPoint(pointer.x, pointer.y)),
    /** Whether this click was meant for a button. If one appears mid-press, the browser gives the click to the row. */
    covers: ({ clientX: x, clientY: y }: MouseEvent) => {
      const { left, right, top, bottom } = box.getBoundingClientRect();
      return box.isConnected && right > left && x >= left && x <= right && y >= top && y <= bottom;
    },
  };
}
