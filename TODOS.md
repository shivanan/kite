# TODOs

Deferred from version 1 (see [the plan](docs/PLAN.md)):
- AI features, built on the command layer. Cloud AI may trigger Google's security assessment, so check first.
- Command-line tool. It opens a second way into mail, so it needs access controls.
- Calendar
- Mobile
- Windows and Linux builds. `keychain.rs` and `reader_keys.rs` are Mac only.
- Themes
- Custom shortcuts
- Non-Gmail accounts

Needed during version 1:
- Get the rest of Superhuman's shortcuts (send, attach, formatting, "go to"). The rest is in [the list](docs/SHORTCUTS.md).
- Opening an email doesn't mark it read. Add with the action queue in step 3.
- Closing the window quits Kite. Snooze and send later (step 4) need it to keep running.
- The first sync of a large inbox is slow: about 80 messages a minute. If it annoys, fetch headers first at a third of the cost.
- There is no way to remove an account yet.
