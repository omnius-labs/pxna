# Browse Through the Shelves and Open Search as an Unsaved Shelf

## 1. About This Plan

This work puts the list of Shelves under the tree in the left area, lists a saved Shelf at `/shelves/{id}` and an Unsaved Shelf at `/search` through one Shelf screen, and moves the search conditions from the left area into the conditions bar above the listing.
It is the first half of C15 of [Client Design §6.2](../design/client.md#62-roadmap); saving and editing Shelves follow in a later plan.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [Client Design §3.1](../design/client.md#31-web), [§3.5](../design/client.md#35-loading-listings), [§3.6](../design/client.md#36-shelves-and-search) | The left area, the URLs, reading a Shelf, the conditions bar, the notices, and the operations in a Shelf |
| [Client Design §5.1](../design/client.md#51-decided) | The decisions on the Shelves and their reasons |
| [Client Design §6](../design/client.md#6-current-state-and-remaining-work) | The current code and the roadmap C15 to C18 |
| [design.md §6.5](../design.md#65-shelves-and-folder-settings) | How Shelves are stored and served |
| [Listing and Search Design §5](../design/listing.md#5-name-search) | The Scope, the Filter, the default kinds, and the warnings of `listEntries` |
| [terms.md](../terms.md#2-term-list) | Shelf, Unsaved Shelf, Scope, Start, Missing start, Filter, Layout |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-11-28 / Target commit `24163f6`

## 2. Purpose and Completion Conditions

The owner opens any saved Shelf from the left area without leaving the tree, and searches over starts in any Libraries with the conditions above the listing, so that the Libraries and the Shelves stay in sight while a search is edited.

### 2.1 Completion Conditions

1. On a wide screen the left area shows the tree of Libraries under the heading "Library" and, below it, the Shelves that `GET /shelves` returns, in that order, under the heading "Shelf"; the open folder or Shelf is highlighted, and on a narrow screen the drawer holds both
2. `/shelves/{id}` lists that Shelf by sending its Scope and Filter to `POST /entries` as they are, in the grid or the list, with its Layout, sort, tile size, and thumbnail shape taken value by value from the Shelf and then the display preferences; a Shelf whose Layout is `timeline` is shown in the grid, and an id that `GET /shelves` does not return shows "Not found."
3. `/search` reads `start`, `flat=1`, `archives=1`, `q`, `rating`, `tag`, `kind`, `layout`, and `view` as Client Design §3.6 defines them, sends the Scope and Filter they make to `POST /entries`, and writes the same query back when a condition changes, replacing the URL
4. The old forms are replaced with `/search` URLs: `lib` with `path` becomes `start`, `/search/{libraryId}` becomes a start at that Library's root, and `/browse/...` with `q` becomes that folder as the start with `flat=1` unless `deep=1` was attached
5. The conditions bar above the listing has the starts, "サブフォルダを含めない", "アーカイブの中も探す", the name terms, the rating, a choice per tag word, and the kinds; the starts popover shows the tree of every Library with a checkbox on each folder and archive, so the starts can span Libraries, and no checked start means the root of every Library; the bar folds into one row that names the conditions in effect
6. On a narrow screen the name terms are in a row below the header, and the other conditions are in a sheet opened from that row whose button shows the number of those conditions that narrow the listing
7. An Unsaved Shelf whose only condition is its starts sends no `POST /entries` and prompts for input
8. Above the results, a Shelf shows the index notice when the response names walked starts, the partial-result notice when it names cut-off starts, and the list of missing starts when it names missing starts
9. When a Shelf reads descendants or has starts in several Libraries, each Entry shows its parent folder: relative to the start, with "." for a direct child, when there is one start, and otherwise the Library name followed by the Library-relative path
10. In a Shelf on a wide screen, delete, download, cut, copy, rename, and "Show in folder" work on a selection that may span Libraries, opening a folder moves to folder view, opening an archive moves into it as a folder, and the viewer moves among the Shelf's images and videos; after the web client changes Entries, the Shelves that list a changed Library are reread
11. The switch's "検索" and `/` pressed in folder view on a wide screen open the Unsaved Shelf last used in the tab, or one over every Library with no conditions; "このフォルダ内を検索" in the tree and the listing opens an Unsaved Shelf whose start is that folder; in a Shelf, `/` focuses the name terms
12. `SearchPage`, `SearchPanel`, and the `search` kind of the listing source no longer exist, Client Design §6.1 describes the Shelf screen, and the lint, the type check, the tests, and the build of the web client pass

### 2.2 Non-Goals

- Saving an Unsaved Shelf, the create button of the left area, "保存" and "元に戻す", leaving with unsaved changes, renaming, deleting, and reordering Shelves, "Shelf に追加…", and saving the settings menu's changes into a Shelf. They are the rest of C15, in a later plan; until then the settings menu in a Shelf changes the display preferences, and a value the Shelf itself sets wins over them.
- The timeline Layout of a Shelf and its years and months in the left area. They are C16 of [Client Design §6.2](../design/client.md#62-roadmap); until then the default Shelf Timeline is shown in the grid, and `/timeline` stays as it is.
- Opening archives in the viewer by the setting of how an archive opens. It is C17.
- Removing the switch and the timeline screen, and the toolbar's search button that replaces the switch's "検索". They are C18.

## 3. Current State

Search mode is [SearchPage at SearchPage.tsx#L43](../../ui-web/src/pages/SearchPage.tsx#L43). It puts [SearchPanel](../../ui-web/src/components/SearchPanel.tsx#L66) in the left area in place of the tree ([SearchPage.tsx#L227](../../ui-web/src/pages/SearchPage.tsx#L227), [AppShell.tsx#L69](../../ui-web/src/components/AppShell.tsx#L69)), and the panel chooses Libraries and lets a start be chosen only while one Library is checked ([SearchPanel.tsx#L121](../../ui-web/src/components/SearchPanel.tsx#L121)).
Its URL is [SearchLocation at location.ts#L11](../../ui-web/src/location.ts#L11), written by [searchHref at location.ts#L119](../../ui-web/src/location.ts#L119) and read by [searchLocation at location.ts#L143](../../ui-web/src/location.ts#L143) with `lib`, `path`, `flat`, `q`, `rating`, `tag`, and `view`; it has no `archives`, `kind`, or `layout`. The routes and the redirects of older forms are at [router.tsx#L146](../../ui-web/src/router.tsx#L146), [router.tsx#L167](../../ui-web/src/router.tsx#L167), and [router.tsx#L182](../../ui-web/src/router.tsx#L182).
The listing store reads a folder or a search ([ListingSource at listing.ts#L31](../../ui-web/src/library/listing.ts#L31)). A search is [SearchCriteria at listing.ts#L16](../../ui-web/src/library/listing.ts#L16), one path for every Library, turned into a request by [fetchSearchPage at entries.ts#L191](../../ui-web/src/library/entries.ts#L191), which asks for every kind when the search is recursive and reports only whether a start was walked; cut-off starts become `truncated` ([entries.ts#L55](../../ui-web/src/library/entries.ts#L55)) and missing starts are not shown ([ListingNotices.tsx#L11](../../ui-web/src/components/ListingNotices.tsx#L11)).
The web client does not read the Shelves: no source file outside [schema.d.ts](../../ui-web/src/api/schema.d.ts#L1) names `/shelves`, although the daemon serves them ([openapi.yaml#L297](../../daemon/openapi.yaml#L297)) and creates the default Shelf on the first read.
The entrances to search are the switch ([ModeSwitch.tsx#L47](../../ui-web/src/components/ModeSwitch.tsx#L47)) with the conditions remembered by [searchReturn.ts#L7](../../ui-web/src/library/searchReturn.ts#L7), `/` in folder view, which opens a search of that folder ([BrowsePage.tsx#L126](../../ui-web/src/pages/BrowsePage.tsx#L126)), and "このフォルダ内を検索" ([TreeMenu.tsx#L73](../../ui-web/src/components/TreeMenu.tsx#L73), [EntryMenu.tsx#L159](../../ui-web/src/components/EntryMenu.tsx#L159)).
The left area therefore cannot hold the Libraries and the Shelves together, and a search cannot have starts in several Libraries or be the listing of a saved Shelf.

## 4. Change Policy

Make a Shelf, saved or unsaved, one value of Scope, Filter, and display values, and let one listing source carry the Scope and the Filter to `listEntries` unchanged. The Shelf screen reads that value from `GET /shelves` or from the `/search` query and shares everything else, so the later plan that saves and edits Shelves changes only where the value comes from and where it goes.
The left area always renders the tree and the list of Shelves, except on the timeline screen, which keeps its own left area until C16.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| The Libraries and the Shelves in the left area, and no condition panel there | [Client Design §5.1](../design/client.md#keep-the-libraries-and-the-shelves-in-the-left-area) |
| The conditions bar above the listing, the narrow row and sheet, and no kind in folder view | [Client Design §5.1](../design/client.md#edit-a-shelfs-conditions-in-a-bar-above-the-listing) |
| Starts chosen from a tree of every Library | [Client Design §5.1](../design/client.md#choose-starts-from-a-tree-of-every-library-and-add-a-folder-from-its-menu) |
| A saved Shelf's id in the URL and an Unsaved Shelf's conditions in the query | [Client Design §5.1](../design/client.md#put-a-saved-shelfs-id-in-the-url-and-an-unsaved-shelfs-conditions-in-the-query) |
| No folder settings in a Shelf except how an archive opens | [Client Design §5.1](../design/client.md#do-not-apply-folder-settings-inside-a-shelf-except-how-an-archive-opens) |
| Opening search with the Unsaved Shelf last used | [Client Design §5.1](../design/client.md#open-search-with-the-unsaved-shelf-last-used) |
| The operations allowed in a Shelf | [Client Design §5.1](../design/client.md#shelves-allow-operations-up-to-renaming) |
| The query of `/search`, the notices, the parent folder shown, and rereading after changes | [Client Design §3.6](../design/client.md#36-shelves-and-search) |
| The kinds a recursive listing returns when its Filter names none | [Listing and Search Design §5](../design/listing.md#5-name-search) |

### 4.2 Scope of Impact

The web client's router, location helpers, listing store, left area, toolbar, menus, and strings change; `ui-web/src/library/shelves.ts`, `ui-web/src/components/{ShelfList,ShelfConditionsBar}.tsx`, `ui-web/src/pages/ShelfPage.tsx`, and their tests are new, and `SearchPage.tsx`, `SearchPanel.tsx`, `searchCriteria.ts`, and their tests are removed.
The web URLs are visible from outside: `/search` gains `start`, `archives`, `kind`, and `layout`, and its `lib` and `path` are redirected, so old bookmarks keep working; `/shelves/{id}` is new. Their names are already in [terms.md](../terms.md#2-term-list), and step 8 checks them against what is built. A recursive Unsaved Shelf without `kind` no longer lists folders, as Listing and Search Design §5 defines. The daemon and the API do not change.

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Read the Shelves and represent a Shelf's conditions | - | Not started |
| [2](#s-2) | Carry a Scope and a Filter through the listing store | 1 | Not started |
| [3](#s-3) | Route `/shelves/{id}` and the new `/search` | 1 | Not started |
| [4](#s-4) | Put the list of Shelves under the tree | 1 | Not started |
| [5](#s-5) | Build the conditions bar | 1 | Not started |
| [6](#s-6) | Build the Shelf screen and remove search mode | 2, 3, 4, 5 | Not started |
| [7](#s-7) | Move the entrances of search to the Unsaved Shelf | 6 | Not started |
| [8](#s-8) | Confirm in a browser and update the current state | 7 | Not started |

<a id="s-1"></a>
### Step 1. Read the Shelves and Represent a Shelf's Conditions

**Locations to change**
New `ui-web/src/library/shelves.ts` and its test. [location.ts#L11](../../ui-web/src/location.ts#L11), [location.ts#L119](../../ui-web/src/location.ts#L119), [location.ts#L143](../../ui-web/src/location.ts#L143), and [location.test.ts](../../ui-web/src/location.test.ts#L1).

**What to do**
Add the query of `GET /shelves`, and a Shelf value of Scope, Filter, and display values that a saved Shelf and an Unsaved Shelf share. Replace `SearchLocation` with the Unsaved Shelf's location: write and read the query of Client Design §3.6, drop empty and repeated values, and keep the order of starts. Add the `/shelves/{id}` URL with `view`. Resolve a Shelf's Layout, sort, tile size, and thumbnail shape value by value over the display preferences for the set in use.

**Completion condition**
Tests show the round trip of every query key, starts in several Libraries, the omitted values, the `/shelves/{id}` URL, and the resolution of a value the Shelf sets and one it leaves unset.

<a id="s-2"></a>
### Step 2. Carry a Scope and a Filter Through the Listing Store

**Locations to change**
[listing.ts#L16](../../ui-web/src/library/listing.ts#L16), [listing.ts#L31](../../ui-web/src/library/listing.ts#L31), [listing.ts#L96](../../ui-web/src/library/listing.ts#L96), [listing.ts#L151](../../ui-web/src/library/listing.ts#L151), [listing.ts#L531](../../ui-web/src/library/listing.ts#L531), [entries.ts#L191](../../ui-web/src/library/entries.ts#L191), and [listEntriesRequests.test.ts](../../ui-web/src/library/listEntriesRequests.test.ts#L1).

**What to do**
Replace the `search` source with a `shelf` source holding a Scope and a Filter, and send them unchanged with the sort and the page. Keep the Entry keys that include the Library. Hold the walked, cut-off, and missing starts of the latest page for the screen. `locate` sends the Library id and the Library-relative path. A store covers every Library of its starts, so rereading after a change reaches it.

**Completion condition**
Tests show the request body for starts in two Libraries with `insideArchives`, a Filter without kinds sent without kinds, the three kinds of warning held, `locate` in a Shelf, and a Shelf store reread after a change to one of its Libraries.

<a id="s-3"></a>
### Step 3. Route `/shelves/{id}` and the New `/search`

**Locations to change**
[router.tsx#L146](../../ui-web/src/router.tsx#L146), [router.tsx#L167](../../ui-web/src/router.tsx#L167), [router.tsx#L182](../../ui-web/src/router.tsx#L182), [router.tsx#L262](../../ui-web/src/router.tsx#L262), and [router.test.ts](../../ui-web/src/router.test.ts#L1).

**What to do**
Add the `/shelves/$id` route and give `/search` the query of step 1. Redirect `lib` with `path`, `/search/{libraryId}`, and `/browse/...` with `q` to the corresponding `/search` URL with `replace`, turning an old `view` into the Library id followed by the Library-relative path.

**Completion condition**
Router tests show each old form replaced with its `/search` URL, including its `view`, and the two routes rendering the component given to them.

<a id="s-4"></a>
### Step 4. Put the List of Shelves Under the Tree

**Locations to change**
New `ui-web/src/components/ShelfList.tsx` and its test. [AppShell.tsx#L69](../../ui-web/src/components/AppShell.tsx#L69), [AppShell.tsx#L104](../../ui-web/src/components/AppShell.tsx#L104), [AppShell.tsx#L121](../../ui-web/src/components/AppShell.tsx#L121), and the strings in [en.ts](../../ui-web/src/i18n/locales/en.ts#L1) and [ja.ts](../../ui-web/src/i18n/locales/ja.ts#L1).

**What to do**
Render the tree under "Library" and the Shelves under "Shelf" in one left area, in the wide layout and in the narrow drawer, and highlight the open Shelf. Pressing a Shelf pushes `/shelves/{id}` and closes the drawer. Only the timeline screen keeps its own left area.

**Completion condition**
Component tests show the Shelves in the order `GET /shelves` returns, the highlight, the navigation and the closed drawer after a press, and the tree beside them; the AppShell tests still pass.

<a id="s-5"></a>
### Step 5. Build the Conditions Bar

**Locations to change**
New `ui-web/src/components/ShelfConditionsBar.tsx` and its test. [Tree.tsx#L21](../../ui-web/src/components/Tree.tsx#L21), [Toolbar.tsx#L80](../../ui-web/src/components/Toolbar.tsx#L80), [useDebouncedParam.ts](../../ui-web/src/library/useDebouncedParam.ts#L1), and the strings.

**What to do**
Lay out the conditions of completion condition 5 and fold them into one row that names those in effect. Give the tree a mode with a checkbox on each folder and archive of every Library for the starts popover. Put terms in the URL when input stops for 300 ms and the other conditions at once. On a narrow screen, put the terms in the row below the header and the rest in a sheet whose button counts the narrowing conditions. The bar reports a changed Shelf value and does not know whether the Shelf is saved.

**Completion condition**
Component tests show each condition changing the reported value, starts checked in two Libraries, no checked start meaning every Library's root, the folded row's text, the 300 ms delay of the terms, and the narrow row, sheet, and count.

<a id="s-6"></a>
### Step 6. Build the Shelf Screen and Remove Search Mode

**Locations to change**
New `ui-web/src/pages/ShelfPage.tsx` and its test, ported from [SearchPage.tsx#L43](../../ui-web/src/pages/SearchPage.tsx#L43) and [SearchPage.test.tsx](../../ui-web/src/pages/SearchPage.test.tsx#L1). [ListingNotices.tsx#L11](../../ui-web/src/components/ListingNotices.tsx#L11). Removed `SearchPage.tsx`, `SearchPanel.tsx`, `searchCriteria.ts`, and their tests.

**What to do**
Read the Shelf value from `GET /shelves` for `/shelves/{id}` or from the query for `/search`, show the conditions bar above the listing, and list it with the resolved display values, the grid standing in for `timeline`. Show the prompt instead of a request for an Unsaved Shelf with starts only, "Not found." for an unknown id, and the three notices with the missing starts named. Keep the parent folder, the operations, the info panel's Library name, and the viewer of search mode, and open folders and archives in folder view.

**Completion condition**
Page tests cover completion conditions 2, 3, 7, 8, 9, and 10, and no source file imports the removed modules.

<a id="s-7"></a>
### Step 7. Move the Entrances of Search to the Unsaved Shelf

**Locations to change**
[ModeSwitch.tsx#L47](../../ui-web/src/components/ModeSwitch.tsx#L47), [searchReturn.ts#L7](../../ui-web/src/library/searchReturn.ts#L7), [BrowsePage.tsx#L126](../../ui-web/src/pages/BrowsePage.tsx#L126), [TreeMenu.tsx#L73](../../ui-web/src/components/TreeMenu.tsx#L73), [EntryMenu.tsx#L159](../../ui-web/src/components/EntryMenu.tsx#L159), and their tests.

**What to do**
Remember the last Unsaved Shelf for the tab without `view`, open it from the switch's "検索" and from `/` in folder view, and open an Unsaved Shelf whose start is the folder from "このフォルダ内を検索". The switch marks "検索" while a Shelf is open.

**Completion condition**
Tests show the remembered Unsaved Shelf opened by the switch and by `/`, the empty one the first time, and the folder's start from both menus.

<a id="s-8"></a>
### Step 8. Confirm in a Browser and Update the Current State

**Locations to change**
[client.md §6.1](../design/client.md#61-current-code), [terms.md](../terms.md#2-term-list) if a name built differs from its row, and [plans.md](../plans.md#2-plan-list).

**What to do**
Run the browser rows of §6 on the web client served by the daemon, describe the left area, the Shelf screen, and the conditions bar in §6.1 in place of search mode, and mark this plan done.

**Completion condition**
Every observation of §6 matches, §6.1 no longer describes search mode or `SearchPanel`, the rows of terms.md match the built URLs and query keys, and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `cd ui-web && npx vitest run src/components/ShelfList.test.tsx src/components/AppShell.test.tsx` | The order, highlight, navigation, drawer, and tree tests pass |
| 2, 7, 8, 9, 10 | `cd ui-web && npx vitest run src/pages/ShelfPage.test.tsx src/library/listEntriesRequests.test.ts` | The tests for the saved Shelf's request and display values, the timeline Layout in the grid, an unknown id, the prompt, the notices, the parent folder, the operations, and the reread pass |
| 3, 4 | `cd ui-web && npx vitest run src/location.test.ts src/router.test.ts` | The round-trip and redirect tests pass |
| 5, 6 | `cd ui-web && npx vitest run src/components/ShelfConditionsBar.test.tsx src/components/Tree.test.tsx` | The condition, starts, folding, delay, and narrow tests pass |
| 11 | `cd ui-web && npx vitest run src/components/ModeSwitch.test.tsx src/pages/BrowsePage.test.tsx src/components/EntryMenu.test.tsx src/components/Tree.test.tsx` | The tests for the remembered Unsaved Shelf, `/`, and the folder entrances pass |
| 1, 2, 5, 6, 8, 10, 11 | playwright-cli at 1440x900 and 390x844 on the web client served by a daemon whose two Libraries and state directory are fresh copies under `$AGENT_TEMP_DIR` (§7): open the default Shelf from the left area, check starts in both Libraries, toggle each condition, rename and delete an Entry in a Shelf, remove a start's folder, press `/` in folder view, and read the `POST /entries` bodies | Each behaves as its condition states, the bodies carry the Scope and Filter of the URL or the Shelf, and the removed folder is listed as a missing start |
| 12 | `rg -n "SearchPage\|SearchPanel\|searchCriteria\|kind: \"search\"" ui-web/src` and `rg -n "SearchPanel\|search mode" docs/design/client.md` | The first prints nothing, and the second prints only decisions and rejected alternatives that name the earlier form |
| 12 | `cd ui-web && npm run lint && npm run typecheck && npm test && npm run build` | All exit with 0 |

The new tests protect the following.
The location tests protect old bookmarks and the shape of shared `/search` URLs.
The listing tests protect that a Shelf's Scope and Filter reach the daemon unchanged.
The conditions bar tests protect the mapping between its controls and the URL.
The Shelf screen tests protect the notices and the operations across Libraries.

## 7. Risks and Rollback

The browser check of §6 renames and deletes Entries, and deleting removes files permanently because the Trash is not implemented ([Client Design §6.1](../design/client.md#61-current-code)); `git revert` does not bring them back.
The check therefore runs only against a daemon whose configuration points both Libraries and the state directory at fresh copies of test files under `$AGENT_TEMP_DIR`, never at a real Library. A failed or interrupted check is undone by stopping that daemon and deleting the copies, and the next run makes new copies.
