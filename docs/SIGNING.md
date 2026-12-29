# Signing Kite

The Keychain remembers which app you allowed by its signature. All of Kite's scripts sign it as `app.kite.mail` from your developer team, so builds from the same team count as one app.

## On this Mac
Nothing to set up beyond an **Apple Development** certificate (Xcode > Settings > Accounts > your team > Manage Certificates > +).

- `bunx tauri dev` signs each build before running it.
- `./scripts/build-app.sh` makes a `Kite.app` to drag to Applications.

The first time, macOS asks once for each account. Type your Mac's password and choose **Always Allow**, not Allow. It asks again if you switch to a certificate from another team.

## For other Macs
Other Macs only open an app without warnings if it is signed with a **Developer ID** and Apple has checked it ("notarized" it). Set up once, with a paid developer membership:

1. **Certificate.** Xcode > Settings > Accounts > your team > Manage Certificates > + > **Developer ID Application**. Only the team's Account Holder can make one. Use the same team as your development certificate, or the Keychain will ask again.
2. **Password for Apple's checking service.** At [account.apple.com](https://account.apple.com), under Sign-In and Security, make an app-specific password. Then run this in Terminal, which asks for the password and keeps it in your Keychain:
   ```
   xcrun notarytool store-credentials kite --apple-id YOUR_APPLE_ID --team-id YOUR_TEAM_ID
   ```

Then, for each version:
```
./scripts/build-app.sh --share
```
It makes a disk image for Apple and Intel Macs, sends it to Apple and waits for the result. On the other Mac, open the image and drag Kite to Applications. It needs macOS 14.4 or later.

## Signing in on the other Mac
The app contains no mail, logins or Google details. On the other Mac:

1. Copy the client file you downloaded from Google Cloud (`client_secret_….json`) there. Treat it like a password.
2. In Kite, choose **Add account** and pick that file, then sign in in the browser. Google warns that the app is unverified.

Mail downloads again from Gmail. Drafts, snooze times, snippets and settings stay on the first Mac.

**Don't use two Macs with the same Gmail account if you snooze mail.** Snooze times are only on the Mac where you set them, so the other one puts snoozed mail straight back in the inbox.
