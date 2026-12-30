import { invoke } from "@tauri-apps/api/core";
import type { Command } from "./commands";
import { say } from "./toast";

let zoom = 1;

/** Each window has its own size until it opens again. The last one you chose is remembered. */
function setZoom(next: number) {
  zoom = Math.max(0.5, Math.min(3, next));
  invoke("set_zoom", { zoom }).catch((e) => say(String(e), { time: 10_000 }));
}

/** Uses the size you chose last. */
export async function restoreZoom() {
  zoom = await invoke<number>("zoom");
  if (zoom !== 1) setZoom(zoom);
}

const everywhere: Command["where"] = ["list", "reader", "agenda", "calendar", "compose"];
export const zoomCommands: Omit<Command, "group">[] = [
  { name: "Bigger text", keys: ["cmd+="], where: everywhere, run: () => setZoom(zoom + 0.1) },
  { name: "Smaller text", keys: ["cmd+-"], where: everywhere, run: () => setZoom(zoom - 0.1) },
  { name: "Normal text size", keys: ["cmd+0"], where: everywhere, run: () => setZoom(1) },
];
