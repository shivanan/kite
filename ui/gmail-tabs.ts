/** Which of Gmail's own tabs the inbox has. */
import { invoke } from "@tauri-apps/api/core";
import { el } from "./parts";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const ABOUT: Record<string, string> = {
  Important: "What Gmail expects you to care about",
  Primary: "People you know, and whatever fits nowhere else",
  Promotions: "Offers and marketing",
  Social: "Social networks and sharing sites",
  Updates: "Receipts, bills, confirmations and notifications",
  Forums: "Mailing lists and groups",
};

/** Returns whether anything changed. */
export async function chooseGmailTabs(): Promise<boolean> {
  const tabs = await invoke<{ name: string; on: boolean }[]>("gmail_tabs");
  const dialog = $<HTMLDialogElement>("gmail-tabs");
  const [save, problem] = [$<HTMLButtonElement>("gmail-tabs-save"), $("gmail-tabs-problem")];
  const boxes = tabs.map(({ name, on }) => {
    const box = el("input");
    Object.assign(box, { type: "checkbox", checked: on, value: name });
    return box;
  });
  $("gmail-tabs-list").replaceChildren(...boxes.map((box) => el("label", "", box, el("b", "", box.value), el("span", "", ABOUT[box.value]))));
  const focus = document.activeElement as HTMLElement | null;
  problem.textContent = "";
  save.disabled = false;
  return new Promise((resolve) => {
    let changed = false;
    $("gmail-tabs-form").onsubmit = async (e) => {
      e.preventDefault();
      if (save.disabled) return;
      if (boxes.every((box, i) => box.checked === tabs[i].on)) return dialog.close();
      // A large inbox takes a moment to sort.
      save.disabled = true;
      problem.textContent = "Sorting your inbox…";
      try {
        await invoke("set_gmail_tabs", { names: boxes.filter((b) => b.checked).map((b) => b.value) });
        changed = true;
        dialog.close();
      } catch (e) {
        problem.textContent = String(e);
        save.disabled = false;
      }
    };
    $("gmail-tabs-cancel").onclick = () => dialog.close();
    dialog.oncancel = (e) => save.disabled && e.preventDefault();
    dialog.onkeydown = (e) => e.stopPropagation();
    dialog.onclose = () => {
      focus?.focus();
      resolve(changed);
    };
    dialog.showModal();
  });
}
