import { invoke } from "@tauri-apps/api/core";
import { askGuests } from "./event-form";
import { el } from "./parts";
import { say } from "./toast";

export type Answer = "yes" | "maybe" | "no";

/** An event you were asked to, as far as an answer needs it. */
export interface Asked {
  id: number;
  key: string;
  /** Your answer so far. `none` if there isn't one. */
  answer: Answer | "none" | "";
  owner: string;
}

const NAMES: Record<Answer, string> = { yes: "Yes", maybe: "Maybe", no: "No" };

/** Yes, Maybe and No, with yours marked. */
export function answerButtons(answer: Asked["answer"], choose: (answer: Answer) => unknown) {
  const row = el("div", "k-answers");
  row.role = "group";
  row.ariaLabel = "Your answer";
  for (const [value, name] of Object.entries(NAMES) as [Answer, string][]) {
    const button = el("button", "k-btn k-btn-sm", name);
    button.type = "button";
    button.ariaPressed = String(value === answer);
    button.onclick = (e) => {
      e.stopPropagation();
      void choose(value);
    };
    row.append(button);
  }
  return row;
}

let asking = false;

/** Asks whether to tell whoever invited you, then answers. Returns whether it did. */
export async function sendAnswer({ id, key, owner, answer: before }: Asked, which: "one" | "all", answer: Answer) {
  if (asking || answer === before) return false;
  asking = true;
  try {
    const notify = await askGuests([], owner || "whoever invited you", "Send answer");
    if (notify === null) return false;
    await invoke("answer_event", { id, key, which, answer, notify });
    say(`Answered ${NAMES[answer].toLowerCase()}.${notify ? " It is sent in 10 seconds." : ""}`, { undo: true, time: 10_000 });
    return true;
  } catch (e) {
    say(String(e));
    return false;
  } finally {
    asking = false;
  }
}
