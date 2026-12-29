import type { Command } from "./commands";
import type { Composer } from "./compose";

/** The shortcuts of a window with an email in it. The main window only lists them, so it has no composer. */
export const writingCommands = (composer?: Composer, close: () => unknown = () => {}, menu: () => unknown = () => {}): Command[] => ([
  { name: "Command menu", keys: ["cmd+k"], run: menu, hidden: true },
  { name: "Close draft", menuGroup: "Email", keys: ["escape"], run: close },
  { name: "Send", menuGroup: "Sending", keys: ["cmd+enter"], run: () => composer!.send(false, false) },
  { name: "Send and mark done", menuGroup: "Sending", keys: ["cmd+shift+enter"], run: () => composer!.send(false, true) },
  { name: "Send instantly", menuGroup: "Sending", keys: ["cmd+shift+z"], run: () => composer!.send(true, false) },
  { name: "Send later", menuGroup: "Sending", keys: ["cmd+shift+l"], run: () => composer!.sendLater() },
  { name: "Remind me", menuGroup: "Sending", keys: ["cmd+shift+h"], run: () => composer!.remind() },
  { name: "Use snippet", menuGroup: "Email", keys: ["cmd+;"], run: () => composer!.snippet() },
  { name: "Insert free times", menuGroup: "Email", keys: [], run: () => composer!.freeTimes() },
  { name: "To", menuGroup: "Go to", keys: ["cmd+shift+o"], run: () => composer!.focus("to") },
  { name: "Cc", menuGroup: "Go to", keys: ["cmd+shift+c"], run: () => composer!.focus("cc") },
  { name: "Bcc", menuGroup: "Go to", keys: ["cmd+shift+b"], run: () => composer!.focus("bcc") },
  { name: "From", menuGroup: "Go to", keys: ["cmd+shift+f"], run: () => composer!.focus("from") },
  { name: "Subject", menuGroup: "Go to", keys: ["cmd+shift+s"], run: () => composer!.focus("subject") },
  { name: "Attach", menuGroup: "Email", keys: ["cmd+shift+u"], run: () => composer!.attach() },
  { name: "Discard draft", menuGroup: "Email", keys: ["cmd+shift+,"], run: () => composer!.discard() },
  { name: "Move introducer to Bcc", menuGroup: "People", keys: ["cmd+shift+i"], run: () => composer!.intro() },
  { name: "Bold", menuGroup: "Format", keys: ["cmd+b"], run: () => composer!.format("bold") },
  { name: "Italic", menuGroup: "Format", keys: ["cmd+i"], run: () => composer!.format("italic") },
  { name: "Underline", menuGroup: "Format", keys: ["cmd+u"], run: () => composer!.format("underline") },
  { name: "Strikethrough", menuGroup: "Format", keys: ["cmd+shift+x"], run: () => composer!.format("strikeThrough") },
  { name: "Link", menuGroup: "Format", keys: ["cmd+shift+k"], run: () => composer!.link() },
  { name: "Colour", menuGroup: "Format", keys: ["cmd+o"], run: () => composer!.colour() },
  { name: "Numbered list", menuGroup: "Format", keys: ["cmd+shift+7"], run: () => composer!.format("insertOrderedList") },
  { name: "Bulleted list", menuGroup: "Format", keys: ["cmd+shift+8"], run: () => composer!.format("insertUnorderedList") },
  { name: "Quote", menuGroup: "Format", keys: ["cmd+shift+9"], run: () => composer!.format("formatBlock", "blockquote") },
  { name: "Increase indent", menuGroup: "Format", keys: ["cmd+]"], run: () => composer!.format("indent") },
  { name: "Decrease indent", menuGroup: "Format", keys: ["cmd+["], run: () => composer!.format("outdent") },
] as Omit<Command, "group" | "where">[]).map((c) => ({ ...c, group: "Writing", where: ["compose"] }));
