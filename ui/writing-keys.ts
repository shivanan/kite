import type { Command } from "./commands";
import type { Composer } from "./compose";

/** The shortcuts of a window with an email in it. The main window only lists them, so it has no composer. */
export const writingCommands = (composer?: Composer, close: () => unknown = () => {}): Command[] => ([
  { name: "Close draft", keys: ["escape"], run: close },
  { name: "Send", keys: ["cmd+enter"], run: () => composer!.send(false, false) },
  { name: "Send and mark done", keys: ["cmd+shift+enter"], run: () => composer!.send(false, true) },
  { name: "Send instantly", keys: ["cmd+shift+z"], run: () => composer!.send(true, false) },
  { name: "Send later", keys: ["cmd+shift+l"], run: () => composer!.sendLater() },
  { name: "Remind me", keys: ["cmd+shift+h"], run: () => composer!.remind() },
  { name: "Use snippet", keys: ["cmd+;"], run: () => composer!.snippet() },
  { name: "To", keys: ["cmd+shift+o"], run: () => composer!.focus("to") },
  { name: "Cc", keys: ["cmd+shift+c"], run: () => composer!.focus("cc") },
  { name: "Bcc", keys: ["cmd+shift+b"], run: () => composer!.focus("bcc") },
  { name: "From", keys: ["cmd+shift+f"], run: () => composer!.focus("from") },
  { name: "Subject", keys: ["cmd+shift+s"], run: () => composer!.focus("subject") },
  { name: "Attach", keys: ["cmd+shift+u"], run: () => composer!.attach() },
  { name: "Discard draft", keys: ["cmd+shift+,"], run: () => composer!.discard() },
  { name: "Move introducer to Bcc", keys: ["cmd+shift+i"], run: () => composer!.intro() },
  { name: "Bold", keys: ["cmd+b"], run: () => composer!.format("bold") },
  { name: "Italic", keys: ["cmd+i"], run: () => composer!.format("italic") },
  { name: "Underline", keys: ["cmd+u"], run: () => composer!.format("underline") },
  { name: "Strikethrough", keys: ["cmd+shift+x"], run: () => composer!.format("strikeThrough") },
  { name: "Link", keys: ["cmd+k"], run: () => composer!.link() },
  { name: "Colour", keys: ["cmd+o"], run: () => composer!.colour() },
  { name: "Numbered list", keys: ["cmd+shift+7"], run: () => composer!.format("insertOrderedList") },
  { name: "Bulleted list", keys: ["cmd+shift+8"], run: () => composer!.format("insertUnorderedList") },
  { name: "Quote", keys: ["cmd+shift+9"], run: () => composer!.format("formatBlock", "blockquote") },
  { name: "Increase indent", keys: ["cmd+]"], run: () => composer!.format("indent") },
  { name: "Decrease indent", keys: ["cmd+["], run: () => composer!.format("outdent") },
] as Omit<Command, "group" | "where">[]).map((c) => ({ ...c, group: "Writing", where: ["compose"] }));
