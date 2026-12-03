# "Search in This Folder" from the Tree Does Not Focus the Field in the Open Folder

**Severity: Low**

Investigated 2026-12-03 / Target commit `659bdaa`

One item of [issues.md](../issues.md).

## Symptom

In folder view, choosing "このフォルダ内を検索" (Search in this folder) from the tree's menu of the folder already open opens the search bar, but the field for name terms is not focused, so typing does not enter terms.
It was observed at 1440x900 on Chromium.
From the empty space of the same folder's listing, the field is focused.

## Location

- [TreeMenu.tsx#L78](../../ui-web/src/components/TreeMenu.tsx#L78): the menu item asks for the search and does not keep the menu from restoring the focus.
- [TreeMenu.tsx#L53](../../ui-web/src/components/TreeMenu.tsx#L53): the menu keeps the focus where it is only for the items that set `preserveFocus`, which are new folder and rename.
- [SearchBar.tsx#L37](../../ui-web/src/components/SearchBar.tsx#L37): the bar focuses its field when it is drawn and when it is asked to.

## Cause

The item does not set `preserveFocus`, so the menu returns the focus when it closes ([a Radix context menu returns the focus to what had it when the menu opened](../knowledge/radix-menu-returns-focus.md)).
In the folder already open, the bar seems to focus its field before that, so that the focus then goes back to the tree; this order is an inference that was not traced in the browser.
[Client Design §3.6](../design/client.md#36-shelves-and-search) says that the bar focuses its field when the toolbar's search button or `/` opens it, and the menu item is meant to do the same.

## Impact

The owner has to press the field before typing.
Nothing else of the search changes.

## Remedy

Set `preserveFocus` for the item as for new folder and rename.
The component tests do not reproduce the menu's restoring of the focus, so confirm it in a browser, also from a folder that is not open and from a Shelf's tree.
