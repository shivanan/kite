# Building, signing and sharing Kite

The Keychain remembers which app you allowed by its signature. All of Kite's scripts sign it as `app.kite.mail` from your developer team, so builds from the same team count as one app.

Run the commands below in Kite's folder.

## On this Mac
This needs an **Apple Development** certificate. If you don't have one: Xcode > Settings > Accounts > your team > Manage Certificates > **+** > **Apple Development**.

1. Quit Kite and stop `bunx tauri dev` if either is running.
2. Build it:
   ```
   ./scripts/build-app.sh
   ```
3. Drag the `Kite.app` it names at the end (in `target/release/bundle/macos/`) to Applications.
4. If macOS asks about the Keychain, type your Mac's password and choose **Always Allow**, not Allow. It asks once for each account, and again only if you switch to a certificate from another team.

To update, repeat these steps and replace the old app. Mail and settings are stored separately, so they stay.

`bunx tauri dev` also signs each build before running it.

## For other Macs: set up once
Other Macs only open an app without warnings if it is signed with a **Developer ID** and Apple has checked it ("notarized" it). This needs a paid developer membership.

1. **Create the certificate.** Xcode > Settings > Accounts > your team > Manage Certificates > **+** > **Developer ID Application**. Only the team's Account Holder can make one. Use the same team as your development certificate (`3K6CXN493J`), or the Keychain will ask again.
2. **Check that it's there.** This should list a "Developer ID Application" line:
   ```
   security find-identity -v -p codesigning
   ```
3. **Make an app-specific password** at [account.apple.com](https://account.apple.com), under Sign-In and Security.
4. **Save it in your Keychain.** Use your own Apple ID here, and enter the app-specific password when asked:
   ```
   xcrun notarytool store-credentials kite --apple-id YOUR_APPLE_ID --team-id 3K6CXN493J
   ```

## For other Macs: each version
1. Raise `"version"` in `src-tauri/tauri.conf.json`, for example from `0.1.0` to `0.1.1`.
2. Build it:
   ```
   ./scripts/build-app.sh --share
   ```
   This signs the app for Apple and Intel Macs, uploads it to Apple to be checked, and waits for the result.
3. Send the `.dmg` it names at the end (in `target/universal-apple-darwin/release/bundle/`) by AirDrop, a shared drive or a download link.
4. On the other Mac, open it and drag Kite to Applications. It needs macOS 14.4 or later.

Kite doesn't update itself, so do this for each new version.

Not tested yet: `--share` from start to finish, which needs the Developer ID certificate, and running Kite on an Intel Mac.

## Signing in on the other Mac
The app contains no mail, logins or Google details.

1. Copy over the client file you downloaded from Google Cloud (`client_secret_….json`). Treat it like a password.
2. In Kite, choose **Continue with Google**, pick that file and sign in in the browser. Kite keeps the file's contents in the Keychain, so you can delete it afterwards. Google warns that the app is unverified, which is expected.

Mail downloads again from Gmail. Snoozes and reminders come along too. Drafts, scheduled emails, snippets, inbox parts and settings stay on the Mac where you made them.

Before you sign in there:

- **Wait until 5 January 2027** to use your own accounts on another Mac. Signing in again before then could spoil the 8-day login test.
- **Update Kite on every Mac first.** Versions from before 30 December 2026 don't share snooze times, and put snoozed mail straight back in the inbox. Open the new version once on the first Mac, online, before you sign in on another.
