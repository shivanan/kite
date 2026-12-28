Kite is a Mac mail client for Gmail that feels like a friendly notebook and moves like a terminal. Pastel, rounded and a little informal on the surface; dense, fast and keyboard-first underneath. Every rule below serves one of three promises: **it's quick, it's calm, and you can always find the thing.**

## Content fundamentals

- Write like a helpful colleague: second person, contractions, short sentences. "You're all caught up." "Nothing here yet. Drag a message in to label it."
- Sentence case everywhere: buttons, menus, section heads ("Labels", never "LABELS").
- Lead with the verb in actions: "Archive", "Snooze until Monday", "Jump to message".
- Confirm with past tense and a count, then offer Undo: "Archived 3 conversations · Undo".
- Be a little warm, never cute. No exclamation marks in errors, and no emoji in the UI. Emoji in people's mail render as sent.
- Use Gmail's words for Gmail things: *label* (not folder), *archive*, *conversation*, *Primary / Promotions / Updates*.
- Times are relative close up and absolute further out: "10:03 AM", "Yesterday", "Mar 3", "Mar 3, 2025".

## Visual foundations

**Colour.** Pastel grounds, ink text and one accent.
- The window is `surface`. The sidebar and the attachment rail are `sidebar`, a pale lilac frame around the content. Cards, popovers and buttons sit on `surface-raised`.
- Text is `ink`, secondary text is `ink-muted`, and timestamps and counts are `ink-faint`. `ink-faint` only reads on the four grounds its note names, so switch to `ink-muted` on `row-cursor` and `row-checked`.
- `accent` (Kite teal) is used sparingly: the unread dot, the one primary button, links, the active mailbox count and the focus ring. Text on an accent fill is `on-accent`, never a literal white.
- The six label tones (`label-*-bg` with its `label-*-ink`) carry Gmail labels, avatars and file types. Each tone's ink passes 5:1 on its own fill in both themes. Never put one tone's ink on another tone's fill.
- `row-cursor` (the J/K cursor) and `row-checked` (X-selected) are deliberately different hues, so both stay visible at once.
- `danger` is only for destructive and failed states, and always comes with a word or an icon.
- Dark mode keeps the same roles: deep violet-greys for grounds, and tones that keep their hue but flip from pastel to muted.

**Type.** The Mac system face (SF Pro, set as `--font-sans`) for everything; SF Mono (`--font-mono`) only for keycaps.
- The interface runs at 13px: `body` for UI text, `sender` for names, `snippet` (12/16) for the second line of rows and for file names, and `meta` (11/14, tabular numerals) for times, sizes and counts.
- `reading` (14/22) is for message bodies only: the one place Kite loosens density.
- `title-xl` is the thread subject and `title` is pane titles. There's no larger display type in the app.
- Unread is marked by weight (700 sender, 600 subject) plus the dot, never by colour alone.

**Density and layout.** Three panes at 13px on a 4px grid.
- Sidebar `sidebar-width` (216px), message list `list-width` (360px, resizable 300–480px), reader fluid. In a thread, the reader adds the attachment rail at `rail-width` (272px).
- Message rows are `row-message` (52px, two lines). Sidebar rows are `row-sidebar` (28px). Toolbars are `toolbar` (44px) and double as the window's title bar.
- Spacing comes from `space-1`…`space-8`: `space-2` inside rows, `space-3` for row side padding, `space-4`/`space-5` for pane padding. Don't add space to make a list feel calmer; use pastel grounds and hairlines instead.

**Shape.** `radius-xs` (4) for keycaps, chips and file tiles; `radius-sm` (6) for rows, buttons and inputs; `radius-md` (10) for message cards and toasts; `radius-lg` (14) for the palette and sheets; `radius-pill` for avatars and the unread dot.

**Edges and depth.** Hairlines (`line`) separate rows and outline cards. Inputs and quiet buttons use `control-border`, which holds 3:1. Shadows are for floating layers only: `shadow-popover` for the palette, menus, toasts and Quick Look, and `shadow-hairline` for the selected segment. Nothing in a pane casts a shadow.

