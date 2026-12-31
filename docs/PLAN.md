# Kite: a fast, local, keyboard-driven Gmail client

**Goal:** clear several Gmail and Workspace inboxes from the keyboard, with no server and no waiting on the network.
**Review mode:** Selective Expansion. 6 extras offered, 6 accepted.

## Decisions for you
1. **How much mail to keep locally?** I recommend all message text, newest first. Google's quota allows about 100 full messages a minute, so 50,000 take 8+ hours in the background. Until then, search also asks Gmail.
2. **Who will use it?** I recommend only you, with your own Google app registrations. Sharing it widely means Google verification.
3. **Encrypt the database separately?** I recommend relying on FileVault. Separate encryption adds complexity and little protection while you're logged in.
4. **Which shortcuts win when Superhuman and Gmail differ?** Gmail's, since the redesign (`docs/design/HANDOFF.md`). Superhuman's fill the rest.

## Scope
- **Core:** multiple accounts, reading, compose and reply, labels, search, Cmd+K, undo, 10-second undo send, offline use.
- **Accepted extras:** snooze and send later, custom split inbox, unified inbox, AI groundwork, snippets with fill-ins, follow-up reminders.
- **Added later:** assistants such as Claude and ChatGPT can read mail and prepare work, if you allow it (`assistants.rs`). They can never send.
- **Not now:** other AI features, command-line tool, mobile, Windows and Linux builds, themes, custom shortcuts, non-Gmail accounts. These go in `TODOS.md`.

## Architecture
```
Web UI (list, reader, compose, Cmd+K)
     | commands            ^ change events
     v                     |
Command layer (Rust) --> SQLite: mail, search index, action queue, timers
                           ^
                           |
Sync engine, one per account <--> Gmail API
     |
macOS Keychain (login tokens)
```
- Tauri with a Rust core. Keypresses never wait for Gmail. The exceptions show a loading or offline state: Gmail search results (listed below local ones), attachments, and older messages not yet downloaded, which jump the queue.
- Every action is a typed command that records who asked for it. A send not started by you needs your approval of that exact content and those recipients; a timer inherits the original requester.
- Every row carries its account, so the unified inbox is a query and not a second copy.

## How the risky parts work
- **First sync:** save Gmail's history position, load the inbox, then the last year, newest first. Older mail waits in the queue until you search, scroll to it or open it, unless you choose to download everything (`older.rs`). Your own actions get quota before backfill.
- **Staying current:** poll every 15 seconds in use, less often in the background. If Gmail says the history position expired (404), save a new one, rebuild labels and deletions from per-label message lists, fetch what's missing, then reapply pending actions.
- **Actions:** update the screen and queue in one transaction, then send to Gmail. Each action applies only to the messages you could see, so a reply that arrives later still reaches the inbox. Undo reverses only what that action changed.
- **Snooze:** remove the email from the inbox and add a `Kite/Snoozed` label. A new reply wakes it early. A second, hidden label holds the time (`Kite/Snoozed/2026-12-31 08:00 UTC`), so every Mac sets the same timer and whichever is awake returns it; reminders use `Kite/Reminder/…`. Kite deletes these a week after their time. If the label exists without a time, it returns to the inbox.
- **Sending:** `editing -> undo window -> sending -> sent`, `failed` or `unconfirmed`. Save the Gmail draft's ID first and only ever send that draft.
- **After a timeout or crash:** if the draft still exists, retry. If it's gone, look for the sent copy. If neither is found, ask you; never resend automatically.
- **Scheduled drafts:** if the draft was edited or deleted in Gmail, hold it and ask.
- **Timers:** run only while Kite is open; closing the window keeps it running. Overdue ones run after waking or relaunching, once that account has synced. Late sends show a notice, and automatic replies don't cancel reminders.
- **Quitting:** Cmd+Q warns about scheduled sends. It sends emails still in their undo window first; if Kite is closed any other way, they reopen as drafts. Only one copy of Kite can run.
- **Attachments:** fetched on demand and never kept in the database. Files opened for viewing use a temporary folder that is cleared. Scheduled attachments wait in the Gmail draft.

## Failures you will see, never silent ones
- **Login expired or revoked:** a banner for that account; its queue pauses and nothing is lost.
- **Workspace admin blocks Kite:** say so plainly and name the admin setting.
- **Rate limited or offline:** back off and retry, with a small sync status.
- **Action rejected by Gmail:** undo it on screen and explain why.
- **Disk full or database damaged:** stop writing and warn. Mail can be downloaded again; unsent emails, snippets, splits and timers are backed up hourly, kept daily, and backed up before upgrades. Label changes still waiting for Gmail are not, because repeating them later could undo something newer. After a restore, nothing sends or replays without your confirmation.

## Security
- Email HTML is sanitised and shown in a sandboxed frame with no scripts and no access to Kite's commands. Shortcuts must still work after you click inside an email.
- Remote images are blocked by default, with an allow option per sender. Links open in your browser.
- Sign in through your browser (PKCE, local redirect). Each account stores which Google app registration it uses, since an Internal Workspace app covers only its own organisation.
- Request one mail permission (`gmail.modify`), which excludes permanent deletion. Logs never contain email content.

## Build order
1. **Prove the risks:** a login lasting beyond 7 days with the Google app set to "In production", finding a sent copy after a lost connection, and shortcuts working while an email has focus. Start the login test first, because it needs over a week to run.
2. **Read:** accounts, sync, list, reader, search, unified inbox.
3. **Act:** shortcuts, Cmd+K, queue, undo, compose, send.
4. **Extras:** splits, snooze and send later, reminders, snippets.
5. **Harden:** failure tests, activity log, sync status screen, signed Mac build.

## Done when
- With 100,000 messages: keypress to screen under 50 ms, launch to inbox under 1 second, local search under 100 ms.
- Tests against a fake Gmail cover expired history, rate limits, lost connections, revoked logins, and a crash at every step of sending, with no lost or duplicate email. They also cover a reply arriving while an archive is queued, and restoring an old backup.
- Hostile email samples can't run scripts, load blocked images or reach Kite's commands.
- You use Kite as your only email client for a week.

## Biggest risk
If Google won't issue lasting logins to an unverified personal app, personal Gmail accounts need a fresh login every week. Workspace accounts can avoid this with an Internal app in their own organisation. Step 1 settles this before the main build.
