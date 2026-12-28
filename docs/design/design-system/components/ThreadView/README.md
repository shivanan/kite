# ThreadView

The reader pane for one conversation: toolbar, subject, labels, message cards, and the AttachmentRail on the right.

**Consumer provides:** `subject`, `labels`, `messages` (each a MessageCard's props plus `id` and `day`, and `attachments` without sender or date, which the view fills in from the message), optional `height` and `activeAttachment`. The view builds the rail from the messages itself.

- Layout: the reader is fluid, the rail is `rail-width` (272px). Below a 760px reader width, the rail turns into a popover on the paperclip button in the toolbar.
- Clicking an attachment in the rail, or pressing ↵ on it, expands that message, scrolls it into view and flashes it. Try it in the preview.
- Toolbar, left to right: Archive (E), Delete (#), Label (L), Snooze (B), then Reply (R) and Forward (F) on the right. Reply all is `A`, as in Gmail.
- Opening a thread marks it read immediately. Use `⇧U` to mark it unread again.
