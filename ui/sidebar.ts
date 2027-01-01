import type { Account } from "./accounts";
import { isClutter } from "./labels";
import { caps, el, icon } from "./parts";

export interface Place {
  /** `null` is every account. */
  account: number | null;
  label: string;
}

/** Name, icon and keys of every mailbox. The first five are always in sight. */
const PLACES: Record<string, [name: string, icon: string, keys: string]> = {
  INBOX: ["Inbox", "inbox", "g i"],
  STARRED: ["Starred", "star", "g s"],
  REMINDERS: ["Snoozed", "clock", "g h"],
  SENT: ["Sent", "send", "g t"],
  DRAFT: ["Drafts", "draft", "g d"],
  ALL: ["All mail", "archive", "g a"],
  DONE: ["Done", "archive", "g e"],
  MUTED: ["Muted", "inbox", "g m"],
  SPAM: ["Spam", "warning", "g !"],
  TRASH: ["Bin", "trash", "g #"],
};
const MAIN = 5;

export const isMailbox = (label: string) => label in PLACES;

/** What a place is called, such as `All inboxes`, `Starred` or the name of a label. */
export function placeName({ account, label }: Place, accounts: Account[]) {
  const owner = accounts.find((a) => a.id === account);
  if (label === "INBOX") return owner?.email ?? (accounts.length === 1 ? "Inbox" : "All inboxes");
  return PLACES[label]?.[0] ?? owner?.labels.find(([id]) => id === label)?.[1] ?? label;
}

const $ = (id: string) => document.getElementById(id)!;

export class Sidebar {
  private open = false;
  private drawn = "";
  private last: [Place, Account[], Map<number, number>] | null = null;

  constructor(private go: (place: Partial<Place>) => void, private openStatus: () => void) {}

  show(place: Place, accounts: Account[], unread: Map<number, number>) {
    this.last = [place, accounts, unread];
    this.drawPlaces(place, accounts, unread);
    this.drawSync(accounts);
  }

  private drawPlaces(place: Place, accounts: Account[], unread: Map<number, number>) {
    const mailboxes = Object.keys(PLACES);
    const elsewhere = !mailboxes.slice(0, MAIN).includes(place.label);
    const open = this.open || elsewhere;
    // Replacing a row under the pointer would lose a click, so only real changes count.
    const key = JSON.stringify([place, accounts.map((a) => [a.id, a.email, a.tone, a.labels, unread.get(a.id)]), open]);
    if (key === this.drawn) return;
    this.drawn = key;

    const everywhere = accounts.reduce((sum, a) => sum + (unread.get(a.id) ?? 0), 0);
    const mailbox = (label: string) => {
      const [name, picture, keys] = PLACES[label];
      if (label === "INBOX") {
        const active = place.label === "INBOX" && place.account === null;
        return item(accounts.length === 1 ? "Inbox" : "All inboxes", icon(picture, 16), active, () => this.go({ account: null, label }), { keys, unread: everywhere });
      }
      return item(name, icon(picture, 16), place.label === label, () => this.go({ label }), { keys });
    };
    const rows: HTMLElement[] = mailboxes.slice(0, MAIN).map(mailbox);
    rows.push(el("div", "k-side-head", "Accounts"));
    accounts.forEach((a, i) => rows.push(item(a.email, el("span", `k-side-dot k-dot-${a.tone}`), place.account === a.id, () => this.go({ account: a.id, label: "INBOX" }), {
      unread: unread.get(a.id), keys: i < 9 ? `ctrl+${i + 1}` : undefined,
    })));

    const more = item("More", icon("more", 12), false, () => {
      this.open = !open;
      if (this.last) this.drawPlaces(...this.last);
      ($("places").querySelector(".k-side-more") as HTMLElement).focus();
    });
    more.classList.add("k-side-more");
    more.ariaExpanded = String(open);
    rows.push(more);
    if (open) {
      rows.push(...mailboxes.slice(MAIN).map(mailbox));
      // One you went to with G then L is listed while you're there.
      const listed = (a: Account) => a.labels.filter(([label, name]) => !isClutter(name) || (place.label === label && place.account === a.id));
      const shown = accounts.filter((a) => listed(a).length && (place.account === null || place.account === a.id));
      for (const a of shown) {
        rows.push(el("div", "k-side-head", shown.length > 1 ? `Labels · ${a.email}` : "Labels"));
        rows.push(...listed(a).map(([label, name]) => item(name, icon("tag", 16), place.label === label && place.account === a.id, () => this.go({ account: a.id, label }))));
      }
    }
    $("places").replaceChildren(...rows);
  }

  /** How getting mail is going. Only here, so it never distracts from the list. */
  private drawSync(accounts: Account[]) {
    const busy = accounts.filter((a) => a.status?.state === "downloading");
    const stuck = accounts.some((a) => a.status?.state === "stopped" || a.status?.state === "retrying");
    const starting = accounts.some((a) => a.status?.state === "syncing" && !a.messages);
    const failed = accounts.reduce((sum, a) => sum + (a.status?.state === "upToDate" ? a.status.failed : 0), 0);
    const words = busy.length ? "Getting your mail" : stuck ? "Can't reach Gmail" : starting ? "Checking for mail" : failed ? `${failed.toLocaleString()} couldn't be downloaded` : "Up to date";
    $("sync").hidden = !accounts.length;
    $("sync-words").textContent = words;
    $("sync-dot").className = `k-sync-dot${stuck && !busy.length ? " is-stuck" : ""}`;
    $("sync-accounts").replaceChildren(...busy.map((a) => {
      const left = a.status?.state === "downloading" ? a.status.waiting : 0;
      const done = a.messages / Math.max(1, a.messages + left);
      const bar = el("div", "k-sync-bar", el("div"));
      (bar.firstElementChild as HTMLElement).style.width = `${(done * 100).toFixed(1)}%`;
      bar.role = "progressbar";
      bar.ariaLabel = a.email;
      bar.ariaValueNow = String(Math.round(done * 100));
      return el("div", "k-sync-account", el("div", "", el("span", "", a.email), el("span", "", `${left.toLocaleString()} left`)), bar);
    }));
    $("sync-status").onclick = () => this.openStatus();
  }
}

function item(name: string, picture: HTMLElement, active: boolean, run: () => void, { unread = 0, keys }: { unread?: number; keys?: string } = {}) {
  const row = el("button", "k-side-item", picture, el("span", "k-side-label", name));
  row.type = "button";
  row.title = name;
  if (active) row.setAttribute("aria-current", "page");
  if (keys) {
    const hint = caps(keys);
    hint.classList.add("k-side-kbd");
    row.append(hint);
  }
  if (unread) {
    const badge = el("span", "k-side-count", unread.toLocaleString());
    badge.ariaLabel = `${unread} unread`;
    row.append(badge);
  }
  row.onclick = run;
  return row;
}
