// Turns the design tokens into the CSS that Kite's window and its email page share.
//   bun run tokens
import { readFileSync, writeFileSync } from "node:fs";

type Themed = { name: string; value: string | { light: string; dark: string } };
interface Style { name: string; fontSize: string; lineHeight: string; fontWeight: number; letterSpacing?: string }

const root = new URL("..", import.meta.url);
export const OUTPUT = new URL("ui/tokens.css", root);

export function css() {
  const tokens = JSON.parse(readFileSync(new URL("docs/design/design-system/tokens.json", root), "utf8"));
  // "{accent}" points at another token.
  const line = (name: string, value: string) => `  --${name}: ${value.replace(/\{([\w-]+)\}/g, "var(--$1)")};\n`;
  const themed: Themed[] = [...tokens.color.tokens, ...tokens.shadow.tokens];
  const theme = (id: "light" | "dark") =>
    `  color-scheme: ${id};\n` + themed.map((t) => line(t.name, typeof t.value === "string" ? t.value : t.value[id])).join("");
  const fixed: { name: string; value: string }[] = [...tokens.spacing.tokens, ...tokens.radius.tokens, ...tokens.size.tokens];
  const families = Object.entries<string>(tokens.type.families).map(([name, value]) => line(`font-${name}`, value));
  const styles = (tokens.type.groups as { family: string; styles: Style[] }[]).flatMap(({ family, styles }) =>
    styles.map((s) => line(`type-${s.name}`, `${s.fontWeight} ${s.fontSize}/${s.lineHeight} var(--font-${family})`)
      + (s.letterSpacing ? line(`tracking-${s.name}`, s.letterSpacing) : "")));
  return `/* Made by scripts/tokens.ts from docs/design/design-system/tokens.json. Don't edit this by hand. */
:root {
${fixed.map((t) => line(t.name, t.value)).join("")}${families.join("")}${styles.join("")}}
:root, [data-theme="light"] {
${theme("light")}}
@media (prefers-color-scheme: dark) {
:root:not([data-theme]) {
${theme("dark")}}
}
[data-theme="dark"] {
${theme("dark")}}
`;
}

if (import.meta.main) writeFileSync(OUTPUT, css());
