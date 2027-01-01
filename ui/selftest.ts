import { invoke } from "@tauri-apps/api/core";
import { addressOf, nameOf, splitPeople } from "./people";
import { tour } from "./tour";

/** Where each letter is on the keyboard, as macOS numbers them. */
const CODES: Record<string, number> = {
  a: 0, s: 1, d: 2, f: 3, h: 4, g: 5, z: 6, x: 7, c: 8, v: 9, b: 11, q: 12, w: 13, e: 14, r: 15, y: 16, t: 17, o: 31, u: 32, i: 34, p: 35, l: 37, j: 38, k: 40, n: 45, m: 46,
  "@": 19, "+": 24,
};
/** Everything with a visible border, apart from quotes, which are part of an email. */
const bordered = (page: Document) =>
  [...page.querySelectorAll("body *")].filter((e) => {
    if (e.closest("blockquote, .kite-mail")) return false;
    const style = getComputedStyle(e);
    return (["Top", "Right", "Bottom", "Left"] as const).some((side) => parseFloat(style[`border${side}Width`]) > 0 && style[`border${side}Style`] !== "none" && !/, 0\)$/.test(style[`border${side}Color`]));
  }).map((e) => `${e.tagName}#${e.id}.${e.className}`);
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const painted = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r)));

export async function run(reader: HTMLIFrameElement, selected: () => number, refresh: () => Promise<void>) {
  const port = await invoke<number | null>("selftest_start");
  if (port === null) return;
  if (await invoke<boolean>("selftest_tour")) return tour();
  const results: [string, boolean][] = [];
  const notes: string[] = [];
  let stage = "starting";
  const stop = (why: string) =>
    void invoke("selftest_finish", {
      results: [...results, ["self-test finished", false]],
      info: `${why} while ${stage}; ${notes.join("; ")}; page ${document.visibilityState}, has focus ${document.hasFocus()}`,
    });
  addEventListener("error", (e) => stop(e.message));
  addEventListener("unhandledrejection", (e) => stop(String(e.reason)));
  setTimeout(() => stop("timed out"), 420_000);
  /** Pictures are for looking at, not checks, and each takes a second. */
  const wanted = await invoke<boolean>("selftest_pictures");
  let pageKeys = 0;
  let escaped = false;
  addEventListener("keydown", () => pageKeys++);
  addEventListener("message", () => (escaped = true));
  const focused = () => document.activeElement === reader;

  /** Keys and clicks only count in the front window, and using the Mac during the test takes that away. */
  let lost = 0;
  const inFront = async () => {
    for (let i = 0; !document.hasFocus(); i++) {
      if (i === 0) lost++;
      if (i === 30) throw new Error("another window kept the focus, so this run proves nothing");
      await invoke("selftest_focus");
      await wait(100);
    }
  };
  const press = async (key: string, code: number): Promise<{ moved: number; time: number }> => {
    stage = `pressing ${key} from email ${selected()}`;
    await inFront();
    const before = selected();
    const start = performance.now();
    await invoke("selftest_key", { key, code, mods: "" });
    while (selected() === before && performance.now() - start < 1000) await wait(1);
    await painted();
    const time = performance.now() - start;
    await wait(60);
    // Another window took the key. Only then is it fair to press again.
    if (selected() === before && !document.hasFocus()) return press(key, code);
    return { moved: selected() - before, time };
  };
  /** Clicks this far down the email. */
  const click = async (down: (height: number) => number) => {
    await inFront();
    const box = reader.getBoundingClientRect();
    const [x, y] = [box.left + box.width / 2, box.top + down(box.height)];
    await invoke("selftest_click", { x, y });
    await wait(300);
  };
  await wait(800);

  const page = () => document.body.dataset.screen ?? "list";
  const dark = () => matchMedia("(prefers-color-scheme: dark)").matches;
  const likeTheMac = dark();
  await wait(700);
  results.push(["starting Kite shows the whole list and marks nothing as read", page() === "list" && !!document.querySelector('#list li[aria-selected="true"].is-unread')]);
  await inFront();
  await invoke("selftest_key", { key: "\r", code: 36, mods: "" });
  await wait(800);
  // The first conversation shows the same logo in all three messages.
  results.push(["a repeated embedded image is loaded once", page() === "conversation" && (await invoke("selftest_image_loads")) === 1]);
  await invoke("selftest_key", { key: "\u001b", code: 53, mods: "" });
  await wait(200);
  results.push(["Escape goes back to the list", page() === "list" && document.activeElement?.id === "list"]);

  const inList = await press("j", 38);
  results.push(["J moves one email in the list, without opening it", inList.moved === 1 && page() === "list"]);

  const every = [...document.querySelectorAll<HTMLElement>("#list li[data-id]")];
  const clicked = every[every.findIndex((li) => li.ariaSelected === "true") + 1].getBoundingClientRect();
  await inFront();
  await invoke("selftest_click", { x: clicked.left + 200, y: clicked.top + 20 });
  await wait(400);
  results.push(["clicking an email opens it", page() === "conversation" && focused() && selected() === 2]);
  await click((height) => height / 2);

  const pageKeysBefore = pageKeys;
  const times: number[] = [];
  const wrong: string[] = [];
  for (let i = 0; i < 40; i++) {
    const [key, code, step] = i % 4 === 3 ? (["k", 40, -1] as const) : (["j", 38, 1] as const);
    const { moved, time } = await press(key, code);
    if (moved !== step || !focused())
      wrong.push(`#${i} ${key} moved ${moved} in ${time.toFixed(0)} ms, focus on ${document.activeElement?.tagName}`);
    times.push(time);
  }
  const reachedPage = pageKeys - pageKeysBefore;
  results.push(["J and K move exactly one email with an email focused", wrong.length === 0]);
  times.sort((a, b) => a - b);
  const p95 = times[Math.floor(times.length * 0.95)];
  results.push(["keypress to screen is under 50 ms (95th percentile)", p95 < 50]);

  // In a conversation, / searches just that.
  const inside = document.querySelector<HTMLInputElement>("#find")!;
  await invoke("selftest_key", { key: "/", code: 44, mods: "" });
  await invoke("selftest_key", { key: "x", code: 7, mods: "" });
  await wait(200);
  results.push(["/ in an email searches that conversation, and the first letter is never lost", document.activeElement === inside && inside.value === "x" && page() === "conversation"]);
  await invoke("selftest_key", { key: "\u001b", code: 53, mods: "" });
  await wait(200);
  results.push(["Escape puts that away and goes back to the email", focused() && inside.value === "" && !document.querySelector("#finding")!.getClientRects().length]);
  await invoke("selftest_key", { key: "u", code: 32, mods: "" });
  await wait(300);

  // Search, starting from the list.
  const search = document.querySelector<HTMLInputElement>("#search")!;
  // Typed without a pause, as people do.
  await invoke("selftest_key", { key: "/", code: 44, mods: "" });
  await invoke("selftest_key", { key: "x", code: 7, mods: "" });
  await wait(200);
  results.push(["in the list, / searches all mail without losing a letter", search.value === "x"]);
  search.value = "";
  results.push(["/ puts the cursor in the search field", document.activeElement === search && search.value === ""]);
  const place = selected();
  await invoke("selftest_key", { key: "j", code: 38, mods: "" });
  await wait(300);
  results.push(["letters typed in search are text, not shortcuts", search.value === "j" && (selected() === place || selected() === 0)]);
  search.value = "ref000300";
  const searched = performance.now();
  search.dispatchEvent(new Event("input"));
  const found = () => document.querySelectorAll("#list li[data-id]").length;
  while (found() !== 1 && performance.now() - searched < 1000) await wait(1);
  const searchTime = performance.now() - searched;
  results.push(["search shows the one match in under 100 ms", found() === 1 && searchTime < 100]);
  await invoke("selftest_key", { key: "\u001b", code: 53, mods: "" });
  await wait(300);
  results.push(["Escape brings the inbox back", found() >= 200 && document.activeElement === document.querySelector("#list")]);

  // Acting, undoing and writing, by keyboard alone.
  const pauseAt = (await invoke<string | null>("selftest_pause"))?.split(",") ?? [];
  const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
  const list = $("list");
  const say = () => ($("toast").hidden ? "" : $("toast").textContent ?? "");
  const undoable = () => !$("toast").hidden && !!$("toast").querySelector("button");
  const row = () => list.querySelector<HTMLElement>('li[aria-selected="true"]')?.dataset.id;
  const title = () => $("place-name").textContent;
  let paused: Promise<unknown> = Promise.resolve();
  /** The sample conversations made for this test. */
  let library: number[] = [];
  const typeInMenu = async (words: string) => {
    $<HTMLInputElement>("menu-search").value = words;
    $("menu-search").dispatchEvent(new Event("input"));
    await wait(60);
  };
  const type = async (key: string, code: number, mods = "") => {
    await paused;
    stage = `typing ${mods}${key}`;
    await inFront();
    await invoke("selftest_key", { key, code, mods });
    await wait(250);
  };
  const check = (what: string, ok: boolean, detail = "") => {
    results.push([what, ok]);
    void invoke("selftest_note", { stage: `${ok ? "pass" : "fail"}  ${what}` });
    if (pauseAt.some((p) => what.startsWith(p))) paused = wait(4000);
    if (!ok) notes.push(`${what}: ${detail || `status "${say()}", focus ${document.activeElement?.id}, in front ${document.hasFocus()}`}`);
  };
  const inOrder = (...ids: string[]) => {
    const boxes = ids.map($).map((e) => e.getBoundingClientRect());
    return [boxes.every((b, i) => b.height > 0 && (!i || b.top >= boxes[i - 1].bottom - 1)), boxes.map((b) => `${b.top.toFixed(0)}-${b.bottom.toFixed(0)}`).join(", ")] as const;
  };
  /** Everything visible is inside the window, one below the other. */
  const laidOut = (...ids: string[]) => {
    const boxes = ids.map($).map((e) => e.getBoundingClientRect());
    const inOrder = boxes.every((b, i) => b.height > 0 && b.top >= (i ? boxes[i - 1].bottom - 1 : 0));
    const ok = inOrder && boxes.at(-1)!.bottom <= innerHeight + 1 && list.getBoundingClientRect().bottom <= innerHeight + 1;
    return [ok, boxes.map((b) => `${b.top.toFixed(0)}-${b.bottom.toFixed(0)}`).join(", ") + ` of ${innerHeight}`] as const;
  };
  const picture = async (name: string) => {
    if (!wanted) return;
    for (const dark of [false, true]) {
      await invoke("selftest_theme", { dark });
      await wait(400);
      await invoke("selftest_preview", { name: `${name}-${dark ? "dark" : "light"}` });
    }
    await invoke("selftest_theme", { dark: false });
  };
  /** The sidebar, the rows and everything around them. */
  const inboxView = async () => {
    const rowOf = (id: string) => list.querySelector<HTMLElement>(`li[data-id="${id}"]`)!;
    const places = () => [...$("places").querySelectorAll<HTMLElement>(".k-side-item")];
    const place = (name: string) => places().find((p) => p.querySelector(".k-side-label")!.textContent === name)!;
    const current = () => places().filter((p) => p.hasAttribute("aria-current")).map((p) => p.querySelector(".k-side-label")!.textContent).join();
    const badge = (name: string) => Number(place(name).querySelector(".k-side-count")?.textContent?.replace(",", "") ?? 0);
    const click = async (element: Element) => {
      if (!element) throw new Error("nothing to click");
      const box = element.getBoundingClientRect();
      const [x, y] = [box.left + box.width / 2, box.top + box.height / 2];
      const seen: string[] = [];
      const name = (e: EventTarget | null) => (e instanceof Element ? `${e.tagName}.${e.className}#${e.id}` : String(e));
      const note = (e: MouseEvent) => seen.push(`${e.type} ${name(e.target)} at ${e.clientX},${e.clientY}`);
      const kinds = ["mousedown", "mouseup", "click"] as const;
      kinds.forEach((kind) => addEventListener(kind, note, true));
      await inFront();
      const there = name(document.elementFromPoint(x, y));
      await invoke("selftest_click", { x, y });
      await wait(400);
      kinds.forEach((kind) => removeEventListener(kind, note, true));
      if (!seen.some((s) => s.startsWith("click"))) notes.push(`lost a click on ${name(element)} at ${x},${y}, where ${there} is; saw [${seen.join(", ")}]`);
    };
    list.scrollTop = 0;
    const names = places().slice(0, 5).map((p) => p.querySelector(".k-side-label")!.textContent).join();
    check("the sidebar lists the mailboxes in order", names === "All inboxes,Starred,Snoozed,Sent,Drafts" && current() === "All inboxes", `${names}; ${current()}`);
    const emails = ["you@home.example", "you@work.example"];
    check("each account has its own colour and count", new Set(emails.map((e) => place(e).querySelector(".k-side-dot")!.className)).size === 2 && emails.every((e) => badge(e) > 0));
    check("the counts add up", badge("All inboxes") === badge(emails[0]) + badge(emails[1]) && $("place-about").textContent === `${badge("All inboxes").toLocaleString()} unread`, $("place-about").textContent ?? "");
    const total = badge("All inboxes");
    const unreadRow = list.querySelector<HTMLElement>("li.is-unread")!.dataset.id!;
    await invoke("act", { targets: [{ thread: Number(unreadRow), newest: Number.MAX_SAFE_INTEGER }], action: { kind: "read" }, what: "test" });
    await refresh();
    await wait(100);
    check("reading one lowers the count at once", badge("All inboxes") === total - 1);
    await invoke("undo");
    await refresh();

    const rows = [...list.querySelectorAll<HTMLElement>("li[data-id]")];
    const tall = (r: HTMLElement) => r.querySelector(".k-file") !== null;
    check("rows are 56 points high, and 86 with attachments", rows.slice(0, 30).every((r) => r.getBoundingClientRect().height === (tall(r) ? 86 : 56)));
    const headings = [...list.querySelectorAll(".k-day")].map((h) => h.textContent);
    check("rows sit under dates, each once", headings.length > 0 && new Set(headings).size === headings.length, headings.join());
    const headAt = $("list-head").getBoundingClientRect();
    list.scrollTop = 400;
    await wait(100);
    const headNow = $("list-head").getBoundingClientRect();
    check("the title and the parts stay above the rows as they scroll", list.scrollTop === 400 && headNow.top === headAt.top && headNow.height > 40 && headNow.bottom <= list.getBoundingClientRect().top && $("list-head").contains($("splits")), `${headAt.top}, ${headNow.top}`);
    check("the date stays at the top", Math.round([...list.querySelectorAll(".k-day")][headings.length > 1 ? 1 : 0].getBoundingClientRect().top) === Math.round(list.getBoundingClientRect().top) || headings.length > 2);
    list.scrollTop = 0;
    const invoice = rows.find((r) => r.textContent!.includes("Invoice"));
    check("rows show attachments and labels", !invoice || (invoice.querySelector(".k-msg-att")?.textContent === "1" && invoice.querySelector(".k-chip")?.textContent === "Receipts"), invoice?.textContent ?? "");

    const other = rows[4].dataset.id!;
    const point = () => {
      const { left, top } = rowOf(other).getBoundingClientRect();
      const on = rowOf(other).querySelector(".k-msg-sender")!;
      on.dispatchEvent(new MouseEvent("mouseover", { bubbles: true, clientX: left + 60, clientY: top + 20 }));
      for (const x of [60, 61]) on.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: left + x, clientY: top + 20 }));
    };
    point();
    check("pointing at a row offers quick actions", row() === other && rowOf(other).querySelectorAll(".k-msg-actions button").length === 3 && getComputedStyle(rowOf(other).querySelector(".k-msg-meta")!).visibility === "hidden");
    const late = rowOf(other).querySelector(".k-msg-actions")!.getBoundingClientRect();
    const slip = { bubbles: true, clientX: late.left + 40, clientY: late.top + 14 };
    // The button appeared between press and release, so the browser gives the click to the row.
    rowOf(other).dispatchEvent(new MouseEvent("click", slip));
    await wait(300);
    check("a click meant for a quick action never opens the email", page() === "list" && row() === other);
    rowOf(other).querySelector(".k-msg-sender")!.dispatchEvent(new MouseEvent("mouseover", slip));
    rowOf(other).querySelectorAll<HTMLElement>(".k-msg-actions button")[2].click();
    for (let i = 0; i < 60 && !rowOf(other).querySelector(".k-star"); i++) await wait(50);
    check("the star works without opening the row", !!rowOf(other).querySelector(".k-star") && page() === "list" && row() === other);
    await type("z", 6);
    point();
    const next = rowOf(other).nextElementSibling as HTMLElement;
    rowOf(other).querySelector(".k-msg-sender")!.dispatchEvent(new MouseEvent("mousemove", slip));
    rowOf(other).querySelectorAll<HTMLElement>(".k-msg-actions button")[0].click();
    await wait(400);
    check("the buttons follow to the row now under the pointer", !!next.querySelector(".k-msg-actions"));
    check("so does archive, and the cursor goes to what took its place", !rowOf(other) && row() === next.dataset.id && say().startsWith("Archived"));
    await type("z", 6);

    await click(place("Starred"));
    check("clicking a mailbox opens it", title() === "Starred" && current() === "Starred" && document.activeElement === list, `${title()}; ${current()}`);
    await click(place(emails[0]));
    check("clicking an account opens its inbox", title() === emails[0] && current() === emails[0] && $("place-about").textContent === `${badge(emails[0])} unread`, `${title()}; ${current()}`);
    await click(place("More"));
    check("More shows the rest, with labels", !!place("Bin") && !!place("Receipts"));
    check("the sidebar leaves out Superhuman's labels", !places().some((p) => p.textContent!.includes("[Superhuman]")));
    await click(place("Receipts"));
    check("a label opens, and its own chip is left out", title() === "Receipts" && !!row() && !list.querySelector(".k-chip"), `${title()}`);
    await type("g", 5);
    await type("i", 34);
    check("G then I shows every inbox", title() === "All inboxes" && current() === "All inboxes", `${title()}; ${current()}`);

    // Mail that is still in Gmail.
    const dates = async (since: number | null) => (await invoke<{ date: number }[]>("threads", { account: null, label: "ALL", filter: null, keep: null, limit: 9999, since })).map((r) => r.date);
    const every = await dates(null);
    const day = 86_400_000;
    const from = every[Math.floor(every.length / 2)] - day;
    const shownRows = () => list.querySelectorAll("li[data-id]").length;
    const foot = () => list.querySelector(".k-note")?.textContent ?? "";
    await invoke("selftest_older", { since: from });
    await type("g", 5);
    await type("i", 34);
    check("the inbox doesn't wait for older mail", !foot());
    await type("g", 5);
    await type("a", 0);
    for (let i = 0; i < 20 && title() !== "All mail"; i++) await wait(50);
    await wait(200);
    const some = (await dates(from)).length;
    check("a list goes as far back as it is complete", some < every.length && shownRows() === Math.min(some, 200), `${shownRows()} of ${some}, ${every.length} in all`);
    for (let i = 0; i < 100 && (shownRows() < every.length || foot()); i++) {
      list.scrollTop = list.scrollHeight;
      await wait(100);
    }
    check("scrolling gets the rest from Gmail, and then says nothing", shownRows() === every.length && !foot(), `${shownRows()} of ${every.length}, ${foot()}`);
    await invoke("selftest_older", { since: null });
    await type("g", 5);
    await type("i", 34);
    await wait(200);
    await click(place("More"));

    // The calendar
    const body = $("cal-body");
    const card = $("cal-card");
    const events = () => [...body.querySelectorAll<HTMLElement>("[data-event]")];
    const called = (name: string) => events().find((e) => e.textContent!.includes(name))!;
    await type("g", 5);
    await type("c", 8);
    await wait(300);
    const lined = () => {
      const days = [...body.querySelectorAll(".cal-day")].map((d) => d.getBoundingClientRect());
      return days.length === 7 && [...body.querySelectorAll(".cal-heads button")].every((h, i) => Math.abs(h.getBoundingClientRect().left - days[i].left) < 1 && Math.abs(h.getBoundingClientRect().right - days[i].right) < 1);
    };
    check("G then C opens the calendar, its headings above their days", "calendar" in document.body.dataset && lined() && document.activeElement === $("calendar"), `${$("cal-title").textContent}`);
    const calendarNames = [...$("cal-list").querySelectorAll(".k-side-label")].map((l) => l.textContent).join();
    check("every account's calendars are listed", calendarNames === "Calendar,Family,Holidays,Calendar,Product team,Release dates" && $("cal-list").querySelectorAll(".k-side-head").length === 2, calendarNames);
    const reviews = events().filter((e) => e.textContent!.includes("Design review"));
    const [a, b] = [reviews[0].getBoundingClientRect(), called("Budget check").getBoundingClientRect()];
    check("a meeting on two calendars shows once, beside what overlaps it", reviews.length === 1 && reviews[0].querySelectorAll(".cal-dots i").length === 2 && a.right <= b.left + 1 && a.bottom > b.top, `${reviews.length}; ${a.right}, ${b.left}`);
    check("no borders in the calendar", !bordered(document).length, bordered(document).join());
    await picture("calendar-week");
    called("Design review").scrollIntoView({ block: "center" });
    await click(called("Design review"));
    await wait(200);
    const box = card.getBoundingClientRect();
    check("a click opens the event beside it", !card.hidden && box.right <= innerWidth && box.bottom <= innerHeight && ["Every week on Tue", "Ana Silva", "Walk through"].every((t) => card.textContent!.includes(t)) && /Join Google Meet|This has ended/.test(card.textContent!) && !card.textContent!.includes("alert"), card.textContent ?? "");
    await picture("calendar-event");
    await type("\u001b", 53);
    check("Escape closes it", card.hidden && "calendar" in document.body.dataset);
    const waits: number[] = [];
    const views: [string, number, string][] = [["m", 46, ".cal-week"], ["y", 16, ".cal-year section"], ["d", 2, ".cal-day"], ["w", 13, ".cal-day"], ["j", 38, ".cal-day"], ["k", 40, ".cal-day"]];
    for (const [key, code, shows] of views) {
      const old = body.firstElementChild;
      const start = performance.now();
      await invoke("selftest_key", { key, code, mods: "" });
      while (body.firstElementChild === old && performance.now() - start < 1000) await wait(1);
      await painted();
      waits.push(Math.round(performance.now() - start));
      check(`${key.toUpperCase()} works in the calendar`, body.querySelector(shows) !== null);
      const cells = [...body.querySelectorAll(".cal-week:first-of-type .cal-cell, .cal-names + .cal-week .cal-cell")].map((c) => c.getBoundingClientRect());
      if (key === "m") check("the days of the month have space between them", cells.length === 7 && cells.every((c, i) => !i || Math.round(c.left - cells[i - 1].right) === 4), cells.map((c) => `${c.left}-${c.right}`).join());
      if (key === "m" || key === "y" || key === "d") await picture(`calendar-${key}`);
    }
    // Pictures take over the screen for a moment, so the first ones are given more room.
    check("each within a blink", Math.max(...waits) < 100, waits.join());
    notes.push(`calendar views ${waits.join(", ")} ms`);
    const all = events().length;
    const family = [...$("cal-list").querySelectorAll<HTMLElement>("button")].find((e) => e.textContent === "Family")!;
    await click(family);
    await wait(200);
    check("a click hides a calendar", events().length < all && !called("School run"), `${all}, ${events().length}`);
    await click([...$("cal-list").querySelectorAll<HTMLElement>("button")].find((e) => e.textContent === "Family")!);
    await wait(200);
    // Changing it. A made-up Google takes ten seconds, so all of this can still be undone.
    const form = $("cal-form");
    const toast = () => $("toast").textContent!;
    const columns = () => [...body.querySelectorAll<HTMLElement>(".cal-day")];
    const pull = async (from: [number, number], to: [number, number]) => {
      await inFront();
      await invoke("selftest_drag", { from, to, label: "main" });
      await wait(400);
    };
    const spot = (day: number, hour: number): [number, number] => {
      const column = columns()[day].getBoundingClientRect();
      return [column.left + column.width / 2, column.top + (column.height * hour) / 24];
    };
    body.querySelector(".cal-hours")!.scrollTop = 48 * 15;
    await wait(100);
    await pull(spot(6, 17), spot(6, 18.5));
    const value = (id: string) => $<HTMLInputElement>(id).value;
    check("dragging across empty time opens a new event there", !form.hidden && value("event-from") === "17:00" && value("event-to") === "18:30" && document.activeElement === $("event-title"), `${form.hidden} ${value("event-from")} ${value("event-to")}`);
    for (const key of "cede") await type(key, CODES[key]);
    const paper = form.getBoundingClientRect();
    check("letters go into the title, and the form is on screen", value("event-title") === "cede" && paper.left >= 0 && paper.right <= innerWidth && paper.bottom <= innerHeight, `${value("event-title")} ${paper.left} ${paper.right} ${paper.bottom}`);
    const across = ["event-day", "event-from", "event-to"].map((id) => $(id).getBoundingClientRect());
    check("the day and the hours are on one line", across.every((r) => Math.abs(r.top - across[0].top) < 1 && r.height > 20 && r.width > 40), across.map((r) => `${r.left},${r.top} ${r.width}x${r.height}`).join("; "));
    check("no borders in the event form", !bordered(document).length, bordered(document).join());
    await picture("event-new");
    await type("\r", 36, "cmd");
    await wait(300);
    check("Cmd+Enter adds it", form.hidden && !!called("cede") && called("cede").classList.contains("is-waiting") && toast().startsWith("Added."), toast());
    await type("z", 6);
    await wait(300);
    check("Z takes it back", !called("cede") && toast().startsWith("Undone"), toast());

    const middle = (name: string): [number, number] => {
      const box = called(name).getBoundingClientRect();
      return [box.left + box.width / 2, box.top + 8];
    };
    called("Dinner with Farid").scrollIntoView({ block: "center" });
    await wait(100);
    const dinner = called("Dinner with Farid").closest<HTMLElement>(".cal-day")!.dataset.day;
    const [x, y] = middle("Dinner with Farid");
    const fifth = columns()[5].getBoundingClientRect();
    await pull([x, y], [fifth.left + fifth.width / 2, y]);
    const moved = called("Dinner with Farid").closest<HTMLElement>(".cal-day")!.dataset.day;
    check("dragging an event moves it to another day, without opening it", moved !== dinner && moved === columns()[5].dataset.day && card.hidden && toast().startsWith("Moved"), `${dinner} ${moved} ${toast()}`);
    await click(called("Dinner with Farid"));
    await wait(200);
    await picture("event-card");
    await type("#", 20, "shift");
    await wait(300);
    check("# deletes the open event", !called("Dinner with Farid") && card.hidden && toast().startsWith("Deleted"), toast());
    await type("z", 6);
    await type("z", 6);
    await wait(300);
    check("Z twice puts it back where it was", called("Dinner with Farid")?.closest<HTMLElement>(".cal-day")!.dataset.day === dinner, toast());

    await type("q", 12);
    await typeInMenu("Tea with Ben at Nobu tomorrow 4pm for 45 min");
    check("typing an event shows what Kite made of it", $("menu-list").textContent!.startsWith("Tea with Ben") && $("menu-list").textContent!.includes("4 – 4:45 PM") && $("menu-list").textContent!.includes("Nobu"), $("menu-list").textContent ?? "");
    await picture("event-typed");
    await type("\r", 36);
    await wait(300);
    check("and puts it in the form before anything is saved", !form.hidden && value("event-title") === "Tea with Ben" && value("event-from") === "16:00" && value("event-to") === "16:45" && value("event-place") === "Nobu" && !called("Tea with Ben"), `${value("event-title")} ${value("event-from")} ${value("event-place")}`);
    const [message, buttons] = [$("toast"), $("event-cancel")].map((e) => e.getBoundingClientRect());
    check("a message doesn't cover the form's buttons", !$("toast").hidden && buttons.bottom <= message.top, `${buttons.bottom} ${message.top}`);
    await click($("event-cancel"));
    await wait(100);
    check("leaving asks first", $<HTMLDialogElement>("menu").open);
    await type("\uf701", 125);
    await type("\r", 36);
    await wait(150);
    check("and drops it", form.hidden && !called("Tea with Ben"));

    // A copy of someone else's meeting, and then one of your own that repeats.
    const copies = (name: string) => events().filter((e) => e.textContent!.includes(name)).length;
    called("Design review").scrollIntoView({ block: "center" });
    await wait(100);
    await click(called("Design review"));
    await wait(300);
    const popped = card.classList.contains("is-popping") && getComputedStyle(card).animationName;
    check("the card pops up", popped === (matchMedia("(prefers-reduced-motion: reduce)").matches ? "none" : "pop"), String(popped));
    const [copyButton, had, hours] = [card.querySelector<HTMLElement>("[title=Duplicate]")!, copies("Design review"), called("Design review").title];
    check("the card has a Duplicate icon", !!copyButton.querySelector(".icon-duplicate") && copyButton.getBoundingClientRect().right <= card.getBoundingClientRect().right);
    await click(copyButton);
    await wait(300);
    check("it opens a new event with the same details", !form.hidden && card.hidden && form.ariaLabel === "New event" && $("event-save").textContent === "Add" && value("event-title") === "Design review" && value("event-notes").includes("Walk through") && hours.includes(String(Number(value("event-from").slice(0, 2)) % 12 || 12)), `${form.ariaLabel}; ${value("event-title")}; ${value("event-notes")}; ${value("event-from")}; ${hours}`);
    check("and its guests, and how it repeats", form.textContent!.split("Ana Silva").length === 2 && $<HTMLSelectElement>("event-repeat").selectedOptions[0].text === "Every week", form.innerText);
    await picture("event-duplicate");
    check("nothing is added yet", copies("Design review") === had, `${had}, ${copies("Design review")}`);
    await click($("event-cancel"));
    await wait(100);
    await type("\uf701", 125);
    await type("\r", 36);
    await wait(150);
    called("Dinner with Farid").scrollIntoView({ block: "center" });
    await wait(100);
    await click(called("Dinner with Farid"));
    await wait(300);
    await type("k", 40, "cmd");
    await typeInMenu("duplicate");
    await type("\r", 36);
    await wait(300);
    check("the command menu duplicates the open event too", !form.hidden && value("event-title") === "Dinner with Farid", value("event-title"));
    const dinners = copies("Dinner with Farid");
    await type("\r", 36, "cmd");
    await wait(300);
    if ($<HTMLDialogElement>("menu").open) {
      // Don't email the guests.
      await type("\uf701", 125);
      await type("\r", 36);
      await wait(300);
    }
    check("saving adds it beside the first", form.hidden && copies("Dinner with Farid") === dinners + 1, `${dinners}, ${copies("Dinner with Farid")}; ${toast()}`);
    await type("z", 6);
    await wait(300);
    check("and Z takes only the copy away", copies("Dinner with Farid") === dinners, `${copies("Dinner with Farid")}`);

    const reminders = () => invoke<{ on: boolean; allowed: string }>("reminders");
    const usual = await reminders();
    await invoke("set_reminders", { on: false });
    const off = await reminders();
    await invoke("set_reminders", { on: true });
    // macOS only answers a real app, see notify.rs.
    check("reminders are on until you turn them off", usual.on && !off.on && (await reminders()).on && ["notInstalled", "unasked"].includes(usual.allowed), JSON.stringify([usual, off]));
    notes.push(`notifications ${usual.allowed}`);

    const focusTimes = () => events().filter((e) => e.textContent!.includes("Focus time")).length;
    called("Focus time").scrollIntoView({ block: "center" });
    await wait(100);
    await click(called("Focus time"));
    await type("e", 14);
    await wait(200);
    check("E opens it to edit, with how it repeats", !form.hidden && value("event-title") === "Focus time" && $<HTMLSelectElement>("event-repeat").selectedOptions[0].text === "Every week", $<HTMLSelectElement>("event-repeat").selectedOptions[0]?.text);
    const fields = [...form.querySelectorAll<HTMLElement>("input, select, textarea, button")].filter((e) => e.checkVisibility()).map((e) => e.getBoundingClientRect());
    check("everything in the form fits, and no end shows no date", fields.length > 9 && fields.every((r) => r.right <= form.getBoundingClientRect().right - 8) && $("event-until").hidden && $<HTMLSelectElement>("event-ends").value === "");
    await picture("event-edit");
    await type("\u001b", 53);
    await click(called("Focus time"));
    await type("#", 20, "shift");
    await wait(200);
    check("one that repeats asks which", $<HTMLDialogElement>("menu").open && $("menu-list").children.length === 3, $("menu-list").textContent ?? "");
    await picture("event-which");
    await type("\r", 36);
    await wait(300);
    check("only this one goes", focusTimes() === 0 && toast().startsWith("Deleted"), toast());
    await type("j", 38);
    await wait(200);
    check("and the next week still has it", focusTimes() === 1);
    await type("k", 40);
    await type("z", 6);
    await wait(300);
    check("until Z brings it back", focusTimes() === 1, toast());

    called("Call with Ben").scrollIntoView({ block: "center" });
    await wait(100);
    await click(called("Call with Ben"));
    await wait(200);
    check("a meeting of somebody else's can be deleted but not edited", card.textContent!.includes("Delete") && !card.textContent!.includes("Edit"), card.textContent ?? "");
    await type("#", 20, "shift");
    await wait(200);
    check("deleting it asks about the guests first", $<HTMLDialogElement>("menu").open && $("menu-list").textContent!.includes("Don't send"), $("menu-list").textContent ?? "");
    await picture("event-guests");
    await type("\u001b", 53);
    await wait(200);
    check("and Escape leaves everything alone", !!called("Call with Ben") && !$<HTMLDialogElement>("menu").open);
    await type("\u001b", 53);

    await type("g", 5);
    await type("i", 34);
    check("G then I goes back to the list", !("calendar" in document.body.dataset) && document.activeElement === list && events().length === all);

    await type("?", 44, "shift");
    const sheet = $<HTMLDialogElement>("sheet");
    check("? lists the shortcuts", sheet.open && sheet.scrollTop === 0 && ["Archive", "Snooze", "Go to starred", "Next conversation"].every((name) => sheet.textContent!.includes(name)));
    await picture("shortcuts");
    await type("?", 44, "shift");
    check("? closes them again", !sheet.open);
    await type("k", 40, "cmd");
    await picture("commands");
    await choose("ref000300");
    await wait(300);
    check("the command menu searches mail", search.value === "ref000300" && title() === "Search results" && list.querySelectorAll("li[data-id]").length === 1, `${title()}`);
    await type("\u001b", 53);
    await wait(200);
    await type("x", 7);
    const at = rowOf(row()!);
    const looks: boolean[] = [];
    for (const look of ["dark mode", "light mode", "dark mode", "auto mode", "light mode", "auto mode"]) {
      await type("k", 40, "cmd");
      await choose(look);
      await wait(300);
      looks.push(dark());
    }
    check("light and dark mode can be chosen, and auto is like the Mac", looks.join() === [true, false, true, likeTheMac, false, likeTheMac].join(), `${looks} on a ${likeTheMac ? "dark" : "light"} Mac`);
    await type("k", 40, "cmd");
    await choose("compact");
    await wait(200);
    const top = (e: Element) => Math.round(e.getBoundingClientRect().top + e.getBoundingClientRect().height / 2);
    const parts = [".k-msg-sender", ".k-msg-sub", "time"].map((q) => at.querySelector(q)!);
    check("compact mode puts each conversation on one line without a picture", at.offsetHeight === 32 && !at.querySelector<HTMLElement>(".k-avatar")!.offsetHeight && parts.every((p) => Math.abs(top(p) - top(at)) <= 2) && (await invoke("compact")) === true, `${at.offsetHeight}; ${parts.map(top)} in ${top(at)}`);
    await picture("compact");
    await type("k", 40, "cmd");
    await choose("compact");
    await wait(200);
    check("and the command puts two lines back", at.offsetHeight === (at.querySelector(".k-file") ? 86 : 56) && (await invoke("compact")) === false);
    check("the title says how many are selected", $("place-about").textContent === "1 selected");
    await type("x", 7);

    const start = row()!;
    const others = [...list.querySelectorAll<HTMLElement>("li[data-id]")].filter((r) => r.dataset.id !== start && r.getBoundingClientRect().top > 200).slice(0, 2);
    for (const each of others) {
      const box = each.getBoundingClientRect();
      each.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: box.left + 200, clientY: box.top + 20 }));
    }
    const pointed = others[1].dataset.id!;
    check("the cursor follows the mouse", row() === pointed);
    await type("x", 7);
    check("and a shortcut is for that conversation", list.querySelectorAll('[aria-checked="true"]').length === 1 && rowOf(pointed).ariaChecked === "true");
    await type("x", 7);
    await type("k", 40);
    check("J and K go on from there", row() !== pointed && list.hasAttribute("data-keys"));
    while (row() !== start) await type(rowOf(start).offsetTop < rowOf(row()!).offsetTop ? "k" : "j", rowOf(start).offsetTop < rowOf(row()!).offsetTop ? 40 : 38);
  };
  /** The design's own conversation, and one with 60 emails. */
  const conversationView = async () => {
    const [showcase, long, visit] = (library = await invoke<number[]>("selftest_showcase"));
    await refresh();
    const openIt = async (id: number) => {
      shows(String(id))!.click();
      await wait(700);
    };
    const doc = () => reader.contentDocument!;
    const cards = () => [...doc().querySelectorAll<HTMLDetailsElement>("details.k-card")];
    const top = (i: number) => Math.round(cards()[i].getBoundingClientRect().top);
    const stops = () => [...$("stops").children] as HTMLElement[];
    const now = () => stops().findIndex((s) => s.ariaCurrent === "true" || s.getAttribute("aria-current") === "true");
    const scroll = async (to: number) => {
      reader.contentWindow!.scrollTo({ top: to, behavior: "instant" });
      await wait(300);
    };
    const at = async (element: Element, inPage = false) => {
      const box = element.getBoundingClientRect();
      const frame = inPage ? reader.getBoundingClientRect() : { left: 0, top: 0 };
      await inFront();
      await invoke("selftest_click", { x: frame.left + box.left + Math.min(20, box.width / 2), y: frame.top + box.top + box.height / 2 });
      await wait(900);
    };

    list.scrollTop = 0;
    await invoke("selftest_status", { state: "downloading" });
    await wait(300);
    const bars = [...document.querySelectorAll<HTMLElement>(".k-sync-bar div")].map((b) => parseFloat(b.style.width));
    check("the sidebar shows what is left to download", $("sync").textContent!.includes("Getting your mail") && $("sync").textContent!.includes("1,200 left") && bars.length === 2 && bars.every((b) => b > 0 && b < 100), $("sync").textContent ?? "");
    await picture("inbox");
    await invoke("selftest_status", { state: "stuck" });
    await wait(300);
    check("a problem gets a quiet banner with a way out", !$("banner").hidden && $("banner").textContent!.includes("No connection.") && $("banner-action").textContent === "Retry", $("banner").textContent ?? "");
    await picture("problem");
    await invoke("selftest_status", { state: "done" });
    await wait(300);
    check("and it goes away by itself", $("banner").hidden && $("sync-words").textContent === "Up to date");
    await invoke("selftest_update", { version: "99.0.10" });
    await wait(300);
    check("a newer Kite is offered above the list, not as a problem", !$("banner").hidden && $("banner-words").textContent === "Kite 99.0.10 is available." && $("banner-action").textContent === "Download" && !$("banner-icon").checkVisibility() && $("banner-dismiss").checkVisibility() && !bordered(document).length, $("banner").textContent ?? "");
    await picture("update");
    await invoke("selftest_status", { state: "stuck" });
    await wait(300);
    check("a problem matters more", $("banner-action").textContent === "Retry" && $("banner-icon").checkVisibility() && !$("banner-dismiss").checkVisibility());
    await invoke("selftest_status", { state: "done" });
    await wait(300);
    await at($("banner-dismiss"));
    check("Not now puts it away", !!$("banner").hidden, $("banner").textContent ?? "");
    await invoke("selftest_update", { version: "99.0.10" });
    await wait(300);
    check("for good", !!$("banner").hidden);
    await invoke("selftest_update", { version: "99.0.11" });
    await wait(300);
    check("until there is another one", $("banner-words").textContent === "Kite 99.0.11 is available." && !$("banner").hidden);
    await at($("banner-dismiss"));
    // Somewhere down the list, so there is a place to come back to.
    for (let i = 0; i < 25; i++) list.scrollTop = list.scrollHeight / 4;
    const far = [...list.querySelectorAll<HTMLElement>("li[data-id]")].find((li) => li.getBoundingClientRect().top > 300)!;
    const place = list.scrollTop;
    far.click();
    await wait(400);
    await type("u", 32);
    check("U returns to the same place in the list", place > 0 && Math.abs(list.scrollTop - place) < 2 && row() === far.dataset.id, `${list.scrollTop} instead of ${place}`);

    list.scrollTop = 0;
    check("lists leave out Superhuman's labels", !!shows(String(showcase)) && !list.textContent!.includes("[Superhuman]"));
    await openIt(showcase);
    check("an open email shows all its labels", $("about-labels").textContent === "[Superhuman]/AI/Respond", $("about-labels").textContent ?? "");
    check("a conversation has a stop for each email", stops().length === 7 && $("strip-count").textContent === "7 emails", $("strip-count").textContent ?? "");
    const clips = stops().map((s) => s.querySelector(".stop-files")!.textContent).join();
    const quiet = getComputedStyle($("do-archive"));
    check("toolbar icons have no border", quiet.borderTopWidth === "0px" && quiet.width === "24px", `${quiet.borderTopWidth} ${quiet.width}`);
    check("stops count their attachments", clips === ",1,1,1,3,2,", clips);
    check("it opens at the first unread email", now() === 6 && top(6) === 16, `stop ${now()}, top ${top(6)}`);
    check("only that one has an unread dot", stops().every((s, i) => !!s.querySelector(".stop-unread") === (i === 6)));
    const files = () => [...document.querySelectorAll<HTMLElement>("#rail .k-att")];
    const names = files().map((f) => f.querySelector(".k-att-name")!.textContent);
    check("the rail lists every file, newest first", names.length === 8 && names.includes("Invoice HL-2041.pdfv2") && names.at(-1) === "Sensor plan", names.join());
    check("copies of a file get no version", names.filter((n) => n === "Purchase order 7730.pdf").length === 2);
    check("signature images appear nowhere", !names.concat([doc().body.textContent]).some((n) => n?.includes("image001")) && $("rail-hidden-count").textContent === "7 signature images hidden", $("rail-hidden-count").textContent ?? "");
    check("quoted emails are folded", doc().querySelectorAll(".kite-quote:not([open])").length === 6, `${doc().querySelectorAll(".kite-quote").length}`);
    const quote = doc().querySelector<HTMLDetailsElement>(".kite-quote")!;
    const waiting = quote.childElementCount === 1;
    quote.open = true;
    for (let i = 0; quote.childElementCount === 1 && quote.childNodes.length === 1 && i < 20; i++) await wait(50);
    check("a quoted email arrives once you open it", waiting && quote.textContent!.length > 20 && !quote.dataset.quote, quote.textContent!.slice(0, 40));
    quote.open = false;
    const total = Number(/of ([\d,]+)$/.exec($("position").textContent ?? "")?.[1].replace(",", ""));
    check("the toolbar says where you are", $("position").textContent!.startsWith(`${selected() + 1} of `) && total > 200, $("position").textContent ?? "");
    await picture("conversation-end");
    await scroll(0);
    check("at the top, the first email is current", now() === 0, `stop ${now()}`);
    await picture("conversation");
    await scroll(reader.contentWindow!.scrollY + top(3) - 60);
    check("scrolling moves the current stop", now() === 3, `stop ${now()}`);
    await scroll(115_000);
    check("at the bottom, the last email is current", now() === 6, `stop ${now()}`);
    const lines = bordered(document).concat(bordered(doc()));
    check("nothing has a border", lines.length === 0, lines.join());
    const about = $("about").getBoundingClientRect();
    check("the subject stays above the emails", about.height > 40 && about.bottom <= reader.getBoundingClientRect().top && $("subject").textContent === "Re: HL-2041 Harbour Library" && $("about-counts").textContent!.startsWith("7 emails · 8 attachments · 5 people"), $("about").innerText);

    // Searching: "invoice" is in two emails, and three more times in quotes.
    const typeInto = async (words: string) => {
      $<HTMLInputElement>("find").value = words;
      $("find").dispatchEvent(new Event("input"));
      await wait(700);
    };
    const badges = () => stops().map((s) => s.querySelector(".stop-hits")?.textContent ?? "").join();
    const dim = () => cards().map((c) => (c.classList.contains("kite-miss") ? "-" : "+")).join("");
    const lit = (name: string) => [...((reader.contentWindow as unknown as typeof window).CSS.highlights.get(name) ?? [])].map(String).join();
    await type("/", 44);
    await typeInto("invoice");
    check("searching marks each match and the emails with one", lit("kite-hit") === "invoice,invoice" && lit("kite-hit-now") === "invoice" && badges() === ",,,,1,1," && dim() === "----++-", `${lit("kite-hit")} ${badges()} ${dim()}`);
    check("the strip and the subject say how many", $("strip-count").textContent === "2 of 7" && $("find-count").textContent === "1 of 2" && $("find-note").textContent === "2 matches in 2 emails · To, Cc, Subject and body · +3 in quoted text", `${$("strip-count").textContent}; ${$("find-count").textContent}; ${$("find-note").textContent}`);
    const seen = () => {
      const [range] = (reader.contentWindow as unknown as typeof window).CSS.highlights.get("kite-hit-now") ?? [];
      const box = (range as Range | undefined)?.getBoundingClientRect();
      return !!box && box.top >= 0 && box.bottom <= reader.clientHeight;
    };
    check("the first match is in view", seen() && now() === 4, `stop ${now()}`);
    await picture("search");
    await type("\r", 36);
    check("Enter goes to the next match, and the cursor stays in the field", $("find-count").textContent === "2 of 2" && seen() && now() === 5 && document.activeElement === $("find"), `${$("find-count").textContent}, stop ${now()}`);
    await at($("find-quoted"));
    check("Quoted text searches the folded emails too", $("find-quoted").ariaChecked === "true" && $("strip-count").textContent === "3 of 7" && $("find-count").textContent!.endsWith("of 5") && badges() === ",,,,1,2,2", `${$("find-count").textContent}; ${badges()}`);
    await picture("search-quoted");
    await typeInto("priya@team");
    check("it finds who an email went to, and shows them", $("find-count").textContent!.endsWith("of 6") && !!cards()[1].querySelector<HTMLElement>(".kite-head")!.offsetHeight, $("find-count").textContent ?? "");
    await typeInto("harbour");
    check("it finds the subject", CSS.highlights.get("kite-hit")?.size === 1 && $("find-note").textContent!.includes("and the subject"), $("find-note").textContent ?? "");
    await type("\u001b", 53);
    cards()[4].open = false;
    await type("/", 44);
    await typeInto("transaction slip");
    check("a match in a collapsed email opens it", $("find-count").textContent === "1 of 1" && cards()[4].open && seen(), $("find-count").textContent ?? "");
    await type("\u001b", 53);
    check("and it collapses again afterwards", !cards()[4].open);
    cards()[4].open = true;
    await type("/", 44);
    await typeInto("nothing like this");
    check("no match says so and dims nothing", $("find-note").textContent!.startsWith("No matches") && $("find-count").textContent === "0 of 0" && !dim().includes("-"));
    await type("\u001b", 53);
    check("Escape leaves the conversation as it was", document.activeElement === reader && $("strip-count").textContent === "7 emails" && !lit("kite-hit") && !doc().querySelector(".kite-quote[open], .kite-miss") && page() === "conversation");
    await scroll(115_000);

    const edge = (e: Element) => e.getBoundingClientRect().right;
    check("emails fill the space up to the attachments", reader.clientWidth - edge(cards()[6]) < 48 && Math.abs(edge(reader) - $("rail").getBoundingClientRect().left) < 1 && $("rail").offsetWidth === 272, `${edge(cards()[6])} of ${reader.clientWidth}`);

    // In one go, so that nothing has noticed the scrolling yet.
    await scroll(0);
    reader.contentWindow!.scrollTo({ top: 115_000, behavior: "instant" });
    dispatchEvent(new KeyboardEvent("keydown", { key: "p", code: "KeyP", bubbles: true, cancelable: true }));
    check("P right after scrolling starts from where you are", now() === 5, `stop ${now()}`);
    // Still on its way there, so Kite must look again afterwards.
    reader.contentWindow!.scrollTo({ top: 0, behavior: "instant" });
    await wait(1200);
    check("scrolling away during a jump counts", now() === 0, `stop ${now()}`);
    await scroll(115_000);
    await type("p", 35);
    check("P points out the email before", !!cards()[5].classList.contains("kite-flash") && now() === 5);
    await wait(900);
    check("and brings it to the top", top(5) === 16 && !cards()[5].classList.contains("kite-flash"), `top ${top(5)}`);
    await type("n", 45);
    await wait(800);
    check("N goes to the next", now() === 6 && top(6) === 16, `stop ${now()}, top ${top(6)}`);
    await at(cards()[6].querySelector(".k-card-to")!, true);
    const head = () => cards()[6].querySelector<HTMLElement>(".kite-head")!;
    check("clicking who an email is to shows its details", cards()[6].open && !!head().offsetHeight && /ToAlex.*CcMaya.*Date.*SubjectRe: HL-2041/s.test(head().textContent ?? "") && cards().filter((c) => c.classList.contains("kite-detailed")).length === 1, head().textContent ?? "");
    await picture("details");
    await refresh();
    await wait(600);
    check("they stay open when new mail arrives", !!head().offsetHeight && head().textContent!.includes("CcMaya"));
    await at(cards()[6].querySelector(".k-card-who b")!, true);
    check("clicking again hides them", cards()[6].open && !head().offsetHeight);
    await type("k", 40, "cmd");
    await choose("view source");
    await wait(1200);
    const label = await invoke<string | null>("selftest_source");
    const source = JSON.parse((label && (await invoke<string | null>("selftest_ask", { label, script: "document.body.innerText" }))) || '""') as string;
    check("View source opens the raw email with its headers in a window", source.startsWith("From: Lucas <lucas@team.example>\n") && source.includes("\nMessage-ID: <") && source.includes("<p>Hi Alex,</p>") && !document.hasFocus(), source.slice(0, 200));
    await invoke("selftest_preview", { name: "source-light", label });
    await invoke("selftest_key", { key: "w", code: 13, mods: "cmd", label });
    await wait(500);
    check("Cmd+W closes it", (await invoke("selftest_source")) === null);
    await inFront();
    reader.focus();
    await scroll(0);
    await at(cards()[0].querySelector("summary")!, true);
    check("clicking a header collapses the email", !cards()[0].open);
    await at(stops()[1]);
    check("clicking a stop jumps to its email", now() === 1 && top(1) === 16, `stop ${now()}, top ${top(1)}`);
    await at(stops()[0]);
    check("and expands it", cards()[0].open && now() === 0);

    await type("A", 0, "shift");
    const active = () => files().findIndex((f) => f.ariaSelected === "true");
    check("Shift+A goes to the attachments", document.activeElement === $("rail-list") && active() === 0);
    await type("j", 38);
    await type("j", 38);
    await type("j", 38);
    await type("k", 40);
    check("J and K move there", active() === 2 && page() === "conversation", `${active()}`);
    await picture("rail");
    await type(" ", 49);
    await wait(800);
    check("Space opens Quick Look", await invoke<boolean>("selftest_look"));
    await wait(300);
    $("rail-list").focus();
    await type("s", 1, "cmd");
    await wait(300);
    check("Cmd+S saves", say().startsWith("Saved "), say());
    await type("\r", 36);
    await wait(900);
    check("Enter jumps to its email and moves the strip", now() === 4 && top(4) === 16 && document.activeElement === reader, `stop ${now()}, top ${top(4)}`);
    await type("A", 0, "shift");
    await type("\u001b", 53);
    check("Escape goes back to the emails", document.activeElement === reader && page() === "conversation");
    await type("0", 29, "cmdalt");
    check("Option+Cmd+0 hides the rail", $("rail").getClientRects().length === 0);
    await type("0", 29, "cmdalt");
    check("and shows it again", $("rail").getClientRects().length === 1);
    $("rail-show").click();
    check("Show lists the signature images apart", files().length === 15 && !!$("rail-list").textContent?.includes("Signature images"), `${files().length}`);
    const docs = () => $("rail-filters").children[2] as HTMLElement;
    $("rail-show").click();
    docs().click();
    check("filters narrow the rail", files().length === 6 && docs().ariaSelected === "true", `${files().length}`);
    const selects = (e: Element) => e.ownerDocument.defaultView!.getComputedStyle(e).getPropertyValue("-webkit-user-select");
    const readable = [$("subject"), $("search"), doc().querySelector(".kite-mail")!, doc().querySelector(".kite-mail p")!, doc().querySelector(".kite-head dd")!].map(selects);
    const labels = [...["place-name", "back-name", "about-counts", "about-account", "rail-list", "strip-count", "position", "sync-words"].map($), ...[".k-card-head", ".k-file-pill", ".kite-head dt", ".kite-quote > summary"].map((s) => doc().querySelector(s)!)].map(selects);
    check("the words of emails can be selected, and Kite's own labels can't", readable.every((v) => v === "text") && labels.every((v) => v === "none"), `${readable}; ${labels}`);
    const above = [...doc().querySelectorAll(".k-card-files")].map((f) => f.getBoundingClientRect().bottom <= f.parentElement!.querySelector(".k-card-body")!.getBoundingClientRect().top);
    check("an email's attachments are above its text", above.length === 5 && above.every(Boolean), above.join());
    await scroll(reader.contentWindow!.scrollY + doc().querySelectorAll(".k-file-pill")[1].getBoundingClientRect().top - 300);
    await at(doc().querySelectorAll(".k-file-pill")[1], true);
    await wait(600);
    check("clicking a file in an email opens Quick Look", await invoke<boolean>("selftest_look"));
    await wait(300);
    reader.focus();
    await scroll(0);
    check("hidden pictures are mentioned", $("about-counts").textContent!.endsWith(" · pictures from 3 senders hidden"), $("about-counts").textContent ?? "");
    await at($("show-pictures"));
    check("one click shows them from now on", $("show-pictures").hidden && $("about-counts").textContent === "7 emails · 8 attachments · 5 people" && document.activeElement === reader, $("about-counts").textContent ?? "");
    await type("k", 40, "cmd");
    await choose("show all pictures");
    await wait(200);
    check("the command menu says when no pictures are hidden", !!document.body.innerText.includes("No pictures are hidden here."));
    await invoke("act", { targets: [{ thread: showcase, newest }], action: { kind: "archive" }, what: "test" });
    await wait(500);
    check("an email archived elsewhere stays open while you read it", stops().length === 7 && page() === "conversation");
    await type("u", 32);

    const start = performance.now();
    shows(String(long))!.click();
    while (cards().length !== 60 && performance.now() - start < 3000) await wait(1);
    await painted();
    const time = performance.now() - start;
    check("60 emails open in under 300 ms", time < 300 && stops().length === 60, `${time.toFixed(0)} ms`);
    notes.push(`60 emails opened in ${time.toFixed(0)} ms`);
    await wait(700);
    for (let i = 0; i < 20; i++) await invoke("selftest_key", { key: "p", code: 35, mods: "" });
    await wait(1500);
    const stop = stops()[now()].getBoundingClientRect();
    const strip = $("strip-scroll").getBoundingClientRect();
    check("the strip keeps the current stop in view", now() === 39 && top(39) === 16 && stop.top >= strip.top && stop.bottom <= strip.bottom, `stop ${now()}, top ${top(39)}`);
    check("changed files are numbered through the conversation", !!$("rail-list").textContent?.includes("v15"));
    await picture("long");
    // Found words come into view, and are where they are said to be, when emails are enlarged.
    for (let i = 0; i < 5; i++) await type("+", 24, "cmd shift");
    await type("f", 3, "cmd");
    $<HTMLInputElement>("find").value = "Update 7";
    $("find").dispatchEvent(new Event("input"));
    await wait(700);
    const hit = [...((reader.contentWindow as unknown as typeof window).CSS.highlights.get("kite-hit-now") ?? [])][0] as Range | undefined;
    const holder = hit?.startContainer.parentElement;
    let inSight = false;
    for (let y = 20; y < reader.clientHeight - 20 && !inSight; y += 8) for (let x = 60; x < reader.clientWidth; x += 60) inSight ||= doc().elementFromPoint(x, y) === holder;
    check("found words come into view in enlarged emails", getComputedStyle(doc().querySelector(".kite-mail")!).zoom === "2" && inSight, `${$("find-count").textContent}, ${hit}, stop ${now()}`);
    await type("\u001b", 53);
    await type(")", 29, "cmd shift");
    await type("u", 32);

    // Attachments in the list, and what the sidebar makes of invitations and links.
    list.scrollTop = 0;
    await wait(200);
    const line = shows(String(visit))!.querySelector<HTMLElement>(".k-msg-files")!;
    const chips = [...line.children] as HTMLElement[];
    const words = chips.map((c) => c.textContent);
    check("a row with attachments is taller", shows(String(visit))!.offsetHeight === 86, `${shows(String(visit))!.offsetHeight}`);
    check("the list shows every attachment, newest first, in one line", words.length === 13 && words[0] === "Handover minutes" && words.at(-1) === "Floor plan level 2.pdf"
      && new Set(chips.map((c) => c.offsetTop)).size === 1 && words.filter((w) => w === "invite.ics").length === 1, words.join());
    line.scrollLeft = 9999;
    await wait(100);
    check("and the line scrolls to the last", line.scrollLeft > 0 && chips.at(-1)!.getBoundingClientRect().right <= line.getBoundingClientRect().right - 20, `${line.scrollLeft}`);
    line.scrollLeft = 0;
    await picture("files");
    await at(chips.find((c) => c.textContent === "Access form.pdf")!);
    check("clicking one opens Quick Look and not the conversation", (await invoke<boolean>("selftest_look")) && page() === "list");
    await wait(300);
    list.focus();
    await openIt(visit);
    const opened = performance.now();
    // Its file is fetched, and then looked up on the calendar.
    while (!document.querySelector("#rail .k-answers") && performance.now() - opened < 5000) await wait(20);
    const answerable = Math.round(performance.now() - opened);
    await wait(200);
    const heads = [...document.querySelectorAll("#rail .k-rail-day")].map((d) => d.textContent);
    check("meetings and shared files come after the attachments", heads.length === 5 && heads[3] === "Meetings" && heads[4] === "Shared files", heads.join());
    const card = document.querySelector<HTMLElement>("#rail .k-event")!;
    check("an invitation shows its details", !!card && ["10:00 – 11:30 AM", "Every week, 3 times", "Harbour Tower, Level 2, Lisbon", "Ana Silva invited you", "4 guests · 2 yes · 1 no", "Join Teams meeting"].every((w) => card.textContent!.includes(w))
      && !card.textContent!.includes("thread.v2") && files().some((f) => f.textContent!.includes("Site visit: level 2 handover")), card?.textContent ?? "no card");
    const list_ = files().map((f) => f.querySelector(".k-att-name")!.textContent);
    check("each meeting and shared file is there once", list_.slice(-5).join() === "Teams meeting,Zoom meeting,Handover minutes,Handover costs.xlsx,Site drawings", list_.join());
    check("nothing in the sidebar is cut off", $("rail-list").scrollWidth <= $("rail-list").clientWidth, `${$("rail-list").scrollWidth} in ${$("rail-list").clientWidth}`);
    const toast = () => $("toast").textContent!;
    const answers = () => [...document.querySelectorAll<HTMLElement>("#rail .k-answers button")];
    const mine = () => answers().filter((b) => b.ariaPressed === "true").map((b) => b.textContent).join();
    check("it can be answered beside the email, once", answers().map((b) => b.textContent).join() === "Yes,Maybe,No" && mine() === "" && document.querySelector("#rail .k-invited p")!.textContent!.startsWith("You "), document.querySelector("#rail .k-invited")?.textContent ?? "no answers");
    const dayOf = $("day");
    const invitedTo = () => dayOf.querySelector<HTMLElement>(".is-asked");
    console.log(`invitation answerable after ${answerable} ms`);
    check(`an invitation can be answered within 2 s`, answerable < 2000, `${answerable} ms`);
    check("and its day is beside it, with the event marked", !!dayOf.getClientRects().length && !!invitedTo()?.textContent!.includes("Site visit") && !dayOf.querySelector(".day-asked") && dayOf.querySelectorAll(".k-answers button").length === 3 && $("day-title").textContent!.endsWith(` ${new Date(Date.now() + 864e5).getDate()}`), dayOf.innerText.slice(0, 200));
    await picture("event");
    await at(answers()[1]);
    await wait(150);
    check("answering asks whether to send it", $<HTMLDialogElement>("menu").open && $("menu-list").textContent!.includes("Send answer") && $("menu-list").textContent!.includes("Don't send"), $("menu-list").textContent ?? "");
    await type("\u001b", 53);
    await wait(100);
    check("Escape answers nothing", mine() === "");
    await at(answers()[1]);
    await wait(150);
    await at([...$("menu-list").children].find((i) => i.textContent!.includes("Don't send")) as HTMLElement);
    await wait(300);
    check("your answer is marked", mine() === "Maybe" && toast().startsWith("Answered maybe"), `${mine()} ${toast()}`);
    await picture("event-answered");
    await type("z", 6);
    await wait(300);
    check("Z takes it back", mine() === "", toast());
    await type("k", 40, "cmd");
    const marked = () => [...$("menu-list").querySelectorAll("[role=option]")].findIndex((li) => li.ariaSelected === "true");
    const steps = [marked()];
    for (const [key, code] of [["n", 45], ["n", 45], ["p", 35]] as const) {
      await type(key, code, "ctrl");
      steps.push(marked());
    }
    check("Ctrl+N and Ctrl+P move in the command menu, and type nothing", steps.join() === "0,1,2,1" && !$<HTMLInputElement>("menu-search").value, `${steps} ${$<HTMLInputElement>("menu-search").value}`);
    await typeInMenu("make an event");
    await type("\r", 36);
    await wait(500);
    const offered = () => [...document.querySelectorAll<HTMLElement>("#event-suggested button")];
    check("an email can become an event", !$("cal-form").hidden && $<HTMLInputElement>("event-title").value === "Site visit and handover" && offered().length > 2 && !document.querySelector("#cal-form .k-person"), `${$<HTMLInputElement>("event-title").value}, ${offered().map((b) => b.textContent)}`);
    await picture("event-from-email");
    await at(offered()[0]);
    await wait(100);
    check("its people become guests only if you say so", document.querySelectorAll("#cal-form .k-person").length === 1, String(document.querySelectorAll("#cal-form .k-person").length));
    const shape = $("cal-form").getBoundingClientRect();
    check("the form is over the email, without going to the calendar", !("calendar" in document.body.dataset) && page() === "conversation" && shape.left >= 0 && shape.right <= innerWidth && shape.top >= 0 && shape.bottom <= innerHeight, `${shape.left} ${shape.top} ${shape.right} ${shape.bottom}`);
    await at($("event-meet"));
    check("it can have a Google Meet link", $<HTMLInputElement>("event-meet").checked && $("event-video").offsetHeight < 40 && !bordered(document).length, `${$("event-video").offsetHeight} ${bordered(document).join()}`);
    await picture("event-meet");
    const eventDay = $<HTMLInputElement>("event-day").value;
    await at($("event-save"));
    await wait(150);
    await at([...$("menu-list").children].find((i) => i.textContent!.includes("Don't send")) as HTMLElement);
    await wait(400);
    check("saving stays in the email", $("cal-form").hidden && !("calendar" in document.body.dataset) && page() === "conversation" && toast().includes("Meet link"), toast());
    const [saved] = (await invoke<{ id: number; key: string; title: string }[]>("agenda", { from: eventDay, to: eventDay })).filter((e) => e.title === "Site visit and handover");
    check("the event asks Google for the link", (await invoke<{ meet: boolean | null }>("event_form", { id: saved.id, key: saved.key })).meet === true);
    await type("g", 5);
    await type("c", 8);
    await type("t", 17);
    await wait(400);
    const made = () => [...document.querySelectorAll<HTMLElement>("#cal-body [data-event]")].find((b) => b.textContent!.includes("Site visit and handover"));
    check("it is on the calendar", !!made(), toast());
    made()?.scrollIntoView({ block: "center" });
    await wait(100);
    if (made()) await at(made()!);
    await wait(300);
    await picture("event-with-email");
    const from = document.querySelector<HTMLElement>("#cal-card .cal-from-email");
    check("and leads back to the email", from?.textContent === "Site visit and handover", from?.textContent ?? "no link");
    if (from) await at(from);
    await wait(500);
    check("which opens it", !("calendar" in document.body.dataset) && page() === "conversation" && $("rail-count").textContent === "13", `${page()} ${$("rail-count").textContent}`);
    await type("z", 6);
    await wait(200);
    $("rail-list").scrollTop = 9999;
    await picture("meetings");
    await type("u", 32);
    await wait(200);

    await type("k", 40, "cmd");
    await typeInMenu("make an event");
    await type("\r", 36);
    await wait(500);
    const over = $("cal-form").getBoundingClientRect();
    check("from the list, the form opens over the list", !$("cal-form").hidden && page() === "list" && !("calendar" in document.body.dataset) && over.left >= 0 && over.right <= innerWidth && over.top >= 0 && over.bottom <= innerHeight, `${page()} ${over.left} ${over.top} ${over.right} ${over.bottom}`);
    await picture("event-from-list");
    await type("\u001b", 53);
    await wait(150);
    await type("\uf701", 125);
    await type("\r", 36);
    await wait(200);
    check("and dropping it goes back to the list", $("cal-form").hidden && page() === "list" && document.activeElement === list, document.activeElement?.id ?? "");

    // Today, beside the inbox
    const agenda = $("agenda");
    const popup = $("cal-card");
    const todays = (name: string) => [...agenda.querySelectorAll<HTMLElement>(".agenda-row")].find((r) => r.textContent!.includes(name));
    const [day, next] = [0, 1].map((n) => new Date(Date.now() + n * 864e5).toLocaleDateString("sv"));
    const { id: mineToo } = (await invoke<{ id: number; yours: boolean }[]>("calendars")).find((c) => c.yours)!;
    await invoke("add_event", { fields: { calendar: mineToo, title: "All-day call", start: day, end: next, place: "https://meet.google.com/abc-defg-hij" }, notify: false, email: null });
    for (let i = 0; i < 20 && !todays("All-day call"); i++) await wait(100);
    const beside = agenda.getBoundingClientRect();
    check("today's agenda is beside the inbox, with a way to join", !!todays("All-day call")?.querySelector(".k-join") && list.getBoundingClientRect().right <= beside.left && Math.abs(beside.right - innerWidth) < 1, agenda.textContent ?? "");
    check("no borders in the agenda", !bordered(document).length, bordered(document).join());
    const kept = document.querySelectorAll("#list li[data-id]").length;
    await at(todays("All-day call")!.querySelector(".agenda-event")!);
    await wait(300);
    const box = popup.getBoundingClientRect();
    check("a click opens the same card as on the calendar", !popup.hidden && popup.querySelector("h2")!.textContent === "All-day call" && !!popup.querySelector(".k-join") && box.right <= innerWidth && box.left >= 0 && box.bottom <= innerHeight, `${popup.hidden} ${popup.textContent}`);
    await picture("agenda");
    await type("\u001b", 53);
    await wait(100);
    check("Escape closes the card and stays in the inbox", popup.hidden && page() !== "conversation");
    await at(todays("All-day call")!.querySelector(".agenda-event")!);
    await wait(300);
    await at(popup.querySelector<HTMLElement>("[title=Duplicate]")!);
    await wait(400);
    check("Duplicate there opens the form over the inbox", !$("cal-form").hidden && !("calendar" in document.body.dataset) && $<HTMLInputElement>("event-title").value === "All-day call" && $<HTMLInputElement>("event-whole").checked && $<HTMLInputElement>("event-day").value === day, `${$<HTMLInputElement>("event-title").value} ${$<HTMLInputElement>("event-day").value}`);
    await type("\u001b", 53);
    await wait(150);
    await type("\uf701", 125);
    await type("\r", 36);
    await wait(200);
    await at(todays("All-day call")!.querySelector(".agenda-event")!);
    await wait(300);
    await type("#", 20, "shift");
    for (let i = 0; i < 20 && todays("All-day call"); i++) await wait(100);
    check("# in the card deletes the event and no email", !todays("All-day call") && popup.hidden && document.querySelectorAll("#list li[data-id]").length === kept, toast());

    // Planning the rest of today, once the other meetings are over. Those in the evening would leave no time for it.
    for (const e of await invoke<{ id: number; key: string; title: string }[]>("agenda", { from: day, to: day }))
      if (["Dinner with Farid", "Night train"].includes(e.title)) await invoke("delete_event", { id: e.id, key: e.key, which: "one", notify: false });
    const ends = (await invoke<{ start: string; end: string }[]>("busy_times", { from: day, to: day })).filter((t) => t.start.length > 10).map((t) => (t.end.slice(0, 10) > day ? 1440 : Number(t.end.slice(11, 13)) * 60 + Number(t.end.slice(14, 16))));
    const minutes = Math.ceil(Math.max(new Date().getHours() * 60 + new Date().getMinutes(), ...ends) / 15) * 15;
    const clockAt = (after: number) => `${day}T${String(Math.floor((minutes + after) / 60)).padStart(2, "0")}:${String((minutes + after) % 60).padStart(2, "0")}`;
    if (minutes + 200 >= 1440) notes.push("too late in the day to check planning it");
    else {
      const plan = $("agenda-plan");
      const until = async (done: () => boolean) => {
        for (let i = 0; i < 30 && !done(); i++) await wait(100);
        return done();
      };
      const add = (title: string, from: number, to: number) => invoke("add_event", { fields: { calendar: mineToo, title, start: clockAt(from), end: clockAt(to) }, notify: false, email: null });
      const slots = () => [...plan.querySelectorAll<HTMLElement>(".plan-free")];
      const blocks = () => [...plan.querySelectorAll<HTMLElement>(".agenda-event")];
      const button = (row?: Element | null) => row?.querySelector<HTMLElement>(".plan-act");
      await add("Plan first", 30, 45);
      await add("Plan last", 180, 195);
      check("the plan has the free time between meetings, with a way to block it", await until(() => slots().at(-1)?.querySelector("span")?.textContent === "2 h 15 min free") && plan.textContent!.includes("First meeting") && plan.textContent!.includes("Last one ends"), plan.innerText);
      await picture("plan");
      const before = slots().length;
      await at(button(slots().at(-1))!);
      check("the first time, Kite asks which calendar", (await until(() => $<HTMLDialogElement>("menu").open)) && $("menu-list").children.length === 2, $("menu-list").textContent ?? "");
      await type("\r", 36);
      check("blocking takes it out of the free time", (await until(() => blocks().length === 1)) && slots().length === before - 1 && !button(blocks()[0].parentElement) && !!todays("Blocked time"), plan.innerText);
      await add("Surprise", 75, 105);
      check("a meeting in it shows as a conflict", (await until(() => !!button(blocks()[0]?.parentElement))) && blocks()[0].textContent!.includes("Overlaps Surprise"), plan.innerText);
      await picture("plan-conflict");
      await at(button(blocks()[0].parentElement)!);
      check("Adjust offers ways around it", (await until(() => $<HTMLDialogElement>("menu").open)) && $("menu-list").textContent!.startsWith("Split it") && $("menu-list").textContent!.includes("Remove it"), $("menu-list").textContent ?? "");
      await picture("plan-adjust");
      await type("\r", 36);
      check("splitting it settles the conflict", (await until(() => blocks().length === 2)) && !blocks().some((b) => button(b.parentElement)) && toast().includes("instead"), plan.innerText);
      await picture("plan-split");
      await type("z", 6);
      check("and one Z puts it back", (await until(() => blocks().length === 1)) && blocks()[0].textContent!.includes("Overlaps Surprise"), plan.innerText);
      check("nothing in the plan is cut off", plan.scrollWidth <= plan.clientWidth && !bordered(document).length, `${plan.scrollWidth} in ${plan.clientWidth}`);
      await type("A", 0, "shift");
      for (let i = 0; i < 20 && !plan.contains(document.activeElement); i++) await type("j", 38);
      check("J reaches the plan too", plan.contains(document.activeElement), document.activeElement?.className ?? "");
      await type("\u001b", 53);
      for (let i = 0; i < 4; i++) await type("z", 6);
      check("undo clears the plan again", await until(() => !blocks().length && !plan.textContent!.includes("Surprise") && !todays("Plan last")), plan.innerText);
    }
  };
  const first = row();
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const second = list.querySelector<HTMLElement>(`li[data-id="${first}"] ~ li[data-id]`)!;
  let left = "";
  const leaves = new MutationObserver((all) => {
    const layer = all.flatMap((m) => [...m.addedNodes]).find((n): n is HTMLElement => n instanceof HTMLElement && n.className === "k-leaving");
    if (layer) left = `${layer.children.length} leaves, ${layer.querySelectorAll("[data-id]").length} rows, next moves: ${second.getAnimations().length > 0}`;
  });
  leaves.observe(document.body, { childList: true, subtree: true });
  await type("e", 14);
  check("E archives and moves on", row() !== first && !list.querySelector(`li[data-id="${first}"]`));
  await wait(400);
  check("the archived row slides away and the next one comes up", still ? !left : left === "1 leaves, 0 rows, next moves: true", left);
  check("and then nothing is left of that", !document.querySelector(".k-leaving") && !second.getAnimations().length);
  leaves.disconnect();
  if (wanted && !still) {
    // Halfway, held still.
    let layer: HTMLElement | undefined;
    const hold = new MutationObserver(() => {
      const found = document.querySelector<HTMLElement>(".k-leaving");
      if (!found && !layer) return;
      if (!layer) for (const a of document.getAnimations()) {
        a.pause();
        a.currentTime = 90;
      }
      layer ??= found!;
      if (!found) $("inbox").append(layer);
    });
    hold.observe(document.body, { childList: true, subtree: true });
    await type("j", 38);
    await type("j", 38);
    await type("e", 14);
    await wait(300);
    await picture("archiving");
    hold.disconnect();
    layer?.remove();
    for (const a of document.getAnimations()) a.cancel();
    await type("z", 6);
    await type("k", 40);
    await type("k", 40);
  }
  await type("z", 6);
  check("Z brings it back", !!list.querySelector(`li[data-id="${first}"]`));
  await type("x", 7);
  await type("j", 38);
  await type("x", 7);
  check("X selects several", list.querySelectorAll('li[aria-checked="true"]').length === 2);
  await type("s", 1);
  check("S stars them all", list.querySelectorAll(".k-star").length === 2);
  await type("z", 6);
  check("undo covers them all", list.querySelectorAll(".k-star").length === 0);

  // Selecting with Shift.
  const chosen = () => list.querySelectorAll('li[aria-checked="true"]').length;
  const listed = (id: string | undefined) => !!list.querySelector(`li[data-id="${id}"]`);
  const rowsNow = () => [...list.querySelectorAll<HTMLElement>("li[data-id]")];
  const clickRow = async (index: number, shift: boolean) => {
    const box = rowsNow()[index].getBoundingClientRect();
    await invoke("selftest_click", { x: box.left + 200, y: box.top + box.height / 2, shift });
    await wait(200);
  };
  await type("\uf700", 126, "cmd");
  await type("J", 38, "shift");
  await type("J", 38, "shift");
  await type("\uf701", 125, "shift");
  const four = chosen();
  await type("K", 40, "shift");
  check("Shift with J, K and arrows selects, and coming back lets go", four === 4 && chosen() === 3 && selected() === 2, `${four}, ${chosen()}, at ${selected()}`);
  await clickRow(5, true);
  const six = chosen();
  await clickRow(1, true);
  check("Shift+click selects up to there without opening it", six === 6 && chosen() === 2 && page() === "list", `${six}, ${chosen()}, ${page()}`);
  await picture("selected");
  await type("s", 1);
  check("an action applies to everything selected", list.querySelectorAll(".k-star").length === 2 && !chosen());
  await type("z", 6);
  await type("\uf701", 125, "shift");
  const archived = rowsNow().filter((r) => r.ariaChecked === "true").map((r) => r.dataset.id);
  await type("e", 14);
  check("and archives them together", archived.length === 2 && archived.every((id) => !listed(id)), archived.join());
  await type("z", 6);
  check("and one undo brings them back", archived.every((id) => listed(id)));
  await type("\u001b", 53);

  // Looks at every frame while conversations change.
  let watching = true;
  let stale = 0;
  let opened = 0;
  /** The subject each email page was first seen with. */
  const pages = new WeakMap<Document, string>();
  const look = () => {
    const subject = $("subject").textContent;
    const wanted = list.querySelector('li[aria-selected="true"] .k-msg-sub')?.firstChild?.textContent;
    const page = reader.contentDocument;
    if (page && document.body.dataset.screen === "conversation" && getComputedStyle(reader).opacity === "1") {
      if (!pages.has(page)) pages.set(page, wanted ?? "");
      subject === wanted && pages.get(page) === wanted ? opened++ : stale++;
    }
    if (watching) requestAnimationFrame(look);
  };
  await type("\r", 36);
  requestAnimationFrame(look);
  check("Enter opens the conversation", document.activeElement === reader);
  for (const [key, code] of [["j", 38], ["j", 38], ["k", 40], ["k", 40]] as const) await type(key, code);
  watching = false;
  check("the last conversation never shows while the next one loads", stale === 0 && opened > 20 && document.activeElement === reader, `${stale} frames of the wrong one, ${opened} of the right one`);
  const open = () => reader.contentDocument!.querySelectorAll("details.k-card[open]").length;
  check("every email starts open", open() === 3, `${open()} open`);
  await type(":", 41, "shift");
  check(": collapses every email", open() === 0, `${open()} open`);
  await type(";", 41);
  check("; expands every email", open() === 3, `${open()} open`);
  await type("\t", 48);
  check("Tab moves between links inside the email", !!reader.contentDocument!.querySelector(".kite-link") && document.activeElement === reader);
  await type("f", 3, "cmd");
  check("Cmd+F searches the conversation too", document.activeElement === $("find"));
  await type("\u001b", 53);

  // Every email being written has a window of its own.
  interface Page { focus: string; front: boolean; title: string; text: string; html: string; to: string; cc: string; bcc: string; chosen: number; below: number; commands: string[]; subject: string; message: string; offered: string[]; menu: string; asks: boolean; selected: string; tidy: boolean; borders: string[]; }
  const windows = () => invoke<string[]>("selftest_windows");
  const lastOpened = async () => (await windows()).at(-1);
  const inPage = async <T>(script: string): Promise<T> => {
    // It answers nothing until its page is there.
    for (let i = 0; ; i++) {
      const label = await lastOpened();
      const said = label && (await invoke<string | null>("selftest_ask", { label, script: `(() => { const $ = (id) => document.getElementById(id); if ($("compose").hidden) return; ${script}; return null })()` }));
      if (said) return JSON.parse(said);
      if (!label || i === 40) return JSON.parse("null");
      await wait(50);
    }
  };
  const see = async () =>
    (await inPage<Page | null>(`
      const line = (id) => [...$(id).parentElement.querySelectorAll(".k-person")].map((p) => p.title).concat($(id).value || []).join(", ");
      const editor = $("editor"), menu = $("menu"), form = $("compose").getBoundingClientRect(), send = $("send").getBoundingClientRect();
      return { focus: document.activeElement.id, front: document.hasFocus(), title: document.title, text: editor.textContent, html: editor.innerHTML, to: line("to"), cc: line("cc"), bcc: line("bcc"), chosen: document.querySelectorAll('.k-person[aria-pressed="true"]').length,
        below: $("below").open ? $("below-page").clientHeight : 0, commands: menu.open ? [...$("menu-list").querySelectorAll(".k-pal-item > :first-child")].map((s) => s.textContent) : [],
        subject: $("draft-subject").value, message: $("draft-message").textContent, offered: $("suggestions").hidden ? [] : [...$("suggestions").children].map((li) => li.firstChild.textContent),
        menu: menu.open ? $("menu-search").placeholder : "", asks: $("confirm").open, selected: String(getSelection()),
        tidy: form.top >= $("grip").getBoundingClientRect().bottom && send.height > 0 && send.bottom <= innerHeight && editor.clientHeight > 100, borders: (${bordered})(document) };`)) ??
    ({ focus: "no window", text: "", html: "", to: "", cc: "", bcc: "", chosen: 0, below: 0, commands: [], subject: "", message: "", offered: [], menu: "", selected: "", title: "", borders: [] } as unknown as Page);
  /** Types in the lastOpened of those windows. */
  const pen = async (key: string, code: number, mods = "") => {
    await paused;
    stage = `typing ${mods}${key} in an email`;
    void invoke("selftest_note", { stage });
    const label = await lastOpened();
    for (let i = 0; !(await see()).front; i++) {
      if (i === 0) lost++;
      if (i === 30) throw new Error("the window with the email never got the focus");
      await invoke("selftest_focus", { label });
      await wait(100);
    }
    await invoke("selftest_key", { key, code, mods, label });
    await wait(250);
  };
  const pictureOf = async (name: string) => {
    if (!wanted) return;
    const label = await lastOpened();
    for (const dark of [false, true]) {
      await invoke("selftest_theme", { dark, label });
      await wait(400);
      await invoke("selftest_preview", { name: `${name}-${dark ? "dark" : "light"}`, label });
    }
    await invoke("selftest_theme", { dark: false, label });
  };
  const allClosed = async () => {
    for (let i = 0; (await windows()).length && i < 20; i++) await wait(50);
    return !(await windows()).length;
  };

  const reading = row();
  // The size of text in emails
  const firstMail = () => reader.contentDocument!.querySelector<HTMLElement>(".kite-mail")!;
  const nameHeight = () => reader.contentDocument!.querySelector(".k-card-who b")!.getBoundingClientRect().height;
  const tall = () => firstMail().closest<HTMLElement>(".k-card")!.offsetHeight;
  const [wasTall, name] = [tall(), nameHeight()];
  const zoomOf = () => getComputedStyle(firstMail()).zoom;
  await type("+", 24, "cmd shift");
  await type("+", 24, "cmd shift");
  const big = [zoomOf(), $("toast").textContent];
  check("Cmd+Shift+= makes the text of emails bigger, and nothing else", big[0] === "1.3" && big[1]!.includes("130%") && tall() > wasTall && nameHeight() === name, `${big}, ${wasTall} to ${tall()}, ${name} to ${nameHeight()}`);
  await picture("text-bigger");
  await type("_", 27, "cmd shift");
  check("Cmd+Shift+- makes it smaller", zoomOf() === "1.15", zoomOf());
  $("do-size").click();
  await wait(200);
  check("the button offers every size", $("menu-list").textContent!.includes("85%") && $("menu-list").textContent!.includes("115%✓") && $("menu-list").textContent!.includes("200%"), $("menu-list").textContent ?? "");
  await type("\u001b", 53);
  await type(")", 29, "cmd shift");
  check("Cmd+Shift+0 is back to normal", zoomOf() === "1" && localStorage.getItem("mail-size") === "1", zoomOf());
  // Checking for AI. The sample mailbox makes up the answers.
  const ai = $("ai");
  const result = () => $("ai-result").innerText;
  const keyWindow = $<HTMLDialogElement>("pangram");
  const giveKey = async (key: string) => {
    $<HTMLInputElement>("pangram-key").value = key;
    $("pangram-save").click();
    await wait(400);
  };
  check("the sidebar offers to check an email for AI", !!ai.getClientRects().length && $("ai-what").textContent === "Check for AI" && $("rail").scrollWidth <= $("rail").clientWidth, $("ai-what").textContent ?? "");
  const atBottom = () => $("rail").classList.contains("is-bare") && Math.abs(ai.getBoundingClientRect().bottom - $("rail").getBoundingClientRect().bottom) < 1;
  check("at the bottom, also when the sidebar is otherwise empty", atBottom(), `${ai.getBoundingClientRect().bottom} of ${$("rail").getBoundingClientRect().bottom}`);
  $("ai-check").click();
  await wait(400);
  check("without a key, it asks for one", keyWindow.open && document.activeElement?.id === "pangram-key" && $("pangram-remove").hidden && keyWindow.querySelectorAll("a").length === 2, result());
  await picture("ai-key");
  await giveKey("wrong");
  check("a key that doesn't work is explained, and stays open", keyWindow.open && $("pangram-message").textContent!.includes("didn't accept your API key"), $("pangram-message").textContent ?? "");
  await giveKey("empty");
  await wait(300);
  check("running out of credits is explained, with a way to add some", !keyWindow.open && result().includes("run out of credits") && result().includes("Add credits"), result());
  await picture("ai-credits");
  await invoke("set_pangram_key", { key: "good" });
  $("ai-check").click();
  await wait(400);
  check("the answer says how much AI wrote", result().includes("AI Assisted") && /AI\s+25%\s+AI-assisted\s+35%\s+Human\s+40%/.test(result()) && / words of this email/.test(result()), result());
  check("and the answer appears above the button, which stays there", atBottom() && $("ai-result").getBoundingClientRect().bottom <= $("ai-check").getBoundingClientRect().top);
  await picture("ai-check");
  // Words you selected, from the middle of one paragraph on.
  const passage = reader.contentDocument!.querySelector<HTMLElement>(".kite-mail")!;
  const words = reader.contentDocument!.createRange();
  words.selectNodeContents(passage);
  const held = reader.contentDocument!.getSelection()!;
  held.removeAllRanges();
  held.addRange(words);
  const bare = (text: string) => text.replace(/\s/g, "").slice(0, 40);
  const passageText = bare(String(held));
  await wait(400);
  const offers = $("ai-what").textContent;
  $("ai-check").click();
  await wait(400);
  check("with words selected, it checks only those", offers === "Check selected text" && result().includes("you selected"), `${offers}: ${result()}`);
  await invoke("set_pangram_key", { key: null });
  await type("r", 15);
  let mail = await see();
  const quotedFirst = mail.html.startsWith("<blockquote") && passageText.length > 5 && bare(mail.text) === passageText;
  check("words you selected are quoted in the answer", quotedFirst && mail.focus === "editor", `${passageText} / ${mail.html.slice(0, 300)}`);
  await pen("j", 38);
  mail = await see();
  check("and you write below them", /<\/blockquote><div>j/.test(mail.html), mail.html.slice(-200));
  // The formatting bar
  const barButton = (name: string) => `document.querySelector('#format [data-format="${name}"]')`;
  const pressBar = async (name: string) => {
    const [x, y] = await inPage<[number, number]>(`const r = ${barButton(name)}.getBoundingClientRect(); return [r.left + 12, r.top + r.height / 2];`);
    await invoke("selftest_click", { x, y, label: await lastOpened() });
    await wait(300);
  };
  const on = (name: string) => inPage<string>(`return ${barButton(name)}.ariaPressed;`);
  const barFits = await inPage<boolean>(`const all = [...document.querySelectorAll("#format button")]; return all.length === 13 && new Set(all.map((b) => b.offsetTop)).size === 1 && all.every((b) => getComputedStyle(b.firstElementChild).maskImage !== "none" || getComputedStyle(b.firstElementChild).webkitMaskImage !== "none");`);
  check("the formatting bar fits on one line, with its icons", barFits);
  await pressBar("bold");
  await pen("k", 40);
  mail = await see();
  check("its buttons keep the cursor in the text, and show what is on", mail.focus === "editor" && /<b>k<\/b>/.test(mail.html) && (await on("bold")) === "true", mail.html.slice(-200));
  await pressBar("bold");
  await pen("l", 37);
  check("once more turns it off", /<b>k<\/b>l/.test((await see()).html) && (await on("bold")) === "false", (await see()).html.slice(-200));
  await pressBar("insertUnorderedList");
  check("it makes lists", /<ul>.*l/.test((await see()).html) && (await on("insertUnorderedList")) === "true", (await see()).html.slice(-200));
  await pressBar("insertUnorderedList");
  await pressBar("quote");
  const made = [(await see()).html.match(/<blockquote/g)?.length, await on("quote")].join();
  await pressBar("quote");
  check("the quote button makes a quote, and takes it out again", made === "2,true" && (await see()).html.match(/<blockquote/g)?.length === 1 && (await on("quote")) === "false", `${made} ${(await see()).html.slice(-200)}`);
  await pen("a", 0, "cmd");
  await pressBar("size");
  await pen("h", 4);
  await pen("\r", 36);
  await wait(300);
  check("text can be huge", /<font size="6">/.test((await see()).html), (await see()).html.slice(0, 300));
  await pictureOf("reply-selected");
  await pen("z", 6, "cmd");
  check("Cmd+Z takes formatting back", !/<font size="6">/.test((await see()).html), (await see()).html.slice(0, 300));
  await pen("a", 0, "cmd");
  await pressBar("removeFormat");
  check("and the last button removes it", !/<b>/.test((await see()).html), (await see()).html.slice(-200));
  await pen("<", 43, "cmd+shift");
  await allClosed();
  held.removeAllRanges();
  await invoke("selftest_focus");
  await wait(300);
  await type("r", 15);
  mail = await see();
  check("without a selection, an answer starts empty", !mail.text, mail.html);
  check("R answers the sender in a window of its own", (await windows()).length === 1 && mail.front && mail.focus === "editor" && mail.to.includes("@team.example"), JSON.stringify(mail));
  check("the email stays in view beside it", ...laidOut("toolbar", "about", "reader"));
  check("its title is the subject", mail.title.length > 0 && mail.title === mail.subject, mail.title);
  check("everything fits in it, without borders", mail.tidy && !mail.borders.length, mail.borders.join("; "));
  const [reachable, x] = (await invoke<[boolean, number] | null>("selftest_reachable", { label: await lastOpened() })) ?? [false, 0];
  check("macOS can switch to it with Cmd+`", reachable);
  notes.push(`the main window starts at ${(await invoke<[boolean, number]>("selftest_reachable", { label: "main" }))[1]}, the reply at ${x}, the screen ends at ${screen.width}`);
  await pictureOf("reply");
  await pen("j", 38);
  await pen("b", 11, "cmd");
  await pen("k", 40);
  mail = await see();
  check("letters typed in an email are text, and Cmd+B is bold", mail.text === "jk" && /<b>k<\/b>|font-weight/.test(mail.html) && row() === reading, mail.html);
  await invoke("selftest_focus");
  await type("j", 38);
  const moved = row() !== reading;
  await type("k", 40);
  check("J and K still move in the main window while a reply is open", moved && row() === reading);
  await invoke("selftest_focus", { label: await lastOpened() });
  await wait(200);
  mail = await see();
  check("going back to the reply finds it as it was", mail.front && mail.focus === "editor" && mail.text === "jk", JSON.stringify(mail));
  await pen("k", 40, "cmd");
  mail = await see();
  check("Cmd+K opens the commands of the email", ["Send", "Send instantly", "Send and mark done", "Send later", "Remove external contacts", "Expand quoted text and signature"].every((c) => mail.commands.includes(c)), mail.commands.join("; "));
  await pictureOf("compose-menu");
  const chooseCommand = async (text: string) => {
    await inPage(`$("menu-search").value = ${JSON.stringify(text)}; $("menu-search").dispatchEvent(new Event("input"));`);
    await pen("\r", 36);
    await wait(400);
  };
  await chooseCommand("expand quoted");
  mail = await see();
  check("it shows the quoted text at its full height, with Send in sight", mail.below > 40 && mail.tidy && mail.focus === "editor", `${mail.below} high, ${mail.focus}`);
  await pictureOf("compose-quoted");
  await pen("l", 37);
  await pen("\u007f", 51);
  check("and the cursor stays where it was", (await see()).text === "jk", (await see()).text);
  await pen("K", 40, "cmd+shift");
  check("Cmd+Shift+K adds a link", (await see()).menu.includes("web address"));
  await pen("\u001b", 53);
  const placeOf = (what: string) => inPage<[number, number]>(`const r = (${what}).getBoundingClientRect(); return [r.left + 20, r.top + r.height / 2];`);
  const someone = (await see()).to;
  const drag = async (from: string, to: string) => {
    await paused;
    await invoke("selftest_drag", { from: await placeOf(from), to: await placeOf(to), label: await lastOpened() });
    await wait(300);
  };
  await drag('$("to").parentElement.querySelector(".k-person")', '$("bcc")');
  mail = await see();
  check("a person can be dragged from To to Bcc", !mail.to && mail.bcc === someone && mail.chosen === 1, JSON.stringify([mail.to, mail.bcc, mail.chosen]));
  await pictureOf("compose-people");
  await pen("\u007f", 51);
  const wasGone = !(await see()).bcc;
  await pen("z", 6, "cmd");
  check("Backspace removes them and Cmd+Z brings them back", wasGone && (await see()).bcc === someone, (await see()).bcc);
  await drag('$("bcc").parentElement.querySelector(".k-person")', '$("to")');
  await inPage(`$("editor").focus();`);
  await pen("k", 40, "cmd");
  await chooseCommand("insert free");
  await wait(400);
  type Free = { open: boolean; days: number; busy: number; text: string; focus: string };
  const free = async () => (await inPage<Free | null>(`return JSON.stringify({ open: $("free").open, days: document.querySelectorAll(".free-day").length, busy: document.querySelectorAll(".free-cell.is-busy").length, text: $("free-text").textContent, focus: document.activeElement.id })`.replace("JSON.stringify(", "(")))!;
  let week = await free();
  check("free times show your week", week.open && week.days === 7 && week.busy > 3 && week.focus === "free-grid", JSON.stringify(week));
  await pictureOf("free-times");
  await pen("j", 38);
  await pen(" ", 49);
  await pen("\uf700", 126, "shift");
  week = await free();
  check("Space and Shift with an arrow choose half hours", /: 8:30 – 9:30 AM\nTimes are in /.test(week.text), JSON.stringify(week));
  const offered = week.text.split("\n");
  const wrote = (await see()).text;
  await pen("\r", 36);
  await wait(150);
  mail = await see();
  check("Enter puts them in the email as text", mail.focus === "editor" && offered.every((line) => mail.text.includes(line)), mail.text);
  await pen("z", 6, "cmd");
  check("and Cmd+Z takes them out", (await see()).text === wrote, (await see()).text);
  await pen("k", 40, "cmd");
  await chooseCommand("remove external");
  mail = await see();
  check("external contacts are removed, with Undo", !mail.to && mail.message.startsWith("Removed ") && mail.message.endsWith("Undo"), `${mail.to}; ${mail.message}`);
  await inPage(`$("draft-message").querySelector("button").click(); $("editor").focus();`);
  await wait(200);
  check("Undo puts them back", (await see()).to === someone, (await see()).to);
  await pen("\r", 36, "cmd");
  await wait(200);
  check("Cmd+Enter sends, with time to undo", (await allClosed()) && document.hasFocus() && say().startsWith("Sending in ") && undoable());
  await type("z", 6);
  await wait(400);
  check("Z stops the send and reopens the email", (await see()).text === "jk");

  // The real clipboard is yours, so these events are made up. The pictures are real.
  const give = (kind: "paste" | "drop", target: string) => inPage(`
    const canvas = document.createElement("canvas"); [canvas.width, canvas.height] = [900, 300];
    const c = canvas.getContext("2d"); c.fillStyle = "#1f5fd0"; c.fillRect(0, 0, 900, 300); c.fillStyle = "#fbf0c9"; c.fillRect(60, 60, 300, 180);
    canvas.toBlob((blob) => {
      const data = new DataTransfer(); data.items.add(new File([blob], "${kind}.png", { type: "image/png" }));
      const e = $("${target}"), box = e.getBoundingClientRect(), at = { bubbles: true, cancelable: true, clientX: box.left + 5, clientY: box.top + 20 };
      if ("${kind}" === "paste") e.dispatchEvent(new ClipboardEvent("paste", { ...at, clipboardData: data }));
      else for (const name of ["dragover", "drop"]) e.dispatchEvent(new DragEvent(name, { ...at, dataTransfer: data }));
    });`);
  interface Pictures { shown: number[][]; files: string; }
  const pictures = async () => (await inPage<Pictures | null>(`return { shown: [...$("editor").querySelectorAll("img")].map((i) => [i.naturalWidth, i.clientWidth]), files: $("draft-files").textContent };`)) ?? { shown: [], files: "" };
  await give("paste", "editor");
  await wait(700);
  let art = await pictures();
  check("a pasted picture shows in the text", art.shown.length === 1 && art.shown[0][0] === 900 && art.shown[0][1] > 300 && !art.files, JSON.stringify(art));
  await give("drop", "editor");
  await wait(700);
  await give("drop", "draft-subject");
  await wait(700);
  art = await pictures();
  check("one dropped on the text does too, and one dropped on the subject is attached", art.shown.length === 2 && art.shown.every(([w]) => w === 900) && art.files.startsWith("drop.png"), JSON.stringify(art));
  await pictureOf("compose-pictures");
  await pen("\r", 36, "cmd");
  await wait(300);
  const kept = (await invoke<{ state: string; content: { html: string; files: { contentId: string | null }[] } }[]>("drafts", { account: null })).find((d) => d.state === "queued")!.content;
  check("they are sent the way emails carry pictures", kept.files.length === 3 && kept.files.filter((f) => f.contentId && kept.html.includes(`src="cid:${f.contentId}"`)).length === 2 && !kept.html.includes("kite-image"), kept.html);
  await type("z", 6);
  await wait(700);
  art = await pictures();
  check("and are still there when you go back to the email", art.shown.length === 2 && art.shown.every(([w]) => w === 900) && art.files.startsWith("drop.png"), JSON.stringify(art));
  await pen("<", 43, "cmd+shift");
  check("Cmd+Shift+, discards", (await allClosed()) && say().includes("discarded"));

  // Twice, because keys pressed in an email take another way in.
  for (const from of ["the list", "an email"]) {
    const inEmail = page() === "conversation";
    if (inEmail !== (from === "an email")) await type(inEmail ? "u" : "\r", inEmail ? 32 : 36);
    await wait(300);
    await type("r", 15);
    await pen("j", 38);
    await pen("\r", 36, "cmd");
    await wait(200);
    const counting = say();
    await type("Z", 6, "cmd+shift");
    await wait(100);
    const after = say();
    await wait(1300);
    check(`Cmd+Shift+Z in ${from} sends without waiting`, counting.includes("Send now") && (after === "Sending…" || after.startsWith("Sample mode")) && say().startsWith("Sample mode"), `${page()}; ${counting}; ${after}; ${say()}`);
  }
  await type("Z", 6, "cmd+shift");
  check("and says when nothing is waiting", say() === "No email is waiting to be sent.", say());
  await type("r", 15);
  await pen("j", 38);
  await pen("\r", 36, "cmd");
  await wait(200);
  const waiting = async () => (await invoke<{ state: string }[]>("drafts", { account: null })).filter((d) => d.state === "queued").length;
  const before = await waiting();
  const started = performance.now();
  await invoke("selftest_send_rest");
  check("quitting sends an email that is still counting down", before === 1 && (await waiting()) === 0 && performance.now() - started < 3000, `${before} waiting, ${Math.round(performance.now() - started)} ms`);
  await wait(300);

  await type("r", 15);
  const write = async (words: string) => {
    for (const letter of words) await pen(letter, CODES[letter.toLowerCase()] ?? 0, letter === "@" || letter === "+" ? "shift" : "");
  };
  const first3 = (person: string) => nameOf(person).slice(0, 3).toLowerCase();
  const { to, cc } = await see();
  const [answered] = splitPeople(to);
  const other = (await invoke<string[]>("people", { typed: "team.example" })).find((p) => !to.includes(addressOf(p)) && first3(p) !== first3(answered))!;
  await write(`@${first3(answered)}`);
  mail = await see();
  check("@ offers people on the email first", mail.offered[0] === answered, mail.offered.join("; "));
  await pictureOf("mention");
  await pen("\r", 36);
  mail = await see();
  check("Enter names them in the text", mail.text.startsWith(`@${nameOf(answered)}`) && mail.html.includes(`href="mailto:${addressOf(answered)}"`), mail.html);
  await write(`+${first3(other)}`);
  await pen("\r", 36);
  mail = await see();
  check("+ adds someone to Cc", mail.to === to && mail.cc.includes(addressOf(other)) && mail.text.includes(`+${nameOf(other)}`), `${mail.cc}; ${mail.html}`);
  const added = mail.cc;
  await write(`+${first3(other)}`);
  await pen("\r", 36);
  mail = await see();
  check("+ never adds anyone twice", added !== cc && mail.cc === added && mail.message.includes("already"), mail.cc);

  await invoke("selftest_focus");
  await type("c", 8);
  mail = await see();
  check("C starts an empty email in another window", (await windows()).length === 2 && mail.focus === "to" && !mail.text && mail.title === "New email", JSON.stringify(mail));
  await pictureOf("compose");
  await pen("\u001b", 53);
  check("Escape drops an email you never touched", (await windows()).length === 1 && !say().includes("Saved"));
  await invoke("selftest_close", { label: await lastOpened() });
  check("closing a window saves the email in it", (await allClosed()) && say().includes("Saved in Drafts"));
  await inFront();
  for (const [key, code, title] of [["l", 37, "Add or remove"], ["v", 9, "Move to"]] as const) {
    await type(key, code);
    check(`${key.toUpperCase()} opens the label menu`, $<HTMLDialogElement>("menu").open && $<HTMLInputElement>("menu-search").placeholder.startsWith(title));
    await type("\u001b", 53);
  }
  const binned = row();
  await type("#", 20, "shift");
  check("# moves to the bin", !list.querySelector(`li[data-id="${binned}"]`) && say().includes("bin"));
  await type("z", 6);

  await type("u", 32);
  check("U goes back to the list", page() === "list" && document.activeElement === list);

  // The inbox in parts, and things that happen later.
  const tab = () => $("splits").querySelector('[aria-selected="true"]')?.textContent ?? "";
  const tabs = () => [...$("splits").querySelectorAll<HTMLElement>('[role="tab"]')].map((t) => t.firstChild!.textContent);
  const choose = async (text: string) => {
    const box = $<HTMLInputElement>("menu-search");
    box.value = text;
    box.dispatchEvent(new Event("input"));
    await type("\r", 36);
  };
  const shows = (id: string | undefined) => list.querySelector<HTMLElement>(`li[data-id="${id}"]`);
  check("the inbox opens on its first part", tabs().join() === "Primary,Other" && tab().startsWith("Primary"), tabs().join());
  const important = row();
  await type("\r", 36);
  // Straight after leaving an email, where Tab means something else.
  await invoke("selftest_key", { key: "u", code: 32, mods: "" });
  await type("\t", 48);
  check("Tab shows the next part", tab().startsWith("Other") && !!row() && !shows(important), tab());
  await type("\u0019", 48, "shift");
  check("Shift+Tab goes back", tab().startsWith("Primary") && !!shows(important), tab());
  check("the parts sit between the title and the first row", ...inOrder("place-name", "splits", "rows"));

  // Gmail's own tabs, only if you ask for them.
  const clickOn = async (element: Element) => {
    const box = element.getBoundingClientRect();
    await inFront();
    await invoke("selftest_click", { x: box.left + box.width / 2, y: box.top + box.height / 2 });
    await wait(250);
  };
  const boxes = () => [...$("gmail-tabs-list").querySelectorAll("input")];
  await clickOn($("splits").querySelector(".split-add")!);
  check("the plus after the parts offers Gmail's tabs first", $<HTMLDialogElement>("menu").open && $("menu-list").firstElementChild!.textContent!.startsWith("Gmail's tabs"), $("menu-list").textContent ?? "");
  await type("\r", 36);
  check("only Primary is on until you choose", $<HTMLDialogElement>("gmail-tabs").open && boxes().map((b) => b.value).join() === "Important,Primary,Promotions,Social,Updates,Forums" && boxes().filter((b) => b.checked).map((b) => b.value).join() === "Primary" && !bordered(document).length, bordered(document).join());
  for (const name of ["Important", "Updates"]) await clickOn(boxes().find((b) => b.value === name)!);
  if (wanted) await picture("gmail-tabs");
  await clickOn($("gmail-tabs-save"));
  for (let i = 0; i < 30 && tabs().length < 4; i++) await wait(100);
  check("the chosen ones join the parts", tabs().join() === "Important,Primary,Updates,Other" && tab().startsWith("Primary") && !!row() && !shows(important) && document.activeElement !== document.body, tabs().join());
  await type("\u0019", 48, "shift");
  check("Important is the first, and claims its emails", tab().startsWith("Important") && !!shows(important), tab());
  if (wanted) await picture("gmail-tabs-shown");
  await type("k", 40, "cmd");
  await choose("gmail categories");
  await wait(200);
  for (const box of boxes().filter((b) => b.checked && b.value !== "Primary")) await clickOn(box);
  await clickOn($("gmail-tabs-save"));
  for (let i = 0; i < 30 && tabs().length > 2; i++) await wait(100);
  // Off the list, or later checks that only pretend to point at a row would compete with the real pointer.
  await clickOn($("place-name"));
  list.focus();
  check("and can go again", tabs().join() === "Primary,Other" && !!shows(important), tabs().join());

  const snoozed = row();
  await type("b", 11);
  check("B asks when", $<HTMLDialogElement>("menu").open && $("menu-list").children.length > 3);
  await choose("tomorrow 9am");
  check("a snoozed conversation leaves the inbox", !shows(snoozed) && say().startsWith("Back tomorrow"));
  await type("g", 5);
  await type("h", 4);
  check("G then H lists it with its time", shows(snoozed)?.querySelector("time")?.textContent?.startsWith("tomorrow") ?? false, list.textContent?.slice(0, 80));
  await type("z", 6);
  await type("g", 5);
  await type("i", 34);
  check("Z ends the snooze", !!shows(snoozed));
  await type("j", 38);
  const later = row();
  const newest = Number.MAX_SAFE_INTEGER;
  await invoke("snooze", { targets: [{ thread: Number(later), newest }], until: Date.now() + 2000, what: "test" });
  await wait(4000);
  const back = list.querySelector<HTMLElement>("li[data-id]");
  check("it comes back on top by itself", back?.dataset.id === later && !!back?.querySelector("time")?.textContent?.startsWith("Back"), back?.textContent ?? "");

  await invoke("save_snippet", { id: null, name: "Meet", html: "Hi {first name}, are you free on {date}?" });
  await type("c", 8);
  await inPage(`for (const [id, value] of [["to", "Ann Lee <ann@team.example>"], ["draft-subject", "Lunch"]]) { $(id).value = value; $(id).dispatchEvent(new Event("input", { bubbles: true })); }`);
  const chooseThere = async (text: string) => {
    await inPage(`$("menu-search").value = ${JSON.stringify(text)}; $("menu-search").dispatchEvent(new Event("input"));`);
    await pen("\r", 36);
  };
  await pen("L", 37, "cmd+shift");
  await chooseThere("tomorrow");
  await wait(200);
  check("Cmd+Shift+L schedules an email", (await allClosed()) && say().startsWith("Will be sent tomorrow"));
  await type("g", 5);
  await type("d", 2);
  check("scheduled emails are listed in Drafts", !!list.textContent?.includes("Scheduled: Ann Lee"), list.textContent?.slice(0, 80));
  await type("z", 6);
  await wait(300);
  check("Z takes it back", (await see()).subject === "Lunch");
  await inPage(`$("editor").focus();`);
  await pen(";", 41);
  await chooseThere("meet");
  mail = await see();
  check("; inserts a snippet, fills in the name and selects the blank", mail.text === "Hi Ann, are you free on {date}?" && mail.selected === "{date}", `${mail.text} / ${mail.selected}`);
  await pen("\r", 36, "cmd");
  check("an unfilled blank asks before sending", (await see()).asks);
  await pen("\u001b", 53);
  await pen("<", 43, "cmd+shift");
  await type("g", 5);
  await type("i", 34);
  check("closing the window only hides it", await invoke<boolean>("selftest_close"));

  await type("k", 40, "cmd");
  const menu = $<HTMLInputElement>("menu-search");
  menu.value = "go to done";
  menu.dispatchEvent(new Event("input"));
  await type("\r", 36);
  check("the command menu runs commands", title() === "Done");
  await type("g", 5);
  await type("i", 34);
  check("G then I returns to the inbox", title() === "All inboxes");
  const target = list.querySelector<HTMLElement>("li.is-unread")!;
  target.click();
  await wait(1500);
  await type("u", 32);
  check("reading an email marks it read", !list.querySelector(`li[data-id="${target.dataset.id}"]`)!.classList.contains("is-unread"));
  list.querySelector<HTMLElement>(`li[data-id="${target.dataset.id}"]`)!.click();
  await type("U", 32, "shift");
  await wait(200);
  const isUnread = () => list.querySelector(`li[data-id="${target.dataset.id}"]`)!.classList.contains("is-unread");
  check("Shift+U marks it unread and goes back", isUnread() && page() === "list");
  await type("I", 34, "shift");
  check("Shift+I marks it read", !isUnread());
  await type("k", 40, "cmd");
  await choose("only unread");
  await wait(200);
  const unread = list.querySelectorAll("li[data-id]").length;
  check("the command menu shows only unread", unread > 0 && unread === list.querySelectorAll("li.is-unread").length, `${unread} rows`);
  $("filter").click();
  await wait(200);

  await inboxView();
  await conversationView();

  // Files from the conversation: an answer to the email with the invoice, which has three.
  const start = async (kind: string) => {
    const { messages } = await invoke<{ messages: { id: number }[] }>("thread", { id: library[0] });
    const { id } = await invoke<{ id: number }>("answer_draft", { thread: library[0], message: messages[4].id, kind });
    await invoke("write", { id, target: null, note: null, fresh: true });
    await wait(500);
  };
  const attached = () => inPage<string[]>(`return [...$("draft-files").children].map((b) => b.textContent.split(" (")[0]);`);
  await start("replyAll");
  const unasked = await attached();
  await pen("k", 40, "cmd");
  await chooseCommand("include original");
  mail = await see();
  const originals = ["Invoice HL-2041.pdf", "Payment slip - HL-2041-A.pdf", "2000018844.jpg"];
  check("the email's own attachments can go along with the answer", !unasked?.length && (await attached()).join() === originals.join() && mail.message === "3 attachments included." && mail.focus === "editor", `${unasked}; ${await attached()}; ${mail.message}; ${mail.focus}`);
  await pictureOf("compose-included");
  await pen("k", 40, "cmd");
  check("and aren't offered again", !(await see()).commands.includes("Include original attachments"), (await see()).commands.join("; "));
  await pen("\u001b", 53);
  await pen("<", 43, "cmd+shift");
  await allClosed();
  await start("replyAll");
  await pen("k", 40, "cmd");
  await chooseCommand("from conversation");
  interface Choice { open: boolean; names: string[]; at: number; on: number; note: string; yes: boolean; fits: boolean; }
  const choice = async () => (await inPage<Choice | null>(`const d = $("include"), boxes = [...d.querySelectorAll("input")]; return { open: d.open, names: [...d.querySelectorAll("label > div > div")].map((n) => n.textContent),
    at: boxes.indexOf(document.activeElement), on: boxes.filter((b) => b.checked).length, note: $("include-note").textContent, yes: !$("include-yes").disabled, fits: d.scrollWidth <= d.clientWidth && $("include-yes").getBoundingClientRect().bottom <= innerHeight };`))!;
  let files = await choice();
  check("the conversation's attachments are listed, newest first, each version once", files.open && files.names.length === 6 && files.names.includes("Invoice HL-2041.pdfv2") && files.names.includes("Invoice HL-2041.pdf")
    && files.names.at(-1) === "Purchase order 7730.pdf" && files.at === 0 && !files.on && !files.yes && files.fits, JSON.stringify(files));
  await pen(" ", 49);
  for (let i = 0; i < 5; i++) await pen("\uf701", 125);
  await pen(" ", 49);
  files = await choice();
  check("arrows move and Space selects", files.at === 5 && files.on === 2 && files.yes && files.note.startsWith("2 files, 1.") && files.note.endsWith(" MB"), JSON.stringify(files));
  await pictureOf("compose-include");
  await pen("a", 0, "cmd");
  const ticked = (await choice()).on;
  await pen("a", 0, "cmd");
  check("Cmd+A selects all or none", ticked === 6 && (await choice()).on === 0, `${ticked}`);
  await pen(" ", 49);
  await pen("\r", 36);
  await wait(300);
  mail = await see();
  check("Enter includes them, oldest first, and goes back to the text", !(await choice()).open && (await attached()).join() === "Purchase order 7730.pdf" && mail.focus === "editor" && mail.message === "1 attachment included.", `${await attached()}; ${mail.focus}; ${mail.message}`);
  await pen("k", 40, "cmd");
  await chooseCommand("from conversation");
  files = await choice();
  await pen("\u001b", 53);
  check("files already on the email aren't listed, and Escape changes nothing", files.names.length === 5 && !(await choice()).open && (await attached()).length === 1 && (await windows()).length === 1, JSON.stringify(files));
  await pen("<", 43, "cmd+shift");
  await allClosed();
  await start("forward");
  await pen("k", 40, "cmd");
  check("a forward has them from the start", (await attached()).length === 3 && !(await see()).commands.includes("Include original attachments"), `${await attached()}`);
  await pen("\u001b", 53);
  await pen("<", 43, "cmd+shift");
  await allClosed();

  await type("k", 40, "cmd");
  await choose("status and act");
  await wait(200);
  const health = $<HTMLDialogElement>("health");
  const removes = () => [...$("health-accounts").querySelectorAll("button")];
  check("the status window shows both accounts and what was done", health.open && removes().length === 2
    && ["Undo: Moved to inbox", "Snoozed: ", "Scheduled an email"].every((what) => $("health-activity").textContent?.includes(what)), $("health-activity").textContent?.slice(0, 300));
  check("downloading everything is off, and says what that means", !$<HTMLInputElement>("all-mail").checked && $("all-mail-note").textContent!.includes("last year"));
  check("and which Kite this is", $<HTMLInputElement>("updates-on").checked && $("updates-note").textContent === "Kite 99.0.11 is available." && !$("health-file").textContent!.includes("Kite 0.1.0"), $("health-file").textContent ?? "");
  if (wanted) await picture("status");
  check("the status window fits", health.getBoundingClientRect().bottom <= innerHeight && health.scrollHeight <= health.clientHeight + 1);
  await invoke("back_up");
  const gone = removes()[1].parentElement!.querySelector("strong")!.textContent!;
  removes()[1].click();
  await wait(100);
  check("removing an account asks first", $<HTMLDialogElement>("confirm").open && !!$("confirm-text").textContent?.includes(gone));
  $("confirm-yes").click();
  for (let i = 0; i < 200 && (removes().length > 1 || $("health-message").textContent); i++) await wait(100);
  check("the account is gone from the lists", removes().length === 1 && !$("places").textContent?.includes(gone) && !!row(), $("health-message").textContent ?? "");
  await type("\u001b", 53);
  check("Escape closes the status window", !health.open);
  await type("k", 40, "cmd");
  await choose("claude");
  await wait(300);
  const helpers = $<HTMLDialogElement>("assistants");
  const permitted = () => invoke<{ access: { on: boolean; changes: boolean; accounts: string[] } }>("assistants").then((s) => s.access);
  check("assistants are off until you say so", helpers.open && !$<HTMLInputElement>("assistants-on").checked && $<HTMLFieldSetElement>("assistants-more").disabled && !(await permitted()).on);
  await clickOn($("assistants-on"));
  await wait(200);
  check("without an account they still see nothing", (await permitted()).on && !(await permitted()).accounts.length && $("assistants-problem").textContent!.includes("Choose an account"), $("assistants-problem").textContent ?? "");
  await clickOn($("assistants-accounts").querySelector("input")!);
  await wait(200);
  const access = await permitted();
  check("you choose the accounts, and changes are apart", access.accounts.length === 1 && !access.changes && !$("assistants-problem").textContent, JSON.stringify(access));
  check("the assistants window fits and has no borders", helpers.getBoundingClientRect().bottom <= innerHeight && helpers.scrollHeight <= helpers.clientHeight + 1 && !bordered(document).length, bordered(document).join());
  if (wanted) await picture("assistants");
  await clickOn($("assistants-on"));
  await wait(200);
  check("and turn them off again", !(await permitted()).on);
  await type("\u001b", 53);
  check("Escape closes the assistants window", !helpers.open);
  await type("k", 40, "cmd");
  await choose("check for updates");
  await wait(300);
  check("asking for updates always answers, even about one you put away", $<HTMLDialogElement>("confirm").open && $("confirm-text").textContent!.startsWith("Kite 99.0.11 is available. You have "), $("confirm-text").textContent ?? "");
  await type("\u001b", 53);
  const kiteMenu = await invoke<string[]>("selftest_menu", { choose: "Check for Updates…" });
  await wait(300);
  check("so does Check for Updates in the menu bar, below About", kiteMenu[0].startsWith("About") && kiteMenu[1] === "Check for Updates…" && $<HTMLDialogElement>("confirm").open && $("confirm-text").textContent!.startsWith("Kite 99.0.11 is available."), kiteMenu.join());
  $("confirm-text").textContent = "Another question";
  await invoke("selftest_menu", { choose: "Check for Updates…" });
  await wait(300);
  check("but it never replaces another question", $("confirm-text").textContent === "Another question" && $("toast").textContent!.includes("99.0.11"), $("confirm-text").textContent ?? "");
  await type("\u001b", 53);

  await type("\r", 36);
  await wait(500);
  // Add hostile content after the sanitiser: the sandbox and policy must hold without it.
  const remote = `http://127.0.0.1:${port}`;
  const render = (html: string, images: boolean) => invoke<string>("selftest_render", { html, images });
  reader.srcdoc = (await render("", false)).replace("</body>", `<div style="background:url(${remote}/css)">x</div>
    <style>@import url(${remote}/import);</style><img src="${remote}/img" onerror="parent.postMessage('x','*')">
    <script>parent.postMessage('x','*')</script><iframe src="${remote}/frame"></iframe></body>`);
  await wait(1000);
  results.push(["scripts in a hostile email never run", !escaped]);
  results.push(["blocked images are never requested", (await invoke("selftest_remote_loads")) === 0]);

  const note = (what: string, page: string) =>
    notes.push(`${what}: page kept ${reader.srcdoc === page}, window focus ${document.hasFocus()}`);
  const allowed = await render(`<img src="${remote}/allowed">`, true);
  reader.srcdoc = allowed;
  const loadStart = performance.now();
  while ((await invoke("selftest_remote_loads")) === 0 && performance.now() - loadStart < 3000) await wait(20);
  await wait(200);
  const loads = await invoke<number>("selftest_remote_loads");
  note(`${loads} image loads`, allowed);
  // Connections are counted, and WebKit may open a spare one.
  results.push(["allowed images are shown", loads > 0]);

  const linked = await render('<a href="https://example.com/kite" style="display:block;padding:300px">link</a>', false);
  reader.srcdoc = linked;
  await wait(500);
  await click(() => 200);
  note("link", linked);
  results.push(["Kite is still here after a link click", location.protocol === "tauri:" && document.contains(reader)]);

  // One-time codes and sign-in links
  await type("u", 32);
  await type("g", 5);
  await type("i", 34);
  await wait(500);
  const tray = $("codes");
  const none = tray.hidden;
  await invoke("selftest_code");
  for (let i = 0; i < 50 && tray.hidden; i++) await wait(100);
  const cards = () => [...tray.querySelectorAll<HTMLElement>(".code-card")];
  check("a new code and sign-in link show above the inbox", none && cards().length === 2 && /GitHub.*verification code.*expires in [67]:\d\d.*482 913/s.test(cards()[0].textContent!) && !!cards()[1].textContent?.includes("✓ Opens notion.so"), tray.textContent ?? "");
  check("their rows say it in short", !!$("rows").textContent?.includes("Code 482 913 · expires in 10 minutes") && !!$("rows").textContent?.includes("Sign-in link · expires in 20 minutes"));
  if (wanted) await picture("codes");
  await type("C", 8, "cmd shift");
  await wait(300);
  check("Cmd+Shift+C copies the newest code", (await invoke("selftest_clipboard")) === "482913", await invoke("selftest_clipboard"));
  check("which stays if you copied something else since", (await invoke("selftest_clipboard", { other: true })) === "482913");
  check("and is cleared when its time is up", (await invoke("selftest_clipboard", { other: false })) === "");
  await invoke("selftest_hud");
  tray.querySelector<HTMLElement>(".code-value")!.click();
  await wait(900);
  const panel = () => reader.contentDocument?.querySelector<HTMLElement>(".kite-code-panel");
  const mark = reader.contentDocument?.querySelector("mark.kite-code")?.textContent;
  check("the email starts with its code", !!panel() && [...panel()!.querySelectorAll(".kite-digits b")].map((b) => b.textContent).join("") === "482913" && mark === "482913"
    && ["Expires in ", "Verified sender: github.com", "Requested from Chrome on macOS · Colombo"].every((w) => panel()!.textContent!.includes(w)), panel()?.textContent ?? "");
  if (wanted) await picture("code-email");
  const tap = async (name: string) => {
    const box = panel()!.querySelector(`a[href$="code/${name}"]`)!.getBoundingClientRect();
    const frame = reader.getBoundingClientRect();
    await inFront();
    await invoke("selftest_click", { x: frame.left + box.left + 20, y: frame.top + box.top + box.height / 2 });
    await wait(700);
  };
  await tap("copy");
  check("its button copies the code", (await invoke("selftest_clipboard")) === "482913" && /Clipboard clears in \d\d s/.test(panel()!.textContent!), panel()!.textContent ?? "");
  await tap("done");
  await type("u", 32);
  await wait(300);
  check("Done archives it, and its card goes", cards().length === 1 && !tray.textContent?.includes("GitHub"), tray.textContent ?? "");

  // Your day beside an email that talks about a time
  await type("u", 32);
  await invoke("selftest_meeting");
  const asking = () => [...$("rows").children].find((r) => r.textContent!.includes("Sensor layout")) as HTMLElement | undefined;
  for (let i = 0; i < 50 && !asking(); i++) await wait(100);
  asking()?.click();
  await wait(900);
  const beside = $("day");
  const pressAt = async (element: Element) => {
    const box = element.getBoundingClientRect();
    await inFront();
    await invoke("selftest_click", { x: box.left + Math.min(20, box.width / 2), y: box.top + box.height / 2 });
    await wait(500);
  };
  const asked = () => beside.querySelector<HTMLElement>(".day-asked");
  const tomorrow = new Date(Date.now() + 864e5).toLocaleDateString("sv");
  const inView = (inner: Element, outer: Element) => ((a, b) => a.top >= b.top - 1 && a.bottom <= b.bottom + 1)(inner.getBoundingClientRect(), outer.getBoundingClientRect());
  check("an email that asks to meet has that day beside it", !!beside.getClientRects().length && !!asked() && inView(asked()!, $("day-hours")) && $("day-note").textContent!.includes("tomorrow at 3pm") && $("day-choices").children.length === 2, beside.innerText);
  check("without attachments there is only the day", !$("rail-list").getClientRects().length && beside.scrollWidth <= beside.clientWidth);
  if (wanted) await picture("day");
  if (asked()) await pressAt(asked()!);
  const form = $("cal-form");
  const field = (id: string) => $<HTMLInputElement>(id).value;
  check("clicking the time starts the event beside the email", !form.hidden && !!form.getClientRects().length && !("calendar" in document.body.dataset) && field("event-title") === "Sensor layout" && field("event-day") === tomorrow && field("event-from") === "15:00" && field("event-to") === "15:30"
    && $("event-suggested").textContent!.includes("Nadia Haddad"), `${field("event-title")} ${field("event-day")} ${field("event-from")} ${field("event-to")}`);
  if (wanted) await picture("day-form");
  await pressAt($("event-save"));
  await wait(400);
  check("saving it there puts it on that day", form.hidden && beside.innerText.includes("You have Sensor layout then") && !("calendar" in document.body.dataset), beside.innerText.slice(0, 200));
  await type("z", 6);
  await wait(500);
  check("Z takes it back, with the keys still in the email", !beside.innerText.includes("You have Sensor layout then"), beside.innerText.slice(0, 200));
  await type("u", 32);
  await wait(200);

  // Without an account, as on a new Mac. Sample mode never signs in for real.
  for (const { id } of (await invoke<{ accounts: { id: number }[] }>("accounts")).accounts) await invoke("remove_account", { id });
  const welcome = $("welcome");
  for (let i = 0; i < 50 && welcome.hidden; i++) await wait(100);
  await wait(300);
  const step = () => [...welcome.querySelectorAll<HTMLElement>("[data-step]")].filter((s) => s.offsetHeight).map((s) => s.dataset.step).join();
  const covers = page() === "list" && [100, innerWidth - 100].every((x) => Array.from({ length: 20 }, (_, i) => 20 + i * 30).every((y) => document.elementFromPoint(x, y)?.closest("#welcome") === welcome));
  check("without an account, Kite offers to sign in", covers && step() === "start" && document.activeElement?.id === "welcome-sign-in" && $("welcome-icon").getBoundingClientRect().width === 112, `${covers} ${step()} ${document.activeElement?.id}`);
  await wait(300);
  if (wanted) await picture("welcome");
  await type("\r", 36);
  await wait(200);
  check("and asks for the client file first", step() === "file" && document.activeElement?.id === "welcome-choose", step());
  if (wanted) await picture("welcome-file");
  const offer = async (text: string) => {
    const files = new DataTransfer();
    files.items.add(new File([text], "client_secret.json"));
    $<HTMLInputElement>("welcome-file").files = files.files;
    $("welcome-file").dispatchEvent(new Event("change"));
    await wait(500);
  };
  await offer("{}");
  check("a wrong file is explained", step() === "file" && $("welcome-problem").textContent!.includes("isn't a client file"), $("welcome-problem").textContent ?? "");
  await offer(JSON.stringify({ installed: { client_id: "i", client_secret: "s", auth_uri: "https://accounts.google.com/o/oauth2/auth", token_uri: "https://oauth2.googleapis.com/token" } }));
  check("the right one goes on to signing in", step() === "start" && $("welcome-problem").textContent!.includes("Sample mode") && !$("welcome-other").hidden, `${step()} ${$("welcome-problem").textContent}`);

  const info = `lost focus ${lost} times, median ${times[20].toFixed(1)} ms, p95 ${p95.toFixed(1)} ms, slowest ${times[39].toFixed(1)} ms, search ${searchTime.toFixed(0)} ms, wrong: [${wrong.join("; ")}], page saw ${reachedPage} of 40 keys typed in an email; ${notes.join("; ")}`;
  await invoke("selftest_finish", { results, info });
}
