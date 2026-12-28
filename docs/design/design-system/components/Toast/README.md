# Toast

Confirms an action that already happened, and offers Undo. Kite never asks "Are you sure?" for reversible actions.

**Consumer provides:** `children` (what happened, past tense, with a count: "Archived 3 conversations"), optional `icon`, `action` ("Undo"), `shortcut` ("Z") and `onAction`.

- Shown bottom-centre for 6 seconds. Hovering pauses the timer, and a new toast replaces the old one.
- Undo send uses the same toast, with the delay set in Gmail settings (5–30s), counting down.
- Inverted colours (`ink` ground, `surface` text) so it reads on any pane in either theme.
