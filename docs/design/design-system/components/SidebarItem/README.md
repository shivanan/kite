# SidebarItem

One mailbox or label row in the sidebar (`sidebar-width` 216px, `row-sidebar` 28px).

**Consumer provides:** `label`, an `icon` for system mailboxes or a `tone` for Gmail labels, optional `count` (unread), `active`, `shortcut` (shown on hover, in place of the count) and `onClick`. Wrap the rows in `.k-side`. Section heads are `.k-side-head` in sentence case ("Labels", not "LABELS").

- Order: Inbox, Starred, Snoozed, Sent, Drafts, then a "Labels" section in the user's Gmail order. All mail, Spam and Trash live under "More".
- Counts show unread messages, not totals. Hide a count of zero.
- The active row uses `row-cursor`, and its count switches to `accent`.
