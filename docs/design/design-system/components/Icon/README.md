# Icon

Stand-in stroke glyphs for previews and web surfaces; the Mac app renders the matching SF Symbol instead.

**Consumer provides:** `name` (one of the keys shown), optional `size` (default 16) and `filled` (stars only). The glyph inherits `color`.

| name | SF Symbol in the app |
| --- | --- |
| inbox | `tray` |
| star | `star` / `star.fill` |
| send | `paperplane` |
| draft | `pencil` |
| archive | `archivebox` |
| trash | `trash` |
| clip | `paperclip` |
| search | `magnifyingglass` |
| download | `arrow.down.to.line` |
| eye | `eye` (Quick Look) |
| jump | `arrow.up.right` |
| reply / forward | `arrowshape.turn.up.left` / `.right` |
| tag | `tag` |
| clock | `clock` (snooze) |
| compose | `square.and.pencil` |

- Do: 16px in rows and toolbars, 14px inside dense controls, 12px beside meta text.
- Don't: colour icons for decoration. Icons are `ink-muted` at rest and `ink` on hover; only `star` and the unread dot carry colour.
