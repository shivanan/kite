# Kite UI redesign: build handoff

This folder is the source of truth for Kite's new UI. Build the macOS app to match it. If this spec and a picture disagree, this spec wins. If this spec and `design-system/` disagree, this spec wins (it is newer).

## What's in here

| Path | What it is | How to use it |
| --- | --- | --- |
| `HANDOFF.md` | This spec: screens, behaviour, rules | Read first |
| `design-system/README.md` | Brand book: voice, colour, type, density, motion, speed rules, full keyboard map, Gmail rules | Read second; follow every rule |
| `design-system/tokens.json` | Every colour (light + dark), type style, spacing, radius, shadow and size | Generate the app's colours/fonts/metrics **from this file**; never hand-copy hex values |
| `design-system/tokens.css` | The same tokens as CSS variables | Reference only (web previews) |
| `design-system/components/<Name>/README.md` | Per-component guidelines: props, states, do/don't | Build one native view per component |
| `design-system/components/bundle.css`, `bundle.js`, `index.d.ts` | Reference implementation (React/CSS) of every component | Read for exact paddings, sizes, states and behaviour. **Do not ship it**; port it |
| `assets/AppIcon.appiconset/` | The macOS app icon, all sizes 16–1024 with `Contents.json` | Drop into the app's asset catalog as `AppIcon` |
| `assets/kite-icon-*-1024.png` | The icon in three colourways (teal is the primary) | Marketing, website, alternative icons |
| `assets/AppIcon-NoTail.appiconset/`, `assets/kite-icon-notail-*-1024.png` | The same icon without the tail, kite enlarged and centred | Use instead of `AppIcon` if the tailless version is chosen |
| `screens/Inbox.dc.html`, `screens/Conversation.dc.html`, `screens/Calendar.dc.html`, `screens/CodeEmail.dc.html`, `screens/CodeNotification.dc.html` | The screens as built mock-ups. Not in the repository | Read for exact layout and composition. Sample data in them is placeholder |

Live versions (need a claude.ai login with access): design system https://claude.ai/artifact/M5pYtbSsyQwLK8X4w4WBN7 · screens https://claude.ai/artifact/Vjtf2pPb5UzmEDrEPtPaCx

## The app has three screens (Inbox, Conversation, Calendar)

There is no three-pane layout and no persistent conversation list beside the reader.

### 1. Inbox (full-page list)

Window grid: `sidebar-width` (216) | list (fills the rest). Rows: `toolbar` (44–52pt unified title bar) | list.

- **Sidebar** (`sidebar` colour): traffic lights; a **Mail | Calendar** segmented switch (⌘1 / ⌘2) that swaps the whole window between Mail and Calendar; primary **Compose** button (C); mailboxes All inboxes (G I), Starred (G S), Snoozed, Sent (G T), Drafts (G D); an **Accounts** section with one row per Gmail account, each with its own tone dot and unread count; at the bottom, a **sync panel** showing per-account "N left" with a 3pt accent progress bar, plus **Add account**. Download progress lives only here, never in the toolbar.
- **Toolbar**: only a 420pt search field on the right (focus with `/`, Gmail query syntax passes through). The mailbox title and unread count head the list itself.
- **List**: full width, built from `MessageRow` (52pt, two lines). Rows are grouped under sticky date headings: Today, then each earlier month this year, then "Earlier this year", then one heading per previous year. Unread = accent dot + bold sender/subject. The J/K cursor row uses `row-cursor`; X-selected rows use `row-checked`.
- **Opening**: click, ↵ or O opens the conversation view, replacing the list. It's not a split view.

### 2. Conversation view

Window grid: message strip 76pt | reader (fills) | attachment rail `rail-width` (272). Rows: toolbar | content. The rail spans the full height.

