# Put Entries in a Shelf Node

## 1. About This Plan

This work lets the owner put Entries into the node that a normal Shelf has open, with new folder, paste, upload, and drops on the Shelf's tree and folder tiles, and gives the tree's nodes the context menu of a Library tree's folders.
It is C22 of [Client Design §6.2](../design/client.md#62-roadmap), the last part of M36 of [design.md §12.2](../design.md#122-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [Client Design §3.6](../design/client.md#36-shelves-and-search) | The open node as the current folder, the drops, the node's context menu, what a Shelf's row and a timeline Shelf offer, and what happens to a node that is renamed, moved, or deleted |
| [Client Design §3.7](../design/client.md#37-entry-operations) | Entry operations, the clipboard, dragging and dropping, and uploads, which a Shelf follows |
| [Client Design §5.1](../design/client.md#51-decided) | The decision on operations in a Shelf and on putting Entries in an open node, and the decision on showing a normal Shelf's folders as a tree |
| [design.md §12](../design.md#12-current-state-and-remaining-work) | The implementation status and the roadmap of M36 |
| [terms.md](../terms.md#2-term-list) | Shelf node |
| [An Open Shelf Keeps Its Old Starts after the Daemon Moves Them](../issues/open-shelf-keeps-old-starts.md) | The known defect that this work does not fix |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-12-02 / Target commit `8fd4e62`

## 2. Purpose and Completion Conditions

The owner organizes a normal Shelf while walking it: with a node open, a new folder, a paste, and an upload go into that node, Entries dragged onto a node of the tree or a folder tile are moved or copied there, and a node has the menu that a Library tree's folder has. The Shelf's row and a timeline Shelf have no current folder and offer none of these.

### 2.1 Completion Conditions

1. While a normal Shelf's node is open, the toolbar's new folder, paste, and upload buttons, `⌥⇧N` and `⌘V`, and "New folder" and "Paste" in the menu of the listing's empty space act on that node in its own Library: a folder is created under it, the clipboard is sent into it, and the files chosen are uploaded into it; a search open in the node does not change the node as the current folder
2. The Shelf's row and a timeline Shelf show none of the new folder, paste, and upload buttons and the two menu items, and `⌥⇧N`, `⌘V`, and a file dropped on the listing do nothing there; in a node of a read-only Library, or of a folder that is read-only, or that no longer names a folder, the buttons are shown disabled and the keys do nothing
3. Dropping Entries on a node of the tree or on a folder tile of a normal Shelf's listing moves them into that folder, and copies them with `⌥`/Alt held, whichever of the row or any node is open, as in folder view; the Entries are dragged from a selection within one Library and dropped on a folder of that Library, and a drop on a read-only Library, a read-only folder, an archive, or another Library is refused, also on a start of the tree, which is judged by its own Library, its own folder, and its kind; so does a drag that starts from a selection spanning Libraries and from a timeline Shelf, and an Entry that is not selected is judged by its own Library and not by the selection's
4. Files dropped from the OS on the listing of an open node go into that node, and on a folder tile of the listing into that folder, and on the Shelf's row nothing is uploaded
5. The context menu of a node of the tree offers "New folder", "Paste", "このフォルダ内を検索", "Show in folder", "無視リストに追加", "Shelf に追加…", and, except at a Library's root, "Rename" and "Delete", and each does what it does for a Library tree's folder, so for a start that is an archive "New folder" and "Paste" are shown disabled and rename and delete act on the archive file, and for a start in a read-only Library or a read-only folder the four items that change a folder are shown disabled (Rename and Delete are not in the menu at a Library's root); "Show in folder" opens the node's parent folder in folder view with the node selected
6. An Entry put into a node that the Shelf's conditions do not keep is not listed, and after a change the listing of every Shelf that lists the changed Library and the Shelf's tree are reread
7. Renaming or deleting the open node or a folder above it with the rename dialog and the delete confirmation, and moving each of them with cut and paste from its parent's listing, leaves `node` in the URL, and the Shelf lists it as a missing start with the tree reread and no error
8. On a narrow screen, the buttons, the keys, the context menus, the drags, and the drops of conditions 1 to 5 are not offered
9. Client Design §6.2 has no row C22, §6.1 has no sentence saying that the operations in a node are not built, design.md §12 has M36 Done and no longer takes M35 and M36 up first, the decisions of this work are in Client Design §3.6, §3.7, and §5.1, and the state of this plan in `docs/plans.md` is Done
10. The web client's lint, type check, tests, and build pass on the final tree, with no more lint warnings than the target commit, and `daemon/` is unchanged
11. The whole flow works in a browser on the build of the final tree, on a wide screen and on a narrow one

### 2.2 Non-Goals

- A change of the daemon. Moves, copies, uploads, and new folders are the Library operations that folder view already sends.
- Following a renamed or moved node to its new path, and dragging a selection that spans Libraries ([Client Design §5.1](../design/client.md#shelves-allow-operations-up-to-renaming-and-putting-entries-in-an-open-node)).
- Reading the list of Shelves again after the daemon reassigns a start, and keeping a draft's starts in step with it. [The known defect](../issues/open-shelf-keeps-old-starts.md) stays, and this work gives it no new way to occur beyond the menu of a node.
- Narrow screens' operations, which Client Design §3.7 keeps on wide screens only.
- The iOS app, which follows the same Client Design in its own repository.
- The defects in [issues.md](../issues.md).

## 3. Current State

A normal Shelf's screen gives the Entry actions `canCreate: false`, an empty `create`, and `crossLibrary: true` ([ShelfPage.tsx#L593](../../ui-web/src/pages/ShelfPage.tsx#L593), [ShelfPage.tsx#L604](../../ui-web/src/pages/ShelfPage.tsx#L604)), its keys are cut, copy, delete, and rename ([ShelfPage.tsx#L518](../../ui-web/src/pages/ShelfPage.tsx#L518)), and its toolbar has no upload button ([ShelfPage.tsx#L639](../../ui-web/src/pages/ShelfPage.tsx#L639)).
A screen over several Libraries has no new folder, paste, drag, or drop: the toolbar and the menu leave out the two operations when `crossLibrary` is set, and the tiles are not draggable and not drop targets ([EntryMenu.tsx#L27](../../ui-web/src/components/EntryMenu.tsx#L27), [EntryMenu.tsx#L62](../../ui-web/src/components/EntryMenu.tsx#L62), [EntryMenu.tsx#L107](../../ui-web/src/components/EntryMenu.tsx#L107), [EntryMenu.tsx#L136](../../ui-web/src/components/EntryMenu.tsx#L136), [EntryMenu.tsx#L219](../../ui-web/src/components/EntryMenu.tsx#L219), [EntryMenu.tsx#L251](../../ui-web/src/components/EntryMenu.tsx#L251)).
Folder view's destination is the Library and the folder path of the actions, which the upload button, the new-folder dialog, and the drop of files read ([UploadButton.tsx#L12](../../ui-web/src/components/UploadButton.tsx#L12), [NameDialog.tsx#L128](../../ui-web/src/components/NameDialog.tsx#L128), [actionContext.ts#L5](../../ui-web/src/library/actionContext.ts#L5)), and its `canCreate` follows the folder's metadata and the Library ([BrowsePage.tsx#L84](../../ui-web/src/pages/BrowsePage.tsx#L84)).
The tree under a normal Shelf's row is a `Tree` given `onSelect`, which counts as picking: its nodes take no drop and have a menu with "無視リストに追加" alone ([Tree.tsx#L68](../../ui-web/src/components/Tree.tsx#L68), [Tree.tsx#L302](../../ui-web/src/components/Tree.tsx#L302), [Tree.tsx#L381](../../ui-web/src/components/Tree.tsx#L381), [ShelfMenu.tsx#L84](../../ui-web/src/components/ShelfMenu.tsx#L84)); a Library tree's folders have the menu of [TreeMenu.tsx](../../ui-web/src/components/TreeMenu.tsx#L14).
A start of the tree is built with its Library's name and path only ([ShelfTree.tsx#L51](../../ui-web/src/components/ShelfTree.tsx#L51)), so the tree makes its row a folder that is not read-only ([tree.ts#L119](../../ui-web/src/library/tree.ts#L119)), and no drop and no menu ([TreeMenu.tsx#L44](../../ui-web/src/components/TreeMenu.tsx#L44), [TreeMenu.tsx#L85](../../ui-web/src/components/TreeMenu.tsx#L85)) can tell a read-only Library, a read-only folder, or an archive start from a writable folder.
A tree's rows hold names only: a node's `readonly` is read from the metadata of its entry ([tree.ts#L98](../../ui-web/src/library/tree.ts#L98)), a summary listing carries none, and the tree's listings fetch details only for a node whose menu is open ([listing.ts#L359](../../ui-web/src/library/listing.ts#L359), [TreeMenu.tsx#L39](../../ui-web/src/components/TreeMenu.tsx#L39)), so a drop on a node that no menu has opened is refused as read-only against the daemon that serves summaries.
A drop is accepted only on a folder of the dragged Entries' own Library ([dnd.ts#L50](../../ui-web/src/library/dnd.ts#L50), [dnd.ts#L106](../../ui-web/src/library/dnd.ts#L106)); the clipboard keeps a selection grouped by Library and a paste sends each group in turn ([clipboard.ts#L34](../../ui-web/src/library/clipboard.ts#L34), [TransferProvider.tsx#L177](../../ui-web/src/components/TransferProvider.tsx#L177)).
Every change of Entries ends in `refreshLibrary`, which rereads the Shelves that have a start in the Library and the tree of that Library ([listing.ts#L552](../../ui-web/src/library/listing.ts#L552)).
The documents already describe the operations in a node, its drops, and its menu, so the web client still differs from them, and a Shelf can be walked but not organized without moving to folder view.

## 4. Change Policy

Give the Entry actions a current folder of their own, `destination`, which a screen over several Libraries sets to the open node and folder view leaves to its `libraryId` and `folderPath`, and read it in one function, so that new folder, paste, upload, and the drop of files take it and a screen without one shows none of them. Give the actions a check of whether a Library is read-only and a flag that the screen's Entries can be dragged, because the `libraryReadonly` of a Shelf's actions only says whether the selection is in a read-only Library, and the destination of a drop or a paste is a tile of any Library.
Give a normal Shelf the node's folder metadata and its Library as folder view has them, derive `canCreate`, `create`, paste, and the new-folder key from them, and add the upload button to the Shelf's toolbar. Let a tile's paste and drop go to the folder that the tile's path names in the tile's own Library, let a drag start from a selection within one Library and carry that Library's paths, and let a timeline Shelf's Entries stay undraggable.
Make the tree under a Shelf's row take drops and open the folder menu with "Show in folder" and "無視リストに追加" added, by telling it apart from the tree that chooses starts, which has checkboxes and offers no drop and no menu; delete the menu that offered "無視リストに追加" alone. Read each start below a Library's root as the Library lists it, give the root the Library's read-only state for the whole tree under it, its own for its row only, and its kind, and take it as read-only until it is read; let the menu offer new folder and paste only for a folder. Ask for a node's details while an Entry is dragged over its row, so that a drop on a node is decided by whether the folder can be changed and not by whether its details happen to be loaded.
Leave `node` alone when a change reaches it, and leave the daemon, the clipboard, the transfer, and `refreshLibrary` as they are, since they already carry a selection per Library and reread the Shelves.
The decisions that the documents did not yet settle are written into them when the work is done, and the plan keeps the conclusions: that a Shelf's drag is of one Library's Entries onto a folder of that Library, that a node renamed, moved, or deleted is kept and listed as a missing start, that a node's menu is the Library tree folder's with two items, and that files from the OS go into the open node or a folder tile of its listing and nowhere on the row (all [Client Design §3.6](../design/client.md#36-shelves-and-search) and the [decision](../design/client.md#shelves-allow-operations-up-to-renaming-and-putting-entries-in-an-open-node)).

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| While a normal Shelf's node is open, new folder, paste, and upload go into it, and drops on a node or a folder tile move or copy there; the row and a timeline Shelf offer none | [Client Design §5.1](../design/client.md#shelves-allow-operations-up-to-renaming-and-putting-entries-in-an-open-node) |
| A node of a normal Shelf's tree lists from itself with the Shelf's conditions, and an Entry put where the conditions do not keep it is not listed | [Client Design §5.1](../design/client.md#show-a-normal-shelfs-folders-as-a-tree-under-it) |
| Entry operations are done on wide screens only, and a drag moves within a Library and copies with ⌥ (Alt) | [Client Design §3.7](../design/client.md#37-entry-operations) |
| A search narrows what is listed and keeps the current folder | [Client Design §5.1](../design/client.md#search-narrows-what-is-being-viewed-for-the-moment) |
| `search-narrowing` is done | [search-narrowing](./search-narrowing.md) |

### 4.2 Scope of Impact

The web client's Entry actions, Shelf screen, listing menu and toolbar, upload button, name dialog, tree, tree menu, and strings change, and the node menu of the list of Shelves is deleted. The daemon, `openapi.yaml`, the generated types, the URLs, and `localStorage` do not change.
No term is added: Shelf node is already in [terms.md](../terms.md#2-term-list).

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Give the Entry actions a current folder, a Library check, and a drag flag | - | Not started |
| [2](#s-2) | Put new folder, paste, and upload into the open node | 1 | Not started |
| [3](#s-3) | Drag and drop the Entries of a normal Shelf's listing | 1 | Not started |
| [4](#s-4) | Give the tree's nodes drops and the folder menu | - | Not started |
| [5](#s-5) | Confirm in a browser and update the documents | 2, 3, 4 | Not started |

<a id="s-1"></a>
### Step 1. Give the Entry Actions a Current Folder, a Library Check, and a Drag Flag

**Locations to change**
[actionContext.ts#L5](../../ui-web/src/library/actionContext.ts#L5), [actionContext.ts#L23](../../ui-web/src/library/actionContext.ts#L23), [UploadButton.tsx#L12](../../ui-web/src/components/UploadButton.tsx#L12), [NameDialog.tsx#L128](../../ui-web/src/components/NameDialog.tsx#L128), and their tests.

**What to do**
Add `destination`, `readonlyLibrary`, and `drag` to the actions and `libraryId` to a create edit, and add one function that returns the current folder: `destination` for a screen over several Libraries, and the `libraryId` and `folderPath` for the others. Let the upload button take its folder from it and show nothing without one, and let the new-folder dialog create in the Library of the edit when it names one.

**Completion Condition**
The tests show the upload button absent without a current folder and sending to `destination` with one, and a new folder created in the Library the edit names; folder view's tests are unchanged and pass; the type check passes.

<a id="s-2"></a>
### Step 2. Put New Folder, Paste, and Upload into the Open Node

**Locations to change**
[ShelfPage.tsx#L418](../../ui-web/src/pages/ShelfPage.tsx#L418), [ShelfPage.tsx#L475](../../ui-web/src/pages/ShelfPage.tsx#L475), [ShelfPage.tsx#L518](../../ui-web/src/pages/ShelfPage.tsx#L518), [ShelfPage.tsx#L593](../../ui-web/src/pages/ShelfPage.tsx#L593), [ShelfPage.tsx#L639](../../ui-web/src/pages/ShelfPage.tsx#L639), [EntryMenu.tsx#L107](../../ui-web/src/components/EntryMenu.tsx#L107), [EntryMenu.tsx#L136](../../ui-web/src/components/EntryMenu.tsx#L136), [EntryMenu.tsx#L211](../../ui-web/src/components/EntryMenu.tsx#L211), and their tests.

**What to do**
In a normal Shelf, take the open node as `destination`, read its folder metadata as folder view does, and set `canCreate` from the node's Library and that metadata; give the actions `create`, the new-folder key, the paste key, `destination`, `readonlyLibrary`, and `drag`, and put the upload button in the toolbar. Show "New folder" and "Paste" in the toolbar and in the menu where the screen has a current folder, send a paste to it, and make a tile's "Paste" go to the tile's folder in the tile's Library. The row and a timeline Shelf have no `destination`, so they show none of the three and their keys do nothing.

**Completion Condition**
The tests show a new folder, a paste, and an upload by the buttons, the keys, and the menu going to the node in its Library, with a search open in the node; none of them on the row, in a timeline Shelf, and on a narrow screen; the buttons disabled for a node of a read-only Library and for one that no longer names a folder, with `node` kept; and a tile's paste going to the Library of the tile; the type check passes.

<a id="s-3"></a>
### Step 3. Drag and Drop the Entries of a Normal Shelf's Listing

**Locations to change**
[EntryMenu.tsx#L27](../../ui-web/src/components/EntryMenu.tsx#L27), [EntryMenu.tsx#L37](../../ui-web/src/components/EntryMenu.tsx#L37), [EntryMenu.tsx#L62](../../ui-web/src/components/EntryMenu.tsx#L62), [EntryMenu.tsx#L74](../../ui-web/src/components/EntryMenu.tsx#L74), [EntryMenu.tsx#L71](../../ui-web/src/components/EntryMenu.tsx#L71), [EntryMenu.tsx#L90](../../ui-web/src/components/EntryMenu.tsx#L90), and their tests.

**What to do**
Make the tiles draggable and the folder tiles drop targets, which archive tiles are not, where the actions say `drag`, which a normal Shelf's listing does and a timeline Shelf's does not. Give a tile's drop and upload destination the Library and the path of the tile, and its read-only check the tile's Library through `readonlyLibrary`. Start a drag only when the selection, with the tile pressed, lies in one Library, and carry that Library and its Library-relative paths. Send files from the OS only where the screen has a current folder. Judge a tile that is not selected, when it is dragged or its menu is opened, by its own Library.

**Completion Condition**
The tests show Entries dragged in a Shelf moving into a folder tile of their Library, copying with Alt, and refused by a read-only Library's folder, and that a drag of a selection spanning Libraries does not start and a timeline Shelf's tiles are not draggable; files dropped on the listing of an open node, and on a folder tile of it, uploaded to that folder, and none uploaded from the row; the type check passes.

<a id="s-4"></a>
### Step 4. Give the Tree's Nodes Drops and the Folder Menu

**Locations to change**
[Tree.tsx#L68](../../ui-web/src/components/Tree.tsx#L68), [Tree.tsx#L302](../../ui-web/src/components/Tree.tsx#L302), [Tree.tsx#L381](../../ui-web/src/components/Tree.tsx#L381), [Tree.tsx#L475](../../ui-web/src/components/Tree.tsx#L475), [TreeMenu.tsx#L14](../../ui-web/src/components/TreeMenu.tsx#L14), [TreeMenu.tsx#L81](../../ui-web/src/components/TreeMenu.tsx#L81), [ShelfMenu.tsx#L84](../../ui-web/src/components/ShelfMenu.tsx#L84), [ShelfTree.tsx#L40](../../ui-web/src/components/ShelfTree.tsx#L40), [tree.ts#L22](../../ui-web/src/library/tree.ts#L22), [tree.ts#L119](../../ui-web/src/library/tree.ts#L119), [queries.ts#L14](../../ui-web/src/library/queries.ts#L14), [en.ts](../../ui-web/src/i18n/locales/en.ts#L302), [ja.ts](../../ui-web/src/i18n/locales/ja.ts#L301), and their tests.

**What to do**
Tell the tree under a Shelf's row, which has `onSelect` and no checkboxes, apart from the tree that chooses starts, and let only the first take drops and the folder menu. Give `TreeMenu` a flag for a Shelf's node that adds "Show in folder", which opens the node's parent in folder view with the node selected and the Library's root for a root, and "無視リストに追加" when the Shelf gives it. Let a node's row ask its listing for the node's details while an Entry is dragged over it and let go of them when the drag leaves. Delete `ShelfNodeMenu` and the string of its label.

**Completion Condition**
The tests show a node's menu listing every item of condition 5 in order and each working, rename and delete reaching the tree, the drop of Entries moving and, with Alt, copying into a node and being refused by a read-only folder, an archive, and a Library that is read-only, the same drop and the four items that change a folder for each kind of start drawn through `ShelfTree` (a writable Library's root, a writable folder, a read-only folder, an archive, a read-only Library's root, and a folder of a read-only Library), the details of a node asked for while an Entry is dragged over it and not for files from the OS, and no menu and no drop on the tree that chooses starts and on a narrow screen; the type check passes.

<a id="s-5"></a>
### Step 5. Confirm in a Browser and Update the Documents

**Locations to change**
[Client Design §3.6](../design/client.md#36-shelves-and-search), [Client Design §3.7](../design/client.md#37-entry-operations), [Client Design §5.1](../design/client.md#shelves-allow-operations-up-to-renaming-and-putting-entries-in-an-open-node), [Client Design §6.1](../design/client.md#61-current-code), [Client Design §6.2](../design/client.md#62-roadmap), [design.md §12.1](../design.md#121-implementation-status), [design.md §12.2](../design.md#122-roadmap), and [plans.md](../plans.md#2-plan-list).

**What to do**
Run the browser row of §6. Write the decisions that the documents did not settle into §3.6, §3.7, and §5.1, describe the operations in a node as the current state in place of the sentence that says they are not built, remove C22 from the roadmap and mark it complete with C19 to C21, mark M36 Done in design.md and say there that M35 and M36 are done, and mark this plan done.

**Completion Condition**
Every observation of §6 matches, no document says that the operations in a node are not built, M36 is Done, and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `cd ui-web && npx vitest run src/pages/ShelfPage.test.tsx src/components/EntryMenu.test.tsx` | The tests for the buttons, the keys, and the menu sending a new folder, a paste, and an upload to the open node in its Library, for a search open in the node leaving the node as the current folder, and for a tile's paste going to the tile's folder pass |
| 2 | `cd ui-web && npx vitest run src/pages/ShelfPage.test.tsx src/components/EntryMenu.test.tsx` | The tests for no new folder, paste, or upload on the Shelf's row and in a timeline Shelf, for the buttons disabled and the keys doing nothing in a read-only Library's node ("offers no new folder, paste, or upload on the Shelf's row, …"), in a node whose folder is read-only ("shows the buttons disabled and does nothing for the keys in a node whose folder is read-only"), and in a node that no longer names a folder ("keeps the node in the URL and offers nothing to put in it when it no longer names a folder"), also when the folder was read as writable first and a later read of it fails before its retries end ("offers nothing to put in the node as soon as a read of its folder fails, before the retries end"), and for files from the OS uploading nothing into a current folder that cannot be changed, pass |
| 3 | `cd ui-web && npx vitest run src/components/EntryMenu.test.tsx src/components/Tree.test.tsx src/components/ShelfTreeStarts.test.tsx src/pages/ShelfPage.test.tsx` | The tests for Entries dragged in a Shelf moving into a folder tile or a node, copying with Alt, refused by a read-only Library's folder and by an archive, a drag of a selection spanning Libraries not starting, a timeline Shelf not dragging, a node's details asked for while an Entry is dragged over it, an Entry that is not selected judged by its own Library for the drag, and the drop on each kind of start drawn through `ShelfTree` pass |
| 4 | `cd ui-web && npx vitest run src/components/EntryMenu.test.tsx` | The test for files dropped on the listing of an open node and on a folder tile uploading into them, and on the Shelf's row uploading nothing, passes |
| 5 | `cd ui-web && npx vitest run src/components/Tree.test.tsx src/components/ShelfTreeStarts.test.tsx` | The tests for the node's menu items in order and each working, for rename and delete reaching the tree, for new folder, paste, rename, and delete of each kind of start drawn through `ShelfTree` following its Library, its own folder, and its kind (the items are present and disabled where the start cannot be changed), and for the enabled items sending their requests for the start itself, in its Library, with an archive start renamed and deleted as a file and the disabled items of a read-only start sending nothing, pass |
| 6 | `cd ui-web && npx vitest run src/library/listing.test.ts src/library/entryActions.test.ts src/components/Tree.test.tsx` | The tests for a Shelf with a start in a refreshed Library read again, for a transfer rereading both Libraries, and for the tree showing a new folder pass; that an Entry the conditions do not keep is not listed is checked only in the browser |
| 7 | `cd ui-web && npx vitest run src/pages/ShelfPage.test.tsx` | The test for the node kept in the URL and the operations disabled when it no longer names a folder, and the existing test for the missing starts above the results, pass; the rename, the delete, and the move of a node are checked only in the browser |
| 8 | `cd ui-web && npx vitest run src/pages/ShelfPage.test.tsx src/components/Tree.test.tsx src/components/EntryMenu.test.tsx src/components/ShelfTree.test.tsx` | The tests for a narrow screen with no buttons, no menu, and no drop in a Shelf and in its tree, and for the start rows carrying their Library's and their own read-only state and their kind, pass |
| 9 | `rg -n "^[\|] C22 " docs/design/client.md`, `rg -n "are not built yet\|which C22 widens" docs/design/client.md`, `rg -n "^[\|] M36 " docs/design.md`, `rg -n "taken up first" docs/design.md`, and `rg -n "shelf-node-operations" docs/plans.md` | The first, second, and fourth print nothing, the third a row ending with `Done`, and the fifth the row of this plan ending with `Done` |
| 10 | `cd ui-web && npm run lint`, `cd ui-web && npm run typecheck`, `cd ui-web && npm test`, `cd ui-web && npm run build`, `cd daemon && RUSTC_WRAPPER= cargo make lint`, and `git diff --stat 8fd4e62 -- daemon` | Each command exits with 0, the web client's lint reports no more warnings than it does on the target commit, and the last prints nothing |
| 11 | playwright-cli at 1440x900 and 390x844 on the web client served by a daemon whose Libraries (two writable and one read-only) and state directory are fresh under `$AGENT_TEMP_DIR`, built from the final tree, with nested folders, a read-only folder, an archive whose entry names are valid, a normal Shelf with excluded places and a kind condition, a Shelf over all three Libraries, and a timeline Shelf: with a node open, make a folder from the toolbar, with `⌥⇧N`, and from the listing's menu; paste a copy and a cut with the toolbar, with `⌘V`, and from the menu; upload with the button, with "Upload a folder", and by dropping a file on the listing and on a folder tile; drag Entries from a node's listing and from the Shelf's row onto a tree node and onto a folder tile, and with Alt held; drag in folder view onto a tree node whose menu was never opened; drag onto a read-only Library, a read-only folder, an archive, a folder tile of a read-only Library, another Library, and, from an Entry of the same read-only Library, a folder of it; open the Shelf's row, a timeline Shelf, and a node of a read-only folder; drop a file on the timeline Shelf; use each item of a node's context menu and of the menu of a start; put an Entry that the Shelf's kind does not keep; open a search in the node; rename the open node and a folder above it, delete the open node and a folder above it, and move the open node and a folder above it with cut and paste, the open node being opened again by going back; reload with a node open; and open a narrow screen on a node that has tiles and tree nodes | The folder is created under the node on disk and shown in the listing and the tree without a reload; a copy leaves the source and a cut removes it, on disk and in the listing; an upload, an uploaded folder, and a dropped file land in the node or in the folder tile; a drag moves and an Alt drag copies, on disk, from the row and from a node, and in folder view without opening the menu first; the refused drops move nothing and show the blocked state; the row, the timeline Shelf, and the node of a read-only folder show none enabled and their keys and file drops send nothing; every item of the node's menu works, "Show in folder" opening folder view with the node selected, and the menu of a start follows the start's Library, folder, and kind; an Entry that the Shelf's kind does not keep is on disk and not in the listing; a search in the node leaves the node as the folder that new folder and paste go into; each of the six changes to the open node or to a folder above it keeps `node` and lists a missing start with the tree reread; the URL, the tree, the tiles, the buttons, and `pxna.*` are the same after a reload; on 390x844 the saved state shows tiles and tree nodes and no button, menu item, drag, or drop is offered; no console error or warning other than the `401 (Unauthorized)` of `GET /api/v1/auth/session` on the first load before login and the `404 (Not Found)` answers for the path of a node that was renamed, moved, or deleted |

The new tests protect the following.
The Shelf screen's tests protect that the open node is the current folder in its own Library and the row and a timeline Shelf have none, that a search does not change it, and that a node that no longer names a folder is kept and offers nothing to put in it.
The menu's tests protect that a Shelf's tiles are dragged within one Library, drop into the Library of the tile, and refuse read-only places, and that files from the OS go only where there is a current folder.
The tree's tests protect that a node under a Shelf has the folder menu and takes drops, that its details are asked for while an Entry is dragged over it, and that the tree that chooses starts has no menu and takes no drop.
