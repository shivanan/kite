import { invoke } from "@tauri-apps/api/core";
import { keyNames } from "./commands";

/** Small pieces of the design system: icons, keycaps and avatars. */

export function el<K extends keyof HTMLElementTagNameMap>(tag: K, name = "", ...inside: (Node | string)[]) {
  const element = document.createElement(tag);
  if (name) element.className = name;
  element.append(...inside);
  return element;
}

/** macOS draws the icons. Until they arrive their places are empty but keep their size. */
export async function loadIcons() {
  const icons = await invoke<Record<string, string>>("symbols");
  const rules = Object.entries(icons).map(([name, url]) => `.icon-${name}{-webkit-mask-image:url(${url});mask-image:url(${url})}`);
  document.head.append(el("style", "", rules.join("\n")));
}

export function icon(name: string, size: 12 | 14 | 16 = 14) {
  const element = el("i", `icon icon-${name}`);
  element.style.setProperty("--size", `${size}px`);
  element.ariaHidden = "true";
  return element;
}

export const kbd = (...keys: string[]) => el("span", "k-kbd-group", ...keys.map((key) => el("kbd", "k-kbd", key)));

/** Keycaps for keys as commands write them, such as `g i`. */
export const caps = (keys: string) => kbd(...keyNames(keys));

export function avatar(initials: string, tone: string) {
  const element = el("span", `k-avatar k-tone-${tone}`, initials);
  element.ariaHidden = "true";
  return element;
}

export const count = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

export const size = (bytes: number) => (bytes < 1_000_000 ? `${Math.ceil(bytes / 1000)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`);
