# AttachmentRail

The right-hand rail in the thread view. It lists every attachment in the conversation, with sender and date, so you never scroll a long thread to find a file.

**Consumer provides:** `attachments`, the thread's files flattened in thread order, each `{id, name, type, size, sender, senderTone, date, day, messageId, version?}`. Also `onJump(attachment)` (scroll to and flash that message), `onPreview(attachment)` (Quick Look), and optionally `activeId` and `order` (`newest` default, or `oldest`). Give it a parent with a height; it fills it and scrolls internally.

**Behaviour**

- Opens whenever a thread has at least one attachment and collapses away when it has none. `⌥⌘0` hides or shows it, and the app remembers the choice.
- Header: paperclip, "Attachments", total, and a Newest/Oldest toggle. Newest first is the default, because the file you want is usually the latest version.
- Filter segments: All, Images, Docs (PDF, docs, sheets, slides) and Other, each with its count. A segment with nothing in it is disabled, not hidden.
- Items are grouped under sticky day headers ("Wed, Mar 4"), and each shows its sender and time (see AttachmentItem).
- Keyboard: `⇧A` moves focus into the rail; `J`/`K` or arrows move; `Space` opens Quick Look; `↵` jumps to the message, expands it and flashes it; `⌘S` saves; `esc` returns focus to the thread. The footer shows these keys.
- Inline images and signature logos are left out. Only real attachments and Drive links are listed; Drive links get the type of the linked file.

- Don't: show thumbnails larger than the 32×36 tile; the rail is an index, not a gallery. Quick Look is the gallery.
