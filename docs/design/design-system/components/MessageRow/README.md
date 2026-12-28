# MessageRow

One conversation in the message list: two lines, 52px, so about 16 fit in a laptop window.

**Consumer provides:** `sender` (or "me, Priya" for threads you replied to), `tone`, `subject`, `snippet`, `time`, and optionally `count` (messages in the thread), `unread`, `starred`, `attachments` (count), `labels` (max two), `cursor` (the J/K row), `checked` (X-selected) and `onClick`. Wrap the rows in `.k-list`.

- Line 1: sender, then thread count. Line 2: subject, a dash, then the snippet in `ink-muted`, then label chips. The right column has the time, then the paperclip count and the star.
- Unread means an accent dot, sender in 700 and subject in 600. Read rows drop all three. Bold and the dot do the work, not colour.
- Time format: "10:03 AM" today, "Yesterday", "Mar 3" this year, "Mar 3, 2025" before that.
- The cursor row (`row-cursor`) and the checked rows (`row-checked`) are different colours, so you can move the cursor through a selection without losing it.
- Hovering a row reveals quick actions (archive, snooze, star) in place of the time. They're never visible at rest.
