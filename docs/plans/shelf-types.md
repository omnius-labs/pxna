# Give Shelves a Type and Excluded Places

## 1. About This Plan

This work makes the daemon store a Shelf type and excluded places with each Shelf and leave the excluded places out of every listing, and makes the web client edit them, list a timeline Shelf by its type, show a normal Shelf's folders as a tree, and create a Shelf by name and type.
It is M35 of [design.md §12.2](../design.md#122-roadmap) with L7 of [Listing and Search Design §9.2](../design/listing.md#92-roadmap), and C20 of [Client Design §6.2](../design/client.md#62-roadmap), which is the second part of M36.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [design.md §6.5](../design.md#65-shelves-and-folder-settings) | The tables, the Shelf type, the excluded places, the migration of existing Shelves, and their reassignment |
| [Listing and Search Design §5.3](../design/listing.md#53-listing-several-starts) | How the excluded places are left out of each start's listing |
| [Timeline Design §7](../design/timeline.md#7-reading) | The timeline-date order and the per-month counts with excluded places |
| [API Design §3.3](../design/api.md#33-scope-and-filter) and [§10.3](../design/api.md#103-shelves-and-folder-settings) | `excludes` in the Scope and `type` of a Shelf |
| [Client Design §3.6](../design/client.md#36-shelves-and-search), [§3.9](../design/client.md#39-display-preferences), and [§3.10](../design/client.md#310-timeline-layout) | The conditions panel, the tree and nodes, the create dialog, and the Layout choices |
| [Client Design §5.1](../design/client.md#51-decided) | The decisions on the Shelf type, the tree, the picked places, and creating a Shelf |
| [terms.md](../terms.md#2-term-list) | Shelf type, Excluded place, Shelf node |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-11-30 / Target commit `15113fa`

## 2. Purpose and Completion Conditions

The owner gives each Shelf a type, normal or timeline, and an ignore list of places that nothing is read from; the daemon keeps both, and every listing of the Shelf leaves the ignored places out. The owner walks a normal Shelf's folders as a tree under its row, and creates a Shelf by naming it and choosing its type.

### 2.1 Completion Conditions

1. The daemon stores a Shelf type and excluded places with each Shelf, and `GET /shelves`, `POST /shelves`, and `PUT /shelves/{shelfId}` carry `type` and `scope.excludes` whole; a request names the type every time, at most 64 excluded places of a valid form are taken, and a Layout value of `timeline` in a Shelf is `400`
2. A Shelf saved before the type existed takes `timeline` when the Layout of either of its sets is the timeline, which is then left unset, and `normal` otherwise, and the default Shelf is created as a timeline Shelf with no Layout value
3. `listEntries` and `listEntryMonths` leave the Entry at an excluded place and everything under it out of the walk, the name index's answers, the timeline-date order, and the per-month counts; a start at or under an excluded place adds nothing and is not missing; the Entries left out count neither toward `totalCount` nor toward the recursion limit; and the per-month counts held per Library are summed only when no place is excluded
4. A rename or move by the daemon reassigns the excluded places at or under the old path as it does the starts, an entry-by-entry move reassigns the folder's own, and a delete keeps them
5. The conditions panel lines up the Shelf type, the starts as a list with × and "追加…", "サブフォルダを含める", "アーカイブの中も探す", the ignore list as the starts are, and the rest; choosing the timeline type keeps only the images and videos among the chosen kinds, or names both when none is chosen; and a saved Shelf's type and excluded places are part of its draft, saved and reverted with it, so a change of the type alone shows "Save" and "Revert" and asks before leaving
6. A timeline Shelf lists in the timeline Layout by its type and a normal Shelf in the grid or the list, the settings menu offers no timeline Layout, and a timeline Shelf's menu shows no Layout choice
7. The row of the open normal Shelf expands to a tree of its starts and the folders and archives under them without the excluded places; pressing a node pushes `node` onto the URL and lists from it with the Shelf's other conditions, keeping the draft; pressing the Shelf's row lists every start; opening a folder in the listing, or an archive that opens as a folder, moves to it as a node; and "無視リストに追加" in the context menu of a node, and of a folder or archive in the listing, adds it to the draft's excluded places
8. The button that creates a Shelf and "新しい Shelf…" ask for a name and a Shelf type, create the Shelf at once, and open it with the conditions panel unfolded: a normal Shelf with the roots of every Library without their descendants, or the one folder, and a timeline Shelf with the descendants, the insides of archives, and images and videos
9. design.md §12 has M35 Done and no longer says that the daemon stores no Shelf type, Listing and Search Design §9.2 has L7 Done, Client Design §6.2 has no row C20 and C21 and C22 no longer depend on it, and M36 is still Not started
10. The daemon's lint and tests, the regeneration of the interface and of the web client's types, and the web client's lint, type check, tests, and build pass on the final tree, with no more lint warnings than the target commit
11. The whole flow works in a browser on the build of the final tree, on a wide screen and on a narrow one

### 2.2 Non-Goals

- The search bar, and removing the Unsaved Shelf, `/search`, "Shelf として保存", and the redirects of old URLs (C21). An Unsaved Shelf stays a normal Shelf, or a timeline Shelf while its URL names `layout=timeline`, and its excluded places are `exclude` in its URL.
- Putting Entries in a node, with new folder, paste, upload, and drops on its tree and folder tiles, and a node's context menu beyond "無視リストに追加" (C22).
- The summary of a folder's direct children does not take excluded places, and the check of whether a folder has children counts them, so a folder whose only subfolder is ignored is shown as expandable and opens to nothing; the tree under a Shelf leaves them out itself ([Client Design §5.1](../design/client.md#show-a-normal-shelfs-folders-as-a-tree-under-it)).
- The iOS app, which follows the Shelf type and the excluded places in its own repository.
- The defects in [issues.md](../issues.md).

## 3. Current State

The `shelves` table has no type column and there is no table of excluded places ([shelves.rs#L60](../../daemon/modules/engine/src/service/shelves.rs#L60)); a Shelf holds its starts, `recursive`, and `insideArchives` ([shelf.rs#L49](../../daemon/modules/engine/src/model/shelf.rs#L49)), and the default Shelf gets the timeline Layout as a display value ([shelf.rs#L138](../../daemon/modules/engine/src/model/shelf.rs#L138)).
`moved` and `moved_folder` reassign the starts and the folder settings ([shelves.rs#L269](../../daemon/modules/engine/src/service/shelves.rs#L269), [shelves.rs#L307](../../daemon/modules/engine/src/service/shelves.rs#L307)), and `ShelfInput` and `EntryScope` have no type and no `excludes` ([openapi.yaml#L2348](../../daemon/openapi.yaml#L2348), [openapi.yaml#L2986](../../daemon/openapi.yaml#L2986)).
A `Scope` is its starts and two choices ([scope.rs#L62](../../daemon/entrypoints/daemon/src/service/listing/scope.rs#L62)); `resolve_scope` resolves every start ([library.rs#L403](../../daemon/entrypoints/daemon/src/service/library.rs#L403)), `snapshot_of` keys a start's snapshot by its path and choices and builds it by a walk or from the name index ([library.rs#L288](../../daemon/entrypoints/daemon/src/service/library.rs#L288)), the walk lists every Entry it meets ([listing.rs#L645](../../daemon/entrypoints/daemon/src/service/listing.rs#L645)), the index query has only a start's range ([name_index.rs#L713](../../daemon/entrypoints/daemon/src/service/listing/name_index.rs#L713)), `ScopeTimeline` reads the rows of its starts ([scope.rs#L231](../../daemon/entrypoints/daemon/src/service/timeline/scope.rs#L231)), and the per-month counts are summed per Library whenever every start is a Library root and descendants are read ([index.rs#L313](../../daemon/entrypoints/daemon/src/service/timeline/index.rs#L313)).
The Shelf routes convert the Scope and the starts only ([shelves.rs#L286](../../daemon/entrypoints/daemon/src/interface/features/shelves.rs#L286)).
The web client decides a Shelf's timeline Layout from a display value and the kinds ([ShelfPage.tsx#L433](../../ui-web/src/pages/ShelfPage.tsx#L433)), and the menu offers it then ([SettingsMenu.tsx#L206](../../ui-web/src/components/SettingsMenu.tsx#L206)).
The panel's starts are one button that opens a popover with the tree of every Library ([ShelfConditionsPanel.tsx#L79](../../ui-web/src/components/ShelfConditionsPanel.tsx#L79)), the create button links to an Unsaved Shelf ([ShelfList.tsx#L84](../../ui-web/src/components/ShelfList.tsx#L84)), "新しい Shelf…" asks for a name only and reads descendants ([ShelfMenu.tsx#L75](../../ui-web/src/components/ShelfMenu.tsx#L75), [shelves.ts#L99](../../ui-web/src/library/shelves.ts#L99)), the tree has the Libraries as its only roots ([Tree.tsx#L39](../../ui-web/src/components/Tree.tsx#L39), [tree.ts#L45](../../ui-web/src/library/tree.ts#L45)), and a saved Shelf's URL has no `node` ([location.ts#L230](../../ui-web/src/location.ts#L230), [router.tsx#L231](../../ui-web/src/router.tsx#L231)).
The documents already describe the type, the excluded places, the tree, and the dialog, so the daemon and the web client still differ from them.

## 4. Change Policy

Hold the type in a column of `shelves` and the excluded places in `shelf_excludes`, in the form of `shelf_starts`, with a migration that gives each existing Shelf its type by its Layouts and unsets the timeline Layout it had. Make `type` required in `ShelfInput` and `Shelf` and `excludes` an optional list of the starts' form in `EntryScope`, generate the interface from them, and refuse the timeline Layout in a Shelf's display values as folder settings do.
Leave the excluded places out where each start's listing is built: a start at or under one is dropped before it is resolved, and each resolved start carries the excluded places under it into its snapshot's key, into the walk, which neither lists nor descends into them, into the name index's query, whose rows are left out in SQL, and into the timeline reading, whose queries leave their rows out and whose months are then counted from the rows. The reassignment of a move is the one of the starts, in the same statements.
In the web client, hold the type in the Shelf's value and the node in the URL; the type comes from the Shelf, the node substitutes the Shelf's starts in the listing only, and the draft and its blocker stay those of the Shelf, so moving between nodes keeps the changes. Generalize the tree to roots that are starts and to a filter of excluded places, put it under the row of an open normal Shelf, and give its nodes and the listing's folders the context menu "無視リストに追加" through the Shelf's draft. Ask for the type in the one dialog that the create button and "新しい Shelf…" open, and ask for the panel to be unfolded once for the Shelf just created.
The decisions that the documents do not yet settle are written into them when the work is done, and the plan keeps the conclusions: the timeline Layout in a Shelf being `400` ([design.md §6.5](../design.md#65-shelves-and-folder-settings)), `type` being required and the summary listing not taking excluded places ([API Design §3.3](../design/api.md#33-scope-and-filter)), the tree leaving the excluded places out itself and showing a nested start once ([Client Design §3.6](../design/client.md#36-shelves-and-search), [§5.1](../design/client.md#show-a-normal-shelfs-folders-as-a-tree-under-it)), and an Unsaved Shelf's type being its `layout=timeline` until C21 removes it ([Client Design §6.1](../design/client.md#61-current-code)). The dialog's normal Shelf reads no descendants for "新しい Shelf…" too.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| A Shelf has the type normal or timeline, and the Layout of a Shelf is the grid or the list | [design.md §6.5](../design.md#65-shelves-and-folder-settings), [Client Design §5.1](../design/client.md#make-the-timeline-a-shelf-type) |
| A start, an excluded place, and a folder are stored in normal form, and the checks of a saved Shelf are of form only, at most 64 excluded places | [design.md §6.5](../design.md#65-shelves-and-folder-settings), [design.md §11.1](../design.md#check-a-shelf-as-the-body-of-listentries-and-its-starts-for-form-only) |
| A move or rename reassigns the excluded places with the starts, and a delete keeps them | [design.md §11.1](../design.md#move-folder-settings-and-shelf-starts-with-the-daemons-own-changes) |
| Excluded places are left out while each start's listing is built, keyed per start | [Listing and Search Design §8.1](../design/listing.md#leave-excluded-places-out-while-each-starts-listing-is-built) |
| The per-month counts held per Library are summed only for whole Libraries with no excluded place | [Timeline Design §7](../design/timeline.md#sum-the-per-month-counts-in-advance-only-for-whole-libraries) |
| The Shelf type decides the timeline Layout, and the menu offers the grid and the list only | [Client Design §5.1](../design/client.md#make-the-timeline-a-shelf-type) |
| A normal Shelf's folders are a tree under its row, and a node lists with the Shelf's conditions | [Client Design §5.1](../design/client.md#show-a-normal-shelfs-folders-as-a-tree-under-it) |
| Starts and excluded places are chosen from a tree of every Library, and "無視リストに追加" adds from a menu | [Client Design §5.1](../design/client.md#choose-starts-and-excluded-places-from-a-tree-of-every-library-and-add-a-folder-from-its-menu) |
| A Shelf is created by a name and a type and saved at once | [Client Design §5.1](../design/client.md#create-a-shelf-by-naming-it-and-choosing-its-type) |
| `left-area-tabs` is done | [left-area-tabs](./left-area-tabs.md) |

### 4.2 Scope of Impact

The daemon's Shelf storage, model, routes, listing, name index, timeline reading, and mutation reassignment change; `openapi.yaml` and the generated `omnius-pxna-interface` change, and so does the web client's generated `schema.d.ts`. The web client's tree, list of Shelves, panel, settings menu, create dialog, Shelf screens, router, and strings change.
The API changes in a way that breaks a client that does not send `type`: a request without it is refused, and a request with `timeline` as a Shelf's Layout is `400`. A response carries `type` and `scope.excludes` that an old client ignores. The storage format changes: a migration adds a column and a table, and rewrites the display values of Shelves that had the timeline Layout, which `git revert` does not undo (§7).
Two query keys are added to the web client's URLs, `node` of a saved Shelf and `exclude` of an Unsaved Shelf; `localStorage` does not change.
No term is added: Shelf type, Excluded place, and Shelf node are already in [terms.md](../terms.md#2-term-list).

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Store the Shelf type and the excluded places, and carry them in the API | - | Not started |
| [2](#s-2) | Leave excluded places out of every listing | 1 | Not started |
| [3](#s-3) | Carry the type and the excluded places in the web client's Shelf values and URLs | 1 | Not started |
| [4](#s-4) | Edit the type and the ignore list in the panel, and list a timeline Shelf by its type | 3 | Not started |
| [5](#s-5) | Show a normal Shelf's folders as a tree with `node` in the URL | 3, 4 | Not started |
| [6](#s-6) | Create a Shelf by name and type, and add to the ignore list from menus | 4, 5 | Not started |
| [7](#s-7) | Confirm in a browser and update the current state | 2, 6 | Not started |

<a id="s-1"></a>
### Step 1. Store the Shelf Type and the Excluded Places, and Carry Them in the API

**Locations to change**
[shelves.rs#L60](../../daemon/modules/engine/src/service/shelves.rs#L60), [shelves.rs#L144](../../daemon/modules/engine/src/service/shelves.rs#L144), [shelves.rs#L269](../../daemon/modules/engine/src/service/shelves.rs#L269), [shelves.rs#L307](../../daemon/modules/engine/src/service/shelves.rs#L307), [shelf.rs#L49](../../daemon/modules/engine/src/model/shelf.rs#L49), [shelf.rs#L138](../../daemon/modules/engine/src/model/shelf.rs#L138), [openapi.yaml#L2348](../../daemon/openapi.yaml#L2348), [openapi.yaml#L2986](../../daemon/openapi.yaml#L2986), the generated `daemon/entrypoints/interface` and `ui-web/src/api/schema.d.ts`, [shelves.rs#L286](../../daemon/entrypoints/daemon/src/interface/features/shelves.rs#L286), [scope.rs#L62](../../daemon/entrypoints/daemon/src/service/listing/scope.rs#L62), and the tests of each.

**What to do**
Add the migration: a `shelf_type` column defaulting to `normal`, the `shelf_excludes` table and its index, and the rule that gives an existing Shelf `timeline` when either set's Layout is the timeline and unsets that Layout. Add `ShelfType` and the excluded places to the model, write and read them in `create`, `replace`, `delete`, and `read`, and reassign them in `moved` and `moved_folder`. Make the default Shelf a timeline Shelf with no display value, and refuse the timeline Layout in a Shelf's display values as folder settings are. Add `ShelfType`, `type`, and `excludes` to `openapi.yaml`, regenerate with `daemon/entrypoints/gen-interface.sh` and `npm run gen:api`, convert them in the Shelf routes, and let `Scope::from_request` check at most 64 excluded places of the starts' form so that saving a Shelf checks them as `listEntryMonths` does.

**Completion condition**
The engine's tests show a Shelf's type and excluded places kept in their order and replaced whole, the timeline Layout refused, the excluded places carried by `moved` and `moved_folder` and kept by a delete, and a database of the earlier schema migrated by its Layouts; the daemon's Shelf tests show the same through HTTP, a missing or unknown `type` and a 65th excluded place refused, and the excluded places following a rename, a move, and a delete; the generated code has no diff against a regeneration.

<a id="s-2"></a>
### Step 2. Leave Excluded Places Out of Every Listing

**Locations to change**
[scope.rs#L62](../../daemon/entrypoints/daemon/src/service/listing/scope.rs#L62), [library.rs#L403](../../daemon/entrypoints/daemon/src/service/library.rs#L403), [library.rs#L288](../../daemon/entrypoints/daemon/src/service/library.rs#L288), [listing.rs#L645](../../daemon/entrypoints/daemon/src/service/listing.rs#L645), the key of [snapshot.rs](../../daemon/entrypoints/daemon/src/service/listing/snapshot.rs#L70), [indexed.rs](../../daemon/entrypoints/daemon/src/service/library/indexed.rs#L53), [name_index.rs#L713](../../daemon/entrypoints/daemon/src/service/listing/name_index.rs#L713), [index.rs#L313](../../daemon/entrypoints/daemon/src/service/timeline/index.rs#L313), [scope.rs#L231](../../daemon/entrypoints/daemon/src/service/timeline/scope.rs#L231), and their tests.

**What to do**
Hold the excluded places in `Scope`, drop a start at or under one before resolving it, and give each resolved start the excluded places under it. Carry them in `ListOptions` into the snapshot's key and into `ListingEntries::scan`, which skips an Entry at or under one and so does not descend into it, and into `IndexedListing::entries`, which leaves them out of the index's query and of the candidates found by path. Give `TimelineReading` the excluded places, leave their rows out in each source's condition, and let `is_whole_libraries` hold only when none is excluded. The summary listing does not take them.

**Completion condition**
The tests show a walk, an answer from the name index, a listing of direct children, the timeline-date order with and without a name condition, and the per-month counts each leaving out the excluded Entries and what is under them and not a sibling that only starts with the name; a start under an excluded place neither listed nor missing; the Entries left out not counted by `totalCount` or the recursion limit; an excluded place inside an archive applying only where the insides are read; and the months equal to the pages for every way of reading.

<a id="s-3"></a>
### Step 3. Carry the Type and the Excluded Places in the Web Client's Shelf Values and URLs

**Locations to change**
[shelves.ts#L99](../../ui-web/src/library/shelves.ts#L99), [location.ts#L230](../../ui-web/src/location.ts#L230), [router.tsx#L231](../../ui-web/src/router.tsx#L231), and their tests.

**What to do**
Give `ShelfValue` the type, send it with the Shelf, and build a new Shelf's value by its type: a normal one without descendants and a timeline one as the default Shelf is. Add the excluded places to the Unsaved Shelf's location and URL as `exclude`, `node` to a saved Shelf's URL, and the commands that add an excluded place and change the type, which narrows a timeline Shelf's kinds. Resolve a Layout of `timeline` in the display values to the grid, and keep the Layout out of an Unsaved Shelf's display values, whose type is its `layout=timeline`.

**Completion condition**
The tests show the value of each type, the type change keeping or narrowing the kinds, the excluded places and the node round-tripping through the URL, the display with a timeline value listing as a grid, and the Shelf commands sending `type`; the type check passes.

<a id="s-4"></a>
### Step 4. Edit the Type and the Ignore List in the Panel, and List a Timeline Shelf by Its Type

**Locations to change**
[ShelfConditionsPanel.tsx#L79](../../ui-web/src/components/ShelfConditionsPanel.tsx#L79), [ShelfPage.tsx#L433](../../ui-web/src/pages/ShelfPage.tsx#L433), [SettingsMenu.tsx#L206](../../ui-web/src/components/SettingsMenu.tsx#L206), [en.ts](../../ui-web/src/i18n/locales/en.ts#L248), [ja.ts](../../ui-web/src/i18n/locales/ja.ts#L247), and their tests.

**What to do**
Line up the type, the starts as a list with × and "追加…", the two checkboxes, and the ignore list in the panel, the lists choosing from the tree of every Library. Take a Shelf's Layout from its type, offer the grid and the list only in the menu, show no Layout choice in a timeline Shelf's, and make the draft of a saved Shelf hold the type and the excluded places and an Unsaved Shelf write its type into `layout`.

**Completion condition**
The panel's tests show the order of the fields, each change reported, the lists adding and removing places, and the type change; the Shelf screens' tests show a timeline Shelf listing in the timeline Layout and a normal Shelf in the grid, the type and the excluded places saved and reverted with the draft, and an Unsaved Shelf of the timeline Layout saved as a timeline Shelf; the menu's tests show no timeline choice.

<a id="s-5"></a>
### Step 5. Show a Normal Shelf's Folders as a Tree with `node` in the URL

**Locations to change**
[Tree.tsx#L39](../../ui-web/src/components/Tree.tsx#L39), [tree.ts#L45](../../ui-web/src/library/tree.ts#L45), new `ui-web/src/components/ShelfTree.tsx` for the tree under a Shelf's row, [ShelfList.tsx](../../ui-web/src/components/ShelfList.tsx#L57), [AppShell.tsx](../../ui-web/src/components/AppShell.tsx#L99), [ShelfPage.tsx](../../ui-web/src/pages/ShelfPage.tsx#L212), [folderSettings.ts#L454](../../ui-web/src/library/folderSettings.ts#L454), and their tests.

**What to do**
Let the tree take roots that are starts and a filter of excluded places, count the folders above a root as open so that its listing is read, and put it under the row of the open normal Shelf with the start under another start shown once and a start at or under an excluded place not at all. List from the pressed node with the Shelf's draft conditions, push `node`, keep the draft and the discard question across nodes, and move to a node when a folder, or an archive that opens as a folder, is opened in the listing. A timeline Shelf has no tree and ignores `node`.

**Completion condition**
The tests show the roots and the filter of the tree, a node listing from itself with the Shelf's other conditions, a pressed node pushing onto history without a question while the draft is kept, a folder and an archive of the listing moving to a node, and no tree in a timeline Shelf.

<a id="s-6"></a>
### Step 6. Create a Shelf by Name and Type, and Add to the Ignore List from Menus

**Locations to change**
[ShelfList.tsx#L84](../../ui-web/src/components/ShelfList.tsx#L84), [ShelfMenu.tsx#L75](../../ui-web/src/components/ShelfMenu.tsx#L75), [ShelfNameDialog.tsx](../../ui-web/src/components/ShelfNameDialog.tsx#L28), new `ui-web/src/components/NewShelfDialog.tsx`, [EntryMenu.tsx](../../ui-web/src/components/EntryMenu.tsx#L182), [actionContext.ts](../../ui-web/src/library/actionContext.ts#L6), [conditionsPanel.ts](../../ui-web/src/library/conditionsPanel.ts#L33), and their tests.

**What to do**
Make the create button open the dialog that asks for a name and a type, create the Shelf at once, and open it with the panel unfolded once, and make "新しい Shelf…" open the same dialog with its folder as the only start. Give the context menu of a node and of a folder or archive in a normal Shelf's listing "無視リストに追加", which adds it to the draft's excluded places once.

**Completion condition**
The tests show the create button sending a normal Shelf of the roots of every Library without descendants and a timeline Shelf as the default Shelf is, and opening it unfolded; a failure keeping the dialog and showing a toast; and the menus adding a place to the draft once.

<a id="s-7"></a>
### Step 7. Confirm in a Browser and Update the Current State

**Locations to change**
[design.md §12.1](../design.md#121-implementation-status), [design.md §12.2](../design.md#122-roadmap), [Listing and Search Design §9](../design/listing.md#9-current-state-and-remaining-work), [Timeline Design §10.1](../design/timeline.md#101-current-code), [API Design §3.3](../design/api.md#33-scope-and-filter), [Client Design §6.1](../design/client.md#61-current-code), [Client Design §6.2](../design/client.md#62-roadmap), and [plans.md](../plans.md#2-plan-list).

**What to do**
Run the browser row of §6. Describe the stored type and excluded places, the listings that leave them out, and the web client's panel, tree, node, and dialog as the current state, remove C20 from the roadmap, and let C21 and C22 depend on nothing. Mark L7 and M35 done without marking M36, and this plan done.

**Completion condition**
Every observation of §6 matches, no document describes the type or the excluded places as not yet stored, M36 is Not started, and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-engine service::shelves::tests`, and `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-daemon interface::features::shelves::tests` | The tests for the type and the excluded places kept in order and replaced whole, the timeline Layout and a missing type refused, 65 excluded places and an invalid form refused, and the Shelf routes carrying `type` and `excludes` pass |
| 2 | `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-engine a_shelf_saved_before_the_type_takes_it_from_its_layouts_test`, and `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-daemon the_first_read_creates_the_default_shelf_once_test` | The test of a database of the earlier schema, whose Shelves take their types by their Layouts with the timeline Layout unset and their other values kept, and the test of the default Shelf as a timeline Shelf with no display value pass |
| 3 | `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-daemon excluded`, `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-daemon a_listing_leaves_out_the_excluded_places_of_a_shelf_scope_test`, and `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-daemon service::timeline::scope` | The tests for the walk, the name index, the direct children, the recursion limit and the total, the archive's insides, a start under an excluded place, the timeline-date order, and the months counted from the rows when a place is excluded pass, and so do the existing months tests |
| 4 | `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-engine a_move_carries_the_excluded_places_and_a_delete_keeps_them_test`, and `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-daemon interface::features::shelves::tests::settings_starts_and_excluded_places` | The tests for the excluded places following a rename, a move across Libraries, a move of several folders, a skipped folder, and a delete pass |
| 5 | `cd ui-web && npx vitest run src/components/ShelfConditionsPanel.test.tsx src/pages/ShelfPage.test.tsx src/library/shelves.test.ts src/location.test.ts` | The tests for the order of the fields, the lists with × and "追加…", the type change and the narrowed kinds, a change of the type alone being a change that asks before leaving, the draft holding the type and the excluded places, and the URL's `exclude` pass |
| 6 | `cd ui-web && npx vitest run src/components/SettingsMenu.test.tsx src/pages/ShelfPage.test.tsx`, and `rg -n "allowTimeline" ui-web/src` | The tests for the menu with no timeline Layout, a timeline Shelf by its type with no Layout choice, and a normal Shelf in the grid pass, and the search prints nothing |
| 7 | `cd ui-web && npx vitest run src/components/ShelfTree.test.tsx src/library/tree.test.ts src/pages/ShelfPage.test.tsx src/components/AppShell.test.tsx` | The tests for the roots and the filter of the tree, a node listing with the Shelf's conditions, `node` pushed onto history while the draft is kept, a folder and an archive moving to a node, "無視リストに追加", and no tree in a timeline Shelf pass |
| 8 | `cd ui-web && npx vitest run src/components/ShelfList.test.tsx src/components/ShelfMenu.test.tsx src/pages/ShelfPage.test.tsx` | The tests for the dialog asking for a name and a type, the Shelves it sends, the panel unfolded once, and a failure keeping the dialog pass |
| 9 | `rg -n "^[|] M3[56] " docs/design.md`, `rg -n "^[|] L7 " docs/design/listing.md`, `rg -n "^[|] C20 " docs/design/client.md`, `rg -n "Neither stores nor reads a Shelf type" docs/design.md`, and `rg -n "shelf-types" docs/plans.md` | The first prints a row of M35 ending with `Done` and a row of M36 ending with `Not started`, the second a row of L7 ending with `Done`, the third and fourth print nothing, and the fifth prints the row of this plan ending with `Done` |
| 10 | `cd daemon && RUSTC_WRAPPER= cargo make lint`, `cd daemon && RUSTC_WRAPPER= cargo make test`, and `cd daemon && rm -rf "$AGENT_TEMP_DIR/interface-before" && cp -r entrypoints/interface "$AGENT_TEMP_DIR/interface-before" && bash entrypoints/gen-interface.sh && diff -r "$AGENT_TEMP_DIR/interface-before" entrypoints/interface`, and `cd ui-web && npm run lint && npm run typecheck && npm test && npm run build` | Each exits with 0, the regeneration of the interface changes nothing, and the web client's lint reports no more warnings than it does on the target commit |
| 11 | playwright-cli at 1440x900 and 390x844 on the web client served by a daemon whose Library and state directory are fresh under `$AGENT_TEMP_DIR`, with folders to exclude: create a normal Shelf and a timeline Shelf from the dialog, walk the tree and open a folder from the listing, add a folder to the ignore list from the tree and from the listing's menu and from the panel, save, reload, change the type back and forth, and change the type alone of a saved Shelf | The dialog asks for a name and a type and opens the Shelf with the panel unfolded; the tree is under the normal Shelf's row without the ignored folders and lists from a node with the Shelf's conditions, with `node` in the URL; an ignored folder disappears from the tree and the listing at once and the change shows "Save" and "Revert" and survives a save and a reload; a change of the type alone shows "Save" and "Revert" and survives a save and a reload; the timeline Shelf lists by date with its months under its row and the settings menu offers no timeline Layout; on 390x844 the drawer holds the same; no console error or warning other than the `401 (Unauthorized)` of `GET /api/v1/auth/session` on the first load before login |

The new tests protect the following.
The engine's tests protect that the type and the excluded places are replaced whole with the Shelf, that an old database is migrated by its Layouts, and that the excluded places move with the starts and are kept by a delete.
The daemon's listing tests protect that the walk and the name index never read what is excluded, that what is left out does not count, that a start under an excluded place is dropped before it is resolved, and that the months are counted from the rows once a place is excluded.
The panel's and the Shelf screens' tests protect that the type and the excluded places are part of the draft, that a change of the type alone is a change that can be saved, reverted, and asked about, that a node keeps the draft, and that the timeline Layout is the type's.
The tree's tests protect that a nested start is shown once and an ignored place never appears.

## 7. Risks and Rollback

The migration of the Shelf type rewrites the display values of every Shelf whose Layout was the timeline, unsetting that Layout, and adds a column and a table. `git revert` of the code does not undo it: an older daemon reads a Shelf whose `display` lacks the Layout as listing in the user's preferred Layout, and ignores the new column and table, so a Shelf that was a timeline would list as a grid. The state directory's `sqlite.db` copied before the first start of the new daemon is the only way back, and restoring it loses the Shelves saved since.
A client that does not send `type` fails to save a Shelf; the web client of the same build sends it, and the iOS app follows in its own repository.
