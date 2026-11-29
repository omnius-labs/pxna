# The Sort Controls Overflow the Settings Menu in English

**Severity: Low**

Investigated 2026-11-29 / Target commit `659dfbc`

One item of [issues.md](../issues.md).

## Symptom

With the English interface, the "Descending" button of the settings menu runs past the right edge of the popover.
It was observed at 390x844 on Chromium; the popover has the same width on wide screens.

## Location

- [SettingsMenu.tsx#L120](../../ui-web/src/components/SettingsMenu.tsx#L120): the popover is `w-80`.
- [SettingsMenu.tsx#L253](../../ui-web/src/components/SettingsMenu.tsx#L253): the sort key and the two directions are laid out in one row.
- [SettingsMenu.tsx#L260](../../ui-web/src/components/SettingsMenu.tsx#L260): the sort key takes a fixed `w-28`.

## Cause

The fixed width of the sort key and the two labelled direction buttons add up to more than the popover's content width, and the row does not wrap.

## Impact

Only the look: the button stays readable and can be pressed.

## Remedy

Let the row wrap, or show the directions with icons and keep their names for assistive technology.
A screenshot at 390x844 with the English interface shows that it is fixed.
