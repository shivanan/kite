import { expect, test } from "bun:test";

// Only the numbers: the rest needs a page.
globalThis.document ??= { getElementById: () => null } as unknown as Document;
const { percents } = await import("./ai-check");

test("percentages always add up", () => {
  expect(percents([0, 0.6, 0.4])).toEqual([0, 60, 40]);
  expect(percents([1 / 3, 1 / 3, 1 / 3]).reduce((a, b) => a + b)).toBe(100);
  expect(percents([0.005, 0, 0.995])).toEqual([1, 0, 99]);
  expect(percents([0, 0, 0])).toEqual([0, 0, 0]);
});
