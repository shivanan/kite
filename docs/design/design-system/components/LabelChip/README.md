# LabelChip

A Gmail label, drawn as a small pastel chip.

**Consumer provides:** `children` (the label name as it is in Gmail) and `tone`. Gmail's own label colours map to the closest of the six tones. A label with no colour in Gmail gets `lilac`.

- In message rows, show at most two chips and then "+N".
- Don't use chips for statuses like "Unread" or "Starred". Those have their own marks: the unread dot and the star.
- Text is the tone's `-ink` on its `-bg`: 5:1 or better in light mode, 8:1 or better in dark.
