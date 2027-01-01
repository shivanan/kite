/** Newer versions of Kite. You download them yourself. */
import { invoke } from "@tauri-apps/api/core";
import { confirm } from "./menu";
import { hush, say } from "./toast";

export interface Updates {
  /** Whether Kite looks by itself, once a day. */
  on: boolean;
  current: string;
  newer: string | null;
  dismissed: boolean;
}

export const openUpdate = (version: string) => invoke("open_update", { version });

/** You asked, so it always answers. */
export async function checkForUpdates() {
  say("Looking for updates…");
  const { current, newer } = await invoke<Updates>("check_updates");
  if (!newer) return say(`You have the newest version, Kite ${current}.`);
  hush();
  // The menu bar works while Kite asks something else. That question comes first.
  if (document.querySelector("#confirm[open]")) return say(`Kite ${newer} is available.`);
  if (await confirm(`Kite ${newer} is available. You have ${current}.\n\nDownload it from the page that opens, then quit Kite and drag the new one to Applications. Your mail and settings stay.`, "Open the page")) await openUpdate(newer);
}
