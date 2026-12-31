import { expect, test } from "bun:test";

// The module looks up elements when it loads.
(globalThis as Record<string, unknown>).document = { getElementById: () => null };
const { setups } = await import("./assistants");

test("each assistant gets something it can use", () => {
  const [code, claude, chatgpt] = setups("/Applications/Kite.app/Contents/MacOS/kite").map((s) => s.copy);
  expect(code).toBe("claude mcp add --scope user kite -- /Applications/Kite.app/Contents/MacOS/kite mcp");
  expect(JSON.parse(`{${claude}}`)).toEqual({ kite: { command: "/Applications/Kite.app/Contents/MacOS/kite", args: ["mcp"] } });
  expect(chatgpt).toBe("/Applications/Kite.app/Contents/MacOS/kite");
});

test("odd folder names survive a terminal", () => {
  expect(setups("/Users/ann/My 'apps'/kite")[0].copy).toBe("claude mcp add --scope user kite -- '/Users/ann/My '\\''apps'\\''/kite' mcp");
});
