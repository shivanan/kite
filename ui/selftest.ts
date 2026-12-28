import { invoke } from "@tauri-apps/api/core";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const painted = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r)));

export async function run(reader: HTMLIFrameElement, selected: () => number) {
  const port = await invoke<number | null>("selftest_start");
  if (port === null) return;
  const results: [string, boolean][] = [];
  let stage = "starting";
  const stop = (why: string) =>
    void invoke("selftest_finish", {
      results: [...results, ["self-test finished", false]],
      info: `${why} while ${stage}; page ${document.visibilityState}, has focus ${document.hasFocus()}`,
    });
  addEventListener("error", (e) => stop(e.message));
  addEventListener("unhandledrejection", (e) => stop(String(e.reason)));
  setTimeout(() => stop("timed out"), 20_000);
  let pageKeys = 0;
  let escaped = false;
  addEventListener("keydown", () => pageKeys++);
  addEventListener("message", () => (escaped = true));
  const focused = () => document.activeElement === reader;

  const press = async (key: string, code: number) => {
    stage = `pressing ${key} from email ${selected()}`;
    const before = selected();
    const start = performance.now();
    await invoke("selftest_key", { key, code });
    while (selected() === before && performance.now() - start < 1000) await wait(1);
    await painted();
    const time = performance.now() - start;
    await wait(60);
    return { moved: selected() - before, time };
  };
  /** Clicks this far down the email. */
  const click = async (down: (height: number) => number) => {
    // macOS spends the first click on an unfocused window just bringing it forward.
    for (let i = 0; !document.hasFocus(); i++) {
      if (i === 30) throw new Error("another window kept the focus, so this run proves nothing");
      await invoke("selftest_focus");
      await wait(100);
    }
    const box = reader.getBoundingClientRect();
    const [x, y] = [box.left + box.width / 2, box.top + down(box.height)];
    await invoke("selftest_click", { x, y });
    await wait(300);
  };
  await wait(800);

  // The first conversation shows the same logo in all three messages.
  results.push(["a repeated embedded image is loaded once", (await invoke("selftest_image_loads")) === 1]);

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
  results.push(["J and K move exactly one email with an email focused", wrong.length === 0]);
  times.sort((a, b) => a - b);
  const p95 = times[Math.floor(times.length * 0.95)];
  results.push(["keypress to screen is under 50 ms (95th percentile)", p95 < 50]);

  // Search, starting from inside an email.
  const search = document.querySelector<HTMLInputElement>("#search")!;
  await invoke("selftest_key", { key: "/", code: 44 });
  await wait(200);
  results.push(["/ moves from an email to search", document.activeElement === search && search.value === ""]);
  const place = selected();
  await invoke("selftest_key", { key: "j", code: 38 });
  await wait(300);
  results.push(["letters typed in search are text, not shortcuts", search.value === "j" && (selected() === place || selected() === 0)]);
  search.value = "ref000300";
  const searched = performance.now();
  search.dispatchEvent(new Event("input"));
  const found = () => document.querySelectorAll("#list li[data-id]").length;
  while (found() !== 1 && performance.now() - searched < 1000) await wait(1);
  const searchTime = performance.now() - searched;
  results.push(["search shows the one match in under 100 ms", found() === 1 && searchTime < 100]);
  await invoke("selftest_key", { key: "\u001b", code: 53 });
  await wait(300);
  results.push(["Escape brings the inbox back", found() >= 200 && document.activeElement === document.querySelector("#list")]);

  // Add hostile content after the sanitiser: the sandbox and policy must hold without it.
  const remote = `http://127.0.0.1:${port}`;
  const render = (html: string, images: boolean) => invoke<string>("selftest_render", { html, images });
  reader.srcdoc = (await render("", false)).replace("</body>", `<div style="background:url(${remote}/css)">x</div>
    <style>@import url(${remote}/import);</style><img src="${remote}/img" onerror="parent.postMessage('x','*')">
    <script>parent.postMessage('x','*')</script><iframe src="${remote}/frame"></iframe></body>`);
  await wait(1000);
  results.push(["scripts in a hostile email never run", !escaped]);
  results.push(["blocked images are never requested", (await invoke("selftest_remote_loads")) === 0]);

  const notes: string[] = [];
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

  const info = `median ${times[20].toFixed(1)} ms, p95 ${p95.toFixed(1)} ms, slowest ${times[39].toFixed(1)} ms, search ${searchTime.toFixed(0)} ms, wrong: [${wrong.join("; ")}], page saw ${pageKeys - pageKeysBefore} of 40 keys typed in an email; ${notes.join("; ")}`;
  await invoke("selftest_finish", { results, info });
}
