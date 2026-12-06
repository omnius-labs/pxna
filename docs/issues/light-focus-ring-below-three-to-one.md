# The Focus Ring Is Below 3:1 in the Light Scheme

**Severity: Medium**

Investigated 2026-12-06 / Target commit `83aad5d`

One item of [issues.md](../issues.md).

## Symptom

In the light scheme, the focus ring of tiles and rows is `#a1a1a1` against the white page, 2.58:1, and 2.37:1 against a selected tile.
The focus of shadcn buttons reaches the same 2.58:1 at its most contrasting pixel; its outer `ring-ring/50` band alone is 1.54:1.
In the dark scheme the same elements reach 4.18:1.
Values were measured in Chromium from screenshot pixels.

## Location

- [index.css#L69](../../ui-web/src/index.css#L69): `--ring: oklch(0.708 0 0)` in the light scheme.
- [Tile.tsx#L58](../../ui-web/src/components/Tile.tsx#L58) and [List.tsx#L316](../../ui-web/src/components/List.tsx#L316): `focus-visible:ring-ring`.
- [button.tsx#L7](../../ui-web/src/components/ui/button.tsx#L7): `focus-visible:border-ring` and `ring-ring/50`.

## Cause

`--ring` is shadcn's neutral default, which is chosen to be quiet and is not checked against 3:1.

## Impact

Keyboard focus is hard to follow whenever the OS chooses the light scheme, and [Web UI Design §3.3](../design/web-ui.md#33-focus) is not met.
It shares the token side of its cause with [selection-is-shown-only-by-color](./selection-is-shown-only-by-color.md), so both are best fixed in one change.

## Remedy

Darken the light `--ring`, or give focus its own token, so that the ring reaches 3:1 against the page and against a selected tile, and differs from the selection frame in color or offset.
The ratios are checked again in a browser in both schemes.
