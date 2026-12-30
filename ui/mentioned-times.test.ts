import { expect, test } from "bun:test";
import { timesAhead, timesIn } from "./mentioned-times";

/** A Tuesday. */
const SENT = new Date(2026, 11, 29, 12, 0);
const said = (text: string, date = SENT.getTime(), message = 0) => ({ message, date, text });
const found = (text: string) => timesIn(said(text)).map((m) => `${m.start.slice(5)}-${m.end.slice(11)}`);

/** The email, and the times in it. */
const EMAILS: [string, string[]][] = [
  ["Can we meet Thursday at 3pm?", ["12-31T15:00-16:00"]],
  ["Can we meet at 3 p.m. on Thursday?", ["12-31T15:00-16:00"]],
  ["Are you free tomorrow at 3?", ["12-30T15:00-16:00"]],
  ["How about tomorrow morning at 10, or Friday 2-3pm?", ["12-30T10:00-11:00", "01-01T14:00-15:00"]],
  ["Thursday or Friday at 3pm both work", ["12-31T15:00-16:00", "01-01T15:00-16:00"]],
  ["Thursday at 2pm or 4pm would be good", ["12-31T14:00-15:00", "12-31T16:00-17:00"]],
  ["3pm Thursday or 10am Friday", ["12-31T15:00-16:00", "01-01T10:00-11:00"]],
  ["Let's do Thursday, January 7 at 14:30 for 45 minutes.", ["01-07T14:30-15:15"]],
  ["Let's do Thursday the 7th of January between 2 and 4pm", ["01-07T14:00-16:00"]],
  ["A 30-minute call on Monday at 11:30 am?", ["01-04T11:30-12:00"]],
  ["Date: Thu, Jan. 7, 2027\nTime: 10:00 AM - 11:30 AM", ["01-07T10:00-11:30"]],
  ["Dinner tonight at 8?", ["12-29T20:00-21:00"]],
  ["Lunch on Wednesday at noon", ["12-30T12:00-13:00"]],
  ["Wednesday 11-1pm", ["12-30T11:00-13:00"]],
  ["Can you do Monday at 1:30?", ["01-04T13:30-14:30"]],
  ["I was wondering if Thursday at 3pm works. Why not Friday at 9am?", ["12-31T15:00-16:00", "01-01T09:00-10:00"]],
  ["Thursday at 3pm doesn't work for me, but Friday at 10am does", ["01-01T10:00-11:00"]],
  ["It moved from Thursday 3pm to Friday 2pm", ["01-01T14:00-15:00"]],
  ["The day after tomorrow at 5pm", ["12-31T17:00-18:00"]],
  // Nothing to put on a calendar
  ["Please send it by Thursday at 3pm", []],
  ["The sale ends Friday at 11:59pm", []],
  ["We spoke last Thursday at 3pm", []],
  ["Let's talk on Thursday", []],
  ["The office is open Monday to Friday, 9am to 5pm", []],
  ["Opening hours: Saturday 9am-1pm", []],
  ["Sent: Monday, December 28, 2026 3:14 PM", []],
  ["Your order from Dec 20 at 3:14 PM", []],
  ["Meet me Thursday at 3 Main Street", []],
  ["Invoice 2027-01-07 for $3.50, 8 January", []],
  ["Version 3.10 comes out Thursday with 40% more", []],
];

for (const [text, times] of EMAILS) test(text.replace("\n", " / "), () => expect(found(text)).toEqual(times));

test("a time in another zone is put on your clock", () => {
  const at = (text: string) => timesIn(said(text)).map((m) => [new Date(m.start).toISOString().slice(0, 16), m.words]);
  expect(at("Thursday at 3pm EST")).toEqual([["2026-12-31T20:00", "Thursday at 3pm EST"]]);
  expect(at("Thursday 15:00 (UTC+5:30)")).toEqual([["2026-12-31T09:30", "Thursday 15:00 (UTC+5:30)"]]);
  expect(at("Thursday at 10am New York time")).toEqual([["2026-12-31T15:00", "Thursday at 10am New York time"]]);
  expect(at("Thursday at 3pm SGT / 7am UTC")).toHaveLength(1);
  // In summer, although it is called EST.
  expect(at("July 8, 2027 at 3pm EST")[0][0]).toBe("2027-07-08T19:00");
});

test("the newest email with a time still ahead counts", () => {
  const now = new Date(2026, 11, 31, 16, 30);
  const [first, second, third] = [said("Thursday at 3pm?"), said("Friday at 10am, or Thursday at 9am?", undefined, 1), said("Great, thanks!", undefined, 2)];
  expect(timesAhead([first, second, third], now).map((m) => [m.message, m.start])).toEqual([[1, "2027-01-01T10:00"]]);
  expect(timesAhead([first, third], now)).toEqual([]);
});
