import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { type Command, Shortcuts } from "./commands";
import { Composer, type Draft } from "./compose";
import { onPageKey } from "./keys";
import { confirm, type Item, pick } from "./menu";
import { loadIcons } from "./parts";
import { writingCommands } from "./writing-keys";
import { restoreZoom, lookCommands } from "./looks";

// One email in a window of its own. Rust opens it, see writing.rs.

const given = new URLSearchParams(location.search);
const label = `write-${given.get("draft")}`;
const message = document.getElementById("draft-message")!;
const composer = new Composer((message, options) => void invoke("written", { message, options }));

let closing = false;
async function putAway() {
  if (closing) return;
  closing = true;
  try {
    if (composer.isOpen) await composer.close();
    else await invoke("written", {});
  } catch (e) {
    if (await confirm(`This email could not be saved: ${e}\n\nClose it anyway? You would lose your latest changes.`, "Close")) await invoke("written", {});
  } finally {
    closing = false;
  }
}

const shortcuts = new Shortcuts([...writingCommands(composer, putAway, openMenu), ...lookCommands.map((c) => ({ ...c, group: "Kite" }))]);

const MENU_ORDER = ["Sending", "People", "Email", "Go to", "Format", "Kite"];

async function openMenu() {
  type Choice = Pick<Command, "run">;
  const items: Item<Choice>[] = [
    ...shortcuts.commands
      .filter((c) => !c.hidden && (composer.answersEmail || c.name !== "Send and mark done"))
      .map((c) => ({ name: c.name, keys: c.keys[0], group: c.menuGroup ?? c.group, value: c })),
    ...composer.menuItems(),
  ].sort((a, b) => MENU_ORDER.indexOf(a.group!) - MENU_ORDER.indexOf(b.group!));
  await (await composer.keepingPlace(() => pick("Type a command", items)))?.run();
}

onPageKey((chord) => {
  if (document.querySelector("dialog[open]")) return false;
  if (chord === "cmd+z" && composer.undoPeople()) return true;
  if (composer.inList && (chord === "tab" || chord === "shift+tab")) {
    composer.format(chord === "tab" ? "indent" : "outdent");
    return true;
  }
  if (chord === "tab" && composer.nextBlank()) return true;
  if (chord === ";" && composer.canStartSnippet) {
    void composer.snippet(";");
    return true;
  }
  return shortcuts.press("compose", chord);
});

// The red button, Cmd+W and quitting all save first.
await listen<string>("put-away", ({ payload }) => payload === label && void putAway());

const subject = document.getElementById("draft-subject") as HTMLInputElement;
/** What the Window menu and Mission Control call it. */
function name() {
  document.title = subject.value.trim() || "New email";
  void invoke("name_window", { title: document.title });
}
subject.addEventListener("input", name);

try {
  const target = given.get("target");
  const [draft] = await Promise.all([invoke<Draft>("draft", { id: Number(given.get("draft")) }), loadIcons(), restoreZoom()]);
  await composer.open(draft, target ? JSON.parse(target) : null, given.has("fresh"));
  message.textContent = given.get("note") ?? "";
  name();
} catch (e) {
  message.textContent = String(e);
  document.getElementById("compose")!.hidden = false;
}
