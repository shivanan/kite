# CommandPalette

`⌘K` opens one box for every action, mailbox, label and search, each shown with its shortcut so people learn the keys.

**Consumer provides:** `items` (`{group, label, icon | tone, shortcut?, hint?}`, already ranked) and optional `query` and `placeholder`. The palette filters what it's given; ranking (recent first, then fuzzy match) is the app's job.

- Groups, in order: Actions (for the current selection), Go to (mailboxes and labels), Search (Gmail query syntax passes straight through, e.g. `has:attachment from:june`).
- Use ↑/↓ to move, ↵ to run and esc to close. `⌘↵` runs a search in a new window.
- Results update on every keystroke from the local index, with no network round trip. A palette that waits is broken.
- Sits on `scrim`, `radius-lg`, `shadow-popover`, 560px wide, about 20% from the top of the window.
