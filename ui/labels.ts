import { el } from "./parts";

export interface Label {
  id: string;
  name: string;
  tone: string;
}

/** Labels that Superhuman made, such as `[Superhuman]/AI/Marketing`. Lists and the sidebar leave them out; an open email shows them. */
export const isClutter = (name: string) => /^\[superhuman\](\/|$)/i.test(name);

export const labelChip = (label: Label) => el("span", `k-chip k-tone-${label.tone}`, label.name);
