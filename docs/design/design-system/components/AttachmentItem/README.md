# AttachmentItem

One file in the AttachmentRail. It answers *what is it, who sent it, when*, without opening the message.

**Consumer provides:** `name`, `type` (`pdf`, `image`, `doc`, `sheet`, `slides`, `zip`, `other`), `size`, `sender`, `senderTone`, `date` (short date, "Mar 4"), optional `time` (full timestamp, shown in the tooltip), optional `version`, `active`, `onClick`, `onJump`, `onPreview`.

- The tile colour comes from the file type: PDF rose, image sky, doc lilac, sheet mint, slides peach, archive butter. The extension sits on the tile, so colour is never the only cue. Images show a thumbnail in the app.
- The meta line is a dot in the sender's avatar tone, the sender's name, then the date. The dot links the file to the sender's avatar in the thread.
- When the same filename arrives again later in the thread, the newer one gets a `v2` (`v3`…) badge.
- The active and hovered items swap the size for three actions: Quick Look (Space), Jump to message (↵) and Save (⌘S). Double-click also jumps.
