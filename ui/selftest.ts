import { invoke } from "@tauri-apps/api/core";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const painted = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r)));

export async function run(reader: HTMLIFrameElement, selected: () => number) {
  const port = await invoke<number | null>("selftest_start");
  if (port === null) return;
  const results: [string, boolean][] = [];
  const notes: string[] = [];
  let stage = "starting";
  const stop = (why: string) =>
    void invoke("selftest_finish", {
      results: [...results, ["self-test finished", false]],
      info: `${why} while ${stage}; page ${document.visibilityState}, has focus ${document.hasFocus()}`,
    });
  addEventListener("error", (e) => stop(e.message));
  addEventListener("unhandledrejection", (e) => stop(String(e.reason)));
  setTimeout(() => stop("timed out"), 80_000);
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

  // The first conversation shows the same logo in all three messages.
  results.push(["a repeated embedded image is loaded once", (await invoke("selftest_image_loads")) === 1]);

  await wait(700);
  results.push(["starting Kite doesn't mark anything as read", !!document.querySelector('#list li[aria-selected="true"].unread')]);

  const inList = await press("j", 38);
  results.push(["J moves one email with the list focused", inList.moved === 1 && !focused()]);

  await click((height) => height / 2);
  results.push(["clicking an email gives it focus", focused()]);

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

  // Search, starting from inside an email.
  const search = document.querySelector<HTMLInputElement>("#search")!;
  // Typed without a pause, as people do.
  await invoke("selftest_key", { key: "/", code: 44, mods: "" });
  await invoke("selftest_key", { key: "x", code: 7, mods: "" });
  await wait(200);
  results.push(["the first letter after / is never lost", search.value === "x"]);
  search.value = "";
  results.push(["/ moves from an email to search", document.activeElement === search && search.value === ""]);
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
  const say = () => $("status").textContent ?? "";
  const row = () => list.querySelector<HTMLElement>('li[aria-selected="true"]')?.dataset.id;
  let paused: Promise<unknown> = Promise.resolve();
  const type = async (key: string, code: number, mods = "") => {
    await paused;
    stage = `typing ${mods}${key}`;
    await inFront();
    await invoke("selftest_key", { key, code, mods });
    await wait(250);
  };
  const check = (what: string, ok: boolean, detail = "") => {
    results.push([what, ok]);
    if (pauseAt.some((p) => what.startsWith(p))) paused = wait(4000);
    if (!ok) notes.push(`${what}: ${detail || `status "${say()}", focus ${document.activeElement?.id}, in front ${document.hasFocus()}`}`);
  };
  /** Everything visible is inside the window, one below the other. */
  const laidOut = (...ids: string[]) => {
    const boxes = [document.querySelector("header")!, ...ids.map($)].map((e) => e.getBoundingClientRect());
    const inOrder = boxes.every((b, i) => b.height > 0 && b.top >= (i ? boxes[i - 1].bottom - 1 : 0));
    const ok = inOrder && boxes.at(-1)!.bottom <= innerHeight + 1 && list.getBoundingClientRect().bottom <= innerHeight + 1;
    return [ok, boxes.map((b) => `${b.top.toFixed(0)}-${b.bottom.toFixed(0)}`).join(", ") + ` of ${innerHeight}`] as const;
  };
  const first = row();
  await type("e", 14);
  check("E archives and moves on", row() !== first && !list.querySelector(`li[data-id="${first}"]`));
  await type("z", 6);
  check("Z brings it back", !!list.querySelector(`li[data-id="${first}"]`));
  await type("x", 7);
  await type("j", 38);
  await type("x", 7);
  check("X selects several", list.querySelectorAll('li[aria-checked="true"]').length === 2);
  await type("s", 1);
  check("S stars them all", list.querySelectorAll("time.star").length === 2);
  await type("z", 6);
  check("undo covers them all", list.querySelectorAll("time.star").length === 0);

  await type("\r", 36);
  check("Enter opens the conversation", document.activeElement === reader);
  const open = () => reader.contentDocument!.querySelectorAll("details[open]").length;
  await type("O", 31, "shift");
  check("Shift+O opens every message", open() === 3, `${open()} open`);
  await type("\t", 48);
  check("Tab moves between links inside the email", !!reader.contentDocument!.querySelector(".kite-link") && document.activeElement === reader);
  await type("f", 3, "cmd");
  await wait(100);
  $<HTMLInputElement>("find").value = "Hi";
  $("find").dispatchEvent(new Event("input"));
  check("Cmd+F finds text in the email", reader.contentWindow!.getSelection()?.toString().toLowerCase() === "hi", `found "${reader.contentWindow!.getSelection()}"`);
  await type("\u001b", 53);

  await type("r", 15);
  const editor = $("editor");
  check("R answers the sender", !$("compose").hidden && document.activeElement === editor && $<HTMLInputElement>("to").value.includes("@team.example"));
  check("the reply sits below the conversation", ...laidOut("top", "reader", "compose"));
  await type("j", 38);
  await type("b", 11, "cmd");
  await type("k", 40);
  check("letters typed in an email are text, and Cmd+B is bold", editor.textContent === "jk" && /<b>k<\/b>|font-weight/.test(editor.innerHTML), editor.innerHTML);
  await type("k", 40, "cmd");
  check("Cmd+K adds a link while writing", $<HTMLDialogElement>("menu").open && $<HTMLInputElement>("menu-search").placeholder.includes("web address"));
  await type("\u001b", 53);
  await type("\r", 36, "cmd");
  await wait(200);
  check("Cmd+Enter sends, with time to undo", $("compose").hidden && say().includes("Z to undo"));
  await type("z", 6);
  await wait(200);
  check("Z stops the send and reopens the email", !$("compose").hidden && editor.textContent === "jk");
  await type("<", 43, "cmd+shift");
  check("Cmd+Shift+, discards", $("compose").hidden && say().includes("discarded"));

  await type("c", 8);
  check("C starts an empty email that fills the pane", document.activeElement === $("to") && editor.textContent === "" && laidOut("compose")[0], laidOut("compose")[1]);
  await type("\u001b", 53);
  check("Escape drops an email you never touched", $("compose").hidden && !say().includes("Saved"));
  for (const [key, code, title] of [["l", 37, "Add or remove"], ["v", 9, "Move to"]] as const) {
    await type(key, code);
    check(`${key.toUpperCase()} opens the label menu`, $<HTMLDialogElement>("menu").open && $<HTMLInputElement>("menu-search").placeholder.startsWith(title));
    await type("\u001b", 53);
  }
  const binned = row();
  await type("#", 20, "shift");
  check("# moves to the bin", !list.querySelector(`li[data-id="${binned}"]`) && say().includes("bin"));
  await type("z", 6);

  // The inbox in parts, and things that happen later.
  const tab = () => $("splits").querySelector('[aria-selected="true"]')?.textContent ?? "";
  const choose = async (text: string) => {
    const box = $<HTMLInputElement>("menu-search");
    box.value = text;
    box.dispatchEvent(new Event("input"));
    await type("\r", 36);
  };
  const shows = (id: string | undefined) => list.querySelector<HTMLElement>(`li[data-id="${id}"]`);
  check("the inbox opens on its first part", tab().startsWith("Important") && $("splits").children.length === 2, tab());
  const important = row();
  reader.focus();
  await wait(100);
  // Straight after leaving an email, where Tab means something else.
  list.focus();
  await type("\t", 48);
  check("Tab shows the next part", tab().startsWith("Other") && !!row() && !shows(important), tab());
  await type("\u0019", 48, "shift");
  check("Shift+Tab goes back", tab().startsWith("Important") && !!shows(important), tab());
  check("the parts sit above the list", $("splits").getBoundingClientRect().bottom <= list.getBoundingClientRect().top + 1);

  const snoozed = row();
  await type("h", 4);
  check("H asks when", $<HTMLDialogElement>("menu").open && $("menu-list").children.length > 3);
  await choose("tomorrow 9am");
  check("a snoozed conversation leaves the inbox", !shows(snoozed) && say().startsWith("Back tomorrow"));
  await type("g", 5);
  await type("h", 4);
  check("G then H lists it with its time", shows(snoozed)?.querySelector("time")?.textContent?.startsWith("⏰ tomorrow") ?? false, list.textContent?.slice(0, 80));
  await type("z", 6);
  await type("g", 5);
  await type("i", 34);
  check("Z ends the snooze", !!shows(snoozed));
  await type("j", 38);
  const later = row();
  const newest = Number.MAX_SAFE_INTEGER;
  await invoke("snooze", { targets: [{ thread: Number(later), newest }], until: Date.now() + 2000, what: "test" });
  await wait(4000);
  const back = list.querySelector<HTMLElement>("li");
  check("it comes back on top by itself", back?.dataset.id === later && !!back?.querySelector("time")?.textContent?.startsWith("Back"), back?.textContent ?? "");

  await invoke("save_snippet", { id: null, name: "Meet", html: "Hi {first name}, are you free on {date}?" });
  await type("c", 8);
  const put = (id: string, value: string) => {
    $<HTMLInputElement>(id).value = value;
    $(id).dispatchEvent(new Event("input", { bubbles: true }));
  };
  put("to", "Ann Lee <ann@team.example>");
  put("draft-subject", "Lunch");
  await type("L", 37, "cmd+shift");
  await choose("tomorrow");
  await wait(200);
  check("Cmd+Shift+L schedules an email", $("compose").hidden && say().startsWith("Will be sent tomorrow"));
  await type("g", 5);
  await type("d", 2);
  check("scheduled emails are listed in Drafts", !!list.textContent?.includes("Scheduled: Ann Lee"), list.textContent?.slice(0, 80));
  await type("z", 6);
  await wait(300);
  check("Z takes it back", !$("compose").hidden && $<HTMLInputElement>("draft-subject").value === "Lunch");
  editor.focus();
  await type(";", 41);
  await choose("meet");
  check("; inserts a snippet, fills in the name and selects the blank", editor.textContent === "Hi Ann, are you free on {date}?" && getSelection()?.toString() === "{date}", `${editor.textContent} / ${getSelection()}`);
  await type("\r", 36, "cmd");
  check("an unfilled blank asks before sending", $<HTMLDialogElement>("confirm").open);
  await type("\u001b", 53);
  await type("<", 43, "cmd+shift");
  await type("g", 5);
  await type("i", 34);
  check("closing the window only hides it", await invoke<boolean>("selftest_close"));

  await type("k", 40, "cmd");
  const menu = $<HTMLInputElement>("menu-search");
  menu.value = "go to done";
  menu.dispatchEvent(new Event("input"));
  await type("\r", 36);
  check("the command menu runs commands", JSON.parse($<HTMLSelectElement>("view").value).label === "DONE");
  await type("g", 5);
  await type("i", 34);
  check("G then I returns to the inbox", JSON.parse($<HTMLSelectElement>("view").value).label === "INBOX");
  const target = list.querySelector<HTMLElement>("li.unread")!;
  target.click();
  await wait(1500);
  check("reading an email marks it read", !list.querySelector(`li[data-id="${target.dataset.id}"]`)!.classList.contains("unread"));
  await type("U", 32, "shift");
  await wait(200);
  const unread = list.querySelectorAll("li[data-id]").length;
  check("Shift+U shows only unread", unread > 0 && unread === list.querySelectorAll("li.unread").length, `${unread} rows`);
  await type("U", 32, "shift");

  await type("k", 40, "cmd");
  await choose("status and act");
  await wait(200);
  const health = $<HTMLDialogElement>("health");
  const removes = () => [...$("health-accounts").querySelectorAll("button")];
  check("the status window shows both accounts and what was done", health.open && removes().length === 2
    && ["Undo: Moved to inbox", "Snoozed: ", "Scheduled an email"].every((what) => $("health-activity").textContent?.includes(what)), $("health-activity").textContent?.slice(0, 300));
  check("the status window fits", health.getBoundingClientRect().bottom <= innerHeight && health.scrollHeight <= health.clientHeight + 1);
  await invoke("back_up");
  const gone = removes()[1].parentElement!.querySelector("strong")!.textContent!;
  removes()[1].click();
  await wait(100);
  check("removing an account asks first", $<HTMLDialogElement>("confirm").open && !!$("confirm-text").textContent?.includes(gone));
  $("confirm-yes").click();
  for (let i = 0; i < 200 && (removes().length > 1 || $("health-message").textContent); i++) await wait(100);
  check("the account is gone from the lists", removes().length === 1 && !$("view").textContent?.includes(gone) && !!row(), $("health-message").textContent ?? "");
  await type("\u001b", 53);
  check("Escape closes the status window", !health.open);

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

  const info = `lost focus ${lost} times, median ${times[20].toFixed(1)} ms, p95 ${p95.toFixed(1)} ms, slowest ${times[39].toFixed(1)} ms, search ${searchTime.toFixed(0)} ms, wrong: [${wrong.join("; ")}], page saw ${reachedPage} of 40 keys typed in an email; ${notes.join("; ")}`;
  await invoke("selftest_finish", { results, info });
}
