# New Folder Stays Enabled for a Folder That Is Gone

**Severity: Low**

Investigated 2026-12-03 / Target commit `659bdaa`

One item of [issues.md](../issues.md).

## Symptom

After the folder open in folder view is deleted or renamed outside Pxna, and its metadata is read again, "新しいフォルダ" (New folder) and paste stay enabled for about 3 seconds although the read has already failed.
In the menu of a tree folder, they stay enabled in the same way while its metadata is read again.

## Location

- [BrowsePage.tsx#L84](../../ui-web/src/pages/BrowsePage.tsx#L84): folder view judges from the last successful read.
- [TreeMenu.tsx#L47](../../ui-web/src/components/TreeMenu.tsx#L47): the tree's menu does the same.
- [unauthorized.ts#L42](../../ui-web/src/auth/unauthorized.ts#L42): a failed read is retried twice, after 1 and 2 seconds.

## Cause

Folder view and the tree's menu look only at whether the query succeeded, which says nothing of a failing reread until its retries end ([TanStack Query keeps the success status of a query whose reread fails until its retries end](../knowledge/tanstack-query-failed-reread.md)).
A Shelf's open node already takes a failed attempt since the last success into account ([ShelfPage.tsx#L495](../../ui-web/src/pages/ShelfPage.tsx#L495)).

## Impact

A new folder or a paste asked for in that time is refused by the daemon, because its destination does not exist, and the screen shows the failure.
No file is affected.

## Remedy

Take a failed attempt into account in both places, as the Shelf's open node does.
A test that fails the reread of the folder and expects both operations to be disabled before the retries end keeps it fixed.
