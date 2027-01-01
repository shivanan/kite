import { AiCheck, askForKey } from "./ai-check";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { onKey } from "./keys";
import { setUpAccounts, type Account } from "./accounts";
import { Agenda } from "./agenda";
import { showAssistants } from "./assistants";
import { chooseGmailTabs } from "./gmail-tabs";
import { chooseWhere } from "./day-plan";
import { CalendarScreen } from "./calendar";
import { preview, type Chip } from "./chips";
import { Codes } from "./codes";
import type { CodeCard } from "./code-words";
import { Shortcuts, type Command } from "./commands";
import type { Draft, Target } from "./compose";
import { labelChip, type Label } from "./labels";
import { confirm, pick, pickTime, type Item } from "./menu";
import { leaving } from "./motion";
import { count, el, icon, loadIcons } from "./parts";
import { Rail, type Attachment } from "./rail";
import { EmailDay } from "./email-day";
import type { Span } from "./event-times";
import { Finder } from "./finder";
import { timesAhead, type Said } from "./mentioned-times";
import { Reader, SIZES } from "./reader";
import { draftRow, drawRow, headingFor, quickActions, type Row } from "./rows";
import { showSheet } from "./sheet";
import { isMailbox, placeName, Sidebar, type Place } from "./sidebar";
import { manageSnippets } from "./snippet-editor";
import { showStatus } from "./status";
import { checkForUpdates, openUpdate, type Updates } from "./updates";
import { Strip, type Message } from "./strip";
import { onSendNow, onUndo, say } from "./toast";
import { describeWhen } from "./when";
import { writingCommands } from "./writing-keys";
import { restoreZoom, lookCommands } from "./looks";

