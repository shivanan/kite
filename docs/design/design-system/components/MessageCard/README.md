# MessageCard

One message inside a thread. Older messages collapse to a single line; the newest one, and any unread ones, start expanded.

**Consumer provides:** `sender`, `tone`, `to`, `time`, `body` (paragraphs split on blank lines), `snippet` (for the collapsed line), `attachments` (`{id, name, type, size}`), `collapsed`, `onToggle`, `onAttachment` and optionally `id`, `flash`.

- Collapsed: avatar, sender, snippet, paperclip count, time. Click or press `O` to expand. `;` expands all, `:` collapses all.
- The body is set in `reading` (14/22), the only text that breathes. Quoted history is folded behind "…".
- Attachments show as compact pills under the body. The full list, with every sender and date, lives in the AttachmentRail.
- `flash` draws a 2px `accent` ring for 900ms when the rail jumps to this message.
