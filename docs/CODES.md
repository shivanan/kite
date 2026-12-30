# One-time codes and sign-in links

Kite looks for a one-time code or a sign-in link in an email, and shows it above the inbox and at the top of that email. This happens on your Mac; nothing is sent anywhere.

## Where it is
| What | File |
|---|---|
| **Finding the code or link** | `crates/kite-core/src/codes.rs`, function `find` |
| Sample emails it is tested with | `crates/kite-core/tests/codes/*.txt` |
| Trying it on your own mail | `crates/kite-core/examples/codes_check.rs` |
| Which cards show, copying, `Cmd+Shift+C` | `src-tauri/src/codes.rs` |
| The "Copied" message over other apps | `src-tauri/src/hud.rs` |
| Cards above the inbox, countdown | `ui/codes.ts`, wording in `ui/code-words.ts` |
| Panel in the email | `code_panel` in `crates/kite-core/src/email_html.rs`, styles in `reader.css` |

What `find` returns is never stored. A better version also works on mail you already have.

## How it decides
1. **Skip** replies (`Re:`), mail you sent, and long emails (over 6,000 characters) unless the subject mentions a code or link.
2. **Look for a code:** 4 to 8 digits, or capitals and digits, such as `482913`, `482 913`, `G-482913` or `XQZ-7HJ`. Each candidate gets points:
   - close to words like "verification code", most of all right after them
   - alone on its line
   - six digits
   - in the subject
   - repeated

   Order numbers, amounts, phone numbers and discount codes are ruled out. Years lose points.
3. **If there is no code, look for a link** whose button says something like "Sign in" or "Verify", in an email about that. It gets more points if the email says it expires or can be ignored, if the address has a long secret in it, and if it opens the sender's own site.
4. **Take the best one** if it has enough points and is clearly ahead. Otherwise find nothing, because a wrong code is worse than none.

It also reads how long the code works and which device asked for it.

A card above the inbox also needs a sender that Gmail confirmed, and an email from the last 30 minutes that is still in the inbox. The panel in the email doesn't.

## Improve it
1. **See what it gets wrong.** This lists what it finds in the last 90 days of your mail, then emails it may have missed. It changes nothing and hides the codes, but it does show senders and subjects.
   ```
   cargo run --release -p kite-core --example codes_check
   ```
   Add `-- 365` at the end for a year.
2. **Add that email as a test:** a new `.txt` file in `crates/kite-core/tests/codes`. Replace real codes, names and secret links with made-up ones, because these files go into git.
   ```
   From: no-reply@app.test
   Subject: Your sign-in code
   Find: code 482913, 10 minutes

   <p>Your code is <b>482913</b>. It expires in 10 minutes.</p>
   ```
   The email comes after the empty line, as HTML or plain text. `Find:` is one of:
   - `nothing`
   - `code 482913`
   - `sign-in link "Log in to Notion" to notion.so` (or `confirmation link`, `password reset link`), with `, not the sender's` after it if the site isn't theirs

   Then add `, 10 minutes` if the email says how long it works (always in minutes, so a day is `1440 minutes`), and `, from Chrome on macOS` if it names the device.
3. **Run the test.** It should fail, and say what was found instead.
   ```
   cargo test -p kite-core codes
   ```
4. **Change the rules** in `codes.rs` until every sample passes. Start with the lists at the top:

   | Problem | Change |
   |---|---|
   | Missed a code, because of its wording or language | `CODE_WORDS` |
   | Took another kind of code, such as a booking code | `OTHER_CODES` |
   | Took an order number or similar | `NUMBERED` (word before it) or `UNITS` (word after it) |
   | Took a discount code with letters in it | `SHOP_WORDS` |
   | Missed a link | `LINK_WORDS` (what the email is about) or `BUTTONS` (what the button says) |
   | Missed the device or place | `ORIGINS` |

   Words in these lists are in lower case. If a list can't fix it, change the points in `code` or `link`. Lowering `ENOUGH_CODE` or `ENOUGH_LINK` finds more, but also more wrong ones.
5. **Run step 1 again** to check that nothing else got worse.

## See it in Kite
```
KITE_DEMO=50 bunx tauri dev
```
This starts Kite with made-up mail, including a new code from GitHub and a sign-in link from Notion. Quit Kite first if it is running, so that both don't want `Cmd+Shift+C`.

Two more tests cover the rest: `bun test ui` for the wording and countdown, and `./scripts/window-test.sh` for the cards, panel and copying in a real window.