interface Thread {
  html: string;
  subject: string;
  account: string;
  accountTone: string;
  /** Such as "7 emails · 8 attachments · 5 people". */
  counts: string;
  /** How many senders' pictures are held back. */
  blocked: number;
  files: Attachment[];
  meetings: Attachment[];
  code: CodeCard | null;
  said: Said[];
  messages: Message[];
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const list = $("list");
const reader = $<HTMLIFrameElement>("reader");
const codes = new Codes($("codes"), $("list"), reader, {
  shows: (card) => place.label === "INBOX" && !searching() && !filter && (place.account === null || place.account === card.accountId),
  open: (card) => attempt(() => openConversation(card.thread)),
  done: (card) => attempt(() => actOn("archive", "Archived", card)),
  spam: (card) => attempt(() => actOn("spam", "Marked as spam", card)),
  expired: () => refresh(true, true),
});
const strip = new Strip((index) => jumpTo(index));
const emailDay = new EmailDay({
  add: (span, from) => attempt(() => eventFromEmail(span, from)),
  open: (event, from, tone) => calendar.openCard(event, from, tone),
  changed: (there, event) => rail.setDay(there, event),
});
const rail = new Rail((index) => jumpTo(index), (id, invited) => emailDay.invite(id, invited));
const conversation = new Reader(reader, (index) => strip.mark(index), (message) => invoke("quote", { thread: showing.id, message }), () => invoke("details", { thread: showing.id }));
const aiCheck = new AiCheck(conversation, () => rail.reveal());
const finder = new Finder(conversation, strip, () => showing.id);
const search = $<HTMLInputElement>("search");
const sidebar = new Sidebar((to) => go(to), () => void openStatus());
/** The list fills the window, and so does a conversation. */
let screen: "list" | "conversation" = "list";
const PAGE = 200;

let accounts: Account[] = [];
/** Unread conversations in each account's inbox. */
let unread = new Map<number, number>();
let place: Place = { account: null, label: "INBOX" };
type Filter = "unread" | "starred" | "important" | "noReply";
const FILTERS: Record<Filter, string> = { unread: "unread", starred: "starred", important: "important", noReply: "waiting for a reply" };

/** A part of the inbox. */
interface Split {
  id: number;
  name: string;
  query: string;
  label: string;
  unread: number;
  count: number;
}

/** What a search in Gmail found. */
interface Found {
  rows: Row[];
  next: Record<string, string>;
}

let splits: Split[] = [];
/** Whose emails the numbers on the parts are about. `undefined` before they are counted. */
let countedFor: number | null | undefined;
let counting = 0;
/** The label of the part being shown. */
let split = "";
let filter: Filter | null = null;
let rows: Row[] = [];
/** The selected conversations, as they were on screen. */
const picked = new Map<number, Target>();
/** While you select with Shift: where that started, and what was selected before. */
let stretch: { from: number; kept: Set<number> } | null = null;
let selected = 0;
/** Where Shift and a click select from: the last conversation you went to, not just pointed at. */
let anchor = 0;
let pointing = false;
let wheeled = false;
/** Where the mouse last was over the list. */
let mouse: { x: number; y: number } | null = null;
let limit = PAGE;
/** Results only Gmail knew about, shown below the local ones. */
let fromGmail: Row[] = [];
/** For each account, the page of Gmail's results that comes next. */
let nextPages: Record<string, string> = {};
/** Why the list may be incomplete. */
let searchNote = "";
/** Which list `since` is about. */
let sinceOf = "";
/** From when on the list is complete on this Mac. What is older may have gaps, so it shows as you scroll there. */
let since: number | null = null;
/** Gmail can't be reached, so older mail shows with its gaps. */
let withGaps = false;
let olderNote = "";
/** Asking Gmail for more, and not again before `olderAgain` if that failed. */
let gettingOlder = false;
let olderAgain = 0;
/** Changes with every new view or search, so late answers to old ones are dropped. */
let question = 0;

// The list

const elements = new Map<number, { row: string; element: HTMLLIElement }>();

const searching = () => !!search.value.trim();

function draw(row: Row) {
  // "Yesterday" is only right for a day.
  const code = row.newest ? codes.about(row.newest) : undefined;
  if (code) row = { ...row, snippet: code };
  const key = JSON.stringify([row, place.label, new Date().toDateString()]);
  const known = elements.get(row.id);
  if (known?.row === key) return known.element;
  const element = drawRow(row, place.label);
  elements.set(row.id, { row: key, element });
  return element;
}

/** Every row, with a heading wherever the date changes enough. */
function drawAll() {
  let last = "";
  return rows.flatMap((row) => {
    const name = headingFor(row, searching() ? "" : place.label);
    if (name === last) return [draw(row)];
    last = name;
    const heading = el("li", "k-day", name);
    heading.role = "presentation";
    return [heading, draw(row)];
  });
}

const nothing = () => (searching() ? "No mail matches that." : place.label === "INBOX" && !filter ? "You're all caught up." : "Nothing here.");

/** Conversations you are doing something to. If that takes them off the list, they slide away. */
const acting = new Set<number>();

/** With `hold`, the conversation you're reading stays even if something else took it off the list. */
function setRows(next: Row[], keepPlace: boolean, hold = false) {
  const current = rows[selected];
  if (hold && screen === "conversation" && current && !next.some((r) => r.id === current.id)) next.splice(selected, 0, current);
  const before = current && elements.get(current.id)?.element.offsetTop;
  elements.get(current?.id)?.element.setAttribute("aria-selected", "false");
  rows = next;
  const index = keepPlace && current ? rows.findIndex((r) => r.id === current.id) : 0;
  // If the open conversation left the list, move to whatever took its place.
  selected = index >= 0 ? index : Math.max(0, Math.min(selected, rows.length - 1));
  if (!keepPlace || !rows.some((r) => r.id === anchor)) anchor = rows[selected]?.id ?? 0;
  if (!keepPlace) lead("keys");
  const shown = new Set(rows.map((r) => r.id));
  const gone = screen === "list" ? [...acting].filter((id) => !shown.has(id)).flatMap((id) => elements.get(id)?.element ?? []) : [];
  const settle = leaving(list, () => [...$("rows").children] as HTMLElement[], gone.filter((e) => e.isConnected));
  for (const id of elements.keys()) if (!shown.has(id)) elements.delete(id);
  for (const id of picked.keys()) if (!shown.has(id)) picked.delete(id);
  $("rows").replaceChildren(...drawAll());
  drawPicked();
  const note = searchNote || olderNote;
  if (note || !rows.length) $("rows").append(el("li", "k-note", note || nothing()));
  const element = mark();
  if (!keepPlace) {
    list.scrollTop = 0;
    stretch = null;
  }
  // New mail above must not push what you're looking at off the screen.
  else if (list.scrollTop > 0 && index >= 0 && element && before !== undefined) list.scrollTop += element.offsetTop - before;
  rowActions.follow();
  // Only now: what is under the pointer depends on where the rows really are.
  settle();
  void show();
  // Too short to scroll, or already at the end, so scrolling won't ask for more.
  if (list.scrollTop + list.clientHeight * 2 > list.scrollHeight) void loadMore();
}

function unpick() {
  picked.clear();
  stretch = null;
}

function drawPicked() {
  for (const row of rows) elements.get(row.id)!.element.ariaChecked = String(picked.has(row.id));
  drawAbout();
}

/** One line for each conversation, without pictures. The current one stays where it is on screen. */
async function toggleCompact() {
  const row = elements.get(rows[selected]?.id)?.element;
  const before = row?.offsetTop ?? 0;
  const compact = document.body.toggleAttribute("data-compact");
  if (row && list.scrollTop > 0) list.scrollTop += row.offsetTop - before;
  row?.scrollIntoView({ block: "nearest" });
  await invoke("set_compact", { compact });
}

function mark() {
  const element = rows[selected] && elements.get(rows[selected].id)?.element;
  if (element) element.ariaSelected = "true";
  return element;
}

function select(index: number) {
  if (!rows.length) return;
  stretch = null;
  elements.get(rows[selected].id)!.element.ariaSelected = "false";
  selected = Math.max(0, Math.min(rows.length - 1, index));
  anchor = rows[selected].id;
  lead("keys");
  const element = mark()!;
  // The first row brings its heading along.
  if (selected) element.scrollIntoView({ block: "nearest" });
  else list.scrollTop = 0;
  if (selected > rows.length - 50) void loadMore();
  if (screen === "list") return;
  void show();
  visit();
}

/** The conversation under the mouse becomes the current one, so shortcuts are for it. */
function pointAt(index: number) {
  if (index < 0) return;
  lead("mouse");
  if (index === selected) return;
  elements.get(rows[selected].id)!.element.ariaSelected = "false";
  selected = index;
  mark();
}

/** Whichever you used last moves the cursor. While it's the keys, the row under a resting mouse doesn't light up. */
function lead(by: "keys" | "mouse") {
  pointing = by === "mouse";
  if (!pointing) wheeled = false;
  list.toggleAttribute("data-keys", !pointing);
}

async function loadMore() {
  if (search.value.trim()) return moreFromGmail();
  // Fewer rows than asked for means this is everything on this Mac.
  if (rows.filter((r) => !r.draft).length < limit) return getOlder();
  limit += PAGE;
  await refresh(true);
}

const canGetOlder = () => !gettingOlder && performance.now() > olderAgain;

/** Asks Gmail for mail from before what is here, a little at a time. */
async function getOlder() {
  const list = sinceOf;
  if (since === null || list !== listed() || !canGetOlder()) return;
  gettingOlder = true;
  try {
    const next = await invoke<number | null>("older", { account: place.account, label: place.label, filter, before: since });
    if (list !== sinceOf) return;
    since = next;
    olderNote = next === null ? "" : GETTING;
  } catch (e) {
    if (list !== sinceOf) return;
    withGaps = true;
    olderAgain = performance.now() + 15_000;
    olderNote = `Some older mail is only in Gmail, which Kite can't reach now. ${e}`;
  } finally {
    gettingOlder = false;
  }
  if (!searching()) await refresh(true, true);
}

async function moreFromGmail() {
  if (!Object.keys(nextPages).length || !canGetOlder()) return;
  const query = search.value.trim();
  const [pages, account] = [nextPages, place.account];
  gettingOlder = true;
  try {
    const found = await invoke<Found>("search_gmail", { account, query, pages });
    if (pages !== nextPages) return;
    nextPages = found.next;
    fromGmail.push(...found.rows.filter((r) => !fromGmail.some((f) => f.id === r.id)));
    searchNote = Object.keys(nextPages).length ? "Searching Gmail for more…" : "";
  } catch (e) {
    if (pages !== nextPages) return;
    olderAgain = performance.now() + 15_000;
    searchNote = `There may be more in Gmail. ${e}`;
  } finally {
    gettingOlder = false;
  }
  setRows(results(), true, true);
}

const GETTING = "Getting older mail from Gmail…";
const listed = () => JSON.stringify([place, filter]);

/** Finds out how far back a list is complete, when it is a different one from before. */
async function lookBack(mine: number) {
  const now = listed();
  if (now === sinceOf) return;
  const found = await invoke<number | null>("complete_since", { account: place.account, label: place.label, filter });
  if (mine !== question) return;
  [since, sinceOf, withGaps, olderAgain] = [found, now, false, 0];
  olderNote = found === null ? "" : GETTING;
}

async function refresh(keepPlace: boolean, hold = false) {
  void countUnread();
  // The list doesn't wait for the numbers, which take longer in a big inbox.
  await Promise.all([countSplits(), loadList(keepPlace, hold)]);
}

async function loadList(keepPlace: boolean, hold = false) {
  const mine = ++question;
  const query = search.value.trim();
  if (query) return find(query, mine, keepPlace, hold);
  searchNote = "";
  nextPages = {};
  await lookBack(mine);
  if (mine !== question) return;
  // While filtering, what you're reading stays listed even once it no longer matches.
  const keep = keepPlace ? rows[selected]?.id ?? null : null;
  const label = place.label === "INBOX" && split ? split : place.label;
  const [next, unsent] = await Promise.all([
    invoke<Row[]>("threads", { account: place.account, label, filter, keep, limit, since: withGaps ? null : since }),
    place.label === "DRAFT" ? invoke<Draft[]>("drafts", { account: place.account }) : [],
    codes.load(),
  ]);
  if (mine !== question) return;
  drawSplits();
  codes.draw();
  setRows([...unsent.map(draftRow), ...next], keepPlace, hold);
}

async function countSplits() {
  const [mine, account] = [++counting, place.account];
  const parts = await invoke<Split[]>("splits", { account });
  if (mine !== counting) return;
  [splits, countedFor] = [parts, account];
  drawSplits();
}

function drawSplits() {
  $("splits").hidden = place.label !== "INBOX" || searching();
  $("splits").replaceChildren(...splits.map((s) => {
    const button = el("button", "", s.name);
    if (s.unread && countedFor === place.account) button.append(el("span", "k-side-count", s.unread.toLocaleString()));
    button.type = "button";
    button.role = "tab";
    button.ariaSelected = String(s.label === split);
    button.title = s.query;
    button.onclick = () => showSplit(s.label);
    return button;
  }));
  const add = el("button", "split-add", icon("add", 12));
  Object.assign(add, { type: "button", title: "Add a part, or Gmail's tabs", ariaLabel: "Add a part to the inbox", onclick: () => void addSplit() });
  $("splits").append(add);
}

function showSplit(label: string) {
  split = label;
  limit = PAGE;
  unpick();
  drawSplits();
  // The numbers are the same as before.
  void loadList(false);
  list.focus();
}

function nextSplit(step: number) {
  if (place.label !== "INBOX" || !splits.length || search.value) return;
  const at = splits.findIndex((s) => s.label === split);
  showSplit(splits[(at + step + splits.length) % splits.length].label);
}

/** Reads the parts, and shows `preferred` or else the first one with something in it. */
async function loadSplits(preferred = split) {
  // Not dropped if something else counts too: it has to know the parts before it chooses.
  const [mine, account] = [++counting, place.account];
  const parts = await invoke<Split[]>("splits", { account });
  if (mine === counting) countedFor = account;
  splits = parts;
  split = (splits.find((s) => s.label === preferred) ?? splits.find((s) => s.count) ?? splits[0])?.label ?? "";
}

// Search: local results at once, then whatever else Gmail finds

let gmailTimer = 0;
let local: Row[] | null = [];

function results() {
  const known = new Set(local?.map((r) => r.id));
  return [...(local ?? []), ...fromGmail.filter((r) => !known.has(r.id))].sort((a, b) => b.date - a.date);
}

async function find(query: string, mine: number, keepPlace: boolean, hold: boolean) {
  // Started before anything can interrupt, so new mail arriving now can't cancel it.
  if (!keepPlace) askGmail(query);
  const found = await invoke<Row[] | null>("search", { account: place.account, query });
  if (mine !== question) return;
  local = found;
  drawSplits();
  codes.draw();
  setRows(results(), keepPlace, hold);
}

function askGmail(query: string) {
  const current = () => query === search.value.trim();
  fromGmail = [];
  nextPages = {};
  searchNote = "Searching Gmail…";
  clearTimeout(gmailTimer);
  // Wait for a pause in typing.
  gmailTimer = window.setTimeout(async () => {
    let found: Found = { rows: [], next: {} };
    let note = "";
    try {
      found = await invoke<Found>("search_gmail", { account: place.account, query });
      if (Object.keys(found.next).length) note = "Searching Gmail for more…";
    } catch (e) {
      note = `Showing mail on this computer only. Gmail search failed: ${e}`;
    }
    if (!current()) return;
    fromGmail = found.rows;
    nextPages = found.next;
    olderAgain = 0;
    searchNote = note;
    setRows(results(), true, true);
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
let readTimer = 0;
/** You marked this one unread, so looking at it must not undo that. */
let leaveUnread = 0;

/** Uncovers a conversation, unless you have moved on to another one. */
const loaded = (id: number) => () => {
  if (showing.id !== id) return;
  delete document.body.dataset.loading;
  codes.tick();
  finder.again();
};

/** Shows the selected conversation, if a conversation is on screen. */
async function show() {
  clearTimeout(completeTimer);
  if (screen === "list") return;
  const row = rows[selected];
  if (!row) return leave();
  const { id } = row;
  const isNew = showing.id !== id;
  if (isNew) {
    finder.close(true);
    leaveUnread = 0;
    clearTimeout(readTimer);
    showing = { id: 0, html: "" };
    document.body.dataset.loading = "";
  }
  void drawPosition();
  if (row.draft) return showDraft(id, row.draft);
  let thread: Thread;
  try {
    thread = await invoke<Thread>("thread", { id });
  } catch (e) {
    // It was removed a moment ago; the list is about to catch up.
    console.warn(e);
    return;
  }
  // Fast J/K presses can overtake each other; only the latest may win.
  if (id !== rows[selected]?.id || screen !== "conversation") return;
  delete document.body.dataset.draft;
  strip.show(thread.messages, thread.messages.map((_, i) => thread.files.filter((f) => f.message === i && !f.hidden).length));
  emailDay.show(id, thread.said);
  rail.show(id, thread.files, thread.meetings, true);
  aiCheck.show(id);
  codes.show(thread.code);
  drawSubject(thread, rows[selected].labels);
  // Reloading the same page would be a waste.
  const same = showing.id === id;
  if (!same || showing.html !== thread.html) {
    showing = { id, html: thread.html };
    // Start at the first email you haven't read, or else the newest.
    const unread = thread.messages.findIndex((m) => m.unread);
    conversation.open(thread.html, thread.messages.map((m) => m.id), unread < 0 ? thread.messages.length - 1 : unread, same, loaded(id));
  }
  if (!isNew) return;
  // Wait until J/K settles before using the network.
  completeTimer = window.setTimeout(async () => {
    try {
      if (await invoke<boolean>("complete_thread", { id })) await refresh(true, true);
    } catch (e) {
      if (id === rows[selected]?.id) say(`Part of this conversation couldn't be loaded: ${e}`);
    }
  }, 250);
}

function setTextSize(size: number) {
  conversation.textSize = size;
  say(`Text in emails: ${Math.round(size * 100)}%`);
}

/** One size up or down. */
function stepTextSize(step: number) {
  const at = SIZES.indexOf(conversation.textSize) + step;
  setTextSize(SIZES[Math.max(0, Math.min(SIZES.length - 1, at))]);
}

async function chooseTextSize() {
  const size = await pick("Text size in emails", SIZES.map((s) => ({ name: `${Math.round(s * 100)}%`, hint: s === conversation.textSize ? "✓" : "", value: s })));
  if (size) setTextSize(size);
}

/** What the conversation is about, above its emails. */
function drawSubject(thread: Thread, labels: Label[]) {
  const subject = $("subject");
  subject.textContent = thread.subject || "(no subject)";
  subject.title = subject.textContent;
  $("about-account").textContent = thread.account;
  $("about-account").className = `k-chip k-tone-${thread.accountTone}`;
  $("about-labels").replaceChildren(...labels.map(labelChip));
  $("about-counts").textContent = thread.counts + (thread.blocked ? ` · pictures from ${count(thread.blocked, "sender")} hidden` : "");
  $("show-pictures").hidden = !thread.blocked;
}

async function showDraft(id: number, draft: Draft) {
  document.body.dataset.draft = "";
  emailDay.show(id, []);
  rail.show(id, [], [], false);
  aiCheck.show(null);
  codes.show(null);
  const html = await invoke<string>("preview", { html: draft.content.html + draft.content.below });
  if (id !== rows[selected]?.id || (showing.id === id && showing.html === html)) return;
  showing = { id, html };
  strip.show([], []);
  conversation.open(html, [], 0, false, loaded(id));
  say(draft.note || (draft.state === "scheduled" ? `Will be sent ${describeWhen(draft.sendAt!)}. Press Enter to change it.` : "Press Enter to continue writing."));
}

const title = () => (searching() ? "Search results" : placeName(place, accounts));

function drawBack() {
  $("back-name").textContent = title();
  $("back").title = `Back to ${title()} · U`;
}

/** Such as "1 of 13". */
async function drawPosition() {
  drawBack();
  const at = selected + 1;
  const known = searching() ? !Object.keys(nextPages).length : rows.filter((r) => !r.draft).length < limit && since === null;
  const write = (total: string) => ($("position").textContent = `${at.toLocaleString()} of ${total}`);
  if (known) return write(rows.length.toLocaleString());
  if (filter || searching() || since !== null) return write(`${rows.length.toLocaleString()}+`);
  const label = place.label === "INBOX" && split ? split : place.label;
  const total = await invoke<number>("place_size", { account: place.account, label });
  if (at === selected + 1) write(total.toLocaleString());
}

function enter() {
  screen = "conversation";
  document.body.dataset.screen = screen;
  reader.focus();
  return show();
}

/** Back to the list, just where you left it. */
function leave() {
  if (screen === "list") return;
  screen = "list";
  document.body.dataset.screen = screen;
  delete document.body.dataset.draft;
  codes.show(null);
  clearTimeout(readTimer);
  clearTimeout(completeTimer);
  showing = { id: 0, html: "" };
  finder.close(true);
  mark()?.scrollIntoView({ block: "nearest" });
  // It may have gone anywhere since. The first news of it is where it is, not that it moved.
  mouse = null;
  lead("keys");
  list.focus();
}

/** Brings an email to the top, from the strip or the attachments. */
function jumpTo(index: number) {
  conversation.go(index);
  reader.focus();
}

// Kite's own buttons inside the email page
void listen<string>("page-action", ({ payload }) => {
  const email = /^details\/(\d+)$/.exec(payload)?.[1];
  if (email) {
    // Offline, what Kite has stored is enough.
    void conversation.details(Number(email))?.then((filled) => filled && finder.refresh(), () => {});
    return;
  }
  const button = /^code\/(\w+)$/.exec(payload)?.[1];
  if (button) return void attempt(() => codes.press(button));
  const file = rail.files[Number(/^file\/(\d+)$/.exec(payload)?.[1])];
  if (!file) return;
  rail.activate(file);
  void rail.preview(file);
});

/** You went to this conversation, so it counts as read after a moment. Just being shown, as when Kite starts, doesn't. */
function visit() {
  const row = rows[selected];
  clearTimeout(readTimer);
  if (row?.unread && row.id !== leaveUnread) readTimer = window.setTimeout(() => void markRead(row.id), 1000);
}

async function markRead(id: number) {
  const row = rows[selected];
  if (row?.id !== id || screen === "list" || !document.hasFocus()) return;
  if (await invoke<boolean>("mark_read", { target: { thread: id, newest: row.newest } })) await refresh(true, true);
}

// Accounts and status

let unsent: Draft[] = [];

async function countUnread() {
  unread = new Map(await invoke<[number, number][]>("inbox_unread"));
  drawAbout();
}

/** The title of the list with what matters about it, the sidebar, and any problem. */
function drawAbout() {
  $("place-name").textContent = title();
  const waiting = place.account === null ? [...unread.values()].reduce((a, b) => a + b, 0) : unread.get(place.account) ?? 0;
  $("place-about").textContent = picked.size ? `${picked.size.toLocaleString()} selected`
    : searching() ? (rows.length ? count(rows.length, "conversation") : "")
    : place.label === "INBOX" && waiting ? `${waiting.toLocaleString()} unread` : "";
  sidebar.show(place, accounts, unread);
  drawProblem();
}

/** A newer Kite you haven't dismissed. */
let update: string | null = null;

async function findUpdate() {
  const { newer, dismissed } = await invoke<Updates>("updates");
  update = dismissed ? null : newer;
  drawProblem();
}

$("banner-dismiss").onclick = () => void attempt(async () => {
  await invoke("dismiss_update", { version: update });
  await findUpdate();
  list.focus();
});

/** The most pressing problem, with a way to deal with it. Without any, whether there is a newer Kite. */
function drawProblem() {
  const stopped = accounts.find((a) => a.status?.state === "stopped");
  const retrying = accounts.find((a) => a.status?.state === "retrying");
  const attention = unsent.filter((d) => d.state === "failed" || d.state === "unconfirmed").length;
  const reason = (a: Account) => (a.status && "reason" in a.status ? `${a.email}: ${a.status.reason}` : "");
  const [words, action, run]: [string, string, () => unknown] =
    stopped ? [reason(stopped), "Sign in again", () => $("add").click()]
    : attention ? [`${count(attention, "email")} not sent.`, "Show", () => go({ label: "DRAFT" })]
    : retrying ? [`${reason(retrying)} Trying again soon.`, "Retry", () => invoke("check_now")]
    : update ? [`Kite ${update} is available.`, "Download", () => openUpdate(update!)]
    : ["", "", () => {}];
  const problem = stopped || attention || retrying;
  $("banner").hidden = !words;
  $("banner-icon").hidden = !problem;
  $("banner-dismiss").hidden = !!problem || !update;
  // An unchanged alert must not be read out again.
  if ($("banner-words").textContent !== words) $("banner-words").textContent = words;
  $("banner-action").textContent = action;
  $("banner-action").onclick = () => void attempt(async () => run());
}

function go(to: Partial<Place>) {
  calendar.close();
  place = { ...place, ...to };
  // A label belongs to one account, so it can't follow you to another.
  const known = isMailbox(place.label) || accounts.some((a) => a.id === place.account && a.labels.some(([id]) => id === place.label));
  if (!known) place = { ...place, label: "INBOX" };
  leave();
  search.value = "";
  clearTimeout(gmailTimer);
  unpick();
  setFilter(null);
  drawAbout();
  list.focus();
}

function setFilter(next: Filter | null) {
  filter = filter === next ? null : next;
  $("filter").hidden = !filter;
  $("filter").textContent = `Only ${filter && FILTERS[filter]} ×`;
  limit = PAGE;
  void refresh(false);
}

$("filter").onclick = () => setFilter(null);

const { load: loadAccounts, welcome } = setUpAccounts((next) => {
  accounts = next;
  // What was open belonged to an account that is gone.
  if (!next.length) {
    if (calendar.isOpen) calendar.close();
    if (screen !== "list") leave();
  }
  drawAbout();
  calendar.setAccounts(next);
});

const rowAt = (element: Element | null) => rows.findIndex((r) => String(r.id) === element?.closest<HTMLElement>("li")?.dataset.id);
const rowUnder = (e: MouseEvent) => rowAt(e.target as Element);
list.addEventListener("mousemove", (e) => {
  const before = mouse;
  mouse = { x: e.clientX, y: e.clientY };
  // The browser also reports a mouse at rest when the rows below it move.
  if (before && (before.x !== mouse.x || before.y !== mouse.y) && !stretching) pointAt(rowUnder(e));
});
list.addEventListener("wheel", () => (wheeled = true), { passive: true });
/** The mouse went down with Shift, so it is selecting, even if you let go of Shift first. */
let stretching = false;
let stretched = 0;
list.addEventListener("mousedown", (e) => {
  // One from the click before could end this one.
  clearTimeout(stretched);
  stretching = e.shiftKey && e.button === 0 && !rowActions.covers(e);
  if (!stretching) return;
  // Or the text would be selected instead.
  e.preventDefault();
  list.focus();
  const index = rowUnder(e);
  if (index >= 0) stretchTo(index, true);
});
list.addEventListener("mouseover", (e) => {
  const index = stretching && e.buttons & 1 ? rowUnder(e) : -1;
  if (index >= 0 && index !== selected) stretchTo(index, true);
});
// After the click that follows, which mustn't open anything.
addEventListener("mouseup", () => (stretched = window.setTimeout(() => (stretching = false))));
list.addEventListener("click", (e) => {
  const index = rowUnder(e);
  if (index < 0 || stretching || rowActions.covers(e)) return;
  select(index);
  openCurrent();
});
// The list keeps the keyboard.
$("list-head").addEventListener("mousedown", (e) => {
  e.preventDefault();
  list.focus();
});
list.addEventListener("scroll", () => {
  if (wheeled && mouse) pointAt(rowAt(document.elementFromPoint(mouse.x, mouse.y)));
  if (list.scrollTop + list.clientHeight * 3 > list.scrollHeight) void loadMore();
});
const rowActions = quickActions(list, {
  archive: (id) => act({ kind: "archive" }, "Archived", 1, id),
  snooze: (id) => remindMe(id),
  star: (id) => act({ kind: "star" }, "Changed star", 1, id),
});
// "Today" may have ended while Kite was in the background.
let day = new Date().toDateString();
addEventListener("focus", () => {
  if (day === new Date().toDateString()) return;
  day = new Date().toDateString();
  void refresh(true, true);
});

// Actions

const current = () => rows[selected];

/** Whether an action is for all the selected conversations. The buttons on a row are, if it is one of them. */
const isForPicked = (only?: number) => picked.size > 0 && (!only || picked.has(only));

/** What an action is for: the selected conversations, or else `only` this one, or else the current one. */
function targets(only?: number): Target[] {
  if (isForPicked(only)) return [...picked.values()];
  const row = only ? rows.find((r) => r.id === only) : current();
  return row && !row.draft ? [{ thread: row.id, newest: row.newest }] : [];
}

async function attempt(work: () => Promise<unknown>) {
  try {
    await work();
  } catch (e) {
    say(String(e), { time: 10_000 });
  }
}

/** Does something to the selected conversations. `step` then moves: 1 is the next one, -1 the previous. */
function act(action: object, what: string, step = 1, only?: number) {
  return change((targets) => invoke<boolean>("act", { targets, action, what }), what, step, only);
}

function change(run: (targets: Target[]) => Promise<boolean>, what: string, step = 1, only?: number) {
  return attempt(async () => {
    const on = targets(only);
    if (!on.length) return;
    const forPicked = isForPicked(only);
    const place = selected;
    const before = current()?.id;
    for (const { thread } of on) acting.add(thread);
    setTimeout(() => on.forEach(({ thread }) => acting.delete(thread)), 1000);
    const changed = await run(on);
    if (forPicked) unpick();
    await refresh(true);
    // What took its place is the next one already.
    if (step < 0 && place > 0) select(place - 1);
    else if (current()?.id !== before && screen === "conversation") visit();
    const many = on.length > 1 ? ` · ${on.length} conversations` : "";
    if (changed) say(`${what}${many}`, { undo: true });
    else say("There's nothing to change.");
  });
}

/** Does something to the conversation of a code, which may not be in the list. */
async function actOn(kind: string, what: string, card: CodeCard) {
  if (screen === "conversation") return act({ kind }, what);
  const newest = rows.find((r) => r.id === card.thread)?.newest ?? card.message;
  const changed = await invoke<boolean>("act", { targets: [{ thread: card.thread, newest }], action: { kind }, what });
  await refresh(true);
  if (changed) say(what, { undo: true });
}

const simple = (kind: string, what: string) => () => act({ kind }, what);

async function undo() {
  await attempt(async () => {
    const done = await invoke<{ what: string; draft: number | null } | null>("undo");
    say(done?.what ?? "Nothing to undo.");
    await refresh(true);
    if (done?.draft) await openDraft(done.draft);
  });
}

/** Skips what is left of the undo wait. */
const sendNow = () => attempt(async () => say((await invoke<boolean>("send_now")) ? "Sending…" : "No email is waiting to be sent."));

/** Then back to the list, or looking at it would mark it read again. */
async function markUnread() {
  leaveUnread = current()?.id ?? 0;
  clearTimeout(readTimer);
  await act({ kind: "unread" }, "Marked unread");
  leave();
}

// Later

const remindMe = (only?: number) =>
  attempt(async () => {
    const on = targets(only);
    if (!on.length) return;
    const due = rows.some((r) => r.due && on.some((t) => t.thread === r.id));
    const at = await pickTime("Bring back", due ? [{ name: "Remove reminder", value: "none" as const }] : []);
    if (at === "none") await change((targets) => invoke("cancel_timers", { targets, what: "Removed reminder" }), "Removed reminder", 1, only);
    else if (at) {
      const what = `Back ${describeWhen(at)}`;
      await change((targets) => invoke("snooze", { targets, until: at, what }), what, 1, only);
    }
  });

function showUnanswered() {
  go({ label: "REMINDERS" });
  setFilter("noReply");
}

function showPart(which: "first" | "other") {
  go(which === "first" ? { account: null, label: "INBOX" } : { label: "INBOX" });
  const label = which === "first" ? splits[0]?.label : splits.at(-1)?.label;
  if (label) showSplit(label);
}

async function gmailTabs() {
  if (!(await chooseGmailTabs())) return;
  go({ label: "INBOX" });
  await loadSplits();
  await refresh(false);
}

const addSplit = () =>
  attempt(async () => {
    const GMAIL = "Gmail's tabs";
    const examples = ["from:@company.com", "label:receipts", "subject:invoice", "is:starred"].map((value) => ({ name: value, hint: "example", value }));
    const query = await pick("Which emails? A search, such as from:@company.com", [{ name: GMAIL, also: ["Important", "Promotions", "Social", "Updates", "Forums", "Primary", "category", "label:category"], hint: "Important, Promotions, Updates…", value: GMAIL }, ...examples], (typed) => ({ name: `Emails matching ${typed}`, value: typed }), true);
    if (query === GMAIL) return gmailTabs();
    if (!query) return;
    const name = await pick<string>("A name for this part of the inbox", [], (typed) => ({ name: typed, value: typed }));
    if (!name) return;
    const id = await invoke<number>("add_split", { name, query });
    go({ label: "INBOX" });
    showSplit(`SPLIT:${id}`);
  });

const removeSplit = () =>
  attempt(async () => {
    const own = splits.filter((s) => s.id);
    if (!own.length) return say("Your inbox isn't split.");
    const which = await pick("Remove which part? Its emails stay in your inbox", own.map((s) => ({ name: s.name, hint: s.query, value: s })));
    if (!which) return;
    await invoke("remove_split", { id: which.id });
    await loadSplits();
    await refresh(false);
  });

// Labels

interface Choices {
  account: number;
  /** ID, name, and whether it is on all of them, or `null` if on none. */
  labels: [string, string, boolean | null][];
}

const isUserLabel = () => !isMailbox(place.label);

async function chooseLabel(title: string, then: (id: string, name: string, isOn: boolean) => unknown) {
  await attempt(async () => {
    const on = targets();
    if (!on.length) return;
    const { account, labels } = await invoke<Choices>("label_choices", { targets: on });
    type Choice = { id: string | null; name: string; isOn: boolean };
    const items: Item<Choice>[] = labels.map(([id, name, isOn]) => ({ name, hint: isOn ? "✓" : isOn === false ? "on some" : "", value: { id, name, isOn: !!isOn } }));
    const choice = await pick(title, items, (name) => ({ name: `Create "${name}"`, value: { id: null, name, isOn: false } }));
    if (!choice) return;
    const id = choice.id ?? (await invoke<string>("create_label", { account, name: choice.name }));
    await then(id, choice.name, choice.isOn);
    await loadAccounts();
  });
}

const labelPicker = () =>
  chooseLabel("Add or remove a label", (id, name, isOn) =>
    act({ kind: "labels", add: isOn ? [] : [id], remove: isOn ? [id] : [] }, `${isOn ? "Removed" : "Added"} label ${name}`));

const move = () =>
  chooseLabel("Move to", (id, name) =>
    act({ kind: "labels", add: [id], remove: ["INBOX", ...(isUserLabel() && place.label !== id ? [place.label] : [])] }, `Moved to ${name}`));

/** In the inbox, "remove label" means take it out of the inbox. */
function removeLabel(step = 1) {
  if (place.label === "INBOX") return act({ kind: "archive" }, "Archived", step);
  if (!isUserLabel()) return say("Open a label first. Y removes the label you are looking at.");
  return act({ kind: "labels", add: [], remove: [place.label] }, "Removed label", step);
}

const removeAllLabels = () =>
  attempt(async () => {
    const { labels } = await invoke<Choices>("label_choices", { targets: targets() });
    await act({ kind: "labels", add: [], remove: labels.filter(([, , isOn]) => isOn !== null).map(([id]) => id) }, "Removed all labels");
  });

async function goToLabel() {
  const several = accounts.length > 1;
  const items = accounts.flatMap((a) => a.labels.map(([label, name]) => ({ name, hint: several ? a.email : "", value: { account: a.id, label } })));
  const to = await pick("Go to label", items);
  if (to) go(to);
}

// Writing

let opening = false;

/** Runs `prepare` and shows the email it names in a window of its own, so that you can still read. */
async function write(prepare: () => Promise<{ id: number; target?: Target; note?: string; fresh?: boolean } | void>) {
  if (opening) return;
  opening = true;
  try {
    const email = await prepare();
    if (email) await invoke("write", { ...email });
  } finally {
    opening = false;
  }
}

async function openDraft(id: number) {
  const draft = await invoke<Draft>("draft", { id });
  if (draft.state === "queued") return say("This is about to be sent. Press Z to stop it first.");
  if (draft.state === "scheduled") {
    const when = describeWhen(draft.sendAt!);
    if (!(await confirm(`This will be sent ${when}. Stop that, so you can change it?`, "Stop and edit"))) return;
    const stopped = await invoke<boolean>("unschedule", { id });
    if (!stopped) return say("Too late: that email has just been sent.");
    return write(async () => ({ id, note: `No longer scheduled for ${when}. Press Cmd+Shift+L to choose a time again.` }));
  }
  if (draft.state === "sending") return say("This is being sent now, so it can't be changed.");
  await write(async () => ({ id }));
}

const compose = () =>
  attempt(async () => {
    const account = place.account ?? current()?.accountId ?? accounts[0]?.id;
    if (account === undefined) return say("Add an account first.");
    await write(() => invoke<Draft>("new_draft", { account }).then(({ id }) => ({ id, fresh: true })));
  });

const answer = (kind: "reply" | "replyAll" | "forward") => () =>
  attempt(async () => {
    const row = current();
    if (!row || row.draft) return;
    // From the list, open the conversation first.
    if (screen === "list") await enter();
    if (conversation.message === undefined) return;
    // What you selected is what you answer, also if another email is at the top.
    const selected = kind === "forward" ? null : conversation.selected;
    const message = selected?.message ?? conversation.message;
    await write(async () => {
      const { id } = await invoke<Draft>("answer_draft", { thread: row.id, message, kind, selected: selected?.html });
      return { id, target: { thread: row.id, newest: row.newest }, fresh: true };
    });
  });

function openCurrent() {
  const draft = current()?.draft;
  if (draft) void attempt(() => openDraft(draft.id));
  else if (current()) {
    void enter();
    visit();
  }
}

async function draftsChanged() {
  unsent = await invoke<Draft[]>("drafts", { account: null });
  drawAbout();
  if (place.label === "DRAFT") await refresh(true, true);
}

// Selecting several

function toggleSelected() {
  const row = current();
  if (!row || row.draft) return;
  stretch = null;
  anchor = row.id;
  if (!picked.delete(row.id)) picked.set(row.id, { thread: row.id, newest: row.newest });
  drawPicked();
}

/** Moves to a conversation and selects everything from where you started. Coming back lets go again. */
function stretchTo(index: number, byMouse = false) {
  if (!rows.length) return;
  // The keys go on from the row you point at. The mouse is on the last row already, so it needs to know the first.
  const goesOn = stretch && rows.some((r) => r.id === stretch!.from) && (byMouse || !pointing);
  const start = goesOn ? stretch! : { from: byMouse ? anchor : rows[selected].id, kept: new Set(picked.keys()) };
  select(index);
  stretch = start;
  const from = rows.findIndex((r) => r.id === start.from);
  const [first, last] = [Math.min(from, selected), Math.max(from, selected)];
  const before = new Map(picked);
  picked.clear();
  rows.forEach((row, i) => {
    if (!row.draft && ((i >= first && i <= last) || start.kept.has(row.id))) picked.set(row.id, before.get(row.id) ?? { thread: row.id, newest: row.newest });
  });
  drawPicked();
}

function selectFrom(index: number) {
  stretch = null;
  for (const row of rows.slice(index)) if (!row.draft) picked.set(row.id, { thread: row.id, newest: row.newest });
  drawPicked();
}

function back() {
  if (picked.size) {
    unpick();
    return drawPicked();
  }
  if (finder.isOpen) return finder.close();
  if (screen === "conversation") return leave();
  if (search.value) return closeSearch();
  if (filter) return setFilter(null);
  list.focus();
}

// Links, unsubscribe, print, find

async function openSomething() {
  type Choice = { url: string } | { file: Chip };
  const files = screen === "list" ? current()?.shown ?? [] : rail.files.filter((f) => !f.hidden);
  const items: Item<Choice>[] = [
    ...files.map((file) => ({ name: file.name, hint: file.url ? new URL(file.url).host : "Quick Look", value: { file } })),
    // The attachments are links in the page too.
    ...(screen === "list" ? [] : conversation.links()).filter(({ url }) => new URL(url).host !== "kite.invalid").map(({ name, url }) => ({ name, hint: new URL(url).host, value: { url } })),
  ];
  if (!items.length) return say("No links or attachments here.");
  const choice = await pick("Open a link or attachment", items);
  if (!choice) return;
  if ("file" in choice) await preview(choice.file);
  else await attempt(() => invoke("open_url", { url: choice.url }));
}

const unsubscribe = () =>
  attempt(async () => {
    const row = current();
    if (!row || row.draft) return;
    type Way = { kind: "request"; site: string } | { kind: "page"; url: string; site: string } | { kind: "email"; address: string; subject: string };
    const way = await invoke<Way>("unsubscribe_options", { thread: row.id });
    if (way.kind === "email") {
      return write(async () => {
        const { id, accountId: account, content } = await invoke<Draft>("new_draft", { account: row.accountId });
        await invoke("save_draft", { id, account, content: { ...content, to: way.address, subject: way.subject, html: "Please unsubscribe me." } });
        return { id };
      });
    }
    const question = way.kind === "request" ? `Ask ${way.site} to take you off this list?` : `Open ${way.site} in your browser to unsubscribe?`;
    if (!(await confirm(question, way.kind === "request" ? "Unsubscribe" : "Open"))) return;
    await invoke("unsubscribe", { thread: row.id });
    say(way.kind === "request" ? `${way.site} accepted the request.` : `Opened ${way.site}.`);
  });

/** Shows the pictures in this conversation, and from its senders from now on. */
function showPictures() {
  if ($("show-pictures").hidden) return say("No pictures are hidden here.");
  void attempt(async () => {
    await invoke("allow_images", { id: rows[selected]?.id });
    await show();
    reader.focus();
  });
}

/** Opens the email you're on exactly as it was sent, in a window of its own. */
function viewSource() {
  void attempt(async () => {
    const { message } = conversation;
    if (message === undefined) return say("This email hasn't been sent yet, so it has no source.");
    const slow = window.setTimeout(() => say("Getting the source…"), 500);
    await invoke("view_source", { thread: showing.id, message }).finally(() => clearTimeout(slow));
  });
}

function searchAll() {
  leave();
  search.focus();
  search.select();
}

const openFind = () => screen === "conversation" && current() && !current().draft && finder.open();

const print = () =>
  attempt(async () => {
    const row = current();
    if (row && !row.draft) await invoke("print", { thread: row.id });
  });

const openStatus = () =>
  attempt(() => showStatus(() => invoke("put_away"), async () => {
    await loadAccounts();
    await loadSplits();
    // The list may have been showing the account that is gone.
    go({ account: null });
    void agenda.refresh();
    await draftsChanged();
  }));

// Every command, for both the keyboard and the command menu

const both: Command["where"] = ["list", "reader"];
const anywhere: Command["where"] = [...both, "agenda", "calendar"];
/** Moves the cursor a screenful, keeping one row in sight. Rows with attachments are taller. */
function page(step: 1 | -1) {
  let to = selected;
  for (let room = list.clientHeight; rows[to + step]; to += step) {
    room -= elements.get(rows[to].id)!.element.offsetHeight;
    if (room < elements.get(rows[to + step].id)!.element.offsetHeight) break;
  }
  select(to === selected ? selected + step : to);
}
const calendar = new CalendarScreen(() => {
  // You may have hidden a calendar.
  void agenda.refresh();
  (screen === "list" ? list : reader).focus();
}, openConversation);
const agenda = new Agenda((event, from) => calendar.openCard(event, from, event.tone), openCalendar);

/** Opens a conversation that may not be in the list. It stays there while you read it. */
async function openConversation(id: number) {
  const row = await invoke<Row | null>("thread_row", { id });
  if (!row) return say("That conversation is no longer in Gmail.");
  calendar.closeCard();
  calendar.close();
  if (!rows.some((r) => r.id === id)) setRows([...rows.slice(0, selected), row, ...rows.slice(selected)], true);
  select(rows.findIndex((r) => r.id === id));
  openCurrent();
}

/** Where a form about the email you are on goes: beside your day or the attachments, or under its subject or row. */
function besideEmail() {
  if (screen === "list") return elements.get(rows[selected].id)!.element;
  return emailDay.place ?? [$("day-hours"), $("rail-list"), $("subject")].find((e) => e.getClientRects().length)!;
}

/** At the time it talks about, unless you chose another. The email stays in view. */
async function eventFromEmail(span?: Span, beside?: HTMLElement) {
  const row = current();
  if (!row || row.draft) return;
  clearTimeout(readTimer);
  const from = beside ?? besideEmail();
  const { account, title, people, said } = await invoke<{ account: number; title: string; people: string[]; said: Said[] }>("suggest_event", { thread: row.id });
  const start = { fields: { title }, suggested: people, email: row.id, account };
  const time = span ?? (screen === "conversation" ? emailDay.mention : undefined) ?? timesAhead(said)[0];
  await calendar.addBeside(start, from, time && { start: time.start, end: time.end });
}
function openCalendar() {
  // An email you can't see isn't being read.
  clearTimeout(readTimer);
  return calendar.open();
}
const goTo = (label: string) => () => go({ label });

const group = (name: string, list: Omit<Command, "group">[]): Command[] => list.map((c) => ({ ...c, group: name }));

const commands: Command[] = [
  ...group("Anywhere", [
    { name: "Command menu", keys: ["cmd+k"], where: anywhere, run: () => void openMenu(), hidden: true },
    { name: "Search", keys: ["/"], where: ["list"], run: searchAll },
    { name: "Search this conversation", keys: ["/", "cmd+f"], where: ["reader"], run: openFind },
    { name: "Search all mail", keys: [], where: ["reader"], run: searchAll },
    { name: "Undo", keys: ["z"], where: anywhere, run: undo },
    { name: "Send the last email now", keys: ["cmd+shift+z"], where: anywhere, run: () => sendNow() },
    { name: "Keyboard shortcuts", keys: ["?"], where: anywhere, run: () => showSheet(commands) },
  ]),
  ...group("Moving around", [
    { name: "Next conversation", keys: ["j"], where: both, run: () => select(selected + 1), hidden: true },
    { name: "Previous conversation", keys: ["k"], where: both, run: () => select(selected - 1), hidden: true },
    { name: "Next conversation", keys: ["arrowdown"], where: ["list"], run: () => select(selected + 1), hidden: true },
    { name: "Previous conversation", keys: ["arrowup"], where: ["list"], run: () => select(selected - 1), hidden: true },
    { name: "Next email", keys: ["n"], where: ["reader"], run: () => conversation.move(1) },
    { name: "Previous email", keys: ["p"], where: ["reader"], run: () => conversation.move(-1) },
    { name: "Open", keys: ["enter", "o"], where: ["list"], run: openCurrent, hidden: true },
    { name: "Back", keys: ["escape"], where: both, run: back, hidden: true },
    { name: "Back to the list", keys: ["u"], where: ["reader"], run: leave },
    { name: "Page down", keys: ["space"], where: ["list"], run: () => page(1), hidden: true },
    { name: "Page up", keys: ["shift+space"], where: ["list"], run: () => page(-1), hidden: true },
    { name: "Jump to top", keys: ["cmd+arrowup", "g g"], where: ["list"], run: () => select(0) },
    { name: "Jump to bottom", keys: ["cmd+arrowdown"], where: ["list"], run: () => select(rows.length - 1) },
    { name: "Show new messages", keys: ["shift+n"], where: both, run: () => (void invoke("check_now"), select(0)) },
    { name: "Next part of the inbox", keys: ["tab"], where: ["list"], run: () => nextSplit(1) },
    { name: "Previous part of the inbox", keys: ["shift+tab"], where: ["list"], run: () => nextSplit(-1) },
  ]),
  ...group("Actions", [
    { name: "Snooze", keys: ["b", "h"], where: both, run: () => remindMe() },
    { name: "Archive", keys: ["e"], where: both, run: simple("archive", "Archived") },
    { name: "Move back to the inbox", keys: ["shift+e"], where: both, run: simple("unarchive", "Moved to inbox") },
    { name: "Star or remove star", keys: ["s"], where: both, run: simple("star", "Changed star") },
    { name: "Mark read", keys: ["shift+i"], where: both, run: simple("read", "Marked read") },
    { name: "Mark unread", keys: ["shift+u"], where: both, run: markUnread },
    { name: "Mute or unmute", keys: ["shift+m"], where: both, run: simple("mute", "Changed mute") },
    { name: "Move to bin", keys: ["#"], where: both, run: simple("trash", "Moved to bin") },
    { name: "Copy the code", keys: ["cmd+shift+c"], where: anywhere, run: () => attempt(async () => codes.copyNewest()) },
    { name: "Open the sign-in link", keys: [], where: both, run: () => attempt(async () => codes.openNewestLink()) },
    { name: "Mark as spam", keys: ["!"], where: both, run: simple("spam", "Marked as spam") },
    { name: "Unsubscribe", keys: ["cmd+u"], where: both, run: unsubscribe },
    { name: "Print", keys: ["cmd+p"], where: both, run: print },
    { name: "Select conversation", keys: ["x"], where: both, run: toggleSelected },
    { name: "Select down", keys: ["shift+j", "shift+arrowdown"], where: ["list"], run: () => stretchTo(selected + 1) },
    { name: "Select up", keys: ["shift+k", "shift+arrowup"], where: ["list"], run: () => stretchTo(selected - 1) },
    { name: "Select all from here", keys: ["cmd+a"], where: ["list"], run: () => selectFrom(selected) },
    { name: "Select all loaded", keys: ["cmd+shift+a"], where: ["list"], run: () => selectFrom(0) },
  ]),
  ...group("Labels", [
    { name: "Move to label", keys: ["v"], where: both, run: move },
    { name: "Add or remove label", keys: ["l"], where: both, run: labelPicker },
    { name: "Open label menu", keys: ["arrowleft"], where: ["list"], run: labelPicker, hidden: true },
    { name: "Remove label", keys: ["y"], where: both, run: () => removeLabel() },
    { name: "Remove label, then next", keys: ["["], where: both, run: () => removeLabel(1) },
    { name: "Remove label, then previous", keys: ["]"], where: both, run: () => removeLabel(-1) },
    { name: "Remove all labels", keys: ["shift+y"], where: both, run: removeAllLabels },
  ]),
  ...group("Conversation", [
    { name: "Compose", keys: ["c"], where: both, run: compose },
    { name: "Reply all", keys: ["a"], where: both, run: answer("replyAll") },
    { name: "Open the link, or reply all", keys: ["enter"], where: ["reader"], run: () => conversation.openLink() || answerOrEdit() },
    { name: "Reply", keys: ["r"], where: both, run: answer("reply") },
    { name: "Forward", keys: ["f"], where: both, run: answer("forward") },
    { name: "Open link or attachment", keys: ["cmd+o"], where: both, run: openSomething },
    { name: "Next link", keys: ["tab"], where: ["reader"], run: () => conversation.nextLink(1), hidden: true },
    { name: "Previous link", keys: ["shift+tab"], where: ["reader"], run: () => conversation.nextLink(-1), hidden: true },
    { name: "Expand or collapse email", keys: ["o"], where: ["reader"], run: () => conversation.toggle() },
    { name: "Expand all emails", keys: [";", "shift+o"], where: ["reader"], run: () => conversation.setAll(true) },
    { name: "Collapse all emails", keys: [":"], where: ["reader"], run: () => conversation.setAll(false) },
    { name: "Show all pictures", keys: [], where: ["reader"], run: showPictures },
    { name: "Show or hide email details", keys: ["shift+h"], where: ["reader"], run: () => conversation.toggleHeaders().then((filled) => filled && finder.refresh(), () => {}) },
    { name: "Make an event from this email", also: ["Create an event", "Create a meeting"], keys: [], where: both, run: () => attempt(() => eventFromEmail()) },
    { name: "Bigger text in emails", also: ["Increase font size"], keys: ["cmd+shift+="], where: ["reader"], run: () => stepTextSize(1) },
    { name: "Smaller text in emails", also: ["Decrease font size"], keys: ["cmd+shift+-"], where: ["reader"], run: () => stepTextSize(-1) },
    { name: "Normal text size in emails", also: ["Reset font size"], keys: ["cmd+shift+0"], where: ["reader"], run: () => setTextSize(1) },
    { name: "Check for AI", also: ["Was this written by AI?", "Pangram"], keys: [], where: ["reader", "rail"], run: () => aiCheck.check() },
    { name: "View source", keys: [], where: ["reader"], run: viewSource },
  ]),
  ...group("Attachments", [
    { name: "Go to the attachments", keys: ["shift+a"], where: ["reader"], run: () => rail.focus() },
    { name: "Show or hide the attachments", keys: ["cmd+alt+0"], where: ["reader"], run: () => rail.toggle() },
    { name: "Join the meeting", keys: [], where: ["reader", "rail"], run: () => rail.joinLatest() },
    { name: "Answer the invitation: yes", keys: [], where: ["reader", "rail"], run: () => rail.answerLatest("yes") },
    { name: "Answer the invitation: maybe", keys: [], where: ["reader", "rail"], run: () => rail.answerLatest("maybe") },
    { name: "Answer the invitation: no", keys: [], where: ["reader", "rail"], run: () => rail.answerLatest("no") },
    { name: "Next attachment", keys: ["j", "arrowdown"], where: ["rail"], run: () => rail.move(1) },
    { name: "Previous attachment", keys: ["k", "arrowup"], where: ["rail"], run: () => rail.move(-1) },
    { name: "Quick Look", keys: ["space"], where: ["rail"], run: () => rail.previewActive() },
    { name: "Jump to its email", keys: ["enter"], where: ["rail"], run: () => rail.jumpToActive() },
    { name: "Save attachment", keys: ["cmd+s"], where: ["rail"], run: () => rail.saveActive() },
    { name: "Back to the emails", keys: ["escape"], where: ["rail"], run: () => reader.focus() },
  ]),
  ...group("Today's agenda", [
    { name: "Go to today's agenda", keys: ["shift+a"], where: ["list"], run: () => agenda.focus() },
    { name: "Show or hide today's agenda", keys: ["cmd+alt+0"], where: ["list", "agenda"], run: () => agenda.toggle() },
    { name: "Join the next meeting", keys: [], where: both, run: () => agenda.joinNext() },
    { name: "Choose the calendar for blocked time", keys: [], where: anywhere, run: () => attempt(chooseWhere) },
    { name: "Next event", keys: ["j", "arrowdown"], where: ["agenda"], run: () => agenda.move(1) },
    { name: "Previous event", keys: ["k", "arrowup"], where: ["agenda"], run: () => agenda.move(-1) },
    { name: "Back to the emails", keys: ["escape"], where: ["agenda"], run: () => list.focus(), hidden: true },
  ]),
  ...group("Go to", [
    { name: "Go to inbox", keys: ["g i"], where: both, run: () => showPart("first") },
    { name: "Go to calendar", keys: ["g c"], where: [...both, "agenda"], run: openCalendar },
    { name: "Type an event", keys: [], where: both, run: () => calendar.type() },
    { name: "Go to other", keys: ["g o"], where: both, run: () => showPart("other") },
    { name: "Go to snoozed", keys: ["g h"], where: anywhere, run: goTo("REMINDERS") },
    { name: "Snippets", keys: ["g ;"], where: both, run: () => attempt(manageSnippets) },
    { name: "Choose Gmail's tabs for the inbox", also: ["Gmail tabs: Important, Promotions, Social, Updates, Forums, Primary", "Gmail categories"], keys: [], where: both, run: () => attempt(gmailTabs) },
    { name: "Add a part to the inbox", keys: [], where: both, run: addSplit },
    { name: "Remove a part from the inbox", keys: [], where: both, run: removeSplit },
    { name: "Go to starred", keys: ["g s"], where: anywhere, run: goTo("STARRED") },
    { name: "Go to drafts", keys: ["g d"], where: anywhere, run: goTo("DRAFT") },
    { name: "Go to sent", keys: ["g t"], where: anywhere, run: goTo("SENT") },
    { name: "Go to done", keys: ["g e"], where: anywhere, run: goTo("DONE") },
    { name: "Go to muted", keys: ["g m"], where: anywhere, run: goTo("MUTED") },
    { name: "Go to spam", keys: ["g !"], where: anywhere, run: goTo("SPAM") },
    { name: "Go to bin", keys: ["g #"], where: anywhere, run: goTo("TRASH") },
    { name: "Go to all mail", keys: ["g a"], where: anywhere, run: goTo("ALL") },
    { name: "Go to label", keys: ["g l"], where: both, run: goToLabel },
    { name: "Show only unread", keys: [], where: both, run: () => setFilter("unread") },
    { name: "Show only starred", keys: ["shift+s"], where: both, run: () => setFilter("starred") },
    { name: "Show only important", keys: [], where: both, run: () => setFilter("important") },
    { name: "Show only emails nobody answered", keys: ["shift+r"], where: both, run: showUnanswered },
    { name: "All accounts", keys: ["ctrl+0"], where: both, run: () => go({ account: null }) },
    ...Array.from({ length: 9 }, (_, i) => ({
      name: i ? `Account ${i + 1}` : "Account 1, 2, 3…", keys: [`ctrl+${i + 1}`], where: both, hidden: true, offSheet: i > 0, run: () => accounts[i] && go({ account: accounts[i].id, label: "INBOX" }),
    })),
  ]),
  ...group("Kite", [
    { name: "Compact mode on or off", keys: [], where: ["list"], run: () => attempt(toggleCompact) },
    ...lookCommands,
    { name: "Add account", keys: [], where: anywhere, run: () => $("add").click() },
    { name: "Status and activity", keys: [], where: anywhere, run: openStatus },
    { name: "Remove an account", keys: [], where: anywhere, run: openStatus },
    { name: "Use Kite from Claude or ChatGPT", also: ["Assistants", "MCP server", "AI", "Codex"], keys: [], where: anywhere, run: () => attempt(showAssistants) },
    { name: "Pangram API key", also: ["API key for AI checks"], keys: [], where: anywhere, run: () => attempt(askForKey) },
    { name: "Check for updates", keys: [], where: anywhere, run: () => attempt(checkForUpdates) },
  ]),
  ...group("Calendar", calendar.commands()),
  ...writingCommands(),
];

const shortcuts = new Shortcuts(commands);

const MENU_ORDER = ["Calendar", "Actions", "Go to", "Conversation", "Labels", "Today's agenda", "Moving around", "Kite", "Anywhere"];

async function openMenu() {
  const here = calendar.isOpen ? "calendar" : screen === "list" ? "list" : "reader";
  type Choice = Pick<Command, "run">;
  const items: Item<Choice>[] = commands
    .filter((c) => !c.hidden && c.where.includes(here))
    .sort((a, b) => MENU_ORDER.indexOf(a.group) - MENU_ORDER.indexOf(b.group))
    .map((c) => ({ name: c.name, also: c.also, keys: c.keys[0], group: c.group, value: c }));
  const find = (typed: string) => ({ name: `Search mail for "${typed}"`, value: { run: () => searchFor(typed) } });
  await (await pick("Type a command or a search", items, find))?.run();
}

function searchFor(query: string) {
  calendar.close();
  leave();
  search.value = query;
  limit = PAGE;
  void refresh(false);
  list.focus();
}

/** Enter on a draft continues it. */
const answerOrEdit = () => (current()?.draft ? openCurrent() : answer("replyAll")());

$("back").onclick = () => leave();
$("show-pictures").onclick = showPictures;
$("do-archive").onclick = () => void act({ kind: "archive" }, "Archived");
$("do-delete").onclick = () => void act({ kind: "trash" }, "Moved to bin");
$("do-label").onclick = () => void labelPicker();
$("do-snooze").onclick = () => void remindMe();
$("do-size").onclick = () => void chooseTextSize();
$("do-reply").onclick = () => void answer("replyAll")();
$("do-forward").onclick = () => void answer("forward")();
onUndo(() => void undo());
onSendNow(() => void sendNow());
$("write").onclick = () => void compose();
for (const button of document.querySelectorAll<HTMLElement>(".to-calendar")) button.onclick = () => void openCalendar();
for (const button of document.querySelectorAll<HTMLElement>(".to-mail")) button.onclick = () => calendar.close();

await onKey(reader, (chord) => {
  // These were meant for the email whose window is on its way.
  if (opening) return true;
  if (welcome.isOpen || document.querySelector("dialog[open]")) return false;
  const forCard = calendar.cardKey(chord);
  if (forCard !== null) return forCard;
  const focus = document.activeElement;
  // Also while its form is beside an email.
  if (calendar.isTyping) return false;
  if (calendar.isOpen) {
    if (focus instanceof HTMLButtonElement && (chord === "enter" || chord === "space")) return false;
    return shortcuts.press("calendar", chord);
  }
  if (focus === $("find")) return finder.key(chord);
  if (focus === search) {
    if (chord === "arrowdown") select(selected + 1);
    else if (chord === "arrowup") select(selected - 1);
    else if (chord === "enter") list.focus();
    else if (chord === "escape") closeSearch();
    else return false;
    return true;
  }
  // Buttons keep Enter and Space.
  if (focus instanceof HTMLButtonElement && (chord === "enter" || chord === "space")) return false;
  if (agenda.element.contains(focus)) return shortcuts.press("agenda", chord);
  if (rail.element.contains(focus)) return shortcuts.press("rail", chord);
  return shortcuts.press(screen === "list" ? "list" : "reader", chord);
});

await listen("codes-changed", () => void codes.load().then(() => codes.draw()));
// The shortcut, while it belongs to Kite everywhere.
await listen("copy-code", () => void attempt(async () => codes.copyNewest()));
await listen("mail-changed", () => {
  void refresh(true, true);
  void loadAccounts();
});
await listen("status", () => void loadAccounts());
await listen("updates-changed", () => void findUpdate());
// From the menu bar.
await listen("check-for-updates", () => void attempt(checkForUpdates));
await listen("calendar-changed", () => {
  calendar.refresh();
  void agenda.refresh();
  void rail.findInvitations();
  void emailDay.refresh();
});
await listen("drafts-changed", () => void draftsChanged());
await listen<{ message: string | null; options: Parameters<typeof say>[1] | null }>("written", ({ payload: { message, options } }) => {
  if (message) say(message, { time: 10_000, ...options });
  void draftsChanged();
});
await listen<string>("open-day", ({ payload }) => {
  clearTimeout(readTimer);
  void calendar.openDay(payload);
});
await listen<string>("notice", ({ payload }) => say(payload, { time: 10_000 }));
await listen<number>("quit-asked", async ({ payload: count }) => {
  const emails = count === 1 ? "An email is" : `${count} emails are`;
  const yes = await confirm(`${emails} scheduled. Kite can only send while it is running. Quit anyway?`, "Quit");
  await invoke("quit", { yes });
});
const [compact] = await Promise.all([invoke<boolean>("compact"), loadIcons(), loadAccounts(), agenda.refresh(), emailDay.refresh()]);
document.body.toggleAttribute("data-compact", compact === true);
await loadSplits();
await refresh(false);
await draftsChanged();
await findUpdate();
await restoreZoom();
if (!welcome.isOpen) list.focus();
const startupNote = await invoke<string | null>("startup_note");
if (startupNote) await confirm(startupNote, "OK", false);

if (import.meta.env.VITE_SELFTEST) {
  const { run } = await import("./selftest");
  // Not awaited, so that a failure in it is reported instead of waiting for the time to run out.
  void run(reader, () => selected, () => refresh(true));
}
