/** Whether Claude, ChatGPT and other assistants may use Kite, and how to connect them. */
import { invoke } from "@tauri-apps/api/core";
import { el } from "./parts";
import { activity, type Entry } from "./status";

interface Access {
  on: boolean;
  changes: boolean;
  accounts: string[];
}

interface Settings {
  access: Access;
  accounts: string[];
  program: string;
  recent: Entry[];
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const box = (id: string) => $<HTMLInputElement>(id);

/** For a terminal. */
const quoted = (path: string) => (/^[\w/.-]+$/.test(path) ? path : `'${path.replaceAll("'", "'\\''")}'`);

/** What to copy for each assistant, and where it goes. */
export const setups = (program: string) => [
  { name: "Claude Code", copy: `claude mcp add --scope user kite -- ${quoted(program)} mcp`, how: "Copied. Run it in Terminal." },
  { name: "Claude app", copy: `"kite": ${JSON.stringify({ command: program, args: ["mcp"] })}`, how: "Copied. In Claude, open Settings > Developer > Edit Config and paste it inside “mcpServers”. Then quit Claude and open it again." },
  { name: "ChatGPT app", copy: program, how: "Copied. In ChatGPT, open Settings > MCP servers > Add server and choose STDIO. Name it kite, paste this as the command, and add mcp as its argument. Then choose Restart. ChatGPT on the web can’t reach your Mac." },
];

export async function showAssistants() {
  const dialog = $<HTMLDialogElement>("assistants");
  const focus = document.activeElement as HTMLElement | null;
  const { accounts, program } = await draw();

  async function draw() {
    const settings = await invoke<Settings>("assistants");
    const { access, recent } = settings;
    box("assistants-on").checked = access.on;
    box("assistants-changes").checked = access.changes;
    $<HTMLFieldSetElement>("assistants-more").disabled = !access.on;
    for (const choice of $("assistants-accounts").querySelectorAll("input")) choice.checked = access.accounts.includes(choice.value);
    $("assistants-recent").replaceChildren(...(recent.length ? recent.map((e) => activity(e, "")) : [el("li", "", "Nothing yet.")]));
    return settings;
  }

  async function save() {
    const chosen = [...$("assistants-accounts").querySelectorAll("input")].filter((b) => b.checked).map((b) => b.value);
    const access: Access = { on: box("assistants-on").checked, changes: box("assistants-changes").checked, accounts: chosen };
    let problem = "";
    try {
      await invoke("set_assistants", { access });
    } catch (e) {
      problem = String(e);
    }
    await draw();
    $("assistants-problem").textContent = problem || (access.on && !chosen.length ? "Choose an account, or they can’t see anything." : "");
  }

  $("assistants-accounts").replaceChildren(...accounts.map((email) => {
    const choice = el("input");
    Object.assign(choice, { type: "checkbox", value: email });
    return el("label", "", choice, email);
  }));
  $("assistants-setup").replaceChildren(...setups(program).map(({ name, copy, how }) => {
    const button = el("button", "", `Copy for ${name}`);
    button.type = "button";
    button.onclick = async () => {
      try {
        await navigator.clipboard.writeText(copy);
        $("assistants-how").textContent = how;
      } catch (e) {
        $("assistants-how").textContent = `Could not copy it: ${e}`;
      }
    };
    return button;
  }));
  $("assistants-how").textContent = $("assistants-problem").textContent = "";
  await draw();
  dialog.onchange = () => void save();
  dialog.onkeydown = (e) => e.stopPropagation();
  $("assistants-close").onclick = () => dialog.close();
  const timer = window.setInterval(() => void draw().catch(() => {}), 2000);
  dialog.onclose = () => {
    clearInterval(timer);
    focus?.focus();
  };
  dialog.showModal();
}
