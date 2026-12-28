import { invoke } from "@tauri-apps/api/core";
import { onKey } from "./keys";

// Placeholder mail until step 2 brings real sync.
const emails = Array.from({ length: 50 }, (_, i) => ({
  subject: `Sample email ${i + 1}`,
  html: `<h2>Sample email ${i + 1}</h2><p>Click in here, then press J and K.</p>
         <p><a href="https://example.com/kite">A link that opens in your browser</a></p>`,
}));

const list = document.querySelector<HTMLUListElement>("#list")!;
const reader = document.querySelector<HTMLIFrameElement>("#reader")!;
let selected = 0;

const rows = emails.map((email, i) => {
  const row = document.createElement("li");
  row.role = "option";
  row.textContent = email.subject;
  row.onclick = () => select(i);
  return row;
});
list.append(...rows);

function select(index: number) {
  rows[selected].ariaSelected = "false";
  selected = Math.max(0, Math.min(rows.length - 1, index));
  rows[selected].ariaSelected = "true";
  rows[selected].scrollIntoView({ block: "nearest" });
  void show(selected);
}

async function show(index: number) {
  const page = await invoke<string>("render_email", { html: emails[index].html });
  // Fast J/K presses can overtake each other; only the latest may win.
  if (index === selected) reader.srcdoc = page;
}

await onKey(reader, ({ key, meta, ctrl, alt }) => {
  if (meta || ctrl || alt) return false;
  if (key === "j" || key === "ArrowDown") select(selected + 1);
  else if (key === "k" || key === "ArrowUp") select(selected - 1);
  else return false;
  return true;
});
select(0);
list.focus();

if (import.meta.env.VITE_SELFTEST) {
  const { run } = await import("./selftest");
  await run(reader, () => selected);
}
