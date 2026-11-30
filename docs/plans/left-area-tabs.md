# Switch the Left Area with Tabs and Edit Conditions in a Panel

## 1. About This Plan

This work gives the web client's left area the tabs "Library" and "Shelf", opens the place last opened in each tab, and moves a Shelf's conditions from the bar above the listing into a panel below the list of Shelves, in the narrow drawer too.
It is C19 of [Client Design §6.2](../design/client.md#62-roadmap), the first part of M36 of [design.md §12.2](../design.md#122-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [Client Design §3.1](../design/client.md#31-web) | The tabs, the left area, the last place of each tab, and the narrow drawer |
| [Client Design §3.6](../design/client.md#36-shelves-and-search) | The conditions panel, its handle and fold, and its save controls |
| [Client Design §5.1](../design/client.md#switch-between-the-libraries-and-the-shelves-with-tabs-in-the-left-area) | The decisions on the tabs, the last place, and the panel |
| [terms.md](../terms.md#2-term-list) | Conditions panel, Folder view, Shelf, Unsaved Shelf |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-11-30 / Target commit `95e057f`

## 2. Purpose and Completion Conditions

The owner moves between folders and Shelves with two tabs in the left area, each of which returns to where the owner was, and edits a Shelf's conditions in a panel that keeps the listing's height, on a wide screen and in the narrow drawer alike.

### 2.1 Completion Conditions

1. The left area of every screen starts with the tabs "Library" and "Shelf"; the Library tab holds the tree and no list of Shelves, the Shelf tab holds the list of Shelves with the button that creates one, and below it the conditions panel; the Shelf tab is selected at `/shelves/{id}`, `/shelves`, and `/search`, and the Library tab elsewhere
2. Pressing a tab opens the place last opened in it: the Library tab the folder saved under `pxna.lastFolder`, and the Shelf tab the Shelf saved under `pxna.lastShelf` while it exists, else the default Shelf, else the first Shelf; with no Shelf, `/shelves` stays and shows the button that creates one and an empty listing; pressing the selected tab opens nothing again
3. No screen has the conditions bar above the listing; the conditions panel holds the starts, "Include subfolders", "Also look inside archives", the terms, the rating, the tags, and the kinds, applies a change to the listing at once, and ends with "Save" and "Revert" for a saved Shelf that has changes and with "Save as Shelf" for an Unsaved Shelf, while the search button still opens the Unsaved Shelf last used
4. The conditions panel has a handle on its top edge that changes its height by dragging and with the up and down arrow keys, and folds into its heading; the height and whether it is folded are saved per device in `localStorage` and restored after a reload
5. On a narrow screen the drawer holds the same tabs, the list of Shelves with the create button, and the panel, the header has no row of conditions and no sheet of them, switching a tab in the drawer keeps the drawer open, and an Unsaved Shelf with no conditions opens the drawer
6. Client Design §6.1 describes the tabs and the panel, §6.2 has no row C19, design.md §12 no longer says that the left area is still that of M30, M36 is still Not started, and the lint, the type check, the tests, and the build of the web client pass

### 2.2 Non-Goals

- The Shelf type, excluded places, and the starts as a list with × and "追加…" in the panel, and creating a Shelf by name and type in a dialog: they are C20. The panel keeps the starts picker of the bar, and the create button keeps opening an Unsaved Shelf with no conditions.
- The tree under a normal Shelf, Shelf nodes, and `node` in the URL (C20), and putting Entries in a node (C22). The row of a timeline Shelf keeps its years and months under it.
- The search bar, and removing the Unsaved Shelf, `/search`, "Shelf として保存", and the redirects of old URLs (C21). The Unsaved Shelf is shown in the Shelf tab as the row "検索", and the toolbar's search button and `/` in folder view work as they do.
- The defects in [issues.md](../issues.md), including the old starts of an open Shelf.

## 3. Current State

The left area stacks the tree under "Library" above the list of Shelves, with no tabs ([AppShell.tsx#L58](../../ui-web/src/components/AppShell.tsx#L58)), and the drawer holds the same two ([AppShell.tsx#L100](../../ui-web/src/components/AppShell.tsx#L100)).
A Shelf's conditions are edited in [ShelfConditionsBar](../../ui-web/src/components/ShelfConditionsBar.tsx#L285) above the listing on a wide screen, which folds into one row and is unfolded by `/`, and in [ShelfConditionsRow](../../ui-web/src/components/ShelfConditionsBar.tsx#L372) on a narrow screen, whose terms field sits in a row below the header ([Toolbar.tsx#L114](../../ui-web/src/components/Toolbar.tsx#L114)) and whose other conditions open in a bottom sheet ([ShelfPage.tsx#L603](../../ui-web/src/pages/ShelfPage.tsx#L603), [ShelfPage.tsx#L658](../../ui-web/src/pages/ShelfPage.tsx#L658)).
The bar's checkbox is "サブフォルダを含めない" ([ShelfConditionsBar.tsx#L256](../../ui-web/src/components/ShelfConditionsBar.tsx#L256)), the opposite of the panel's "サブフォルダを含める" in Client Design §3.6.
The last folder is saved under `pxna.lastFolder` ([folderReturn.ts#L4](../../ui-web/src/library/folderReturn.ts#L4)) and opened by `/` ([router.tsx#L111](../../ui-web/src/router.tsx#L111)); nothing saves the last Shelf, and there is no URL that opens one without an id ([router.tsx#L215](../../ui-web/src/router.tsx#L215)).
The list of Shelves shows the row "検索" of an Unsaved Shelf only in the timeline Layout, to hang its months under it ([ShelfList.tsx#L101](../../ui-web/src/components/ShelfList.tsx#L101)), and the default Shelf's id is already in the cached list ([shelves.ts#L22](../../ui-web/src/library/shelves.ts#L22)).
[ResizeHandle](../../ui-web/src/components/ResizeHandle.tsx#L29) already moves a height by drag and by arrow keys, and [panelWidth.ts](../../ui-web/src/library/panelWidth.ts#L4) saves a size per device, but only for sizes that grow by moving the handle down, right, or left.
Leaving a saved Shelf with changes already asks whether to discard them ([ShelfPage.tsx#L242](../../ui-web/src/pages/ShelfPage.tsx#L242)).
Client Design §3.1 and §3.6 have the tabs and the panel, so the web client still differs from them.

## 4. Change Policy

Make the tab follow the screen: a Shelf screen is the Shelf tab and every other screen is the Library tab, so a URL opened directly picks its tab with no state of its own. Make each tab a link, `/` for the Library tab, which already opens the last folder, and a new `/shelves` for the Shelf tab, which opens the Shelf last opened. Both are redirects with `replace`, so the tab's place is decided in one spot per tab and the link works in another browser tab.
Turn the bar into a panel by reusing its fields in one column, with the height and the fold held per device as the widths are, and give the panel to the frame through the Shelf's chrome so the frame places it below the list in the wide left area and in the drawer. Remove the row below the narrow header and the sheet, since the drawer holds the panel.

The entrance `/shelves`, the tabs' behavior when selected, and the narrow drawer's behavior across a tab switch are written into Client Design §3.1 and §5.1; the saved keys, the saved value's shape, and the panel's initial height and range are written into §6.1 when the work is done. An Unsaved Shelf with no conditions opens the narrow drawer and the Shelf's `flat` is shown as the opposite checkbox "Include subfolders", both until C21 and C20 replace them.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| The left area has the tabs "Library" and "Shelf", and the listing changes with the tab | [Client Design §5.1](../design/client.md#switch-between-the-libraries-and-the-shelves-with-tabs-in-the-left-area) |
| Each tab opens the place last opened in it, saved per device | [Client Design §5.1](../design/client.md#open-the-place-last-opened-when-the-tab-is-switched) |
| A Shelf's conditions are edited in a panel below the list of Shelves, which changes its height and folds, and in the drawer on narrow screens | [Client Design §5.1](../design/client.md#edit-a-shelfs-conditions-in-a-panel-below-the-list-of-shelves) |
| The panel's height and fold are saved per device as the widths are | [Client Design §5.1](../design/client.md#change-the-width-of-the-tree-and-info-panel-by-dragging-and-save-it-per-device) |
| Each tab is a link to an entrance, `/` and `/shelves`; the selected tab is not followed; a tab switched in the drawer keeps it open | [Client Design §5.1](../design/client.md#open-the-place-last-opened-when-the-tab-is-switched), [§3.1](../design/client.md#31-web) |
| A timeline Shelf's years and months stay under its row | [Client Design §5.1](../design/client.md#show-a-timeline-shelfs-years-and-months-under-it-in-the-left-area) |

### 4.2 Scope of Impact

The web client's frame, list of Shelves, Shelf screens, router, strings, and tests change; `ShelfConditionsBar.tsx` becomes `ShelfConditionsPanel.tsx`, and `ShelfConditionsRow` is removed.
The daemon, the API, and the existing URLs do not change; `/shelves` is added. Two keys are added to `localStorage` for the panel and one for the last Shelf, none of which an older client reads.
No term is added: "Conditions panel" is already in [terms.md](../terms.md#2-term-list).

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Add the conditions panel | - | Not started |
| [2](#s-2) | Add the tabs to the left area and the drawer | - | Not started |
| [3](#s-3) | Open the place last opened in each tab | 2 | Not started |
| [4](#s-4) | Put the panel in the Shelf screens in place of the bar and the narrow row | 1, 2 | Not started |
| [5](#s-5) | Confirm in a browser and update the current state | 3, 4 | Not started |

<a id="s-1"></a>
### Step 1. Add the Conditions Panel

**Locations to change**
[ShelfConditionsBar.tsx#L285](../../ui-web/src/components/ShelfConditionsBar.tsx#L285) and its test, renamed to `ShelfConditionsPanel.tsx` and `ShelfConditionsPanel.test.tsx`; [ResizeHandle.tsx#L29](../../ui-web/src/components/ResizeHandle.tsx#L29); new `ui-web/src/library/conditionsPanel.ts` and its test for the keys, the range, and the saved fold; [en.ts](../../ui-web/src/i18n/locales/en.ts#L286) and [ja.ts](../../ui-web/src/i18n/locales/ja.ts#L285).

**What to do**
Lay the fields out in one column below a heading button that folds the panel, with a handle on the top edge that grows the panel when moved up, which needs a direction for a panel below its handle in `ResizeHandle`. Show the Unsaved Shelf's `flat` as "Include subfolders" (`サブフォルダを含める`) in the opposite sense. Keep the starts picker, the terms' 300 ms input, the `/` key that unfolds and focuses the terms, and the timeline's limit on kinds. Drop the folded summary row, the narrow row and its sheet, and the strings only they used. Start unfolded without overwriting the saved choice when the panel is asked to unfold, as for an Unsaved Shelf with no conditions.

**Completion condition**
The panel's test shows the order of the fields, each change reported to `onChange`, the fold and the height saved and restored, the handle moved by drag and by the up and down keys within 96 to 640, and the unfold request keeping the saved fold; the panel is not yet drawn by any screen, and the build and the existing tests pass.

<a id="s-2"></a>
### Step 2. Add the Tabs to the Left Area and the Drawer

**Locations to change**
[AppShell.tsx#L58](../../ui-web/src/components/AppShell.tsx#L58), [AppShell.tsx#L100](../../ui-web/src/components/AppShell.tsx#L100), [Toolbar.tsx#L41](../../ui-web/src/components/Toolbar.tsx#L41), [ShelfList.tsx#L55](../../ui-web/src/components/ShelfList.tsx#L55), the strings `appShell.libraryTab`, `appShell.shelfTab`, and `appShell.tabs`, and [AppShell.test.tsx](../../ui-web/src/components/AppShell.test.tsx#L1).

**What to do**
Put two link tabs at the top of the left area and of the drawer, `/` and `/shelves`, selected by whether the screen is a Shelf's. The Library tab holds the tree alone; the Shelf tab holds the list of Shelves and the Shelf's panel, given through the Shelf's chrome. The list shows the row "検索" for an Unsaved Shelf whether or not it has months, takes its heading from the list's own name, and leaves the drawer open when the create button is pressed. Arrow keys move focus between the tabs. Pressing the selected tab does nothing, and a tab switched in the drawer keeps the drawer open for the screen it opens.

**Completion condition**
The frame's tests show the tabs on both widths, the tree alone under the Library tab, the list and the panel under the Shelf tab, the tab chosen by the path of a URL opened directly, the selected tab ignoring a press, and the drawer staying open across a switch; the existing tests pass with the Shelf screens still drawing the bar.

<a id="s-3"></a>
### Step 3. Open the Place Last Opened in Each Tab

**Locations to change**
[router.tsx#L215](../../ui-web/src/router.tsx#L215), [ShelfPage.tsx#L211](../../ui-web/src/pages/ShelfPage.tsx#L211), new `ui-web/src/library/shelfReturn.ts` and its test, the string `shelf.createHint`, and [AppShell.test.tsx](../../ui-web/src/components/AppShell.test.tsx#L1).

**What to do**
Save the id of a saved Shelf under `pxna.lastShelf` whenever it is shown. Add `/shelves`, which reads the list of Shelves and redirects with `replace` to the saved Shelf while it exists, else the default Shelf, else the first Shelf; with no Shelf, or when the list cannot be read, it shows the Shelf tab with an empty listing and a hint to create one, and the list shows the failure. A value saved in another shape is ignored.

**Completion condition**
Tests show `/shelves` opening the saved Shelf, then the default one when the saved one is gone, then the first, and staying on the empty screen with no Shelf; the Library tab returning to the folder that was last open after a Shelf was viewed; and a saved value of another shape being ignored.

<a id="s-4"></a>
### Step 4. Put the Panel in the Shelf Screens

**Locations to change**
[ShelfPage.tsx#L603](../../ui-web/src/pages/ShelfPage.tsx#L603), [ShelfPage.tsx#L658](../../ui-web/src/pages/ShelfPage.tsx#L658), [Toolbar.tsx#L114](../../ui-web/src/components/Toolbar.tsx#L114), and [ShelfPage.test.tsx](../../ui-web/src/pages/ShelfPage.test.tsx#L1).

**What to do**
Give the frame the panel, with the save controls as its end, in place of the bar above the listing and of the row below the narrow header. Ask for it to be unfolded, and for the drawer to open on a narrow screen, while an Unsaved Shelf has no conditions. Move the existing tests of the bar to the panel, and add a test that the saved fold does not keep an Unsaved Shelf with no conditions from showing the terms.

**Completion condition**
`rg -n "ShelfConditionsBar|ShelfConditionsRow" ui-web/src` prints nothing, the Shelf screens' tests pass on the panel with each of their earlier assertions, and no listing has anything above it.

<a id="s-5"></a>
### Step 5. Confirm in a Browser and Update the Current State

**Locations to change**
[client.md §3.1](../design/client.md#31-web), [client.md §6.1](../design/client.md#61-current-code), [client.md §6.2](../design/client.md#62-roadmap), [design.md §12.1](../design.md#121-implementation-status), [design.md §12.2](../design.md#122-roadmap), and [plans.md](../plans.md#2-plan-list).

**What to do**
Run the browser row of §6. Write the entrance `/shelves` into §3.1. Describe the tabs, the panel, and the saved keys in §6.1 in place of the stacked left area and the conditions bar, and cut the sentence of the gap down to what C20 to C22 still replace. Remove the row C19 of §6.2 and C19 from the dependencies of C20, and change the sentence that matches C19 to C22 with M36 to C20 to C22, without marking M36 Done. Correct the sentence of design.md §12.1 on the left area. Mark this plan done.

**Completion condition**
Every observation of §6 matches, neither Client Design nor design.md describes the stacked left area or the conditions bar as current, M36 is Not started, and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `cd ui-web && npx vitest run src/components/AppShell.test.tsx` | The tests for the tabs on both widths, the tree alone under the Library tab, the list and the panel under the Shelf tab, the Unsaved Shelf's row, and the tab chosen by the path of a URL pass |
| 2 | `cd ui-web && npx vitest run src/library/shelfReturn.test.ts src/components/AppShell.test.tsx src/pages/ShelfPage.test.tsx` | The tests for the Shelf tab opening the saved, the default, or the first Shelf, the empty screen with no Shelf, the Library tab returning to the last folder, the selected tab ignoring a press, and the saved Shelf being remembered pass |
| 3 | `cd ui-web && npx vitest run src/components/ShelfConditionsPanel.test.tsx src/pages/ShelfPage.test.tsx`, and `rg -n "ShelfConditionsBar\|ShelfConditionsRow" ui-web/src` | The tests pass, and the search prints nothing |
| 4 | `cd ui-web && npx vitest run src/components/ShelfConditionsPanel.test.tsx src/components/AppShell.test.tsx src/library/conditionsPanel.test.ts` | The tests for the fold and the height saved and restored, the handle moved by drag and by keys, and the range pass |
| 5 | `cd ui-web && npx vitest run src/components/AppShell.test.tsx src/pages/ShelfPage.test.tsx`, and `rg -n "field\?: ReactNode\|shelf.field" ui-web/src` | The tests for the drawer's tabs, list, and panel, for staying open across a switch, and for opening on an Unsaved Shelf with no conditions pass, and the search prints nothing |
| 6 | `cd ui-web && npm run lint && npm run typecheck && npm test && npm run build`, `rg -n "C19" docs/design.md docs/design docs/terms.md`, `rg -n -i "conditions bar\|stacked\|ShelfConditionsBar" docs/design.md docs/design docs/terms.md`, `rg -n "still those of M30" docs/design.md`, and `rg -n "^\| M36 " docs/design.md` | The web client's commands exit with 0; the first two searches print nothing except the `conditions bar` listed as an avoided alias in terms.md and the M30 row of design.md §12.2, which names what M30 built; the third prints nothing, so the old sentence of §12.1 is gone; the fourth prints one row that ends with `Not started` |
| 1 to 5 | playwright-cli at 1440x900 and 390x844 on the web client served by a daemon whose Library and state directory are fresh copies under `$AGENT_TEMP_DIR`: save two Shelves, reload, then switch the tabs from a folder and from each Shelf, reload on each, change a condition, fold and resize the panel and reload, press the search button, open `/shelves` with no Shelf saved | The tab follows the screen and each tab opens the place last opened; the panel is below the list, changes the listing at once, shows "Save" and "Revert" after a change, keeps its height and fold across a reload, and ends with "Save as Shelf" on the Unsaved Shelf; on 390x844 the drawer holds the same and stays open when the tab is switched; no console error or warning other than the `401 (Unauthorized)` of `GET /api/v1/auth/session` on the first load before login, which is the expected answer of the session check |

The new tests protect the following.
The panel's tests protect the order of the fields, the opposite sense of "Include subfolders", and that the height and the fold survive a reload without an unfold request overwriting them.
The frame's tests protect that the tab is chosen by the screen, that the Library tab holds no list of Shelves and the Shelf tab no tree, and that the drawer is the same left area.
The tests of the last place protect the order of the three fallbacks and that a malformed saved value is ignored.
The Shelf screens' tests protect that every earlier assertion on the bar still holds on the panel.
