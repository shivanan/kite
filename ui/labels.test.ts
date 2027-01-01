import { expect, test } from "bun:test";
import { isClutter } from "./labels";

test("only Superhuman's own labels are clutter", () => {
  expect(["[Superhuman]", "[Superhuman]/AI/Marketing", "[superhuman]/Muted"].every(isClutter)).toBe(true);
  expect(["Superhuman", "Work/[Superhuman]/AI", "[Superhuman] invoices", "Receipts"].some(isClutter)).toBe(false);
});
