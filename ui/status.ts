import { invoke } from "@tauri-apps/api/core";
import type { Account } from "./accounts";
import { showAssistants } from "./assistants";
import { confirm } from "./menu";
import type { Updates } from "./updates";

interface Health {
  id: number;
  email: string;
  status: Account["status"];
  checked: number | null;
  calendar: Account["status"];
  eventChanges: number;
  counts: { messages: number; downloading: number; older: number; failed: number; changes: number; drafts: number; scheduled: number; snoozed: number };
}

export interface Entry {
  at: number;
  account: string | null;
  who: string;
  what: string;
  count: number;
  subject: string | null;
  waiting: boolean;
  problem: string | null;
}

interface Reminders {
  on: boolean;
  allowed: "yes" | "no" | "unasked" | "notInstalled";
}

const NOTES: Record<Reminders["allowed"], string> = {
  yes: "At the times set in Google Calendar, while Kite is running.",
  no: "macOS doesn't let Kite show them. Allow it in System Settings, under Notifications.",
  unasked: "macOS will ask whether Kite may show them.",
  notInstalled: "They only show inside Kite's window, because this copy of Kite isn't installed as an app.",
};

interface Overview {
  accounts: Health[];
  allMail: boolean;
  activity: Entry[];
  backedUp: number | null;
  size: number;
  free: number;
  folder: string;
  updates: Updates;
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const dialog = $<HTMLDialogElement>("health");
const message = $("health-message");

const some = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;
const size = (bytes: number) => bytes < 1e9 ? `${(bytes / 1e6).toFixed(1)} MB` : `${(bytes / 1e9).toFixed(1)} GB`;
const time = (ms: number) => {
  const date = new Date(ms);
  const today = date.toDateString() === new Date().toDateString();
  return date.toLocaleString([], { ...(today ? {} : { day: "numeric", month: "short" }), hour: "2-digit", minute: "2-digit" });
};

function part(tag: string, text: string, name = "") {
  const element = document.createElement(tag);
  element.textContent = text;
  element.className = name;
  return element;
}

function state({ status, checked, counts }: Health) {
  const last = checked ? `, last checked ${time(checked)}` : "";
  switch (status?.state) {
    case "syncing": return "Checking for mail";
    case "downloading": return `${some(counts.downloading, "email")} left to download`;
    case "upToDate": return `Up to date${last}`;
    case "retrying": return `${status.reason} Trying again soon${last}.`;
    case "stopped": return `Stopped: ${status.reason}`;
    default: return "Not syncing";
  }
}

/** Only for accounts whose calendar is connected. */
function calendarState(status: Account["status"]) {
  switch (status?.state) {
    case undefined: return "";
    case "stopped": return `Calendar stopped: ${status.reason}`;
    case "retrying": return `Calendar: ${status.reason} Trying again soon.`;
    case "upToDate": return status.failed ? "Calendar only partly up to date, see below" : "Calendar up to date";
    default: return "Checking the calendar";
  }
}

function detail({ counts: c, calendar, eventChanges }: Health) {
  return [
    `${some(c.messages, "email")} on this computer`,
    c.older && `${some(c.older, "older one")} in Gmail`,
    c.changes && `${some(c.changes, "action")} waiting for Gmail`,
    c.scheduled && `${c.scheduled} scheduled`,
    c.snoozed && `${c.snoozed} snoozed`,
    c.failed && `${c.failed} could not be downloaded`,
    calendarState(calendar),
    eventChanges && `${some(eventChanges, "change")} waiting for Google Calendar`,
  ].filter(Boolean).join(" · ");
}

export function activity(e: Entry, who = { user: "", undo: "Undo: ", assistant: "Assistant: " }[e.who] ?? "Kite: ") {
  const row = part("li", "");
  const about = e.subject ? `: ${e.subject}` : e.count > 1 ? `: ${e.count} conversations` : "";
  row.append(part("time", time(e.at)), part("span", `${who}${e.what}${about}`), part("small", [e.waiting && "waiting for Gmail", e.account].filter(Boolean).join(" · ")));
  if (e.problem) row.append(part("em", e.problem));
  return row;
}

/** Shows how each account is doing and what Kite did. `removed` runs after an account has gone. */
export async function showStatus(beforeRemoving: () => Promise<unknown>, removed: () => Promise<unknown>) {
  const focus = document.activeElement as HTMLElement | null;

  async function attempt(doing: string, work: () => Promise<unknown>) {
    message.textContent = doing;
    try {
      await work();
      message.textContent = "";
    } catch (e) {
      message.textContent = String(e);
    }
    await draw();
  }

  async function remove({ id, email, counts: c, eventChanges }: Health) {
    const losses = [
      `Remove ${email} from Kite? This deletes its mail and its login from this computer. Gmail keeps everything. You would have to sign in again to add it back.`,
      c.drafts - c.scheduled > 0 && `${some(c.drafts - c.scheduled, "unsent draft")} will be deleted.`,
      c.scheduled > 0 && `${some(c.scheduled, "scheduled email")} will not be sent. Look for it in Gmail's drafts.`,
      c.snoozed > 0 && `${some(c.snoozed, "snoozed conversation")} will not come back by itself. Look under the label Kite/Snoozed in Gmail.`,
      c.changes > 0 && `${some(c.changes, "action")} that Gmail hasn't received yet will be lost.`,
      eventChanges > 0 && `${some(eventChanges, "change")} to your calendar that Google hasn't received yet will be lost.`,
    ];
    if (!(await confirm(losses.filter(Boolean).join("\n\n"), "Remove"))) return;
    await attempt(`Removing ${email}…`, async () => {
      await beforeRemoving();
      try {
        await invoke("remove_account", { id });
      } finally {
        await removed();
      }
    });
  }

  async function draw() {
    const [all, reminders] = await Promise.all([invoke<Overview>("overview"), invoke<Reminders>("reminders")]);
    $("health-reminders").hidden = !all.accounts.some((a) => a.calendar);
    $<HTMLInputElement>("reminders-on").checked = reminders.on;
    $("reminders-note").textContent = reminders.on ? NOTES[reminders.allowed] : "";
    $<HTMLInputElement>("all-mail").checked = all.allMail;
    $("all-mail-note").textContent = all.allMail ? "All of it can be searched and read offline." : "Off: your inbox and the last year are here. Older mail comes from Gmail when you search, scroll or open it.";
    const { on, newer } = all.updates;
    $<HTMLInputElement>("updates-on").checked = on;
    $("updates-note").textContent = newer ? `Kite ${newer} is available.` : on ? "Kite asks GitHub once a day, without anything about you or your mail." : "";
    const key = JSON.stringify(all.accounts.map((a) => a.id));
    // Updates arrive often; replacing a button mid-click would lose the click.
    if ($("health-accounts").dataset.key !== key) {
      $("health-accounts").dataset.key = key;
      $("health-accounts").replaceChildren(...all.accounts.map(() => {
        const row = part("li", "");
        const button = part("button", "Remove…") as HTMLButtonElement;
        row.append(part("strong", ""), button, part("span", ""), part("small", ""));
        return row;
      }));
    }
    all.accounts.forEach((account, i) => {
      const [email, button, now, more] = $("health-accounts").children[i].children as HTMLCollectionOf<HTMLElement>;
      email.textContent = account.email;
      now.textContent = state(account);
      now.className = ["stopped", "retrying"].includes(account.status?.state ?? "") ? "bad" : "";
      more.textContent = detail(account);
      button.onclick = () => void remove(account);
    });
    $("health-retry").hidden = !all.accounts.some((a) => a.counts.failed);
    $("health-file").textContent = [
      all.backedUp ? `Last backup ${time(all.backedUp)}` : "No backup yet",
      `mail file ${size(all.size)}`, `${size(all.free)} free on this disk`, `Kite ${all.updates.current}`,
    ].join(" · ");
    $("health-file").title = all.folder;
    $("health-activity").replaceChildren(...(all.activity.length ? all.activity.map((e) => activity(e)) : [part("li", "Nothing yet.")]));
  }

  message.textContent = "";
  await draw();
  $("reminders-on").onchange = () => void attempt("", () => invoke("set_reminders", { on: $<HTMLInputElement>("reminders-on").checked }));
  $("all-mail").onchange = () => void attempt("", () => invoke("set_all_mail", { on: $<HTMLInputElement>("all-mail").checked }));
  $("updates-on").onchange = () => void attempt("", () => invoke("set_update_checks", { on: $<HTMLInputElement>("updates-on").checked }));
  $("health-check").onclick = () => void attempt("", () => invoke("check_now"));
  $("health-backup").onclick = () => void attempt("Backing up…", () => invoke("back_up"));
  $("health-retry").onclick = () => void attempt("", () => invoke("retry_downloads"));
  $("health-assistants").onclick = () => {
    dialog.close();
    void showAssistants();
  };
  $("health-close").onclick = () => dialog.close();
  const timer = window.setInterval(() => void draw().catch(() => {}), 2000);
  dialog.onclose = () => {
    clearInterval(timer);
    focus?.focus();
  };
  dialog.showModal();
  $("health-close").focus();
}
