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
  const click = async (x: number, y: number) => {
    await invoke("selftest_click", { x, y });
    await wait(300);
  };
  const box = reader.getBoundingClientRect();
  await wait(800);

  const inList = await press("j", 38);
  results.push(["J moves one email with the list focused", inList.moved === 1 && !focused()]);

  await click(box.left + box.width / 2, box.top + box.height / 2);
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

  // Skip the sanitiser: the sandbox and policy must hold without it.
  const remote = `http://127.0.0.1:${port}`;
  reader.srcdoc = `<body style="background:url(${remote}/css)"><img src="${remote}/img" onerror="parent.postMessage('x','*')">
    <script>parent.postMessage('x','*')</script><iframe src="${remote}/frame"></iframe></body>`;
  await wait(1000);
  results.push(["scripts in a hostile email never run", !escaped]);

  reader.srcdoc = await invoke<string>("render_email", {
    html: `<a href="https://example.com/kite" style="display:block;padding:300px">link</a><img src="${remote}/clean">`,
  });
  await wait(500);
  await click(box.left + box.width / 2, box.top + 200);
  results.push(["Kite is still here after a link click", location.protocol === "tauri:" && document.contains(reader)]);

  const info = `median ${times[20].toFixed(1)} ms, p95 ${p95.toFixed(1)} ms, slowest ${times[39].toFixed(1)} ms, wrong: [${wrong.join("; ")}], page saw ${pageKeys - pageKeysBefore} of 40 keys typed in an email`;
  await invoke("selftest_finish", { results, info });
}
