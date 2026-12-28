/** Where a shortcut works. Keys the attachment rail doesn't use work there as they do in the reader. The command menu lists those for "list" and "reader". */
export type Where = "list" | "reader" | "rail" | "compose";

export interface Command {
  name: string;
  /** Any of these. Two parts mean one key after the other. */
  keys: string[];
  where: Where[];
  run: () => unknown;
  /** Left out of the command menu. */
  hidden?: boolean;
}

const SYMBOLS: Record<string, string> = {
  cmd: "⌘", alt: "⌥", ctrl: "⌃", shift: "⇧", enter: "↵", escape: "esc", arrowup: "↑", arrowdown: "↓", arrowleft: "←", arrowright: "→",
};

export const label = (keys: string) =>
  keys.split(" ").map((chord) => chord.split(/\+(?=.)/).map((k) => SYMBOLS[k] ?? (k.length === 1 ? k.toUpperCase() : k)).join("")).join(" then ");

/** Finds the command for each key press, remembering the first half of pairs like G then I. */
export class Shortcuts {
  private first = "";
  private timer = 0;
  private table = new Map<string, Command>();
  private starts = new Set<string>();

  constructor(readonly commands: Command[]) {
    for (const command of commands) {
      for (const where of command.where) {
        for (const keys of command.keys) {
          const id = `${where} ${keys}`;
          if (this.table.has(id)) throw new Error(`${id} is used by both "${this.table.get(id)!.name}" and "${command.name}"`);
          this.table.set(id, command);
          if (keys.includes(" ")) this.starts.add(`${where} ${keys.split(" ")[0]}`);
        }
      }
    }
  }

  /** Returns whether the key was used. */
  press(where: Where, chord: string): boolean {
    const keys = this.first ? `${this.first} ${chord}` : chord;
    this.first = "";
    clearTimeout(this.timer);
    if (where === "rail" && !this.table.has(`rail ${keys}`)) where = "reader";
    const command = this.table.get(`${where} ${keys}`);
    if (command) {
      void command.run();
      return true;
    }
    if (this.starts.has(`${where} ${chord}`) && keys === chord) {
      this.first = chord;
      this.timer = window.setTimeout(() => (this.first = ""), 1500);
      return true;
    }
    return keys !== chord;
  }
}