**Focus.** Keyboard focus is a solid 2px `focus-ring` (accent) with a 2px offset, 3:1 or better on every surface in both themes. The list cursor is the `row-cursor` fill, not a ring, so arrowing through 50 rows doesn't flicker.

**Motion.** Fast and functional. Use 120ms ease-out for state changes and 180ms for panels and sheets. Moving through lists with J/K, switching mailboxes and opening a thread have no animation at all. The only flourish is the 900ms accent flash on a message you jumped to from the attachment rail. Respect Reduce Motion.

## Speed

Speed is a design rule, not just an engineering target.
- **Act first, sync later.** Archive, label, star, snooze and send update the UI instantly and sync to Gmail in the background. Failures surface as a quiet banner with Retry, never a blocking dialog.
- **Undo instead of confirm.** Every reversible action shows a Toast with Undo (`Z`). Only Delete forever and Empty trash ask first, using a `danger` button.
- **No spinners under 300ms.** Between 300ms and 1s, show a thin accent progress line under the toolbar. Over 1s, explain what's happening in words.
- Open the next conversation before it's asked for: archiving a thread drops you straight into the next one.
- The command palette and search results update on every keystroke from the local index.

## Keyboard

Gmail's shortcuts work unchanged, so people's muscle memory transfers. Kite adds a few of its own. Every shortcut is shown in the button's tooltip, the menus, the palette, and the `?` sheet.

| Keys | Action | | Keys | Action |
| --- | --- | --- | --- | --- |
| `J` / `K` | Next / previous conversation | | `C` | Compose |
| `O` or `↵` | Open | | `R` / `A` / `F` | Reply / reply all / forward |
| `U` | Back to list | | `⌘↵` | Send |
| `E` | Archive | | `Z` | Undo |
| `#` | Delete | | `L` / `V` | Label / move to |
| `S` | Star | | `B` | Snooze (Kite) |
| `X` | Select | | `⇧I` / `⇧U` | Mark read / unread |
| `/` | Search | | `G` then `I` `S` `T` `D` | Go to Inbox, Starred, Sent, Drafts |
| `⌘K` | Command palette (Kite) | | `?` | Shortcut sheet |
| `⇧A` | Focus attachment rail (Kite) | | `⌥⌘0` | Show or hide the rail (Kite) |
| `;` / `:` | Expand / collapse all messages | | `Space` | Quick Look the selected attachment |

## The attachment rail

When you open a thread that has attachments, the right side of the reader becomes the **AttachmentRail**. It lists every file in the conversation, newest first, grouped by day. Each file shows its type tile, name, a dot in the sender's avatar colour, the sender's name and the date it was sent. Filters (All, Images, Docs, Other), a `v2` badge on re-sent files, Quick Look and "Jump to message" mean you never scroll a 40-message thread to find the latest budget. See the AttachmentRail and ThreadView guidelines for the full behaviour.

## Gmail

- Labels are labels: a conversation can have several, shown as `LabelChip`s in Gmail's colours mapped to the six tones.
- Archive (`E`) is the default way to clear a message. Delete is secondary.
- The Inbox respects the user's Gmail categories (Primary, Promotions, Updates…) as tabs above the list when they're enabled in Gmail.
- Undo send uses the delay set in Gmail (5–30s), shown as a counting-down Toast.
- Search accepts Gmail query syntax directly (`has:attachment from:june older_than:7d`).

## Iconography

- The Mac app uses **SF Symbols** at regular weight: 16pt in rows and toolbars, 14pt in dense controls, 12pt beside meta text. Icons are `ink-muted` at rest and `ink` on hover. The `Icon` component maps each name to its symbol.
- The stroke glyphs in this system's previews are stand-ins for SF Symbols, which can't ship in a web preview.
- No logo has been provided, so the name is set in plain type. Don't draw one.

## Components

`window.Kite` (`components/bundle.js`, React 18) provides: Icon, Button, Kbd, Avatar, LabelChip, SidebarItem, MessageRow, MessageCard, AttachmentItem, AttachmentRail, ThreadView, CommandPalette, Toast. Load `tokens.css`, then `components/bundle.css`, then the bundle. Each component's guidelines say what the consumer provides.
