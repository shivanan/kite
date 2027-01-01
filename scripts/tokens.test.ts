import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { css, OUTPUT } from "./tokens";

test("the CSS matches the design tokens; if not, run `bun run tokens`", () => {
  expect(readFileSync(OUTPUT, "utf8")).toBe(css());
});

test("every token used exists", () => {
  const known = new Set([...css().matchAll(/--([\w-]+):/g)].map((m) => m[1]));
  const files = ["ui/style.css", "crates/kite-core/src/reader.css"];
  const text = files.map((f) => readFileSync(new URL(`../${f}`, import.meta.url), "utf8")).join("\n");
  const own = new Set([...text.matchAll(/--([\w-]+):/g)].map((m) => m[1]));
  own.add("clip"); // Set by email_html.rs.
  own.add("mail-size"); // Set by reader.ts.
  const missing = [...text.matchAll(/var\(--([\w-]+)/g)].map((m) => m[1]).filter((n) => !known.has(n) && !own.has(n));
  expect(missing).toEqual([]);
});
