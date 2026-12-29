import { expect, test } from "bun:test";
import { pattern } from "./matches";

const found = (typed: string, text: string) => [...text.matchAll(pattern(typed)!)].map((m) => m[0]);

test("matches any case, across line breaks, and takes symbols as they are", () => {
  expect(found("Invoice", "invoice INVOICES")).toEqual(["invoice", "INVOICE"]);
  expect(found(" purchase  order ", "Purchase\n\u00a0order")).toEqual(["Purchase\n\u00a0order"]);
  expect(found("a.b (c)", "aXb (c) a.b (c)")).toEqual(["a.b (c)"]);
  expect(found("$5*", "$5* $55")).toEqual(["$5*"]);
  expect(pattern("  ")).toBeNull();
});
