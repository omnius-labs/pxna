# Exclusion Pattern Fields Act on the Enter That Confirms Text Composition

**Severity: Medium** (not reproduced; depends on how the browser delivers the confirming Enter)

Investigated 2026-12-06 / Target commit `83aad5d`

One item of [issues.md](../issues.md).

## Symptom

In a Shelf's conditions panel, the field that adds an exclusion pattern and the field of each existing pattern act on every Enter.
When a browser delivers the Enter that confirms an IME conversion as `key === "Enter"`, the unconfirmed reading is added as a pattern or committed in place of the converted words.
It was not reproduced, since the headless browser had no IME.

## Location

- [ShelfConditionsPanel.tsx#L333](../../ui-web/src/components/ShelfConditionsPanel.tsx#L333): the add field.
- [ShelfConditionsPanel.tsx#L371](../../ui-web/src/components/ShelfConditionsPanel.tsx#L371): each existing pattern.
- [EntryTags.tsx#L101](../../ui-web/src/components/EntryTags.tsx#L101): the tag field of the info panel, which already checks `isComposing`.

## Cause

Neither handler checks `isComposing`, which the tag field does for the same reason.

## Impact

A wrong pattern changes what the Shelf lists, which shows at once in the listing; the change is a draft until "保存" (Save), so "元に戻す" (Revert) or removing the pattern undoes it.
[Web UI Design §4.2](../design/web-ui.md#42-enter-and-text-composition) is not met.

## Remedy

In both handlers, cancel Enter's default first and then neither add nor commit while `isComposing` is true or `keyCode` is 229 ([Web UI Design §4.2](../design/web-ui.md#42-enter-and-text-composition)).
A component test that fires a composing Enter and expects no added pattern keeps it fixed.
