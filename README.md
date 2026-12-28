# Kite

A fast, local, keyboard-driven Gmail client. See [the plan](docs/PLAN.md).

**Status:** build step 1, proving the risks. The window shows sample email; real mail arrives in step 2.

## Run it
```
bun install
bunx tauri dev
```

## Test it
```
cargo test --workspace      # login, send recovery, email sanitising
./scripts/window-test.sh    # real key presses in a real window; needs an unlocked screen
```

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
cargo run -p kite-core --example risk_check -- check                  # run again after 8 days
```
Sign in with one personal Gmail and one Workspace account. Logins are kept in the macOS Keychain.

## Layout
- `crates/kite-core`: login, Gmail, sending, email sanitising. No user interface.
- `src-tauri`: the Mac app, including key presses inside emails (`reader_keys.rs`).
- `ui`: the interface.
