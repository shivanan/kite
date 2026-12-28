# Button

Every button teaches its shortcut: pass `shortcut` and the keycap renders inside the button and in its tooltip.

**Consumer provides:** `children` (label, sentence case, verb first), `variant` (`quiet` default, `primary`, `ghost`, `danger`), `size` (`md` 28px, `sm` 24px), optional `icon`, optional `shortcut` (a key or an array of keys) and any `<button>` props.

- **Primary** at most once per surface: Send in compose, Search in an empty state. Never in the reader toolbar.
- **Ghost icon buttons** (no children) are the reader toolbar. They need a `title` that names the action and its key, e.g. "Archive · E".
- **Danger** only for actions that skip the undo toast (Delete forever, Empty trash). Everything else is reversible, so it stays quiet.
- Don't put more than one keycap group in a button, and don't show keycaps on buttons narrower than 80px.
