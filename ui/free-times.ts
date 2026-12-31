/** Pick times you are free from your week. They go into the email as text, in your own time zone. */
import { invoke } from "@tauri-apps/api/core";
import { addDays, clock, dayNumber, daysBetween, heading, today, times, usualStart, weekdayName, weekOf } from "./calendar-layout";
import { later, timeOn, type Span } from "./event-times";
import { el, icon } from "./parts";

/** Minutes in one cell, and the hours shown. */
const CELL = 30;
const [FIRST, LAST] = [7, 21];
const ROWS = ((LAST - FIRST) * 60) / CELL;

interface Taken extends Span {
  title: string;
}

/** Cells that follow each other become one time. */
export function join(cells: Iterable<string>): Span[] {
  const spans: Span[] = [];
  for (const start of [...cells].sort()) {
    const last = spans.at(-1);
    if (last?.end === start) last.end = later(start, CELL);
    else spans.push({ start, end: later(start, CELL) });
  }
  return spans;
}

/** `GMT+8` on that day, which clock changes can make different from today. */
function offset(time: string, zone: string) {
  // Noon in Greenwich is on the same day nearly everywhere, and no clock changes then.
  const parts = new Intl.DateTimeFormat("en-US", { timeZone: zone, timeZoneName: "shortOffset" }).formatToParts(new Date(`${time.slice(0, 10)}T12:00Z`));
  return parts.find((p) => p.type === "timeZoneName")?.value ?? "";
}