- **Toolbar** (spans strip + reader): traffic lights; **← All inboxes** (U) back to the list, restoring scroll position and cursor; Archive E, Delete #, Label L, Snooze B (ghost icon buttons); then "1 of 13" (position in the list; J/K move to the next/previous conversation from here); Reply all (A) and Forward (F).
- **Message strip** (NEW component, not yet in the design system; spec below).
- **Reader**: subject (`title-xl`), account chip + "7 emails · 7 attachments · 6 people", then **every email expanded** as an unboxed `MessageCard` in a column capped at 720pt. Clicking a card header collapses or expands it. Bottom padding lets the last email scroll to the top.
- **Attachment rail**: `AttachmentRail` exactly as its README describes. It lists all real attachments in the conversation with type tile, name, sender (dot in sender's tone + name) and date, grouped by day, newest first, filterable. Below it is a 48pt footer: "N signature images hidden · Show".

### 3. Calendar (week view)

Same window shell and minimal rules as Mail: no borders, panes separated by background only. Grid: `sidebar-width` (216) | week.

- **Sidebar** (`sidebar` colour, top to bottom):
  - traffic lights;
  - **Mail | Calendar** switch (Calendar active);
  - primary **New event** button (C);
  - a **mini month**: Monday-first, today as an accent disc, the visible week's row tinted `row-cursor`, ‹ › to change month, click a day to jump;
  - **calendars grouped by account**: a heading per Gmail/Google account (its address), then one row per calendar with a checkbox drawn in that calendar's tone (filled with a white tick when on, outline when off; off rows go `ink-muted`). Toggling hides or shows that calendar's events immediately. Calendar colours map to the six label tones; each calendar keeps the colour Google gives it, mapped to the nearest tone;
  - **Add account** at the bottom.
- **Toolbar**: Today (T), ‹ › previous/next week (K / J), title as a date range ("Dec 28 – Jan 3", `title-xl`) with the ISO week number in `meta`; on the right, a Day / Week / Month segmented control (D / W / M) and an event search button (/).
- **Week grid**:
  - Day headings show the weekday in `meta` and the date at 17pt. Today has an accent disc and an accent weekday.
  - An **all-day** row sits under the headings: pill events in the calendar's tone.
  - The timed grid runs 8 AM – 8 PM by default at 60pt per hour and scrolls for earlier or later hours. Hour labels sit in a 56pt gutter. Faint `line` hour rules are at 60% opacity, with no vertical lines. Weekend columns get a `surface-sunken` wash.
  - **Events** are `radius-sm` blocks with the calendar tone's `-bg` fill and `-ink` text, and no border. The title is 12/16 semibold; the time range shows at ≥45 min and the location at ≥60 min. Past events drop to 55% opacity.
  - **Now** is a 2pt `danger` line with an 8pt dot across today's column.
- Events from all accounts are merged into one grid; the colour says which calendar (and so which account) each comes from. Overlapping events split the column width side by side (not shown in the mock-up).

### Find in conversation (new)

A search field in the conversation toolbar (300pt, `surface-sunken`, no border; ⌘F focuses it) searches **only this conversation**.

- **Fields searched:** To, Cc, Subject and body of every email. Quoted text (earlier emails quoted underneath a reply) is **excluded by default**. A small **"Quoted text"** switch next to the field includes it. Matching is case-insensitive substring; diacritic-insensitive is preferred.
- **In the field:** "2 of 5" counter, previous/next buttons (⇧⌘G / ⌘G; ⇧↵ / ↵ while typing), clear (esc). When empty it shows a ⌘F keycap. With no results: "No matches".
- **Summary line** above the first email: "3 matches in 2 emails · To, Cc, Subject and body". If quoted text is off but has matches, append a link "+1 in quoted text" that turns the switch on.
- **Message strip:** emails with matches get an accent count badge on their avatar (bottom-right, 16pt pill, `on-accent` text). Emails without matches fade to 35% opacity. The strip header becomes "2 of 7".
- **Reader:** emails with matches are force-expanded and show "N matches" next to the time. Emails without matches fade to 40% but stay in place for context. Every match is wrapped in a highlight (`label-butter-bg` fill, `ink` text, 3pt radius). The **current** match uses `accent` fill with `on-accent` text and is scrolled to about a third of the way down the reader.
- **Header fields:** each expanded email shows To and Cc rows (and a Subject row only when the subject itself matched), so header hits are visible and highlighted.
- **Quoted text:** collapsed behind "··· Show quoted text". When the switch is on and the quoted part has matches, it opens automatically with the matches highlighted.
- Clearing the search restores everything (no fading, original collapse state).

### Message strip spec (new)

One stop per email in the conversation, oldest at the top.

- Column 76pt wide, `sidebar` background, hairline right border. Header "7 emails" (`meta`, `ink-faint`). Footer keycaps `N` `P`.
- Each stop is a 64pt-wide button: `Avatar` 28pt (photo if Gmail has one, else initials in the sender's tone), then the date (`meta`: "Today", "Dec 22", "Nov 3, 2025"), then a 14pt row with paperclip + count **only if the email has attachments** (keep the row's height when empty so stops align).
- A 1pt `line-strong` vertical line joins the avatars (first to last), behind them; each avatar has a 3pt `sidebar`-colour ring so the line breaks around it.
- Unread email: 8pt `unread` dot at the avatar's top-right with a 2pt ring.
- The current email gets a `row-cursor` background (radius-sm) and `aria-current`. Tooltip and accessibility label: "Sender, full date and time, N attachments".
- **Scroll-spy**: as the reader scrolls, the current stop is the last email whose top is above (reader top + 80pt); at the bottom of the scroll it's the last email.
- **Jump**: clicking a stop (or N / P) scrolls that email to the top of the reader (16pt inset), expands it if collapsed, and flashes a 2pt accent ring for 900ms. Pause scroll-spy for ~600ms during the programmed scroll.
- With more emails than fit, the strip scrolls on its own and keeps the current stop in view.

## Visual style: minimal, content first (overrides the component CSS)

The screens are deliberately borderless. Where `bundle.css` or a component README draws a hairline, a card border or a boxed control, the screens win:

- **No borders or dividers anywhere.** That includes pane edges, toolbar bottoms, list rows, sticky headings, cards, file pills, keycaps, and the rail footer. Panes are told apart only by background: `sidebar` tint for the mailbox sidebar and the attachment rail, `surface` for content.
- **Message list rows** have no separators. They are 56pt tall with a `radius-sm` hover (`surface-sunken`) and cursor (`row-cursor`) fill, inset 24pt from the window edge. The page title "All inboxes" (`title-xl`) sits at the top of the list, not in the toolbar. The toolbar holds only search. There's no shortcut strip; shortcuts live in tooltips, menus and ⌘K.
- **Emails in a conversation are not cards.** Each is avatar + name/recipients + time, then the body in `reading` type indented 44pt to line up with the name. Emails are separated by 24pt of space, with the column capped at 720pt. The jump highlight is an `accent-soft` background that fades over 400ms, not a ring.
- **Toolbar actions** are all ghost buttons (icon or icon + label), with no visible keycaps; the shortcut is in each tooltip.
- **Message strip** sits on `surface` with no fill of its own; the connecting line is `line`, and avatar rings use `surface`.
- **Keycaps** (where shown: the strip footer, the rail footer, search) are `surface-sunken` fills with no border.
- The "pictures hidden" notice is inline meta text after the email/attachment count, with a "Show pictures" text button. It's not a banner.

## Codes: one-time codes and sign-in links (new)

Kite pulls the code or link out of verification emails and puts it where it can be used in one action.

### Detection (on device, no network)
- **Candidate email**: received in the last 30 minutes, **sender authenticated** (Gmail `Authentication-Results` shows DKIM or SPF pass for the From domain), and the subject or body contains a trigger phrase in any common form: *verification code, one-time, OTP, passcode, security code, 2FA, sign in, log in, confirm your email, magic link*.
- **Code**: a 4–8 character token (digits, or uppercase letters and digits, optionally split by a space or dash) within ~120 characters of a trigger phrase, or set apart on its own line or in a large/bold style. Reject years, dates, times, amounts, phone numbers, order numbers and anything inside a URL. Pick the highest-confidence single candidate; if two tie, show none and fall back to the plain email.
- **Link**: a button-like link (`<a>` styled as a button, or link text such as Sign in, Log in, Verify, Confirm) whose host is the sender's registrable domain or a subdomain of it. If the host differs from the sender's domain, still show it but with a **warning** in `danger`: "Opens xyz-login.com, not github.com".
- **Expiry**: parse "expires in N minutes/hours" or "valid for N…". Otherwise default to 10 minutes for codes and 20 for links, counted from the received time.

### Inbox: Codes tray
- A **Codes** section above the first date group, shown only while at least one unexpired code or link exists. One card per item (max 3, newest first), side by side, each on `surface-sunken` with `radius-md` and no border.
- **Code card**: sender avatar and name, "verification code", live "expires in m:ss"; the code in SF Mono 28pt semibold with 0.12em tracking, grouped 3+3 for 6 digits; **Copy code** (primary, ⇧⌘C keycap) and **Done** (marks used and archives, E). Clicking the code opens the email.
- **Link card**: sender, "sign-in link", expiry; the link's text as a 15pt title; a check-line "✓ Opens notion.so, which matches the sender" (`label-mint-ink`), or the `danger` warning above; **Open link** (primary) and **Copy link**.
- When a card expires it fades out. The email stays in the inbox and is not auto-archived unless the user turns that on in Settings (default: archive codes 1 hour after they are copied).
- The code emails also appear as normal rows in the list, with the snippet replaced by "Code 482 913 · expires in 10 minutes".

### Opening a code email
- The extracted item appears first, in a `sidebar`-tinted panel (`radius-lg`, 24pt padding) above the original message:
  - the header shows "Verification code" and the live expiry, which turns `danger` in the last minute and reads "Expired" after;
  - each digit sits in its own 52×64 `surface-sunken` cell in SF Mono 34pt, grouped 3+3;
  - **Copy code** (primary, ⇧⌘C) and **Done, archive it**; after copying, the hint reads "Clipboard clears in 90s";
  - a footer shows "✓ Verified sender: github.com", any device/location details parsed from the email, and a `danger` text button **Didn't request this?** (opens report-phishing / secure-account help).
- Below it, an **Original email** section (Hide/Show), in `ink-muted`, with the extracted code highlighted in place so people can verify what was picked.

### Background and keyboard
- **⇧⌘C** is a global shortcut: it copies the newest unexpired code from any app, shows a small confirmation HUD, and clears the clipboard after 90 seconds (only if the clipboard still holds that code). Mark the pasteboard item as concealed/transient so clipboard managers skip it.
- When Kite isn't frontmost, a new code posts a macOS notification: title "<Sender> code", body showing the code in mono plus the expiry, actions **Copy code** and **Open email**. Sign-in links get **Open link** instead, with the destination domain shown in the body.
- Copying never happens automatically without a user action.

## Attachment rules (most important behaviour)

1. **Hide signature/inline images from the rail and from the message's attachment pills**: any MIME part that's referenced by `cid:` from the HTML body, or has `Content-Disposition: inline`, or is an image under ~20 KB with no filename (or a generic one such as `noname`, `image`, `mobile`, `email`). Count them for the "N signature images hidden · Show" footer; Show reveals them in a separate group.
2. **Identical files** (same content hash) sent more than once are listed under each message that sent them. A file with the **same name but different content** later in the thread gets a `v2`, `v3`… badge.
3. **Drive links** in the body count as attachments, typed by the linked file.
4. Rail keyboard: ⇧A focus rail · J/K move · Space Quick Look · ↵ jump to the email (expands + flashes + moves the strip) · ⌘S save · esc back to reader.

## App icon

A tilted pastel kite, flat and faceted. Its top facet's V-shaped lower edge doubles as an envelope flap, and its tail has two bows. Primary colourway: Kite teal (`#11766f`) ground, with butter (`#f5c451`), rose (`#f4a9c1`) and lilac (`#c9b8ff`) facets and a soft-teal tail. A **tailless** version (kite 10% larger, centred) is also provided. **Ivory** and **Night** colourways are provided as optional alternative icons (e.g. a Settings choice). The PNGs follow the macOS grid: an 824pt rounded square inside a 1024 canvas with a soft drop shadow, on a transparent background.

## Non-negotiables (from the design system README)

- Gmail shortcuts work unchanged; every button shows its shortcut in its tooltip.
- Archive, label, star, snooze and send update the UI instantly and sync in the background. Undo toast (Z) instead of confirmation dialogs.
- No spinners under 300ms. No animation on list navigation. Respect Reduce Motion.
- Light and dark themes come from `tokens.json` themes `light` / `dark`. Every text pairing there is contrast-checked; use the token named in each `usage` note.
- System font (SF Pro) at the sizes in `tokens.json` → `type`; SF Mono only for keycaps. SF Symbols for icons (mapping in `components/Icon/README.md`).

## Superseded

- `components/ThreadView` describes the old reader-plus-rail layout with older messages collapsed. The **Conversation view above replaces it**: all emails expanded, with the message strip on the left.
- The sample people, messages, dates and attachment assignments in `screens/*.dc.html` are placeholders.

## Done means

- [ ] Inbox and Conversation match the screens at 1440×900 in light and dark, with no borders or dividers.
- [ ] Opening a conversation and pressing U returns to the same list position.
- [ ] Strip scroll-spy, click-to-jump, and N/P all work, and the rail's ↵ updates the strip.
- [ ] Signature images never appear in the rail or pills; the hidden count is right.
- [ ] Every action has its Gmail shortcut; no confirmation dialogs for reversible actions.
- [ ] Codes: tray appears for fresh verified codes and links, Copy and ⇧⌘C work from anywhere, the clipboard clears after 90s, and links show a domain check.
- [ ] Calendar week view merges both accounts' calendars, toggles per calendar, and matches the screen in light and dark.
- [ ] Find in conversation searches To/Cc/Subject/body, skips quoted text unless the switch is on, badges and fades strip stops, and highlights every match with the current one distinct.
