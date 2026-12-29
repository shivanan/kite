import { expect, test } from "bun:test";
import { parseEvent, ruleInWords } from "./event-words";

/** A Tuesday, 3:10 PM. */
const now = new Date(2026, 11, 29, 15, 10);
const read = (typed: string) => {
  const { title, place, rule, start, end, guessed } = parseEvent(typed, now);
  return [title, start.slice(5), end.slice(start.length > 10 && end.slice(0, 10) === start.slice(0, 10) ? 11 : 5), place && `@${place}`, rule, guessed && "guessed"].filter(Boolean).join(" | ");
};

test("rules in words", () => {
  const words = ["", "FREQ=DAILY", "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH", "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "FREQ=YEARLY;UNTIL=20270301"].map(ruleInWords);
  expect(words).toEqual(["", "Every day", "Every 2 weeks on Mon, Thu", "Every week on weekdays", "Every year until 2027-03-01"]);
});

test("typed events", () => {
  const cases: Record<string, string> = {
    "Lunch with Ann Friday 1pm for 45 min": "Lunch with Ann | 01-01T13:00 | 13:45",
    "lunch at Nobu tomorrow 12:30": "lunch | 12-30T12:30 | 13:30 | @Nobu",
    "Call Ben 5pm": "Call Ben | 12-29T17:00 | 18:00",
    "Call Ben 9am": "Call Ben | 12-30T09:00 | 10:00",
    "Call Ben today 9am": "Call Ben | 12-29T09:00 | 10:00",
    "Tuesday 5pm gym": "gym | 12-29T17:00 | 18:00",
    "Tuesday 9am gym": "gym | 01-05T09:00 | 10:00",
    "Dentist at 3": "Dentist | 12-30T15:00 | 16:00",
    "Dentist at 11 on 5 Jan": "Dentist | 01-05T11:00 | 12:00",
    "Review 2-3pm tomorrow": "Review | 12-30T14:00 | 15:00",
    "Review 11-1pm tomorrow": "Review | 12-30T11:00 | 13:00",
    "Review tomorrow from 9:15 to 10:00": "Review | 12-30T09:15 | 10:00",
    "Review tomorrow 14:00–15:30": "Review | 12-30T14:00 | 15:30",
    "Party Sat 10pm-2am": "Party | 01-02T22:00 | 01-03T02:00",
    "Train tonight for 1h 30m": "Train | 12-29T19:00 | 20:30",
    "Nap this afternoon for half an hour": "Nap | 12-29T14:00 | 14:30",
    "Yoga tomorrow morning": "Yoga | 12-30T09:00 | 10:00",
    "Walk at noon for 1.5 hours": "Walk | 12-30T12:00 | 13:30",
    "Ann's birthday Jan 14": "Ann's birthday | 01-14 | 01-15",
    "Offsite Jan 5-8": "Offsite | 01-05 | 01-09",
    "Offsite 5 to 8 January": "Offsite | 01-05 | 01-09",
    "Offsite Monday to Wednesday": "Offsite | 01-04 | 01-07",
    "Holiday from Jan 30 to Feb 2": "Holiday | 01-30 | 02-03",
    "Trip Friday for 3 days": "Trip | 01-01 | 01-04",
    "Stand-up every weekday 9:30 for 15 min": "Stand-up | 12-30T09:30 | 09:45 | FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
    "Gym every Monday and Thursday 7am": "Gym | 12-31T07:00 | 08:00 | FREQ=WEEKLY;BYDAY=MO,TH",
    "Swim every Friday at 6pm until March 1": "Swim | 01-01T18:00 | 19:00 | FREQ=WEEKLY;UNTIL=20270301",
    "Rent every month Jan 1": "Rent | 01-01 | 01-02 | FREQ=MONTHLY",
    "1:1 with Ben every other week Thursday 10am": "1:1 with Ben | 12-31T10:00 | 11:00 | FREQ=WEEKLY;INTERVAL=2",
    // Only what is surely about time is taken.
    "Read chapter 5": "Read chapter 5 | 12-29T15:30 | 16:30 | guessed",
    "Look at slides": "Look at slides | 12-29T15:30 | 16:30 | guessed",
    "Plan May offsite with Tom": "Plan May offsite with Tom | 12-29T15:30 | 16:30 | guessed",
    "Buy 2 tickets for 3 people Friday": "Buy 2 tickets for 3 people | 01-01 | 01-02",
    "Morning run tomorrow 7am": "Morning run | 12-30T07:00 | 08:00",
    "Visit 24-7 shop at 25:00": "Visit 24-7 shop at 25:00 | 12-29T15:30 | 16:30 | guessed",
    "Meet 31 February": "Meet 31 February | 12-29T15:30 | 16:30 | guessed",
    "": "12-29T15:30 | 16:30 | guessed",
  };
  expect(Object.fromEntries(Object.keys(cases).map((typed) => [typed, read(typed)]))).toEqual(cases);
});
