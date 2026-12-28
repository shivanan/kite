import { invoke } from "@tauri-apps/api/core";
import { confirm, pick, type Item } from "./menu";
import { loadSnippets, snippetItems, type Snippet } from "./snippets";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const dialog = $<HTMLDialogElement>("snippet");
const text = $("snippet-text");
const name = $<HTMLInputElement>("snippet-name");

/** Lists your snippets, to change one or add another. */
export async function manageSnippets() {
  const items: Item<Snippet | "new">[] = [...snippetItems(await loadSnippets()), { name: "New snippet", value: "new" }];
  const chosen = await pick("Edit a snippet, or type a name for a new one", items, (typed) => ({
    name: `Create "${typed}"`,
    value: { id: 0, name: typed, html: "" },
  }));
  if (chosen) await edit(chosen === "new" ? { id: 0, name: "", html: "" } : chosen);
}

function edit(snippet: Snippet): Promise<void> {
  const id = snippet.id || null;
  name.value = snippet.name;
  // Cleaned when it was saved.
  text.innerHTML = snippet.html;
  $("snippet-delete").hidden = !id;
  $("snippet-message").textContent = "";
  const attempt = async (work: () => Promise<unknown>) => {
    try {
      await work();
      dialog.close();
    } catch (e) {
      $("snippet-message").textContent = String(e);
    }
  };
  return new Promise((resolve) => {
    dialog.onkeydown = (e) => e.stopPropagation();
    dialog.onclose = () => {
      text.replaceChildren();
      resolve();
    };
    $<HTMLFormElement>("snippet-form").onsubmit = (e) => {
      e.preventDefault();
      void attempt(() => invoke("save_snippet", { id, name: name.value, html: text.innerHTML }));
    };
    $("snippet-cancel").onclick = () => dialog.close();
    $("snippet-delete").onclick = async () => {
      if (await confirm(`Delete the snippet "${snippet.name}"?`, "Delete")) await attempt(() => invoke("delete_snippet", { id }));
    };
    dialog.showModal();
    (snippet.name ? text : name).focus();
  });
}

// Pasted formatting comes from anywhere, and here only the words matter.
text.addEventListener("paste", (e) => {
  e.preventDefault();
  document.execCommand("insertText", false, e.clipboardData?.getData("text/plain") ?? "");
});
