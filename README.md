# Kite

A fast, local, keyboard-driven Gmail client. See [the plan](docs/PLAN.md).

**Status:** build step 5, ready for everyday use. You can read, search, archive, label, bin, write, send, snooze, schedule emails, set reminders, use snippets and split the inbox. With accounts connected, all of this changes your real mail: even looking at an email for a second marks it read in Gmail.

## Run it
```
bun install
bunx tauri dev                    # your accounts
KITE_DEMO=2000 bunx tauri dev     # 2,000 made-up emails, no network
```
Without an account, Kite opens with **Continue with Google**, for your mail and calendar. It asks once for the client file described [below](#check-it-against-real-google-accounts) and keeps it in the Keychain.

Accounts you signed in to with `risk_check` appear there and under **Add account**. Connect them there; don't sign in again, or the 8-day login test starts over. macOS will ask to let Kite read the Keychain: choose **Always Allow**, and it asks only once.

For everyday use, build the app and drag it to Applications:
```
./scripts/build-app.sh
```
It is signed with your own Apple Development certificate. `./scripts/build-app.sh --share` makes a disk image for other Macs instead; [signing](docs/SIGNING.md) says what that needs. To start it when you log in, add it in System Settings > General > Login Items. Quit it before running `tauri dev`: only one copy can be open.

Keys: `Cmd+K` runs any command or search, and `?` shows every shortcut. `Z` undoes the last action, including a send within 10 seconds; `Cmd+Shift+Z` skips that wait. See [all shortcuts](docs/SHORTCUTS.md).

Every email you write, answer or forward has a window of its own, so you can keep reading. ``Cmd+` `` switches between windows. Closing one saves the email in Drafts. If you select words in an email before you reply, they are quoted above your answer.

`Cmd+K` works there too: every way to send, removing people outside your organisation, and showing the quoted text. People in To, Cc and Bcc can be selected, dragged to another line and deleted. Pictures you paste or drop on the text go into it; files, and anything dropped above the text, are attached. In an answer, **Include original attachments** there adds the files of the email you are answering, and **Include attachments from conversation** lets you choose from every file in the conversation.

The bar at the bottom formats the text: size, bold, italic, underline, strikethrough, colour, links, lists, quotes and indents. It shows what the cursor is in, and pointing at a button shows its key.

While writing, `@` and a name or address mentions someone, and `+` also adds them to the email unless they are already on it.

Actions work offline and reach Gmail when you're back online. Emails you are writing stay on this computer until you send or schedule them.

One-time codes and sign-in links that arrive show as cards above the inbox for up to half an hour, and at the top of their email. `Cmd+Shift+C` copies the newest code, from any app while there is one, and the clipboard is cleared after 90 seconds. Only emails whose sender Gmail confirmed get a card. All of this happens on your Mac.

If Kite misses a code or picks the wrong one, [docs/CODES.md](docs/CODES.md) says how to improve and test it.

Closing the window keeps Kite running, so snoozed and scheduled mail is on time. Click it in the Dock to bring it back; `Cmd+Q` quits, after sending any email still in its 10 seconds. (Quitting from the Dock, logging out or shutting down can't wait for that: such an email goes back to Drafts, and Kite says so when it next opens.) Whatever came due while Kite was closed or the Mac was asleep happens once Kite is running and online again. Snoozed mail has the label `Kite/Snoozed` in Gmail. Snoozes and reminders are the same on all your Macs: a hidden label in Gmail holds the time, such as `Kite/Snoozed/2026-12-31 08:00 UTC`, and Kite deletes it a week later. Whichever Mac is awake brings the email back. Every Mac needs this version, because older ones return snoozed mail at once. Scheduled emails go out from the Mac where you scheduled them.

The inbox fills the window, with mailboxes and accounts in the sidebar; **More** there holds the rest, including your labels. Labels that Superhuman made (`[Superhuman]/…`) are left out of the lists and the sidebar, and `G` then `L` still finds them. An open email shows all its labels below the subject. The inbox starts split into Primary and Other. `Cmd+K` also has **Light mode**, **Dark mode** and **Auto mode**, which follows the Mac. Use `Cmd+K` to add a part, such as `from:@company.com`, or to remove one. Without parts, it is one list again, and the **+** stays.

Of what Gmail sorts by itself, only Primary is there at first. For Important, Promotions, Social, Updates and Forums, choose **Gmail's tabs** from the **+** after the parts, or **Choose Gmail's tabs for the inbox** in `Cmd+K`, and tick the ones you like. Important comes first. Emails go to your own parts first, then Important, then Gmail's tabs, so nothing important hides under Promotions. A conversation is where its newest email is. `category:promotions` works in searches too.

In a conversation, `/` searches just that one: `Enter` and `Shift+Enter` go through the matches, and the strip on the left shows which emails have any. It leaves out quoted text unless you switch on **Quoted text**.

Search understands `from:`, `to:`, `subject:`, `is:unread`, `is:starred`, `in:inbox`, `in:sent`, `has:attachment` and quotes offline. Gmail answers everything else.

Kite keeps your inbox, the last year, and everything starred, snoozed or drafted on your Mac. Older mail stays in Gmail until you search for it, scroll down to it or open its conversation; then it stays here too. That needs a connection, and Google allows about 100 emails a minute, so scrolling far back takes patience. To have everything offline, tick **Download all mail** in the status window. Unticking it later deletes nothing.

A conversation fills the window: a stop for each email on the left (`N` and `P` move between them), its attachments on the right (`Shift+A`) and at the top of the email they came in, and `U` to go back. Signature images are left out of the attachments; **Show** lists them. Calendar files show their event, and video meetings and shared files (Google Drive, Dropbox, SharePoint, OneDrive) are listed below the attachments. Kite recognises those by their address alone and never contacts the services. In the list, each conversation shows its attachments; click one for Quick Look, or press `Cmd+O`.

`G` then `C` opens your calendars, and `G` then `I` goes back to where you were. `D`, `W`, `M` and `Y` show a day, week, month or year; `J` and `K` move on and back; `T` is today. Click a calendar in the sidebar to show or hide it. Kite keeps a copy of your Google calendars and looks for changes every minute, or every 5 when you are in another app.

Once a calendar is connected, the inbox shows the rest of today on its right. Click an event for its details, or **Join** for its meeting. `Shift+A` goes there and `Option+Cmd+0` hides it.

Below it, **Plan your day** has when your first meeting starts, when the last one ends, and what is still free in between. **Block** keeps a free time for yourself: it adds "Blocked time" to your calendar, where others see you as busy. If a meeting lands in it, the plan says so, and **Adjust** offers to split, shorten, move or remove it. `Z` undoes each of these. Meetings are whatever takes up time on your own calendars that are shown; whole days, what you declined and gaps under 15 minutes don't count. With several accounts, Kite asks once which calendar to use; **Choose the calendar for blocked time** in the command menu changes that.

`C` adds an event, or drag across empty time. Drag an event to move it, or its lower edge to change how long it is. `E` edits and `#` deletes the open event, or the one under the mouse. The Duplicate icon on an event, also under `Cmd+K`, opens the form for a new one with the same details, guests and repeats; nothing is added until you save it. If an event repeats, Kite asks which dates you mean; if it has guests, whether Google should email them. Nobody is emailed without that. Every change shows at once, waits 10 seconds for `Z`, then goes to Google. `Z` still works afterwards, unless guests were told or the event was deleted. Without a connection changes wait, marked with an arrow. If somebody else changed the same thing meanwhile, the sidebar asks whose version to keep.

Tick **Google Meet link** in the form to give an event a video call, or untick it to take the link away. Google makes the link when the event reaches it, about 10 seconds after you save, and puts it in the invitation. Calls from other services, such as Zoom, stay as they are.

`Q` adds an event from words, such as "Lunch with Ann Friday 1pm for 45 min". It shows what it understood as you type, then opens the form, and nothing is saved until you save it there. **Make an event from this email** in the command menu takes the subject as the title and offers the people as guests; nobody is added until you click them. The form opens over the email, so you can go on reading. The event then has a link back to the email, which stays on this Mac.

While writing, **Insert free times** in the command menu shows your week. Drag over the times you can offer, and they go into the email as text with your time zone. Only your own calendars that are shown count as busy, and whole-day events marked "free" in Google don't.

When an email has an invitation or talks about a time, such as "can we meet Thursday at 3pm?", that day of your calendar shows beside it with the time marked. Click the time, or any free half hour, to start an event there. **Make an event from this email** in the command menu (also under "Create an event" and "Create a meeting") starts with that time too. Kite only takes a day together with a time of day, and shows the words it read, so you can check. Your own time zone counts unless the email names another. If it reads one wrong, `ui/mentioned-times.ts` is where to improve it, with example sentences in `mentioned-times.test.ts`.

An invitation has Yes, Maybe and No beside the email, with what else you have then. They appear once Google has put the event on your calendar.

Kite reminds you of events at the times set in Google Calendar, for the calendars you show and only while it is running. macOS asks once whether it may. **Status** has the switch, and says if macOS doesn't allow them. They need the installed app; from the project folder they only show inside Kite. If Google Calendar or another app reminds you too, turn one of them off.

## Checking for AI
**Check for AI**, in the sidebar beside an email and under `Cmd+K`, asks [Pangram](https://www.pangram.com) whether AI wrote it. It checks the words you selected, or else what the sender wrote above the signature and the quoted email. It is an estimate and can be wrong.

It needs an API key of your own, which Kite asks for the first time and keeps in the Keychain. **Pangram API key** under `Cmd+K` shows the credits you have left, and changes or removes the key. Only the text you check is sent, and only when you ask. Pangram charges your account for it and may keep it in your history there. Kite doesn't pay twice for the same text while it is open, and asks first above 2,000 words.

## Claude and ChatGPT
Kite can let assistants on this Mac look things up in your mail and calendar, over the [Model Context Protocol](https://modelcontextprotocol.io). It is off until you press `Cmd+K`, choose **Use Kite from Claude or ChatGPT**, turn it on and tick the accounts they may use. The buttons there copy what Claude Code, the Claude app and the ChatGPT app each need, and say where it goes. Codex shares the ChatGPT app's settings. ChatGPT on the web can't reach your Mac.

- **They can read:** search, conversations, names of attachments, events and free times, in the ticked accounts only.
- **With "Let them make changes":** write drafts and replies, archive, label, snooze, and add or change events. Kite says so each time, and `Z` undoes all but the drafts.
- **They can't:** send or delete email, unsubscribe, invite people, change events that have guests, or change settings.

What an assistant reads goes to the company that runs it. Emails about sign-in codes, sign-in links and passwords are held back, but Kite won't recognise every one. An email may also contain text meant to mislead an assistant, so check a draft and its recipients before you send it. What they asked for is listed in the same window, without its content.

Kite has to be open. The assistant starts `kite mcp`, which passes each request to it through a socket in Kite's folder that only you can open; nothing listens on the network. To try it with made-up mail, start `kite mcp` with `KITE_FOLDER` set to the sample's folder, `kite-sample-…` in `$TMPDIR`.

## Looking after it
**Status**, opened by the line at the bottom of the sidebar or with `Cmd+K`, shows how each account is doing, the last backup and what Kite did to your mail. It lists actions, not every email you opened.

Once a day, Kite asks GitHub whether there is a newer version and says so above the list. **Download** opens its page, and **Not now** hides it until the next one. The question contains nothing about you or your mail. Turn it off under **Status**; **Check for Updates…** in the Kite menu, or in `Cmd+K`, still asks. To update, quit Kite and drag the new one to Applications.

Mail is kept in `~/Library/Application Support/kite`. Gmail has a copy of it, but not of your drafts, snooze times, snippets, inbox parts and settings, so Kite copies those to `backups` there every hour. It keeps one copy a day for two weeks, and one from before each upgrade. Attachments on unsent emails are not in the backups.

If the mail file is damaged, Kite moves it to a `damaged-…` folder, restores the newest backup and downloads your mail again. Scheduled emails come back as drafts, so nothing is sent twice. Delete the `damaged-…` folder yourself once all is well. Kite stops downloading when less than 1 GB is free.

Removing an account, also in **Status**, deletes its mail, login and backups from this Mac. Gmail keeps everything. To withdraw Kite's access completely, remove it at [your Google Account](https://myaccount.google.com/connections).

## Test it
```
cargo test --workspace      # login, sync, search, actions, sending, snooze, backups, email sanitising
bun test ui scripts         # understanding times such as "3pm friday", and the design tokens
./scripts/window-test.sh    # real key presses in real but invisible windows, so you can keep working
KITE_DEMO=20000 ./scripts/window-test.sh
cargo run --release -p kite-core --example speed_check   # 100,000 messages
```

## Website
`site/` is the page at https://shivanan.github.io/kite/, published by every push to `main` that changes it. `./scripts/site-pictures.sh` takes its pictures again, with made-up mail. `privacy.html` says what Kite keeps and whom it contacts, so update it, and its date, when that changes.

## Connect your calendars
Each account's calendar has a login of its own, so trouble with one never stops your mail.
1. In [Google Cloud](https://console.cloud.google.com), enable the **Google Calendar API** in every project Kite uses. A Workspace admin may have to allow it.
2. In Kite, press `G` then `C` and choose **Connect** for each account. Leave every box ticked on Google's page.

Kite asks to see your calendars and to see and change what is on them, not to share or delete them.

Before the first one, you can see that adding, changing and deleting work with the real Google Calendar. Make a calendar called **Kite test** there, and **Kite test 2** to check moving between calendars, then run this and sign in to the same account:
```
cargo run -p kite-core --example calendar_check -- ~/Downloads/client_secret_XXXX.json
```
It changes nothing on any other calendar, emails nobody, and removes its events afterwards. The sign-in isn't kept.

## Check it against real Google accounts
In [Google Cloud](https://console.cloud.google.com):
1. Create a project and enable the **Gmail API**.
2. Set up the Google Auth Platform with audience **External**.
3. Set the publishing status to **In production**. In "Testing", logins expire after 7 days.
4. Create an OAuth client of type **Desktop app** and download its JSON file. Keep it out of git.

Then sign in. Google will warn that the app is unverified, which is expected for your own app.
```
cargo run -p kite-core --example risk_check -- login ~/Downloads/client_secret_XXXX.json
cargo run -p kite-core --example risk_check -- send you@example.com   # emails you, from you
cargo run -p kite-core --example risk_check -- check                  # run again 8 days after your last sign-in
```
Sign in with one personal Gmail and one Workspace account. Logins are kept in the macOS Keychain.

## Layout
- `crates/kite-core`: everything without a user interface. `sync.rs` keeps `store.rs` (SQLite) matching `gmail.rs`, and `calendar_sync.rs` does the same for `google_calendar.rs`. Both send their requests through `google.rs`, paced by `quota.rs`.
- `src-tauri`: the Mac app. `app.rs` holds the commands the interface calls; `act.rs` holds those that change mail; `health.rs` holds status, backups and removing accounts; `reader_keys.rs` handles key presses inside emails.
- Email pages are built by `email_html.rs`; `attachments.rs` decides what counts as an attachment, `links.rs` finds shared files and meetings, `codes.rs` finds one-time codes and sign-in links, `calendar.rs` reads invitations, `event_emails.rs` remembers which email an event came from, `agenda.rs` keeps the events of your calendars, what is left of today and what takes up your time in it (`ui/day-plan.ts` finds the free time and ways around a conflict), `reminders.rs` works out when to remind you, `event_changes.rs` queues what you change on them and `event_sender.rs` takes that to Google, `repeats.rs` works out when they repeat and `quotes.rs` folds quoted emails.
- `ui`: the interface. Every shortcut is in the table in `main.ts`; `rows.ts` and `sidebar.ts` make up the inbox; `strip.ts` and `rail.ts` are the two sides of a conversation.
- `docs/design`: the design. Colours, type and sizes come from its `tokens.json`; after changing it, run `bun run tokens`.

## License
[MIT](LICENSE)
