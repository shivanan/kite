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
- Get Superhuman's full shortcut list (Cmd+K in the app).
- Email `<style>` blocks and embedded images are dropped by the sanitiser. Support them in step 2.
- Remote images are always blocked. Add the per-sender allow option in step 2.