/** One line for each day, then whose clock it is. */
export function inWords(spans: Span[], zone = Intl.DateTimeFormat().resolvedOptions().timeZone, at = offset): string[] {
  const days = new Map<string, Span[]>();
  for (const s of spans) days.set(s.start.slice(0, 10), [...(days.get(s.start.slice(0, 10)) ?? []), s]);
  // Newer versions of macOS call it GMT+0.
  const from = (s: Span) => at(s.start, zone).replace(/^GMT[+-]0$/, "GMT");
  const offsets = new Set(spans.map(from));
  const month = (day: string) => new Date(`${day}T00:00Z`).toLocaleDateString("en-US", { month: "short", timeZone: "UTC" });
  const lines = [...days].map(([day, list]) =>
    `${weekdayName(day)}, ${month(day)} ${dayNumber(day)}: ${list.map(times).join(", ")}${offsets.size > 1 ? ` (${from(list[0])})` : ""}`);
  const place = zone.includes("/") ? `${zone.split("/").at(-1)!.replaceAll("_", " ")} time` : zone;
  return lines.length ? [...lines, `Times are in ${place}${offsets.size === 1 ? ` (${[...offsets][0]})` : ""}.`] : [];
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/** The lines to put in the email. `null` if you'd rather not. */
export async function pickFreeTimes(): Promise<string[] | null> {
  const dialog = $<HTMLDialogElement>("free");
  const grid = $("free-grid");
  const starts = (await invoke<number | null>("week_start")) ?? usualStart();
  const chosen = new Set<string>();
  /** Nine o'clock. */
  const MORNING = ((9 - FIRST) * 60) / CELL;
  // Starts at the next half hour, or tomorrow morning if the day is over.
  const soon = Math.max(MORNING, Math.ceil((new Date().getHours() * 60 + new Date().getMinutes() - FIRST * 60) / CELL));
  const first = soon < ROWS ? today() : addDays(today(), 1);
  let week = weekOf(first, starts);
  let [column, row] = [daysBetween(week, first), soon < ROWS ? soon : MORNING];
  let cells: HTMLElement[][] = [];
  let question = 0;
  const now = () => timeOn(today(), new Date().getHours() * 60 + new Date().getMinutes());
  const cellAt = (c: number, r: number) => timeOn(addDays(week, c), FIRST * 60 + r * CELL);

  const mark = () => {
    cells.forEach((list, c) => list.forEach((cell, r) => {
      cell.ariaSelected = String(chosen.has(cellAt(c, r)));
      cell.classList.toggle("is-at", c === column && r === row);
    }));
    grid.setAttribute("aria-activedescendant", cells[column]?.[row]?.id ?? "");
    cells[column]?.[row]?.scrollIntoView({ block: "nearest" });
    const words = inWords(join(chosen));
    $("free-text").textContent = words.join("\n") || "Drag over the times you can offer.";
    $<HTMLButtonElement>("free-insert").disabled = !words.length;
  };
  /** Dragging goes around what is taken. Choosing exactly that is up to you. */
  const set = (c: number, r: number, on: boolean, passing = false) => {
    const cell = cellAt(c, r);
    if (cell < now() || (on && passing && cells[c][r].classList.contains("is-busy"))) return;
    if (on) chosen.add(cell);
    else chosen.delete(cell);
  };
  const draw = async () => {
    const mine = ++question;
    const [taken, calendars] = await Promise.all([invoke<Taken[]>("busy_times", { from: week, to: addDays(week, 6) }), invoke<unknown[]>("calendars")]);
    if (mine !== question) return;
    $("free-week").textContent = heading("week", week, starts);
    $("free-note").textContent = calendars.length ? "" : "No calendar is connected, so Kite can't tell when you are busy.";
    cells = [];
    const hours = el("div", "free-hours", el("b", ""), ...Array.from({ length: LAST - FIRST }, (_, i) => el("span", "", clock(timeOn(week, (FIRST + i) * 60)))));
    grid.replaceChildren(hours, ...Array.from({ length: 7 }, (_, c) => {
      const day = addDays(week, c);
      const list = Array.from({ length: ROWS }, (_, r) => {
        const start = cellAt(c, r);
        const busy = taken.filter((t) => t.start < later(start, CELL) && t.end > start);
        // Its name goes where it starts.
        const named = busy.find((t) => t.start >= start) ?? (r ? undefined : busy[0]);
        const cell = el("div", `free-cell${busy.length ? " is-busy" : ""}${start < now() ? " is-past" : ""}`, named?.title ?? "");
        Object.assign(cell, { id: `free-${c}-${r}`, role: "option", title: [clock(start), ...busy.map((t) => t.title)].join(" · "), ariaLabel: `${weekdayName(day)} ${clock(start)}${busy.length ? `, busy: ${busy.map((t) => t.title).join(", ")}` : ""}` });
        cell.dataset.at = `${c} ${r}`;
        return cell;
      });
      cells.push(list);
      return el("div", "free-day", el("b", day === today() ? "is-today" : "", `${weekdayName(day)} ${dayNumber(day)}`), ...list);
    }));
    mark();
  };
  const turn = (by: number) => {
    const next = addDays(week, by * 7);
    if (addDays(next, 6) < today()) return;
    week = next;
    row = MORNING;
    void draw();
  };

  return new Promise((resolve) => {
    let answer: string[] | null = null;
    /** Whether the mouse is choosing or taking back, and where it started. */
    let drag: { on: boolean; column: number; row: number; before: string[] } | null = null;
    const under = (e: PointerEvent) => (document.elementFromPoint(e.clientX, e.clientY) as HTMLElement | null)?.closest<HTMLElement>("[data-at]")?.dataset.at?.split(" ").map(Number);
    grid.onpointerdown = (e) => {
      const at = under(e);
      if (!at || e.button) return;
      e.preventDefault();
      grid.focus();
      [column, row] = at;
      drag = { on: !chosen.has(cellAt(column, row)), column, row, before: [...chosen] };
      set(column, row, drag.on);
      mark();
    };
    dialog.onpointermove = (e) => {
      const at = drag && under(e);
      if (!drag || !at) return;
      // Everything between, across days too, as it was before plus this.
      chosen.clear();
      drag.before.forEach((c) => chosen.add(c));
      for (let c = Math.min(drag.column, at[0]); c <= Math.max(drag.column, at[0]); c++) for (let r = Math.min(drag.row, at[1]); r <= Math.max(drag.row, at[1]); r++) set(c, r, drag.on, c !== drag.column || r !== drag.row);
      [column, row] = at;
      mark();
    };
    dialog.onpointerup = dialog.onpointercancel = () => (drag = null);
    const insert = () => {
      const words = inWords(join(chosen));
      if (!words.length) return;
      answer = words;
      dialog.close();
    };
    dialog.onkeydown = (e) => {
      e.stopPropagation();
      if (e.isComposing) return;
      const step = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
      const button = (e.target as Element).closest("button");
      if (step) {
        const from = chosen.has(cellAt(column, row));
        column = Math.max(0, Math.min(6, column + step[0]));
        row = Math.max(0, Math.min(ROWS - 1, row + step[1]));
        // Shift takes the choice along.
        if (e.shiftKey) set(column, row, from, true);
        mark();
      } else if (e.key === " " && !button) {
        set(column, row, !chosen.has(cellAt(column, row)));
        mark();
      } else if (e.key === "Enter" && !button) insert();
      else if (e.key === "j") turn(1);
      else if (e.key === "k") turn(-1);
      else return;
      e.preventDefault();
    };
    $("free-before").onclick = () => turn(-1);
    $("free-after").onclick = () => turn(1);
    $("free-insert").onclick = insert;
    $("free-cancel").onclick = () => dialog.close();
    dialog.onclose = () => resolve(answer);
    $("free-before").replaceChildren(icon("back", 16));
    $("free-after").replaceChildren(icon("more", 16));
    void draw().then(() => {
      dialog.showModal();
      grid.focus();
      mark();
    }, (e) => {
      $("draft-message").textContent = `Your calendar couldn't be read: ${e}`;
      resolve(null);
    });
  });
}
