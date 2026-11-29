# Save and Arrange the Shelves

## 1. About This Plan

This work lets the owner save a search as a Shelf, change and save a saved Shelf's conditions and display values, create, rename, delete, and reorder Shelves, and add a folder to a Shelf from its context menu.
It is the second half of C15 of [Client Design §6.2](../design/client.md#62-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [Client Design §3.6](../design/client.md#36-shelves-and-search), [§3.9](../design/client.md#39-display-preferences) | Saving, reverting, leaving with changes, creating, renaming, deleting, reordering, "Shelf に追加…", the narrow screen, and the settings menu in a Shelf |
| [Client Design §5.1](../design/client.md#51-decided) | The decisions on the Shelves and their reasons |
| [Client Design §6](../design/client.md#6-current-state-and-remaining-work) | The current code and what remains of C15 |
| [design.md §6.5](../design.md#65-shelves-and-folder-settings) | How Shelves are stored and served |
| [openapi.yaml#L284](../../daemon/openapi.yaml#L284) | `createShelf`, `replaceShelf`, `deleteShelf`, `reorderShelves`, and the limits of a Shelf |
| [terms.md](../terms.md#2-term-list) | Shelf, Unsaved Shelf, Scope, Start, Filter, Layout |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-11-29 / Target commit `eb0101d`

## 2. Purpose and Completion Conditions

A search worth keeping becomes a Shelf in one step, a Shelf's conditions and look can be changed and kept, and the list of Shelves can be arranged and grown from the folders the owner walks.

### 2.1 Completion Conditions

1. An Unsaved Shelf's bar shows "Shelf として保存", which asks for a name, sends `POST /shelves` with its Scope, Filter, and display values, and moves to `/shelves/{id}` of the created Shelf, which is last in the left area; a failed create keeps the Unsaved Shelf and shows a toast
2. The left area has a button that creates a Shelf; it opens `/search` with no conditions and the bar unfolded, ignoring the Unsaved Shelf last used
3. While a saved Shelf's conditions or display values differ from the saved ones, the bar shows "保存" and "元に戻す"; "保存" sends `PUT /shelves/{id}` with the whole Shelf and hides both, "元に戻す" returns to the saved values, and a failed save keeps the changes and shows a toast
4. Leaving a saved Shelf with changes, to another route, another Shelf, or by reloading or closing the tab, asks whether to discard them; declining keeps the Shelf open with its changes, and moving the viewer within the Shelf does not ask
5. In a Shelf, the settings menu shows the Layout (grid and list), sort, tile size, and thumbnail shape resolved for the Shelf, and its changes become the saved Shelf's changes to save, or, in an Unsaved Shelf, are kept for the tab with the Layout in the URL; folder view keeps changing the display preferences
6. On a wide screen, a Shelf's context menu in the left area renames it through a name dialog and deletes it after a confirmation, and dragging a Shelf in the list reorders it with `PUT /shelves/order`; deleting the open Shelf shows "This Shelf was not found." in its place; a failed rename, delete, or reorder leaves the list as it was and shows a toast
7. On a wide screen, "Shelf に追加…" in the context menu of a folder or an archive, in the tree and in the listing of folder view and of a Shelf, lists the Shelves; choosing one adds the folder as a start with `PUT /shelves/{id}`, a start already present is not added twice, and the last item "新しい Shelf…" asks for a name and creates a Shelf whose only start is that folder; a failed request, such as one over the limit of 64 starts or 200 Shelves, changes nothing and shows a toast
8. On a narrow screen, "保存", "元に戻す", and "Shelf として保存" are at the end of the conditions sheet, the create button is with the Shelves in the drawer, and no Shelf context menu, drag, or "Shelf に追加…" is offered
9. Client Design §6.1 and §6.2 describe the saving and arranging of Shelves and no longer list them as remaining, and the lint, the type check, the tests, and the build of the web client pass

### 2.2 Non-Goals

- The timeline Layout and its choice in the settings menu, which C16 of [Client Design §6.2](../design/client.md#62-roadmap) adds; until then the menu offers the grid and the list, and a Shelf that keeps `timeline` keeps it when saved.
- How an archive opens and folder settings, which are C17.
- Removing the switch and adding the toolbar's search button, which are C18.

## 3. Current State

A saved Shelf keeps a changed condition only in the state of [SavedShelfScreen at ShelfPage.tsx#L115](../../ui-web/src/pages/ShelfPage.tsx#L115), with no way to save or revert it, and an Unsaved Shelf writes its conditions into its URL ([ShelfPage.tsx#L74](../../ui-web/src/pages/ShelfPage.tsx#L74)).
The settings menu reads and writes only the display preferences ([SettingsMenu at SettingsMenu.tsx#L30](../../ui-web/src/components/SettingsMenu.tsx#L30)), and the Shelf screen renders it unchanged ([ShelfPage.tsx#L361](../../ui-web/src/pages/ShelfPage.tsx#L361)), so a value a Shelf sets wins over the menu.
[shelves.ts#L22](../../ui-web/src/library/shelves.ts#L22) has only the query of `GET /shelves`, although the daemon serves the four commands ([openapi.yaml#L317](../../daemon/openapi.yaml#L317), [openapi.yaml#L346](../../daemon/openapi.yaml#L346), [openapi.yaml#L375](../../daemon/openapi.yaml#L375), [openapi.yaml#L403](../../daemon/openapi.yaml#L403)).
[ShelfList at ShelfList.tsx#L18](../../ui-web/src/components/ShelfList.tsx#L18) renders links only, with no create button, menu, or drag, and the context menus of the listing and the tree end their folder items with "このフォルダ内を検索" ([EntryMenu.tsx#L166](../../ui-web/src/components/EntryMenu.tsx#L166), [TreeMenu.tsx#L81](../../ui-web/src/components/TreeMenu.tsx#L81)).
No screen guards leaving: the web client registers a leave confirmation only during uploads ([upload.ts#L338](../../ui-web/src/library/upload.ts#L338)).
A Shelf therefore cannot be made, kept, or arranged from the web client.

## 4. Change Policy

Keep a saved Shelf's changes as one draft of the whole Shelf value beside the saved one, so that the bar, the settings menu, saving, reverting, and the question on leaving all read one comparison. An Unsaved Shelf keeps its conditions and Layout in its URL as now, and its other display values in the tab beside the remembered Unsaved Shelf.
The Shelf commands live with the query in `shelves.ts` and put the daemon's answer into the cached list, so the left area follows without a reread.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| Saving, reverting, the question on leaving, "Shelf として保存", the create button, renaming, deleting, and reordering | [Client Design §3.6](../design/client.md#36-shelves-and-search) |
| One bar for saved and Unsaved Shelves | [Client Design §5.1](../design/client.md#edit-a-shelfs-conditions-in-a-bar-above-the-listing) |
| "Shelf に追加…" from a folder's or an archive's menu | [Client Design §5.1](../design/client.md#choose-starts-from-a-tree-of-every-library-and-add-a-folder-from-its-menu) |
| The settings menu's changes in a Shelf, and the timeline Layout offered only in a Shelf of images and videos | [Client Design §3.9](../design/client.md#39-display-preferences), [§5.1](../design/client.md#offer-the-timeline-layout-only-in-a-shelf-of-images-and-videos) |
| The narrow screen's placement and the wide-screen-only operations | [Client Design §3.6](../design/client.md#36-shelves-and-search) |

### 4.2 Scope of Impact

The web client's Shelf screen, conditions bar, settings menu, left area, context menus, and strings change, and `ui-web/src/components/{ShelfNameDialog,ShelfMenu}.tsx` and their tests are new.
The web client starts sending `POST /shelves`, `PUT /shelves/{id}`, `DELETE /shelves/{id}`, and `PUT /shelves/order`, which the daemon already serves; the daemon, the API, and the URLs do not change, and no name visible from outside is added.

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Add the Shelf commands | - | Not started |
| [2](#s-2) | Keep a saved Shelf's draft and save or revert it | 1 | Not started |
| [3](#s-3) | Ask before leaving a Shelf with changes | 2 | Not started |
| [4](#s-4) | Save an Unsaved Shelf and add the create button | 1 | Not started |
| [5](#s-5) | Let the settings menu change a Shelf | 2, 4 | Not started |
| [6](#s-6) | Rename, delete, and reorder Shelves in the left area | 1 | Not started |
| [7](#s-7) | Add a folder to a Shelf from its menu | 1, 4 | Not started |
| [8](#s-8) | Place the controls on a narrow screen | 2, 4 | Not started |
| [9](#s-9) | Confirm in a browser and update the current state | 3, 5, 6, 7, 8 | Not started |

<a id="s-1"></a>
### Step 1. Add the Shelf Commands

**Locations to change**
[shelves.ts#L22](../../ui-web/src/library/shelves.ts#L22) and [shelves.test.ts](../../ui-web/src/library/shelves.test.ts#L1).

**What to do**
Add creating, replacing, deleting, and reordering Shelves, each putting the daemon's answer into the cached list of `GET /shelves`, and a helper that adds a start to a Shelf value without repeating one.

**Completion condition**
Tests show the request of each command, the cached list after each, and adding a new and an existing start.

<a id="s-2"></a>
### Step 2. Keep a Saved Shelf's Draft and Save or Revert It

**Locations to change**
[ShelfPage.tsx#L115](../../ui-web/src/pages/ShelfPage.tsx#L115), [ShelfConditionsBar.tsx#L272](../../ui-web/src/components/ShelfConditionsBar.tsx#L272), [ShelfPage.test.tsx](../../ui-web/src/pages/ShelfPage.test.tsx#L1), [ShelfConditionsBar.test.tsx](../../ui-web/src/components/ShelfConditionsBar.test.tsx#L1), and the strings.

**What to do**
Hold the draft of the whole Shelf value for the open Shelf, compare it with the saved value, and give the bar "保存" and "元に戻す" while they differ. Saving replaces the Shelf whole and drops the draft; a failure keeps it and shows a toast.

**Completion condition**
Tests show the two buttons appearing after a change, the `PUT` body, the buttons hidden after a save, the saved values back after a revert, and the draft kept after a failed save.

<a id="s-3"></a>
### Step 3. Ask Before Leaving a Shelf with Changes

**Locations to change**
[ShelfPage.tsx#L115](../../ui-web/src/pages/ShelfPage.tsx#L115) and its test.

**What to do**
While the draft differs, block navigations that leave the Shelf with a confirmation, and register a `beforeunload` listener for reloading and closing, as uploads do. Changing only `view` is not blocked.

**Completion condition**
Tests show a navigation to folder view and to another Shelf asking, declining keeping the draft, accepting leaving, a `view` change not asking, and the listener registered only while the draft differs.

<a id="s-4"></a>
### Step 4. Save an Unsaved Shelf and Add the Create Button

**Locations to change**
New `ui-web/src/components/ShelfNameDialog.tsx` and its test. [ShelfPage.tsx#L74](../../ui-web/src/pages/ShelfPage.tsx#L74), [ShelfConditionsBar.tsx#L272](../../ui-web/src/components/ShelfConditionsBar.tsx#L272), [ShelfList.tsx#L18](../../ui-web/src/components/ShelfList.tsx#L18), and the strings.

**What to do**
Add a name dialog that trims the name and accepts 1 to 100 characters. Give an Unsaved Shelf's bar "Shelf として保存", which creates the Shelf from the current value and pushes its URL. Put a create button in the list of Shelves that pushes `/search` with no conditions.

**Completion condition**
Tests show the name rules, the `POST` body, the move to the new Shelf's URL, the Unsaved Shelf kept after a failed create, and the create button opening `/search` with the bar unfolded after another Unsaved Shelf was used.

<a id="s-5"></a>
### Step 5. Let the Settings Menu Change a Shelf

**Locations to change**
[SettingsMenu.tsx#L30](../../ui-web/src/components/SettingsMenu.tsx#L30), [ShelfPage.tsx#L361](../../ui-web/src/pages/ShelfPage.tsx#L361), [searchReturn.ts](../../ui-web/src/library/searchReturn.ts#L1), and their tests.

**What to do**
Let the menu take its values and handlers from its screen. In a saved Shelf, write its changes into the draft's display values for the set in use; in an Unsaved Shelf, write the Layout into the URL and the other values into the tab's display values of Unsaved Shelves. Folder view keeps the display preferences.

**Completion condition**
Tests show the menu showing a Shelf's own tile size, a change in a saved Shelf showing "保存", the Layout of an Unsaved Shelf in its URL, its tile size surviving a change of conditions, and folder view still writing the display preferences.

<a id="s-6"></a>
### Step 6. Rename, Delete, and Reorder Shelves in the Left Area

**Locations to change**
[ShelfList.tsx#L18](../../ui-web/src/components/ShelfList.tsx#L18), [ShelfList.test.tsx](../../ui-web/src/components/ShelfList.test.tsx#L1), and the strings.

**What to do**
Give each Shelf a context menu with renaming, through the name dialog of step 4 and a replace of the whole Shelf, and deleting after a confirmation. Let a Shelf be dragged within the list and send the new order. A failure leaves the cached list as it was and shows a toast. None of these are offered on a narrow screen.

**Completion condition**
Tests show the rename and delete requests and the list after each, the order request after a drag, the list unchanged and a toast after a failure, and no menu or drag on a narrow screen.

<a id="s-7"></a>
### Step 7. Add a Folder to a Shelf from Its Menu

**Locations to change**
New `ui-web/src/components/ShelfMenu.tsx` and its test. [EntryMenu.tsx#L166](../../ui-web/src/components/EntryMenu.tsx#L166), [TreeMenu.tsx#L81](../../ui-web/src/components/TreeMenu.tsx#L81), and their tests.

**What to do**
Add a submenu "Shelf に追加…" for a folder or an archive, in the tree and on an Entry of the listing in folder view and in a Shelf, where the Entry's key gives its Library and Library-relative path; it lists the Shelves and ends with "新しい Shelf…". Choosing a Shelf adds the folder as a start and replaces the Shelf; "新しい Shelf…" asks for a name and creates a Shelf whose only start is the folder, reading its descendants. A failed request shows a toast.

**Completion condition**
Tests show the submenu on folders and archives and not on files, in folder view and in a Shelf, the `PUT` body with the added start, no request for a start already present, the `POST` body of "新しい Shelf…", and a toast after a failed request.

<a id="s-8"></a>
### Step 8. Place the Controls on a Narrow Screen

**Locations to change**
[ShelfConditionsBar.tsx#L342](../../ui-web/src/components/ShelfConditionsBar.tsx#L342), [AppShell.tsx#L84](../../ui-web/src/components/AppShell.tsx#L84), and their tests.

**What to do**
End the conditions sheet with the save controls of the open Shelf, and keep the create button with the Shelves in the drawer.

**Completion condition**
Tests show "保存" and "元に戻す" at the end of the sheet of a changed saved Shelf, "Shelf として保存" at the end of an Unsaved Shelf's sheet, and the create button in the drawer.

<a id="s-9"></a>
### Step 9. Confirm in a Browser and Update the Current State

**Locations to change**
[client.md §6.1](../design/client.md#61-current-code), [client.md §6.2](../design/client.md#62-roadmap), and [plans.md](../plans.md#2-plan-list).

**What to do**
Run the browser rows of §6, describe the saving and arranging of Shelves in §6.1, remove them from what remains of C15 in §6.2, and mark this plan done.

**Completion condition**
Every observation of §6 matches, §6.2 no longer has the sentence that lists what remains of C15, and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1, 2 | `cd ui-web && npx vitest run src/pages/ShelfPage.test.tsx src/components/ShelfNameDialog.test.tsx src/components/ShelfList.test.tsx` | The tests for saving an Unsaved Shelf, the name rules, and the create button pass |
| 3, 4 | `cd ui-web && npx vitest run src/pages/ShelfPage.test.tsx src/components/ShelfConditionsBar.test.tsx` | The tests for saving, reverting, a failed save, and the question on leaving pass |
| 5 | `cd ui-web && npx vitest run src/components/SettingsMenu.test.tsx src/pages/ShelfPage.test.tsx` | The tests for the menu in a saved Shelf, in an Unsaved Shelf, and in folder view pass |
| 6 | `cd ui-web && npx vitest run src/components/ShelfList.test.tsx src/library/shelves.test.ts` | The tests for renaming, deleting, and reordering pass |
| 7 | `cd ui-web && npx vitest run src/components/ShelfMenu.test.tsx src/components/EntryMenu.test.tsx src/components/Tree.test.tsx` | The tests for "Shelf に追加…" and "新しい Shelf…" pass |
| 8 | `cd ui-web && npx vitest run src/components/ShelfConditionsBar.test.tsx src/components/AppShell.test.tsx` | The narrow sheet and drawer tests pass |
| 1 to 8 | playwright-cli at 1440x900 and 390x844 on the web client served by a daemon whose Libraries and state directory are fresh copies under `$AGENT_TEMP_DIR`: save a search as a Shelf, change and save its conditions and tile size, revert a change, leave with a change and decline, reload with a change, rename, reorder, and delete Shelves, add a folder from the tree to a Shelf and to a new one, and read the requests | Each behaves as its condition states, and the `POST`, `PUT`, and `DELETE` bodies match the values on screen |
| 9 | `rg -n "Of C15" docs/design/client.md` and `cd ui-web && npm run lint && npm run typecheck && npm test && npm run build` | The first prints nothing, and all of the second exit with 0 |

The new tests protect the following.
The command tests protect that the left area follows the daemon's answer without a reread.
The draft tests protect that a saved Shelf changes only when it is saved.
The leaving tests protect that changes are not lost silently.
The menu tests protect that a Shelf's look does not leak into the display preferences.
