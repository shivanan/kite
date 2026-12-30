# The calendar as it is built

How the calendar in Kite looks and behaves today.

Added after the first two, in the same style. It covers the mail, which is left just as it was underneath.

- **Getting there:** `G C`, or the calendar icon at the top of the sidebar. `G I`, `U` or the mail icon go back to the place you left.
- **Sidebar** (216pt, `sidebar`): the two icons, a small month, then every account's calendars under its address. A click shows or hides a calendar in Kite only. Hidden ones have a grey swatch and faint name. Days with events have a dot; the days in view are `row-cursor`.
- **Connecting:** an account without its calendar has a "Connect calendar" button under its address; with none connected, the page offers them all. Trouble is one `danger` line under the address, with "Sign in again" if that would help.
- **Toolbar** (44pt): Today, earlier, later, the month as `title-xl`, and Day / Week / Month / Year.
- **Day and week:** 48pt to the hour, 4pt between days. Hours take turns between 4.5% and 2% `ink` over `surface`, so there are no lines (`surface-sunken` is too close to `surface` in the dark). Whole days, and anything of 24 hours or more, run across the top, which stays in place. It opens on the current time, or at 7 AM. Now is a 2pt `danger` line in today's column only.
- **Month:** a tinted cell for each day. Long events run across the days as bars; the rest are a dot, the time and the title. What doesn't fit is "3 more", which opens the day.
- **Year:** twelve small months. The busier the day, the deeper its `accent-soft`. A click opens the day.
- **Events** are filled with their calendar's tone (`*-soft`, with its `*-ink` for text). Overlapping ones share the width. Past ones are faded, declined ones struck out with no fill, and unanswered or "maybe" ones striped. An event on several calendars shows once, with a dot for each.
- **Event card:** 320pt, `surface-raised` with `shadow-popover`, beside the event. It holds what the attachment rail shows for an invitation, then its calendars, a way to open it in Google Calendar, and Edit and Delete with their keys if you may.
- **Today, beside the inbox** (`rail-width`, `sidebar`): what is left of today once a calendar is connected, whole days first. Each has its calendar's dot, the time and place, then "Now" or "In 12 min" in `accent` within the hour. What you declined or hid isn't there. Meetings have a Join button. A click opens the same event card, beside it; while that is open, `E` and `#` are for the event, not an email. Editing happens on the calendar. Windows under 980pt have no room for it.
- **Event form:** 380pt, the same surface, beside the time it is about. The title is `title`, without a box; the day and hours are `surface-sunken` fields on one line; the rest are rows with a 64pt `ink-muted` label. The last day only shows for something that repeats, and its date only once you choose one. Escape asks before it drops anything you wrote.
- **Typing an event** (`Q`) uses the command menu: one row with the title, and the day, time and place it understood as its `meta`. Enter opens the form.
- **From an email:** the people in it are ghost buttons under Guests ("+ Ana Silva"), gone once added. The event card has one ghost button with a `mail` icon and the subject.
- **Your day, beside an email** (`#day`, at the top of the attachment rail, or alone in it): for the newest invitation, or the newest email with a time still ahead. Hours are 40pt. The time asked for is a solid `accent` block, "Create event", and a click on it or on a free half hour opens the event form beside the rail, over the email. Above it are the words Kite read, then "You're free then" in `label-mint-ink` or what you have. Several times in one email are a segmented control. It isn't there without a calendar.
- **Free times** (in the writing window): a dialog of 580pt with a week of half hours from 7 AM to 9 PM. Free is `surface-sunken`, taken is a grey with the event's name where it starts, chosen is `accent`, past is faded. The text that will go in the email is written under it.
- **Dragging:** across empty time adds, an event moves, its last 6pt stretch it. The new place is a filled block with `shadow-popover`, or `accent-soft` days when it is about whole days; the event itself fades to 40%. Times land on quarters of an hour.
- **Invitations:** Yes, Maybe and No as small `surface-sunken` buttons, yours in `accent`, on the event card and under an invitation in the attachment rail. For the day beside the email they are above its hours instead. There, one `meta` line says what else you have then, and one more if the event has moved since the email.
- **Questions** (which dates, whether to email the guests) use the command menu, so they take one key or one click. Nothing is emailed without the second one.
- **Waiting** to reach Google: an arrow after the title. **Changed by someone else too:** a `danger` line at the top of the calendar list with Choose, which shows both versions side by side.
- **Keys:** `D` `W` `M` `Y` change the view, `J` / `K` or the arrows move in time, `T` is today, `N` / `P` move between events, `Enter` opens one and `Esc` closes it.
