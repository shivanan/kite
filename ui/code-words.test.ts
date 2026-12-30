import { expect, test } from "bun:test";
import { grouped, inShort, timeLeft, type CodeCard } from "./code-words";

const card = (more: Partial<CodeCard>) => ({ kind: "code", value: "482913", name: "verification code", date: 0, expires: null, ...more }) as CodeCard;

test("codes are grouped to be read", () => {
  expect(["482913", "12345678", "4471", "90210", "XQZ-7HJ", "A1B2C3"].map(grouped)).toEqual(["482 913", "1234 5678", "4471", "90210", "XQZ-7HJ", "A1B2C3"]);
});

test("the time left is only a promise if the email made one", () => {
  const left = (expires: number | null, now: number) => timeLeft({ date: 0, expires }, now * 1000).words;
  expect([left(600_000, 202), left(600_000, 591), left(600_000, 600), left(864e5, 60), left(6048e5, 60)]).toEqual(["expires in 6:38", "expires in 0:09", "expired", "expires in 23 h", "expires in 6 days"]);
  expect([left(null, 5), left(null, 185), left(null, 9000)]).toEqual(["just arrived", "arrived 3 min ago", ""]);
  expect(timeLeft({ date: 0, expires: 600_000 }, 541_000).urgent).toBe(true);
});

test("rows say it in short", () => {
  expect(inShort(card({ expires: 600_000 }))).toBe("Code 482 913 · expires in 10 minutes");
  expect(inShort(card({}))).toBe("Code 482 913");
  expect(inShort(card({ kind: "link", name: "sign-in link", expires: 864e5 }))).toBe("Sign-in link · expires in 24 hours");
});
