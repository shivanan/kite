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
| `screens/Inbox.dc.html`, `screens/Conversation.dc.html` | The two screens as built mock-ups | Read for exact layout and composition. Sample data in them is placeholder |

Live versions (need a claude.ai login with access): design system https://claude.ai/artifact/M5pYtbSsyQwLK8X4w4WBN7 · screens https://claude.ai/artifact/Vjtf2pPb5UzmEDrEPtPaCx

## The app has three screens

There is no three-pane layout and no persistent conversation list beside the reader.

### 1. Inbox (full-page list)

Window grid: `sidebar-width` (216) | list (fills the rest). Rows: `toolbar` (44–52pt unified title bar) | list.

- **Sidebar** (`sidebar` colour): traffic lights; primary **Compose** button (C); mailboxes All inboxes (G I), Starred (G S), Snoozed, Sent (G T), Drafts (G D); an **Accounts** section with one row per Gmail account, each with its own tone dot and unread count; at the bottom, a **sync panel** showing per-account "N left" with a 3pt accent progress bar, plus **Add account**. Download progress lives only here, never in the toolbar.
- **Toolbar**: only a 420pt search field on the right (focus with `/`, Gmail query syntax passes through). The mailbox title and unread count head the list itself.
- **List**: full width, built from `MessageRow` (52pt, two lines). A row with attachments is 86pt: below the two lines, one line of 24pt file chips (type dot and name; an icon for links, invitations and folders), newest first and each file once, which scrolls sideways and fades out at the edge. A click opens Quick Look, or the browser for a link. Compact mode, switched in the command menu, uses one 32pt line without the avatar or the files: name, subject and snippet, date. Rows are grouped under sticky date headings: Today, then each earlier month this year, then "Earlier this year", then one heading per previous year. Unread = accent dot + bold sender/subject. The cursor row uses `row-cursor`; J/K and the mouse both move it, and whichever was used last leads, so a shortcut is always for the one highlighted row; X-selected rows use `row-checked`.
- **Opening**: click, ↵ or O opens the conversation view, replacing the list. It's not a split view.

### 2. Conversation view

Window grid: message strip 76pt | reader (fills) | attachment rail `rail-width` (272). Rows: toolbar | content. The rail spans the full height.

