import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { onKey } from "./keys";
import { setUpAccounts, type Account } from "./accounts";

interface Row {
  id: number;
  accountId: number;
  senders: string;
  subject: string;
  snippet: string;
  date: number;
  unread: boolean;
  count: number;
}

interface Thread {
  html: string;
  subject: string;
  account: string;
  blocked: string[];
  files: { id: number; name: string; size: number }[];
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const list = $<HTMLUListElement>("list");
const reader = $<HTMLIFrameElement>("reader");
const search = $<HTMLInputElement>("search");
const view = $<HTMLSelectElement>("view");
const status = $("status");
const PAGE = 200;

let accounts: Account[] = [];
let place: { account: number | null; label: string } = { account: null, label: "INBOX" };
let rows: Row[] = [];
let selected = 0;
let limit = PAGE;
/** Results only Gmail knew about, shown below the local ones. */
let fromGmail: Row[] = [];
/** Why the list may be incomplete. */
let searchNote = "";
/** Changes with every new view or search, so late answers to old ones are dropped. */
let question = 0;

// The list

const elements = new Map<number, { row: string; element: HTMLLIElement }>();

function part(tag: string, name: string, text: string) {
  const e = document.createElement(tag);
  e.className = name;
  e.textContent = text;
  return e;
}

function draw(row: Row) {
  const key = JSON.stringify(row);
  const known = elements.get(row.id);
  if (known?.row === key) return known.element;
  const element = document.createElement("li");
  element.role = "option";
  element.dataset.id = String(row.id);
  element.ariaSelected = "false";
  element.classList.toggle("unread", row.unread);
  element.append(
    part("span", "senders", row.count > 1 ? `${row.senders} (${row.count})` : row.senders),
    part("time", "", shortDate(row.date)),
    part("span", "subject", row.subject || "(no subject)"),
    part("small", "", row.snippet),
  );
  elements.set(row.id, { row: key, element });
  return element;
}

function shortDate(ms: number) {
  const date = new Date(ms);
  const now = new Date();
  if (date.toDateString() === now.toDateString()) return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const year = date.getFullYear() === now.getFullYear() ? undefined : "numeric";
  return date.toLocaleDateString([], { day: "numeric", month: "short", year });
}

function setRows(next: Row[], keepPlace: boolean) {
  const current = rows[selected];
  const before = current && elements.get(current.id)?.element.offsetTop;
  elements.get(current?.id)?.element.setAttribute("aria-selected", "false");
  rows = next;
  const index = keepPlace && current ? rows.findIndex((r) => r.id === current.id) : 0;
  // If the open conversation left the list, move to whatever took its place.
  selected = index >= 0 ? index : Math.max(0, Math.min(selected, rows.length - 1));
  const shown = new Set(rows.map((r) => r.id));
  for (const id of elements.keys()) if (!shown.has(id)) elements.delete(id);
  list.replaceChildren(...rows.map(draw));
  if (searchNote || !rows.length) list.append(part("li", "note", searchNote || "Nothing here."));
  const element = mark();
  if (!keepPlace) list.scrollTop = 0;
  // New mail above must not push what you're looking at off the screen.
  else if (list.scrollTop > 0 && index >= 0 && element && before !== undefined) list.scrollTop += element.offsetTop - before;
  void show();
}

function mark() {
  const element = rows[selected] && elements.get(rows[selected].id)?.element;
  if (element) element.ariaSelected = "true";
  return element;
}

function select(index: number) {
  if (!rows.length) return;
  elements.get(rows[selected].id)!.element.ariaSelected = "false";
  selected = Math.max(0, Math.min(rows.length - 1, index));
  mark()!.scrollIntoView({ block: "nearest" });
  if (selected > rows.length - 50) void loadMore();
  void show();
}

async function loadMore() {
  // Fewer rows than asked for means this is already everything.
  if (search.value.trim() || rows.length < limit) return;
  limit += PAGE;
  await refresh(true);
}

async function refresh(keepPlace: boolean) {
  const mine = ++question;
  const query = search.value.trim();
  if (query) return find(query, mine, keepPlace);
  searchNote = "";
  const next = await invoke<Row[]>("threads", { ...place, limit });
  if (mine === question) setRows(next, keepPlace);
}

// Search: local results at once, then whatever else Gmail finds

let gmailTimer = 0;
let local: Row[] | null = [];

function results() {
  const known = new Set(local?.map((r) => r.id));
  return [...(local ?? []), ...fromGmail.filter((r) => !known.has(r.id))];
}

async function find(query: string, mine: number, keepPlace: boolean) {
  // Started before anything can interrupt, so new mail arriving now can't cancel it.
  if (!keepPlace) askGmail(query);
  const found = await invoke<Row[] | null>("search", { account: place.account, query });
  if (mine !== question) return;
  local = found;
  setRows(results(), keepPlace);
}

function askGmail(query: string) {
  const current = () => query === search.value.trim();
  fromGmail = [];
  searchNote = "Searching Gmail…";
  clearTimeout(gmailTimer);
  // Wait for a pause in typing.
  gmailTimer = window.setTimeout(async () => {
    let found: Row[] = [];
    let note = "";
    try {
      found = await invoke<Row[]>("search_gmail", { account: place.account, query });
    } catch (e) {
      note = `Showing mail on this computer only. Gmail search failed: ${e}`;
    }
    if (!current()) return;
    fromGmail = found;
    searchNote = note;
    setRows(results(), true);
  }, 400);
}

search.addEventListener("input", () => {
  limit = PAGE;
  void refresh(false);
});

function closeSearch() {
  if (search.value) {
    search.value = "";
    clearTimeout(gmailTimer);
    void refresh(false);
  }
  list.focus();
}

// The reader

let showing = { id: 0, html: "" };
let completeTimer = 0;

async function show() {
  const id = rows[selected]?.id;
  clearTimeout(completeTimer);
  if (id === undefined) {
    showing = { id: 0, html: "" };
    reader.srcdoc = "";
    $("top").hidden = true;
    return;
  }
  const isNew = showing.id !== id;
  let thread: Thread;
  try {
    thread = await invoke<Thread>("thread", { id });
  } catch (e) {
    // It was removed a moment ago; the list is about to catch up.
    console.warn(e);
    return;
  }
  // Fast J/K presses can overtake each other; only the latest may win.
  if (id !== rows[selected]?.id) return;
  $("top").hidden = false;
  $("subject").textContent = thread.subject || "(no subject)";
  $("subject").title = thread.account;
  const images = $<HTMLButtonElement>("images");
  images.hidden = !thread.blocked.length;
  images.textContent = `Always show images from ${thread.blocked.length > 1 ? `these ${thread.blocked.length} senders` : thread.blocked[0]}`;
  images.title = thread.blocked.join(", ");
  images.onclick = async () => {
    await invoke("allow_images", { id });
    list.focus();
    await show();
  };
  $("files").replaceChildren(...thread.files.map((f) => fileButton(f)));
  // Reloading the same page would lose your place in it.
  if (showing.id !== id || showing.html !== thread.html) {
    showing = { id, html: thread.html };
    reader.srcdoc = thread.html;
  }
  if (!isNew) return;
  // Wait until J/K settles before using the network.
  completeTimer = window.setTimeout(async () => {
    try {
      if (await invoke<boolean>("complete_thread", { id })) await refresh(true);
    } catch (e) {
      if (id === rows[selected]?.id) say(`Part of this conversation could not be loaded: ${e}`);
    }
  }, 250);
}

function fileButton(file: Thread["files"][number]) {
  const button = document.createElement("button");
  const size = file.size < 1_000_000 ? `${Math.ceil(file.size / 1000)} KB` : `${(file.size / 1_000_000).toFixed(1)} MB`;
  button.textContent = `${file.name} (${size})`;
  button.title = "Save to Downloads";
  button.onclick = async () => {
    button.disabled = true;
    say(`Downloading ${file.name}…`);
    try {
      await invoke("save_attachment", { id: file.id });
      say(`Saved ${file.name} to Downloads`);
    } catch (e) {
      say(`Could not save ${file.name}: ${e}`);
    }
    button.disabled = false;
  };
  return button;
}

// Accounts and status

let message = "";
let messageTimer = 0;

function say(text: string) {
  message = text;
  drawStatus();
  clearTimeout(messageTimer);
  messageTimer = window.setTimeout(() => {
    message = "";
    drawStatus();
  }, 6000);
}

function drawStatus() {
  const describe = ({ status: s, email }: Account) => {
    switch (s?.state) {
      case "downloading": return `${email}: ${s.waiting.toLocaleString()} left to download`;
      case "syncing": return `${email}: checking for mail`;
      case "retrying": return `${email}: ${s.reason} Trying again soon.`;
      case "stopped": return `${email}: ${s.reason}`;
      case "upToDate": return s.failed ? `${email}: ${s.failed} messages could not be downloaded` : "";
      default: return "";
    }
  };
  // Problems first, since only the start may fit.
  const order = ["stopped", "retrying"];
  const sorted = [...accounts].sort((a, b) => order.indexOf(b.status?.state ?? "") - order.indexOf(a.status?.state ?? ""));
  status.textContent = message || sorted.map(describe).filter(Boolean).join("   ·   ") || (accounts.length ? "Up to date" : "");
  status.title = status.textContent;
}

const PLACES = [["INBOX", "Inbox"], ["STARRED", "Starred"], ["SENT", "Sent"], ["ALL", "All mail"]];

function drawPlaces() {
  const group = (title: string, account: number | null, places: string[][]) => {
    const element = document.createElement("optgroup");
    element.label = title;
    for (const [label, name] of places) {
      const option = document.createElement("option");
      option.value = JSON.stringify({ account, label });
      option.textContent = account === null ? `${name}, all accounts` : name;
      element.append(option);
    }
    return element;
  };
  view.replaceChildren(
    group("All accounts", null, PLACES),
    ...accounts.map((a) => group(a.email, a.id, [...PLACES, ["SPAM", "Spam"], ["TRASH", "Bin"], ...a.labels])),
  );
  view.value = JSON.stringify(place);
}

view.addEventListener("change", () => {
  place = JSON.parse(view.value);
  limit = PAGE;
  void refresh(false);
  list.focus();
});

const loadAccounts = setUpAccounts((next) => {
  const names = (all: Account[]) => JSON.stringify(all.map((a) => [a.id, a.email, a.labels]));
  const changed = names(next) !== names(accounts);
  accounts = next;
  // Rebuilding the menu would close it while you're choosing.
  if (changed) drawPlaces();
  drawStatus();
});

list.addEventListener("click", (e) => {
  const id = (e.target as HTMLElement).closest("li")?.dataset.id;
  if (id) select(rows.findIndex((r) => r.id === Number(id)));
});
list.addEventListener("scroll", () => {
  if (list.scrollTop + list.clientHeight * 3 > list.scrollHeight) void loadMore();
});

await onKey(reader, ({ key, meta, ctrl, alt }) => {
  if ($<HTMLDialogElement>("setup").open || meta || ctrl || alt) return false;
  if (key === "Escape") {
    closeSearch();
    return true;
  }
  const focus = document.activeElement;
  if (focus === search) {
    if (key === "ArrowDown") select(selected + 1);
    else if (key === "ArrowUp") select(selected - 1);
    else if (key === "Enter") list.focus();
    else return false;
    return true;
  }
  if (focus === view) return false;
  if (key === "j" || key === "ArrowDown") select(selected + 1);
  else if (key === "k" || key === "ArrowUp") select(selected - 1);
  else if (key === "/") {
    search.focus();
    search.select();
  } else return false;
  return true;
});

await listen("mail-changed", () => {
  void refresh(true);
  void loadAccounts();
});
await listen("status", () => void loadAccounts());
await loadAccounts();
await refresh(false);
list.focus();

if (import.meta.env.VITE_SELFTEST) {
  const { run } = await import("./selftest");
  await run(reader, () => selected);
}
