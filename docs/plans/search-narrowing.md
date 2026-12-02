# Search Narrows What Is Being Viewed

## 1. About This Plan

This work makes the web client search by narrowing the listing of folder view or of a Shelf with a search bar, whose conditions are in the query of that place's URL, and removes the Unsaved Shelf, `/search`, "Shelf として保存", and the redirects of old URLs, so that a path the router does not know opens `/`.
It is C21 of [Client Design §6.2](../design/client.md#62-roadmap), the third part of M36 of [design.md §12.2](../design.md#122-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [Client Design §3.1](../design/client.md#31-web) | The toolbar's search button, the narrow header's field row, the URLs, and the path the router does not know |
| [Client Design §3.5](../design/client.md#35-loading-listings) | When the selection is cleared |
| [Client Design §3.6](../design/client.md#36-shelves-and-search) | The search bar, the queries, how a search narrows folder view and a Shelf, when it closes, and the narrow screen's sheet |
| [Client Design §5.1](../design/client.md#51-decided) | The decisions on search as a narrowing, on the URL of a Shelf and of a search, on the entrances, and on creating a Shelf |
| [design.md §8.9](../design.md#89-search) | That a search is read through `listEntries` like any Shelf and never saved |
| [terms.md](../terms.md#2-term-list) | Search, Filter, and the boundary [Search and Filter](../terms.md#t-search-vs-filter) |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-12-01 / Target commit `c86ce28`

## 2. Purpose and Completion Conditions

The owner searches where they are: the search bar narrows what folder view or the open Shelf lists, keeps the search in the URL of that place so that reload and back return to it, and never saves it. Search is no longer a screen of its own, so the Unsaved Shelf and the old URLs of search and the timeline are gone.

### 2.1 Completion Conditions

1. The toolbar's search button, and `/` pressed outside input fields and dialogs on a wide screen, open a search bar above the listing of folder view and of a Shelf and focus its field for name terms; `/` while the bar is open focuses the field again, "×" closes the bar and clears the search, and the button is disabled where the screen has no listing to search
2. In folder view, a search lists from the current folder, with the descendants unless "サブフォルダを含めない" is on, the insides of archives when "アーカイブの中も探す" is on, and the bar's name terms, rating, tag words, and kinds as the Filter; the Entries keep their Library-relative paths so that the operations of the current folder stay, each Entry's folder is shown relative to the current folder, and a bar with no term, rating, tag, or kind lists the folder as it is
3. In a Shelf, a search keeps the Scope of the Shelf's row or of the open node and joins the Filters so that both hold, with the name terms of both, the tag words of both, and the kinds that both allow; the bar offers no rating choice when the Shelf has one and only the Shelf's kinds when it names kinds, a rating or a kind that the bar does not offer is ignored in the URL, and the search is never part of the Shelf's draft
4. A search is read from and written to the query of the URL of the folder or the Shelf as `q`, `rating`, `tag`, `kind`, and, in folder view, `flat=1` and `archives=1`; terms are written after 300 ms and the other conditions at once, each replacing the URL without pushing onto history, terms that are only whitespace are none, and a URL that has the queries opens the bar with them after a reload or the back operation
5. Moving to another folder, node, or Shelf, or switching the tab, closes the bar and clears the search, and "このフォルダ内を検索" in the context menus of the tree and of the listing opens that folder in folder view with the bar open
6. The selection is cleared when a condition of the search changes and kept while only the viewer moves; the viewer opened within a search keeps the search in the URL and moves among its Entries, and opening a folder from a search in folder view moves to it without the search
7. On a narrow screen, the header's search button shows the field for name terms in a row below the header, and the other conditions are in a sheet whose button shows the number of those that narrow the listing
8. The Unsaved Shelf is gone: there is no route at `/search`, no row "検索" in the Shelf tab, no "Shelf として保存", no remembered Unsaved Shelf, and no `start`, `exclude`, or `layout` query; nothing in the web client links to `/search`, and the create button and "新しい Shelf…" open the dialog that asks for a name and a Shelf type
9. A path that the router does not know, including `/search`, `/search/{libraryId}`, `/timeline`, and `/timeline/{libraryId}`, opens `/`, and `/browse` with `q` and `deep=1` is no longer redirected to a search screen
10. Client Design §6.2 has no row C21 and C22 still depends on nothing, §6.1 describes the search bar and no longer the Unsaved Shelf or the redirects of old URLs, design.md §12 no longer says that the search remains as M30 built it, M36 is still Not started, and the decisions of this work are in Client Design §3.6 and §5.1
11. The web client's lint, type check, tests, and build pass on the final tree, with no more lint warnings than the target commit, and `daemon/` is unchanged
12. The whole flow works in a browser on the build of the final tree, on a wide screen and on a narrow one

### 2.2 Non-Goals

- Putting Entries into a node, with new folder, paste, upload, and drops on its tree and folder tiles, and a node's context menu beyond "無視リストに追加" (C22). A node keeps the operations it has.
- A change of the daemon. The Scope and the Filter that `listEntries` takes already hold everything a search needs ([Listing and Search Design §8.1](../design/listing.md#list-the-entries-of-a-scope-through-one-api)).
- Keeping a search across a move, saving it into a Shelf, or reading the earlier forms of search from old URLs ([Client Design §5.1](../design/client.md#search-narrows-what-is-being-viewed-for-the-moment)).
- The iOS app, which follows the same Client Design in its own repository.
- The defects in [issues.md](../issues.md).

## 3. Current State

Search is an Unsaved Shelf at `/search`: its location holds the starts, the excluded places, the choices of the Scope, the Filter, the Layout, the viewer, and the month ([location.ts#L24](../../ui-web/src/location.ts#L24), [location.ts#L144](../../ui-web/src/location.ts#L144), [location.ts#L191](../../ui-web/src/location.ts#L191)), and [UnsavedShelfPage](../../ui-web/src/pages/ShelfPage.tsx#L105) lists it as a Shelf, with "Shelf として保存" as its action and a listing that is not requested until it has a condition ([ShelfPage.tsx#L138](../../ui-web/src/pages/ShelfPage.tsx#L138)).
The toolbar's button and `/` in folder view are links that open the last Unsaved Shelf ([Toolbar.tsx#L125](../../ui-web/src/components/Toolbar.tsx#L125), [BrowsePage.tsx#L135](../../ui-web/src/pages/BrowsePage.tsx#L135)), kept by [searchReturn.ts](../../ui-web/src/library/searchReturn.ts#L1); the list of Shelves has a row "検索" for it ([ShelfList.tsx#L105](../../ui-web/src/components/ShelfList.tsx#L105)), and the panel's `/` unfolds the panel and focuses its terms ([ShelfConditionsPanel.tsx#L368](../../ui-web/src/components/ShelfConditionsPanel.tsx#L368)).
"このフォルダ内を検索" opens an Unsaved Shelf with the folder as its start ([TreeMenu.tsx#L75](../../ui-web/src/components/TreeMenu.tsx#L75), [EntryMenu.tsx#L166](../../ui-web/src/components/EntryMenu.tsx#L166)).
The router has the search route and three redirects of old URLs, `/search/{libraryId}`, `/timeline`, and `/timeline/{libraryId}`, and a redirect of `/browse` with `q` ([router.tsx#L145](../../ui-web/src/router.tsx#L145), [router.tsx#L199](../../ui-web/src/router.tsx#L199), [router.tsx#L247](../../ui-web/src/router.tsx#L247), [router.tsx#L296](../../ui-web/src/router.tsx#L296), [router.tsx#L311](../../ui-web/src/router.tsx#L311)); a path it does not know matches nothing.
A saved Shelf's URL carries `node` and `view` and no search ([location.ts#L241](../../ui-web/src/location.ts#L241)), and the browse URL carries `view` and `reveal` ([location.ts#L111](../../ui-web/src/location.ts#L111)).
A listing source is a folder's direct children or a Shelf's Scope and Filter, whose Entries are keyed by Library ([listing.ts#L18](../../ui-web/src/library/listing.ts#L18), [entries.ts#L164](../../ui-web/src/library/entries.ts#L164), [entries.ts#L214](../../ui-web/src/library/entries.ts#L214)), so no listing reads from a folder with a Filter and keeps the folder's Library-relative paths; the grid and the list tell a search from a folder by the source's kind ([Grid.tsx#L61](../../ui-web/src/components/Grid.tsx#L61), [List.tsx#L70](../../ui-web/src/components/List.tsx#L70)).
The fields of the conditions panel are private to it ([ShelfConditionsPanel.tsx#L69](../../ui-web/src/components/ShelfConditionsPanel.tsx#L69), [ShelfConditionsPanel.tsx#L214](../../ui-web/src/components/ShelfConditionsPanel.tsx#L214), [ShelfConditionsPanel.tsx#L262](../../ui-web/src/components/ShelfConditionsPanel.tsx#L262)), and the strings of the Unsaved Shelf are in [en.ts](../../ui-web/src/i18n/locales/en.ts#L251) and [ja.ts](../../ui-web/src/i18n/locales/ja.ts#L250).
The documents already describe the search bar, its queries, and the unknown path, so the web client still differs from them.

## 4. Change Policy

Make a search a value of its own, `SearchConditions`, whose six queries are read from and written to the URLs of folder view and of a Shelf, and make the conditions panel's value `ShelfConditions`, which is what the Unsaved Shelf's location was without the Layout, the viewer, and the month. A folder's location carries its search, and a Shelf's URL takes one beside `node`, `view`, and `month`.
List a folder's search through a source of the folder with a search, which sends the folder as the only start and the bar's choices and Filter, and returns the Entries with their Library-relative paths, so that the selection, the viewer, and the operations of folder view are unchanged. List a Shelf's search by joining the search into the Shelf's value before it is listed: the Scope is kept, the terms and tag words are joined, and the kinds are the search's, which the bar offers within the Shelf's; what the bar does not offer is dropped, so the URL cannot widen the Shelf.
Give each screen the bar's state through one hook: the bar is shown while the URL has a search or the owner opened it, moving to another place closes it, `/` and the button open it, and a request made before moving, by "このフォルダ内を検索", opens the bar of the place it names. Share the panel's fields with the bar, and put the bar above the listing, with the field in a row below the header and the rest in a sheet on a narrow screen.
Remove the Unsaved Shelf with everything that served it, replace the last of its entrances with the bar, and add a route that sends every path the router does not know to `/`.
The decisions that the documents did not yet settle are written into them when the work is done, and the plan keeps the conclusions: what the bar does with a rating or a kind that the Shelf decides against ([Client Design §3.6](../design/client.md#36-shelves-and-search) and its [decision](../design/client.md#search-narrows-what-is-being-viewed-for-the-moment)), that a bar with no condition is open only until it is closed or its place changes, that the button is disabled where there is no listing, and which conditions the narrow sheet's number counts (all [Client Design §3.6](../design/client.md#36-shelves-and-search)).

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| A search narrows what folder view or the open Shelf lists, is put in the URL of that place, is cleared on a move, and is never saved | [Client Design §5.1](../design/client.md#search-narrows-what-is-being-viewed-for-the-moment) |
| A Shelf's URL holds `node`, `view`, `month`, and the queries of a search, and a path the router does not know opens `/` | [Client Design §5.1](../design/client.md#put-a-shelfs-id-in-the-url-and-its-node-and-a-search-in-the-query) |
| Search is not an entrance: the entrances are the Libraries, the Shelves, and the settings | [Client Design §5.1](../design/client.md#enter-through-the-libraries-and-the-shelves) |
| A Shelf is created by a name and a type and saved at once | [Client Design §5.1](../design/client.md#create-a-shelf-by-naming-it-and-choosing-its-type) |
| A search is sent as a Filter, joined with a Shelf's Filter so that both hold | [terms.md](../terms.md#t-search-vs-filter), [design.md §8.9](../design.md#89-search) |
| `shelf-types` is done | [shelf-types](./shelf-types.md) |

### 4.2 Scope of Impact

The web client's location, router, listing source, Shelf value, panel, toolbar, frame, list of Shelves, context menus, folder view, Shelf screen, and strings change, and the search bar and its hook are new; `searchReturn.ts` is deleted. The daemon, `openapi.yaml`, and the generated types do not change.
The URLs change in a way that breaks bookmarks of the earlier forms: `/search`, `/search/{libraryId}`, `/timeline`, and `/timeline/{libraryId}` open `/`, and the `q` of a browse URL is now a search of that folder, read without `deep`. A saved Shelf's URL gains four query keys, and a folder's gains six, `q`, `rating`, `tag`, `kind`, `flat`, and `archives`. `localStorage` does not change, and the daemon's contract does not change.
No term is added: Search, Filter, and the boundary between them are already in [terms.md](../terms.md#2-term-list).

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Read and write a search in the URLs, and make the conditions' value independent of the Unsaved Shelf | - | Not started |
| [2](#s-2) | List a folder's search, and join a search into a Shelf's value | 1 | Not started |
| [3](#s-3) | Build the search bar and its state | 1 | Not started |
| [4](#s-4) | Search folder view | 2, 3 | Not started |
| [5](#s-5) | Search a Shelf | 2, 3 | Not started |
| [6](#s-6) | Remove the Unsaved Shelf and the redirects of old URLs, and open `/` for an unknown path | 4, 5 | Not started |
| [7](#s-7) | Confirm in a browser and update the documents | 6 | Not started |

<a id="s-1"></a>
### Step 1. Read and Write a Search in the URLs, and Make the Conditions' Value Independent of the Unsaved Shelf

**Locations to change**
[location.ts#L24](../../ui-web/src/location.ts#L24), [location.ts#L111](../../ui-web/src/location.ts#L111), [location.ts#L121](../../ui-web/src/location.ts#L121), [location.ts#L241](../../ui-web/src/location.ts#L241), [router.tsx#L145](../../ui-web/src/router.tsx#L145), [router.tsx#L230](../../ui-web/src/router.tsx#L230), [shelves.ts#L139](../../ui-web/src/library/shelves.ts#L139), [shelves.ts#L168](../../ui-web/src/library/shelves.ts#L168), [shelves.ts#L178](../../ui-web/src/library/shelves.ts#L178), [shelves.ts#L216](../../ui-web/src/library/shelves.ts#L216), and their tests.

**What to do**
Add `SearchConditions` and the reading and writing of its six queries, `flat` and `archives` in folder view only, and let a folder's location and a Shelf's href carry one after `view`, `reveal`, `node`, and `month`. Let the browse and Shelf routes keep the queries they validate as strings. Rename the Unsaved Shelf's location to `ShelfConditions` without the Layout, the viewer, and the month, and turn the functions that built a value from it, and read it back from a value, into `withConditions` and `shelfConditionsOf`, which keep the value's own type and display values. Add the Filter of a search, whether it narrows, the number the narrow sheet shows, and what a Shelf's Filter leaves to the bar.

**Completion condition**
The tests show every query round-tripping through the router, written in order after `view` and `reveal` and after `node`, `view`, and `month`, whitespace-only terms, repeated tags, unknown kinds, and a rating dropped, `flat` and `archives` read and written in folder view only, a URL with none of the queries giving no search and one whose values are all dropped giving an empty one, and the Filter, the count, and the offer of a search; the type check passes.

<a id="s-2"></a>
### Step 2. List a Folder's Search, and Join a Search into a Shelf's Value

**Locations to change**
[listing.ts#L18](../../ui-web/src/library/listing.ts#L18), [listing.ts#L193](../../ui-web/src/library/listing.ts#L193), [listing.ts#L475](../../ui-web/src/library/listing.ts#L475), [entries.ts#L214](../../ui-web/src/library/entries.ts#L214), [shelves.ts#L168](../../ui-web/src/library/shelves.ts#L168), [Grid.tsx#L61](../../ui-web/src/components/Grid.tsx#L61), [List.tsx#L70](../../ui-web/src/components/List.tsx#L70), and their tests.

**What to do**
Give the folder source an optional search, which lists the folder as the only start with the bar's choices and Filter, keeps the Entries' Library-relative paths, keys its pages apart from the folder's and from every other search's while staying under the Library's `entries` key so that a change of the Library rereads it, and locates an Entry below the folder. Let the grid and the list call a folder with a search a search. Join a search into a Shelf's value: keep the Scope, join the terms and the tag words, take the kinds the bar offered within the Shelf's, ignore a rating and a kind the Shelf decides against, and return the value as it is when nothing narrows.

**Completion condition**
The tests show the request of a folder's search with its Scope and Filter and its `locate` below the folder, a missing folder as a missing start, pages of a search never mixing with the folder's or another search's, a search of a refreshed Library read again, and a Shelf's value with the Filters joined, with no condition, with a rating the Shelf has, and with a kind it does not name.

<a id="s-3"></a>
### Step 3. Build the Search Bar and Its State

**Locations to change**
New `ui-web/src/components/SearchBar.tsx` for the bar, new `ui-web/src/library/useSearchBar.ts` for its state and its request, [ShelfConditionsPanel.tsx#L69](../../ui-web/src/components/ShelfConditionsPanel.tsx#L69), [ShelfConditionsPanel.tsx#L186](../../ui-web/src/components/ShelfConditionsPanel.tsx#L186), [ShelfConditionsPanel.tsx#L214](../../ui-web/src/components/ShelfConditionsPanel.tsx#L214), [ShelfConditionsPanel.tsx#L233](../../ui-web/src/components/ShelfConditionsPanel.tsx#L233), [ShelfConditionsPanel.tsx#L262](../../ui-web/src/components/ShelfConditionsPanel.tsx#L262), [ShelfConditionsPanel.tsx#L368](../../ui-web/src/components/ShelfConditionsPanel.tsx#L368), [en.ts](../../ui-web/src/i18n/locales/en.ts#L251), [ja.ts](../../ui-web/src/i18n/locales/ja.ts#L250), and their tests.

**What to do**
Export the panel's fields and let the kinds field show only the kinds it is given and the terms field take a label, and drop the panel's `/` so that the bar owns it. Build the bar: the field for name terms, the rating unless the Shelf has one, the tag words, the kinds within what is offered, and, in folder view, "サブフォルダを含めない" and "アーカイブの中も探す", with "×" at the right end; on a narrow screen the field and a button that shows the number and opens a sheet with the rest. Build the hook: the bar is shown while the URL has a search or the owner opened it, `/` outside inputs and dialogs on a wide screen opens it and asks for the field to be focused, moving to another place closes it, a change opens it and writes the search, closing clears the search, and a request for a place's bar is taken once the screen of that place shows. Add the strings, and remove those of the Unsaved Shelf.

**Completion condition**
The panel's tests show that `/` no longer unfolds the panel or focuses its terms, and that its fields are unchanged; the bar's behavior is shown by the tests of steps 4 and 5; the type check passes.

<a id="s-4"></a>
### Step 4. Search Folder View

**Locations to change**
[BrowsePage.tsx#L44](../../ui-web/src/pages/BrowsePage.tsx#L44), [BrowsePage.tsx#L80](../../ui-web/src/pages/BrowsePage.tsx#L80), [BrowsePage.tsx#L135](../../ui-web/src/pages/BrowsePage.tsx#L135), [Toolbar.tsx#L125](../../ui-web/src/components/Toolbar.tsx#L125), [AppShell.tsx#L99](../../ui-web/src/components/AppShell.tsx#L99), [TreeMenu.tsx#L75](../../ui-web/src/components/TreeMenu.tsx#L75), [EntryMenu.tsx#L166](../../ui-web/src/components/EntryMenu.tsx#L166), and their tests.

**What to do**
Read the search from the folder's URL and list from the folder with it, showing each Entry's folder relative to the current folder while descendants are read and expecting the index, keeping the operations of the current folder, the viewer's URL with the search, and the opening of a folder without it. Include the search in the key that clears the selection and returns the listing to the top. Make the toolbar's button and the narrow header's button call the screen's request to open the bar, disabled where the frame is given none, and drop the link, the remembered Unsaved Shelf, and the screen's own `/`. Make "このフォルダ内を検索" move to the folder's URL after asking for its bar.

**Completion condition**
The tests show `/` and the button opening the bar with its field focused and not opening it from an input, a dialog, or a narrow screen; the folder listed as it is until a term, a rating, a tag, or a kind, and then from the folder with the Scope's choices and the Filter; the terms put in the URL after 300 ms and the rest at once, replacing; whitespace terms none; the bar open from a URL, kept open when the last condition is cleared, and closed by "×" and by moving to another folder, and reopened by back; the selection cleared by a change, also one that leaves the listing as it was; the viewer and a folder opened from a search; the request of the context menus honored for the open folder and for another; and the narrow row and its sheet with its number.

<a id="s-5"></a>
### Step 5. Search a Shelf

**Locations to change**
[ShelfPage.tsx#L193](../../ui-web/src/pages/ShelfPage.tsx#L193), [ShelfPage.tsx#L232](../../ui-web/src/pages/ShelfPage.tsx#L232), [ShelfPage.tsx#L471](../../ui-web/src/pages/ShelfPage.tsx#L471), [ShelfPage.tsx#L755](../../ui-web/src/pages/ShelfPage.tsx#L755), and their tests.

**What to do**
Read the search from the Shelf's URL, join it into the value that the Shelf's row or node lists, which the timeline and the viewer take too, and keep it out of the draft, the discard question, and "保存". Put the bar above the listing with what the Shelf leaves to it, carry the search in the hrefs of the viewer, the month, and a condition change, and clear it by moving to another node, Shelf, or tab. Take the node into the place the bar's state is given, and drop `requested`, the prompt for input, and the Unsaved Shelf's page.

**Completion condition**
The tests show the Shelf listed as it is with a bar and no condition; the Filters joined for terms, tags, and kinds with the Scope kept, also under a node and in a timeline Shelf's viewer; no rating choice and only the Shelf's kinds offered, and a rating and a kind in the URL ignored; the search in the URL of the viewer, the terms replacing after 300 ms, no question to save or to discard from a search, and the draft kept while a search narrows it; the bar closed by "×", by a node, and by another Shelf, and reopened by back; and the selection cleared by a change, also of a tag the Shelf already has, and kept by the viewer.

<a id="s-6"></a>
### Step 6. Remove the Unsaved Shelf and the Redirects of Old URLs, and Open `/` for an Unknown Path

**Locations to change**
[router.tsx#L145](../../ui-web/src/router.tsx#L145), [router.tsx#L199](../../ui-web/src/router.tsx#L199), [router.tsx#L247](../../ui-web/src/router.tsx#L247), [router.tsx#L296](../../ui-web/src/router.tsx#L296), [router.tsx#L311](../../ui-web/src/router.tsx#L311), [router.tsx#L351](../../ui-web/src/router.tsx#L351), [searchReturn.ts](../../ui-web/src/library/searchReturn.ts#L1), [ShelfList.tsx#L105](../../ui-web/src/components/ShelfList.tsx#L105), [Toolbar.tsx#L36](../../ui-web/src/components/Toolbar.tsx#L36), [AppShell.tsx#L139](../../ui-web/src/components/AppShell.tsx#L139), [location.ts#L144](../../ui-web/src/location.ts#L144), [location.ts#L171](../../ui-web/src/location.ts#L171), and their tests.

**What to do**
Delete the search route, the three redirects of old URLs, the redirect of a browse URL with `q`, `searchReturn.ts`, the row "検索" and its `unsaved` flag, and the Unsaved Shelf's href and reader with its query keys. Add a route that matches any path and replaces it with `/`. Check that the create button and "新しい Shelf…" open the typed dialog and nothing links to `/search`.

**Completion condition**
The router's tests show each path of the earlier forms and an arbitrary path opening `/`, and `q` with `deep=1` of a browse URL opening that folder without a redirect and without `deep`; the list's tests show no row for a search; the search for the names of the Unsaved Shelf and for `/search` in the web client's sources prints nothing outside the tests of the unknown path; the type check passes.

<a id="s-7"></a>
### Step 7. Confirm in a Browser and Update the Documents

**Locations to change**
[Client Design §3.6](../design/client.md#36-shelves-and-search), [Client Design §5.1](../design/client.md#search-narrows-what-is-being-viewed-for-the-moment), [Client Design §6.1](../design/client.md#61-current-code), [Client Design §6.2](../design/client.md#62-roadmap), [design.md §12.1](../design.md#121-implementation-status), and [plans.md](../plans.md#2-plan-list).

**What to do**
Run the browser row of §6. Write the decisions that the documents did not settle into §3.6 and §5.1, describe the search bar, its state, and the listings of a search as the current state in place of the Unsaved Shelf and the redirects, remove C21 from the roadmap and mark it complete with C19 and C20, say in design.md §12.1 that what remains of M36 is putting Entries into a node, and mark this plan done without marking M36.

**Completion condition**
Every observation of §6 matches, no document describes the Unsaved Shelf or the redirects of old URLs as current, M36 is Not started, and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `cd ui-web && npx vitest run src/pages/BrowsePage.test.tsx src/pages/ShelfPage.test.tsx src/components/AppShell.test.tsx` | The tests for `/` and the toolbar's button opening the bar and focusing its field, `/` not opening it from an input, a dialog, or a narrow screen, `/` focusing the field of an open bar in a Shelf, "×" closing the bar and clearing the search, and the button being disabled with no listing pass |
| 2 | `cd ui-web && npx vitest run src/library/listEntriesRequests.test.ts src/library/listing.test.ts src/library/shelves.test.ts src/pages/BrowsePage.test.tsx` | The tests for the request of a folder's search, its pages kept apart from the folder's and from each other's, the folder listed as it is until it has a term, a rating, a tag, or a kind, the Scope's choices, and the location column relative to the folder pass |
| 3 | `cd ui-web && npx vitest run src/library/shelves.test.ts src/pages/ShelfPage.test.tsx` | The tests for the Scope kept and the terms, tag words, and kinds joined, the rating and the kinds offered, a rating and a kind in the URL ignored, a node and a timeline Shelf narrowed, and the search kept out of the draft pass |
| 4 | `cd ui-web && npx vitest run src/location.test.ts src/router.test.ts src/pages/BrowsePage.test.tsx src/pages/ShelfPage.test.tsx` | The tests for the six queries round-tripping, `flat` and `archives` in folder view only, terms put in after 300 ms and the rest at once without pushing, whitespace terms none, and the bar opened from a URL and kept when the last condition is cleared pass |
| 5 | `cd ui-web && npx vitest run src/pages/BrowsePage.test.tsx src/pages/ShelfPage.test.tsx src/components/Tree.test.tsx src/components/EntryMenu.test.tsx` | The tests for the bar closed and the search cleared by another folder, node, and Shelf and reopened by back, and for "このフォルダ内を検索" of the tree and of the listing opening the folder's bar, also for the open folder, pass |
| 6 | `cd ui-web && npx vitest run src/pages/BrowsePage.test.tsx src/pages/ShelfPage.test.tsx` | The tests for the selection cleared by a condition, also when joining it leaves the Shelf's Filter or the folder's listing as it was, and kept by the viewer, the search kept in the viewer's URL and its source, and a folder opened from a search without the search pass |
| 7 | `cd ui-web && npx vitest run src/pages/BrowsePage.test.tsx` | The test for the field in a row and the other conditions in a sheet that shows the number of rating, tags, kinds, and "サブフォルダを含めない" passes |
| 8 | `cd ui-web && npx vitest run src/components/ShelfList.test.tsx src/components/AppShell.test.tsx`, `rg -n "unsavedShelf\|UnsavedShelf\|searchReturn\|saveAs\|shelf\.unsaved\|notEntered\|lastUnsaved" ui-web/src`, and `rg -n "/search" ui-web/src --glob '!*.test.*'` | The tests for no row of a search and for the create button's dialog pass, and the two searches print nothing |
| 9 | `cd ui-web && npx vitest run src/router.test.ts`, and `rg -n "legacySearchRoute\|legacyTimelineRoute\|timelineRoute\|searchRoute\|deep" ui-web/src/router.tsx` | The tests for the earlier paths and an arbitrary path opening `/`, and for `q` with `deep=1` opening the folder as it is, pass, and the search prints nothing |
| 10 | `rg -n "^[\|] C2[12] " docs/design/client.md`, `rg -n "^[\|] M36 " docs/design.md`, `rg -n "Unsaved Shelf" docs/design/client.md docs/design.md`, `rg -n "remains as M30 built it" docs/design.md`, and `rg -n "search-narrowing" docs/plans.md` | The first prints the row of C22 only, with no dependency, the second a row ending with `Not started`, the third only the two lines of rejected alternatives in Client Design and, in design.md, the line of a rejected alternative and the row of M30, the fourth nothing, and the fifth the row of this plan ending with `Done` |
| 11 | `cd ui-web && npm run lint`, `cd ui-web && npm run typecheck`, `cd ui-web && npm test`, `cd ui-web && npm run build`, and `git diff --stat c86ce28 -- daemon` | Each command exits with 0, the lint reports no more warnings than it does on the target commit, and the last prints nothing |
| 12 | playwright-cli at 1440x900 and 390x844 on the web client served by a daemon whose Libraries and state directory are fresh under `$AGENT_TEMP_DIR`, built from the final tree, with nested folders and an archive: open the bar from the button and with `/` in a folder and in a normal and a timeline Shelf, tag some Entries, search with terms, a rating, a tag, a tag the Shelf already has, and kinds, switch "サブフォルダを含めない" and "アーカイブの中も探す", reload and go back, open a folder and an image from the results, close with "×", move to another folder, node, and Shelf, use "このフォルダ内を検索" from the tree and from the listing, create a Shelf from the dialog, and open `/search`, `/timeline`, and a path of nothing | The bar is above the listing and its field is focused; the listing is the folder's or the Shelf's until a condition is set and then narrowed with the URL's queries replacing without a new history entry, terms after about 300 ms; a chosen tag narrows the listing to the Entries that have it, and one that the Shelf already has leaves the listing as it was and clears the selection; reload and back reopen the bar with the search; a Shelf's bar has no rating choice when the Shelf has one and only its kinds; opening a folder leaves the search and an image keeps it in the viewer's URL; a move closes the bar; the menus open the folder's bar; on 390x844 the field is in a row below the header and the rest in a sheet with a number; the three old paths open the folder last opened; nothing offers an Unsaved Shelf; no console error or warning other than the `401 (Unauthorized)` of `GET /api/v1/auth/session` on the first load before login |

The new tests protect the following.
The URL tests protect that a search round-trips through the router with its queries in a fixed order, that `flat` and `archives` belong to folder view, and that a URL with no query of a search is not an open bar.
The listing tests protect that a folder's search keeps Library-relative paths and its own pages, so folder view's selection and operations do not change when it is searched.
The Shelf value's tests protect that the Scope is the Shelf's and the Filters are joined, and that a URL cannot widen a Shelf by a rating or a kind.
The screens' tests protect that a search never makes a draft or a question to discard, that the bar follows the place and the URL, and that the viewer keeps the search.
