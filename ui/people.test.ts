import { expect, test } from "bun:test";
import { addressOf, companyOf, isComplete, isOutside, mentionIn, nameOf, splitPeople, whoMatches } from "./people";

test("people are read from an address line", () => {
  expect(splitPeople('"Lee, Ann" <Ann@x.test>, bob@x.test, ')).toEqual(['"Lee, Ann" <Ann@x.test>', "bob@x.test"]);
  expect(addressOf('"Lee, Ann" <Ann@x.test>')).toBe("ann@x.test");
  expect(nameOf('"Lee, Ann" <Ann@x.test>')).toBe("Lee, Ann");
  expect(nameOf("bob@x.test")).toBe("bob@x.test");
});

test("@ and + start a mention only before a name or an address", () => {
  expect(mentionIn("Hi @ann")).toEqual({ sign: "@", typed: "ann", start: 3 });
  expect(mentionIn("+Ann\u00a0Le")).toEqual({ sign: "+", typed: "Ann Le", start: 0 });
  expect(mentionIn("@Ann and +bo")).toEqual({ sign: "+", typed: "bo", start: 9 });
  expect(mentionIn("(+7up@x.test")).toEqual({ sign: "+", typed: "7up@x.test", start: 1 });
  expect(mentionIn("+ann+work@x.test")?.typed).toBe("ann+work@x.test");
  for (const text of ["ann@x.test", "call +94 77", "+1", "2 + b", "a+b", "@", "@Ann ", "@one two three four"]) expect(mentionIn(text)).toBeNull();
});

test("a complete address comes first, then people on the email, each once", () => {
  const known = ["Ann Lee <ann@x.test>", "Anna <anna@x.test>"];
  expect(whoMatches("ann", ["anna@x.test"], known)).toEqual(["anna@x.test", "Ann Lee <ann@x.test>"]);
  expect(whoMatches("ann@x.te", [], known)[0]).toBe("ann@x.te");
  expect(whoMatches("Ann@x.test", [], known)[0]).toBe("Ann Lee <ann@x.test>");
});

test("semicolons and new lines split people too", () => {
  expect(splitPeople('"Lee; Ann" <ann@x.test>; bob@x.test\ncat@x.test')).toEqual(['"Lee; Ann" <ann@x.test>', "bob@x.test", "cat@x.test"]);
  expect([" Ann <ann@x.test> ", "ann@x.test", "ann", "ann@x", "Ann <ann>"].map(isComplete)).toEqual([true, true, false, false, false]);
});

test("outside means another domain than your organisation's", () => {
  expect(companyOf("me@Company.com")).toBe("company.com");
  for (const email of ["me@gmail.com", "me@yahoo.co.uk", "me@icloud.com", ""]) expect(companyOf(email)).toBeNull();
  const outside = (person: string) => isOutside(person, "company.com");
  expect(["a@company.com", "A <a@UK.Company.com>", "half-typed"].map(outside)).toEqual([false, false, false]);
  expect(["a@other.com", "a@notcompany.com", "a@company.com.evil.test", '"a@company.com" <a@gmail.com>'].map(outside)).toEqual([true, true, true, true]);
});
