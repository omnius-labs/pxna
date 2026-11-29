# Replace the View Switch with a Search Button

## 1. About This Plan

This work removes the toolbar's switch between folder view, the timeline, and search, puts a search button in its place, and moves the web client's screen tests onto `POST /entries`.
It is C18 of [Client Design §6.2](../design/client.md#62-roadmap), the last part of M30 of [design.md §12.2](../design.md#122-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [Client Design §3.1](../design/client.md#31-web) | The toolbar, the left area, the search button, and what `/` opens at the root |
| [Client Design §3.6](../design/client.md#36-shelves-and-search) | What the search button and the `/` key open |
| [Client Design §5.1](../design/client.md#keep-the-libraries-and-the-shelves-in-the-left-area) | The decisions on the left area without a switch and on the Unsaved Shelf last used |
| [terms.md](../terms.md#2-term-list) | Shelf, Unsaved Shelf |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-11-29 / Target commit `6255a83`

## 2. Purpose and Completion Conditions

The owner moves between folders and Shelves through the left area alone, and opens search with one button.

### 2.1 Completion Conditions

1. No screen shows the switch between folder view, the timeline, and search
2. The toolbar of a wide screen and the header of a narrow screen have a "検索" (Search) button on every screen they are on, which links to the Unsaved Shelf last used while the tab is open, or to one over every Library with no conditions; while an Unsaved Shelf is open, the link follows its current conditions
3. `ModeSwitch`, `timelineHref`, and the strings only they use no longer exist in the web client, while `/timeline`, `/timeline/{libraryId}`, and the redirect of `/` to the last folder behave as before
4. The web client's tests answer `POST /entries`, `/entries/months`, and `/entries/metadata` in the shapes of the contract, `listingApi.ts` no longer exists, and none of the test files that used it has fewer test cases
5. Client Design §6.1 describes the toolbar without the switch, M30 is Done in design.md §12.2 and its C rows are gone from Client Design §6.2, and the lint, the type check, the tests, and the build of the web client pass

### 2.2 Non-Goals

- The defects in [issues.md](../issues.md), including the old starts of an open Shelf.
- Changing what search opens, the `/` key, or the redirects of the old search and timeline URLs.
- Marking the search button while an Unsaved Shelf is open; it is an action, and the open Shelf is told by the conditions bar.

## 3. Current State

The toolbar of a wide screen and the header of a narrow screen show [ModeSwitch](../../ui-web/src/components/ModeSwitch.tsx#L23) in folder view and in a Shelf ([Toolbar.tsx#L70](../../ui-web/src/components/Toolbar.tsx#L70), [Toolbar.tsx#L114](../../ui-web/src/components/Toolbar.tsx#L114)), not on the screen with no folder.
Its "検索" is the only button that opens the Unsaved Shelf last used; the left area's "New Shelf" button opens one with no conditions ([ShelfList.tsx#L82](../../ui-web/src/components/ShelfList.tsx#L82)), and the `/` key opens the last one in folder view ([BrowsePage.tsx#L135](../../ui-web/src/pages/BrowsePage.tsx#L135)).
The Shelf screen remembers an Unsaved Shelf after it renders ([ShelfPage.tsx#L110](../../ui-web/src/pages/ShelfPage.tsx#L110)), so a link made during that render can point to the conditions before it.
The switch is the only user of [timelineHref](../../ui-web/src/location.ts#L258), of the `modeSwitch` strings ([en.ts#L191](../../ui-web/src/i18n/locales/en.ts#L191), [ja.ts#L190](../../ui-web/src/i18n/locales/ja.ts#L190)), and of the strings `common.folder` and `common.search`.
Client Design §3.1 and §5.1 have no switch between modes and one search button in the toolbar, so the web client still differs from them.
The timeline screen and the search mode that the Shelves replace are already gone; their old URLs are redirects.
Fourteen test files answer `POST /entries` through [listingApi.ts](../../ui-web/src/testing/listingApi.ts#L27), which turns each request back into the shapes of the listing APIs that `listEntries` replaced, so their fixtures are written in shapes the daemon no longer serves.

## 4. Change Policy

Put a link to the search entrance in the toolbar, using the same address the switch's "検索" used, so nothing about what search opens changes. Let the link follow the remembered Unsaved Shelf as it changes, as the screens already follow the display values kept for the tab.
Rewrite the fixtures of the tests to answer in the contract's shapes, with a small helper that builds an Entry page, instead of translating requests; each test keeps what it checks.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| The left area holds the navigation, and the toolbar has no switch between modes | [Client Design §5.1](../design/client.md#keep-the-libraries-and-the-shelves-in-the-left-area) |
| The search button and `/` open the Unsaved Shelf last used | [Client Design §5.1](../design/client.md#open-search-with-the-unsaved-shelf-last-used) |

### 4.2 Scope of Impact

The web client's toolbar, location helpers, strings, and tests change; `ModeSwitch.tsx` and its test and `testing/listingApi.ts` are removed.
The daemon, the API, and the URLs do not change. No term is added.

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Replace the switch with a search button | - | Not started |
| [2](#s-2) | Answer `POST /entries` directly in the tests | - | Not started |
| [3](#s-3) | Confirm in a browser and update the current state | 1, 2 | Not started |

<a id="s-1"></a>
### Step 1. Replace the Switch with a Search Button

**Locations to change**
[Toolbar.tsx#L57](../../ui-web/src/components/Toolbar.tsx#L57), [Toolbar.tsx#L83](../../ui-web/src/components/Toolbar.tsx#L83), [searchReturn.ts#L6](../../ui-web/src/library/searchReturn.ts#L6), [ModeSwitch.tsx#L23](../../ui-web/src/components/ModeSwitch.tsx#L23), [ModeSwitch.test.tsx#L1](../../ui-web/src/components/ModeSwitch.test.tsx#L1), [location.ts#L55](../../ui-web/src/location.ts#L55), [location.ts#L258](../../ui-web/src/location.ts#L258), [location.test.ts#L147](../../ui-web/src/location.test.ts#L147), [AppShell.test.tsx#L93](../../ui-web/src/components/AppShell.test.tsx#L93), [en.ts#L18](../../ui-web/src/i18n/locales/en.ts#L18), [en.ts#L191](../../ui-web/src/i18n/locales/en.ts#L191), [ja.ts#L19](../../ui-web/src/i18n/locales/ja.ts#L19), and [ja.ts#L190](../../ui-web/src/i18n/locales/ja.ts#L190).

**What to do**
Add a link labelled "検索" (`common.search`) to the search entrance, with the search icon, before the other operations of the wide toolbar and of the narrow header, on every screen of the frame; a click with a modifier key or the middle button opens it in another tab. Let the remembered Unsaved Shelf notify its readers so the link follows it. Delete the switch, its test, `timelineHref` and its type, and the strings `modeSwitch` and `common.folder`, and correct the comment of the toolbar.

**Completion condition**
Tests show the button on both widths and on the screen with no folder, linking to `/search` before an Unsaved Shelf is used, to the current conditions while one is open, and to the last one after leaving it, no switch on either width, and `rg -n "ModeSwitch|timelineHref|modeSwitch" ui-web/src` printing only `DisplayModeSwitch` of the viewer.

<a id="s-2"></a>
### Step 2. Answer `POST /entries` Directly in the Tests

**Locations to change**
[listingApi.ts#L27](../../ui-web/src/testing/listingApi.ts#L27), a new helper under `ui-web/src/testing`, and the files that import it: [List.test.tsx#L16](../../ui-web/src/components/List.test.tsx#L16), [Grid.test.tsx#L16](../../ui-web/src/components/Grid.test.tsx#L16), [TimelineGrid.test.tsx#L15](../../ui-web/src/components/TimelineGrid.test.tsx#L15), [Tree.test.tsx#L13](../../ui-web/src/components/Tree.test.tsx#L13), [Viewer.test.tsx#L47](../../ui-web/src/components/Viewer.test.tsx#L47), [UploadTransfer.test.tsx#L12](../../ui-web/src/components/UploadTransfer.test.tsx#L12), [EntryOperations.test.tsx#L14](../../ui-web/src/pages/EntryOperations.test.tsx#L14), [entries.test.ts#L9](../../ui-web/src/library/entries.test.ts#L9), [listing.test.ts#L22](../../ui-web/src/library/listing.test.ts#L22), [timeline.test.ts#L18](../../ui-web/src/library/timeline.test.ts#L18), [summaryListing.test.ts#L11](../../ui-web/src/library/summaryListing.test.ts#L11), [summaryInteraction.test.tsx#L12](../../ui-web/src/library/summaryInteraction.test.tsx#L12), [useEntryInteraction.test.tsx#L15](../../ui-web/src/library/useEntryInteraction.test.tsx#L15), and [viewerTimeline.test.ts#L9](../../ui-web/src/viewer/viewerTimeline.test.ts#L9).

**What to do**
Record the number of test cases of each file with the command of §6 before editing. Rewrite each file's mocks to answer `POST /entries`, `/entries/months`, and `/entries/metadata` with the contract's request and response shapes, with a helper for an Entry page and its warnings, and delete the bridge.

**Completion condition**
`rg -n "listingApi|answerEntries" ui-web/src` prints nothing, each of the fourteen files runs at least as many test cases as at the target commit, and the tests pass.

<a id="s-3"></a>
### Step 3. Confirm in a Browser and Update the Current State

**Locations to change**
[client.md §6.1](../design/client.md#61-current-code), [client.md §6.2](../design/client.md#62-roadmap), [design.md §12.1](../design.md#121-implementation-status), [design.md §12.2](../design.md#122-roadmap), and [plans.md](../plans.md#2-plan-list).

**What to do**
Run the browser rows of §6. Describe the toolbar's search button in place of the switch, drop the sentence about the bridge, mark M30 Done and remove its C rows as finished items are, move M30 in the sentence on priorities under the table of design.md §12.2 from the blocking item to the items that came first and are done, drop the sentence of design.md §12.1 that says M30 rebuilds the rest, and mark this plan done.

**Completion condition**
Every observation of §6 matches, neither document says that M30 remains or describes the switch or the bridge as current, and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `cd ui-web && npx vitest run src/components/AppShell.test.tsx` | The tests for the toolbar without the switch, on both widths and on the screen with no folder, pass |
| 2 | `cd ui-web && npx vitest run src/components/AppShell.test.tsx src/pages/ShelfPage.test.tsx` | The tests for the search button, including on the screen with no folder, and for the link it follows pass |
| 3 | `cd ui-web && npx vitest run src/location.test.ts src/router.test.ts`, `rg -n "ModeSwitch\|timelineHref\|modeSwitch" ui-web/src`, and `awk '/^    common: \{/{f=1} /^    \},/{f=0} f && /^        folder:/' ui-web/src/i18n/locales/en.ts ui-web/src/i18n/locales/ja.ts` | The tests pass, the first search prints only `DisplayModeSwitch` of the viewer, and the second command prints nothing |
| 4 | `rg -n "listingApi\|answerEntries" ui-web/src`, and `cd ui-web && npx vitest list src/components/Grid.test.tsx src/components/List.test.tsx src/components/TimelineGrid.test.tsx src/components/Tree.test.tsx src/components/UploadTransfer.test.tsx src/components/Viewer.test.tsx src/library/entries.test.ts src/library/listing.test.ts src/library/summaryInteraction.test.tsx src/library/summaryListing.test.ts src/library/timeline.test.ts src/library/useEntryInteraction.test.tsx src/pages/EntryOperations.test.tsx src/viewer/viewerTimeline.test.ts \| cut -d' ' -f1 \| uniq -c` before step 2 and after it, then `npm test` | Nothing is printed by the first, no file has fewer test cases after than before, and all pass |
| 5 | `cd ui-web && npm run lint && npm run typecheck && npm test && npm run build`, `rg -n "M30\|C15\|C16\|C17\|C18" docs/design.md docs/design/client.md`, and `rg -n "mode switch\|the switch's\|ModeSwitch\|listingApi" docs/design/client.md` | All exit with 0; the second prints only the M30 row marked Done, the dependency of M32 on it, the sentence on priorities of design.md §12.2 naming M30 among the done items, and the sentence of Client Design naming the finished items; the third prints nothing |
| 1 to 3 | playwright-cli at 1440x900 and 390x844 on the web client served by a daemon whose Library and state directory are fresh copies under `$AGENT_TEMP_DIR`, after saving one Shelf and reloading the tab: look at the toolbar in folder view and in the saved Shelf, press "検索", look at the toolbar of that Unsaved Shelf, type a term, read the button's address, open a folder in the tree (the drawer on the narrow screen), press "検索" again, press `/` in folder view, open `/timeline`, `/timeline/{libraryId}`, and `/` | No screen shows the switch; "検索" opens `/search` the first time and the last conditions after, and its address on the Unsaved Shelf carries the typed term; `/` opens the last conditions on the wide screen and does nothing on the narrow one; `/timeline` becomes the default Shelf, `/timeline/{libraryId}` an Unsaved Shelf of that Library's root in the timeline Layout, and `/` the last folder |

The new tests protect the following.
The toolbar tests protect that search is reachable on both widths without the switch.
The rewritten tests protect the listings as the daemon answers them rather than as the earlier APIs did.
