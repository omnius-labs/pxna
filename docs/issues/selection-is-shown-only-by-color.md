# Selection Is Shown Only by Colors Close to the Unselected Ones

**Severity: Medium**

Investigated 2026-12-06 / Target commit `83aad5d`

One item of [issues.md](../issues.md).

## Symptom

A selected tile or list row differs from an unselected one only by color, apart from the rounded corners of a tile's background, which show no more than the background does: its background is 1.09:1 against the page in the light scheme and 1.31:1 in the dark scheme, and its text color changes from `--foreground` to `--accent-foreground`, `oklch(0.145 0 0)` to `oklch(0.205 0 0)` in the light scheme and not at all in the dark scheme.
A tile's thumbnail covers most of it (47,524 of 51,884 square CSS px in the measured tile), so the color shows only in the strip around the name.
When many Entries are selected with the keyboard, the owner cannot see which are in the selection.

## Location

- [Tile.tsx#L58](../../ui-web/src/components/Tile.tsx#L58): a selected tile adds only `rounded`, `bg-accent`, and `text-accent-foreground`.
- [List.tsx#L316](../../ui-web/src/components/List.tsx#L316): a selected row uses the same classes.
- [index.css#L64](../../ui-web/src/index.css#L64) and [index.css#L99](../../ui-web/src/index.css#L99): `--accent` in the light and dark schemes, shadcn's neutral defaults.
- [index.css#L53](../../ui-web/src/index.css#L53), [index.css#L65](../../ui-web/src/index.css#L65), [index.css#L88](../../ui-web/src/index.css#L88), and [index.css#L100](../../ui-web/src/index.css#L100): `--foreground` and `--accent-foreground` in the light and dark schemes.

## Cause

Selection was given the token shadcn uses for hover and highlighted menu items, which is meant to be a faint tint, and no mark that does not depend on color.

## Impact

[Web UI Design §3.2](../design/web-ui.md#32-selection) is not met: it asks for a check mark and a `primary` frame on a tile, and a check mark on a row.
Only the counts in the status bar and the info panel tell how many Entries are selected, and not which.
The focus ring has the same cause on the token side ([light-focus-ring-below-three-to-one](./light-focus-ring-below-three-to-one.md)).

## Remedy

Show the check mark and the frame of [Web UI Design §3.2](../design/web-ui.md#32-selection), and keep the focus ring distinguishable from the frame (§3.3 there).
A component test that selects a tile and expects the check mark keeps it fixed; the contrast is checked in both schemes in a browser.
