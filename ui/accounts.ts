import { invoke } from "@tauri-apps/api/core";

export interface Account {
  id: number;
  email: string;
  tone: string;
  /** Emails on this computer. */
  messages: number;
  labels: [string, string][];
  status:
    | null
    | { state: "syncing" }
    | { state: "downloading"; waiting: number }
    | { state: "upToDate"; failed: number }
    | { state: "retrying" | "stopped"; reason: string };
}

/** Runs the "Add account" window. Returns a function that reloads the accounts. */
export function setUpAccounts(show: (accounts: Account[]) => void) {
  const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
  const setup = $<HTMLDialogElement>("setup");
  const message = $("setup-message");
  const file = $<HTMLInputElement>("client-file");
  let offered = false;

  const button = (text: string, action: () => Promise<unknown>) => {
    const b = document.createElement("button");
    b.textContent = text;
    b.onclick = () => attempt(action);
    return b;
  };

  async function attempt(action: () => Promise<unknown>) {
    message.textContent = "Working… If a browser or Keychain window opened, answer it there.";
    try {
      await action();
      message.textContent = "";
      setup.close();
    } catch (e) {
      message.textContent = String(e);
    }
    await load();
  }

  file.onchange = () => {
    const chosen = file.files?.[0];
    if (chosen) void attempt(async () => invoke("sign_in", { clientFile: await chosen.text() }));
    file.value = "";
  };
  $("add").onclick = () => setup.showModal();
  $("setup-close").onclick = () => setup.close();

  async function load() {
    const { accounts, available } = await invoke<{ accounts: Account[]; available: string[] }>("accounts");
    show(accounts);
    const stopped = accounts.filter((a) => a.status?.state === "stopped");
    const key = JSON.stringify([available, accounts.map((a) => a.email), stopped.map((a) => a.email)]);
    // Status updates arrive often; replacing a button mid-click would lose the click.
    if ($("available").dataset.key !== key) {
      $("available").dataset.key = key;
      $("available").replaceChildren(
        ...available.map((email) => button(`Connect ${email}`, () => invoke("connect", { email }))),
        ...stopped.map(({ email }) => button(`Sign in again as ${email}`, () => invoke("sign_in", { sameAs: email }))),
      );
      $("same").replaceChildren(
        ...accounts.map(({ email }) => button(`Sign in using the same Google app as ${email}`, () => invoke("sign_in", { sameAs: email }))),
      );
    }
    if (!accounts.length && !offered) {
      offered = true;
      setup.showModal();
    }
  }
  return load;
}
