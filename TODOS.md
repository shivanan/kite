# TODOs

Deferred from version 1 (see [the plan](docs/PLAN.md)):
- AI features, built on the command layer. Cloud AI may trigger Google's security assessment, so check first.
- Command-line tool. It opens a second way into mail, so it needs access controls.
- Mobile
- Windows and Linux builds. `keychain.rs` and `reader_keys.rs` are Mac only.
- Themes
- Custom shortcuts
- Non-Gmail accounts

Redesign (see [the spec](docs/design/HANDOFF.md)):
- A label takes its colour from Gmail once. Changing the colour in Gmail later isn't noticed.
- Gmail's categories (Promotions, Updates…) aren't tabs. Kite's own parts of the inbox can do the same.
- Photos of senders need another Google permission, so signing in again. Until then, initials.
- Drive links are named after their text in the email, since Kite can't ask Drive.

Calendar:
- Reading and changing have only been tested against a made-up Google Calendar. The real one comes after 5 January 2027.
- Once the login test has passed, delete `test_is_over` in `logins.rs` and what uses it.
- To prove on a "Kite test" calendar, because Google doesn't document it: the answer to adding an ID twice (Kite expects 409), what happens to changed dates after a series is cut short, and whether video links survive "this and following".
- Kite can't move every date of an event that repeats on several set days, or has extra or left-out dates, to another day. It says so.
- Editing the notes of an event with formatting saves them as plain text.
- Reminders have never been seen as real Mac notifications, nor has their Join button. Check with the installed app once a calendar is connected.
- An invitation Google hasn't put on your calendar can't be answered from the email.
- There is no way to disconnect a calendar except removing the account.
- Not planned yet: adding Google Meet links, moving events between accounts, making or sharing whole calendars, rooms, tasks, guests' free times, booking pages, calendars that aren't Google's, searching events.

Needed during version 1:
- Emails you are writing are only on this computer. Gmail's own drafts are listed but can't be edited in Kite.
- Quitting from the Dock or by logging out skips the warning about scheduled emails. They go out when Kite next runs.
- If the connection drops just as Kite saves a scheduled email to Gmail's drafts, a spare draft can be left there. It is never sent.
- Kite does not start by itself when you log in. Add it to Login Items.
- A backup can only be restored by Kite itself, when the mail file is damaged. There is no button for it.
- The signed app only runs on this Mac. Sharing it needs a paid Developer ID and notarisation.
- The first sync of a large inbox is slow: about 80 messages a minute. If it annoys, fetch headers first at a third of the cost.
