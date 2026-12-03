# Saving a Shelf Lists Its Old Conditions Once

**Severity: Low** (observed in tests only)

Investigated 2026-12-03 / Target commit `659bdaa`

One item of [issues.md](../issues.md).

## Symptom

When the changes of a Shelf are saved, the screen can draw the Shelf with its conditions before the change once, and then draws the saved ones.
It was observed in a test only: "saves a saved Shelf whole, and keeps the changes when saving fails" in [ShelfPage.test.tsx#L585](../../ui-web/src/pages/ShelfPage.test.tsx#L585) now and then reads the old conditions right after the save when many test processes run at once.
It was not looked for in a browser.

## Location

- [ShelfPage.tsx#L212](../../ui-web/src/pages/ShelfPage.tsx#L212): saving waits for the daemon's answer and then drops the draft.
- [ShelfPage.tsx#L169](../../ui-web/src/pages/ShelfPage.tsx#L169): without a draft, the screen shows the saved value that its parent gave it.
- [shelves.ts#L79](../../ui-web/src/library/shelves.ts#L79): the answer is put in the cached list of Shelves.

## Cause

The draft is dropped right after the answer is put in the cached list, and the parent that gives the saved value learns of the new list only later ([TanStack Query tells its subscribers of a cache change only after the promises that follow it](../knowledge/tanstack-query-notifies-later.md)).
Between the two, there is no draft and the parent still gives the value from before the save.

## Impact

The listing can be read once with the old conditions, and the row of the open Shelf in the left area can draw its old tree or months, until the parent learns of the new list.
The saved Shelf is right, and no change is lost.

## Remedy

Keep the draft until the saved value that the parent gives equals it.
A test that records every source the listing is given during a save, and expects no source with the old conditions, keeps it fixed.