- **Toolbar** (spans strip + reader): traffic lights; **← All inboxes** (U) back to the list, restoring scroll position and cursor; Archive E, Delete #, Label L, Snooze B (ghost icon buttons); then "1 of 13" (position in the list; J/K move to the next/previous conversation from here); Reply all (A) and Forward (F).
- **Message strip** (NEW component, not yet in the design system; spec below).
- **Reader**: subject (`title-xl`), account chip + "7 emails · 7 attachments · 6 people", then **every email expanded** as an unboxed `MessageCard` in a column that fills the space left of the attachment rail, which keeps its width. Clicking the name or the "to" line shows that email's details (from, to, cc, date, subject); clicking elsewhere on the header collapses or expands it. Bottom padding lets the last email scroll to the top.
- **Attachment rail**: `AttachmentRail` exactly as its README describes. It lists all real attachments in the conversation with type tile, name, sender (dot in sender's tone + name) and date, grouped by day, newest first, filterable. Below it is a 48pt footer: "N signature images hidden · Show".

### 3. Calendar

Added after the first two, in the same style. It covers the mail, which is left just as it was underneath.

- **Getting there:** `G C`, or the calendar icon at the top of the sidebar. `G I`, `U` or the mail icon go back to the place you left.
- **Sidebar** (216pt, `sidebar`): the two icons, a small month, then every account's calendars under its address. A click shows or hides a calendar in Kite only. Hidden ones have a grey swatch and faint name. Days with events have a dot; the days in view are `row-cursor`.
- **Connecting:** an account without its calendar has a "Connect calendar" button under its address; with none connected, the page offers them all. Trouble is one `danger` line under the address, with "Sign in again" if that would help.
- **Toolbar** (44pt): Today, earlier, later, the month as `title-xl`, and Day / Week / Month / Year.
- **Day and week:** 48pt to the hour, 4pt between days. Hours take turns between 4.5% and 2% `ink` over `surface`, so there are no lines (`surface-sunken` is too close to `surface` in the dark). Whole days, and anything of 24 hours or more, run across the top, which stays in place. It opens on the current time, or at 7 AM. Now is a 2pt `danger` line in today's column only.
- **Month:** a tinted cell for each day. Long events run across the days as bars; the rest are a dot, the time and the title. What doesn't fit is "3 more", which opens the day.
- **Year:** twelve small months. The busier the day, the deeper its `accent-soft`. A click opens the day.
- **Events** are filled with their calendar's tone (`*-soft`, with its `*-ink` for text). Overlapping ones share the width. Past ones are faded, declined ones struck out with no fill, and unanswered or "maybe" ones striped. An event on several calendars shows once, with a dot for each.
- **Event card:** 320pt, `surface-raised` with `shadow-popover`, beside the event. It holds what the attachment rail shows for an invitation, then its calendars, a way to open it in Google Calendar, and Edit and Delete with their keys if you may.
- **Event form:** 380pt, the same surface, beside the time it is about. The title is `title`, without a box; the day and hours are `surface-sunken` fields on one line; the rest are rows with a 64pt `ink-muted` label. The last day only shows for something that repeats, and its date only once you choose one. Escape asks before it drops anything you wrote.
- **Dragging:** across empty time adds, an event moves, its last 6pt stretch it. The new place is a filled block with `shadow-popover`, or `accent-soft` days when it is about whole days; the event itself fades to 40%. Times land on quarters of an hour.
- **Invitations:** Yes, Maybe and No as small `surface-sunken` buttons, yours in `accent`, on the event card and under an invitation in the attachment rail. There, one `meta` line says what else you have then, and one more if the event has moved since the email.
- **Questions** (which dates, whether to email the guests) use the command menu, so they take one key or one click. Nothing is emailed without the second one.
- **Waiting** to reach Google: an arrow after the title. **Changed by someone else too:** a `danger` line at the top of the calendar list with Choose, which shows both versions side by side.
- **Keys:** `D` `W` `M` `Y` change the view, `J` / `K` or the arrows move in time, `T` is today, `N` / `P` move between events, `Enter` opens one and `Esc` closes it.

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
- **Emails in a conversation are not cards.** Each is avatar + name/recipients + time, then the body in `reading` type indented 44pt to line up with the name. Emails are separated by 24pt of space, with the column filling the space beside the attachment rail. The jump highlight is an `accent-soft` background that fades over 400ms, not a ring.
- **People in To, Cc and Bcc** are `surface-sunken` chips (24pt, `radius-xs`) with the name and a faint ×; selected ones are `accent`, and anything that is not an address is `danger-soft`. The line under a dragged person turns `accent-soft`. Send and its neighbours stay at the bottom of the window.
- **Toolbar actions** are all ghost buttons (icon or icon + label), with no visible keycaps; the shortcut is in each tooltip.
- **Message strip** sits on `surface` with no fill of its own; the connecting line is `line`, and avatar rings use `surface`.
- **Keycaps** (where shown: the strip footer, the rail footer, search) are `surface-sunken` fills with no border.
- The "pictures hidden" notice is inline meta text after the email/attachment count, with a "Show pictures" text button. It's not a banner.

## Attachment rules (most important behaviour)

1. **Hide signature/inline images from the rail and from the message's attachment pills**: any MIME part that's referenced by `cid:` from the HTML body, or has `Content-Disposition: inline`, or is an image under ~20 KB with no filename (or a generic one such as `noname`, `image`, `mobile`, `email`). Count them for the "N signature images hidden · Show" footer; Show reveals them in a separate group.
2. **Identical files** (same content hash) sent more than once are listed under each message that sent them. A file with the **same name but different content** later in the thread gets a `v2`, `v3`… badge.
3. **Shared files** (links to Google Drive, Dropbox, SharePoint and OneDrive) count as attachments, typed by the linked file. The rail lists them last, under "Shared files", with the name of the service.
4. **Invitations** (.ics) show the event in the rail: a calendar page as the tile, the title, and below it when, how often, where, who, the notes and a Join button. Times are the reader's own, with the sender's time when it differs. Cancelled events are struck out.
5. **Meetings** (links to Zoom, Teams and Google Meet) are listed once each under "Meetings", after the attachments, with a Join button. They don't count as attachments.
6. Rail keyboard: ⇧A focus rail · J/K move · Space Quick Look · ↵ jump to the email (expands + flashes + moves the strip) · ⌘S save · esc back to reader.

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
- [ ] The calendar, in all four views, also has no lines, and going back to the mail keeps your place.
- [ ] Strip scroll-spy, click-to-jump, and N/P all work, and the rail's ↵ updates the strip.
- [ ] Signature images never appear in the rail or pills; the hidden count is right.
- [ ] Every action has its Gmail shortcut; no confirmation dialogs for reversible actions.
