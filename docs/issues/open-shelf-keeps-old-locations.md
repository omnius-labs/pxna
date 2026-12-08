# An Open Shelf Keeps Its Old Locations after the Daemon Moves Them

**Severity: Medium**

Investigated 2026-11-29 / Target commit `659dfbc`

One item of [issues.md](../issues.md).

## Symptom

While a saved Shelf is open, the owner renames or moves a folder that is one of its locations from the tree.
The Shelf then lists without that folder and shows the notice of a missing location, although the daemon has carried the location to the new path.
Saving unsaved changes made from a list of Shelves read before the change writes the old path back, even after the list is read again, and so does renaming the Shelf from the left area before then.

## Location

- [listing.ts#L516](../../ui-web/src/library/listing.ts#L516): the refresh after a change of Entries rereads the listings, the timeline, and the folder settings, not the list of Shelves.
- [ShelfPage.tsx#L230](../../ui-web/src/pages/ShelfPage.tsx#L230): the screen shows the unsaved changes, a copy of the whole Shelf value, in place of the saved value.
- [ShelfPage.tsx#L257](../../ui-web/src/pages/ShelfPage.tsx#L257): saving replaces the Shelf with that copy.
- [ShelfList.tsx#L272](../../ui-web/src/components/ShelfList.tsx#L272): renaming a Shelf replaces it with the value the left area held when its menu was chosen.
- [shelves.ts#L27](../../ui-web/src/library/shelves.ts#L27): `GET /shelves` is read again only when something else asks for the list.

## Cause

The daemon reassigns the locations of Shelves with its own renames and moves ([design.md §11.1](../design.md#move-folder-settings-and-shelf-locations-with-the-daemons-own-changes)), but the web client keeps the list of Shelves it read before the change.

## Impact

The list of Shelves is read again when a screen of a Shelf is opened, when the menu of a folder or an archive is opened, or when the tab becomes visible again; without unsaved changes, the Shelf then lists the new path.
Unsaved changes made from a list read before the change keep the old location whatever is read afterwards.
Saving them, or renaming the Shelf before the list is read again, loses the location the daemon carried: the Shelf names a path that is not there until the owner chooses the folder again.
No file is affected.

## Remedy

Read the list of Shelves again in the refresh after a change of Entries, and in unsaved changes replace each location that the saved value had before with its new path, keeping the locations the owner added.
Tests that rename a location from the tree and expect the listing, a save of unsaved changes, and a rename of the Shelf to use the new path keep it fixed.
