/** Takes the pictures for the website, with made-up mail. Run by `scripts/site-pictures.sh`. */
import { invoke } from "@tauri-apps/api/core";
import { showAssistants } from "./assistants";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function press(key: string, code: number, mods = "") {
  await invoke("selftest_focus");
  await invoke("selftest_key", { key, code, mods });
  await wait(400);
}

async function picture(name: string) {
  for (const dark of [true, false]) {
    await invoke("selftest_theme", { dark });
    await wait(700);
    await invoke("selftest_preview", { name: dark ? `${name}-dark` : name });
  }
}

async function open(subject: string) {
  const row = [...document.querySelectorAll<HTMLElement>("#list li[data-id]")].find((li) => li.textContent!.includes(subject));
  if (!row) throw new Error(`no email about ${subject}`);
  row.click();
  await wait(1500);
}

export async function tour() {
  let info = "pictures taken";
  try {
    await invoke("selftest_status", { state: "done" });
    await wait(2000);
    await picture("inbox");
    await open("HL-2041 Harbour Library");
    // The one that says what was agreed.
    document.querySelectorAll<HTMLElement>("#strip button")[1]?.click();
    await wait(800);
    await picture("conversation");
    await press("u", 32);
    await open("Sensor layout");
    await picture("meeting");
    await press("u", 32);
    await press("k", 40, "cmd");
    const words = $<HTMLInputElement>("menu-search");
    words.value = "snooze";
    words.dispatchEvent(new Event("input"));
    await wait(300);
    await picture("commands");
    await press("\u001b", 53);
    await press("g", 5);
    await press("c", 8);
    await wait(800);
    document.querySelector(".cal-hours")!.scrollTop = 48 * 7.5;
    await picture("calendar");
    await press("g", 5);
    await press("i", 34);
    const accounts = (await invoke<{ accounts: string[] }>("assistants")).accounts;
    await invoke("set_assistants", { access: { on: true, changes: true, accounts } });
    await invoke("selftest_assistants");
    await showAssistants();
    await wait(300);
    await picture("assistants");
    $<HTMLDialogElement>("assistants").close();
    await invoke("selftest_code");
    for (let i = 0; $("codes").hidden && i < 50; i++) await wait(100);
    if ($("codes").hidden) throw new Error("no codes");
    await picture("codes");
  } catch (e) {
    info = String(e);
  }
  await invoke("selftest_finish", { results: [[info, info === "pictures taken"]], info });
}
