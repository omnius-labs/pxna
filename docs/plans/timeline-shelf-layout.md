# Show a Shelf in the Timeline Layout

## 1. About This Plan

This work lets a Shelf of images and videos be shown in the timeline Layout, with its years and months under it in the left area, and replaces the timeline screen and its URLs with the default Shelf.
It is C16 of [Client Design §6.2](../design/client.md#62-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [Client Design §3.10](../design/client.md#310-timeline-layout) | The timeline Layout, `month`, the years and months in the left area, aggregation, the old URLs |
| [Client Design §3.9](../design/client.md#39-display-preferences), [§5.1](../design/client.md#51-decided) | Offering the timeline Layout only in a Shelf of images and videos, and the decisions on the timeline |
| [Listing and Search Design §4.6](../design/listing.md#46-pages-in-timeline-date-order) | Pages in timeline-date order over a Scope and a Filter |
| [Timeline Design §7](../design/timeline.md#7-reading) | The months and what aggregation answers |
| [design.md §6.5](../design.md#65-shelves-and-folder-settings) | `defaultShelfId` |
| [terms.md](../terms.md#2-term-list) | Timeline, Shelf, Unsaved Shelf, Layout |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-11-29 / Target commit `1bd6001`

## 2. Purpose and Completion Conditions

The owner looks through any Shelf of images and videos by date, jumping by year and month from the left area, and the default Shelf Timeline is the timeline that old links open.

### 2.1 Completion Conditions

1. A Shelf whose Layout is `timeline` and whose Filter's kind names only images, videos, or both is shown in the timeline Layout of Client Design §3.10, reading `POST /entries` in timeline-date order over its Scope and Filter; a Shelf whose Layout is `timeline` but whose kind names anything else, or none, is shown in the grid
2. The month being viewed is in `month` of the Shelf's URL, `/shelves/{id}?month=` or `/search?…&month=`, written by scrolling without pushing onto history, and opening a URL with `month` reads from that month
3. On a wide screen, the row of the open Shelf in the timeline Layout expands to its years and months with the counts of `POST /entries/months` over its Scope and Filter, in the shape of the tree; an open Unsaved Shelf in the timeline Layout has the row "検索" at the top of the list for them; pressing a month rereads from that month, the month being viewed is highlighted, and on a narrow screen the same rows are in the drawer
4. While aggregation runs in a Library of the Shelf's starts, "集計中" and the files processed are shown, and "今すぐ更新" starts aggregation of those Libraries and rereads
5. The settings menu offers the timeline Layout only in a Shelf whose kind names only images, videos, or both, and shows no sort while it is chosen; while it is chosen, the conditions bar offers no other kind; folder view offers the grid and the list only
6. `/timeline` is replaced by `/shelves/{defaultShelfId}`, keeping `month` and `view`, or, when `GET /shelves` names no default Shelf, by an Unsaved Shelf over every Library with the insides of archives, images and videos, and the timeline Layout; `/timeline/{libraryId}` is replaced by an Unsaved Shelf whose start is that Library's root with the same conditions, keeping `month` and putting the Library in front of `view`
7. `TimelinePage`, `TimelineSidebar`, the timeline props of the frame, and the code that writes `timelineLibraries` in the web client no longer exist, Client Design §6.1 and Timeline Design §10 describe the timeline Layout of a Shelf, and the lint, the type check, the tests, and the build of the web client pass

### 2.2 Non-Goals

- How an archive opens and folder settings, which are C17 of [Client Design §6.2](../design/client.md#62-roadmap).
- Removing the switch and the test bridge `listingApi.ts`, and the toolbar's search button, which are C18; until then the switch's "タイムライン" links to `/timeline`.

## 3. Current State

The timeline is its own screen, [TimelinePage at TimelinePage.tsx#L56](../../ui-web/src/pages/TimelinePage.tsx#L56), over the Libraries of `timelineLibraries` with its own left area [TimelineSidebar](../../ui-web/src/components/TimelineSidebar.tsx#L31), given to the frame through its `timeline` and `sidebar` props ([AppShell.tsx#L29](../../ui-web/src/components/AppShell.tsx#L29)).
Its store and queries take Library ids and build one fixed Scope and Filter from them ([timelineScope at timeline.ts#L441](../../ui-web/src/library/timeline.ts#L441)), used by [fetchPage at timeline.ts#L405](../../ui-web/src/library/timeline.ts#L405), [useTimelineStore at timeline.ts#L474](../../ui-web/src/library/timeline.ts#L474), [refreshTimeline at timeline.ts#L498](../../ui-web/src/library/timeline.ts#L498), and [timelineMonthsQuery at timeline.ts#L516](../../ui-web/src/library/timeline.ts#L516).
The Shelf screen shows a Shelf whose Layout is `timeline` in the grid ([ShelfPage.tsx#L366](../../ui-web/src/pages/ShelfPage.tsx#L366)), the settings menu offers the timeline Layout nowhere ([SettingsMenu.tsx#L44](../../ui-web/src/components/SettingsMenu.tsx#L44)), and the Shelf URLs carry no `month` ([UNSAVED_SHELF_KEYS at location.ts#L172](../../ui-web/src/location.ts#L172), [shelfHref at location.ts#L231](../../ui-web/src/location.ts#L231)).
`/timeline` opens the timeline screen and `/timeline/{libraryId}` redirects to it ([router.tsx#L260](../../ui-web/src/router.tsx#L260), [router.tsx#L268](../../ui-web/src/router.tsx#L268)), and the list of Shelves is read without the default Shelf's id ([shelvesQuery at shelves.ts#L22](../../ui-web/src/library/shelves.ts#L22)).
A Shelf therefore cannot be looked through by date, and the timeline does not follow the owner's Timeline.

## 4. Change Policy

Let the timeline store read any Scope and Filter, so that the Shelf screen chooses between the listing store and the timeline store by the resolved Layout, as it already chooses between the grid and the list. The years and months are a part of the list of Shelves that the open Shelf feeds, so that the timeline screen and its left area go away.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| The timeline Layout, `month`, the years and months under the Shelf, aggregation, and the old URLs | [Client Design §3.10](../design/client.md#310-timeline-layout) |
| Offering the timeline Layout only in a Shelf of images and videos | [Client Design §5.1](../design/client.md#offer-the-timeline-layout-only-in-a-shelf-of-images-and-videos) |
| The years and months under the open Shelf | [Client Design §5.1](../design/client.md#show-a-timeline-shelfs-years-and-months-under-it-in-the-left-area) |
| A saved Shelf's id and `view` and `month` in its URL | [Client Design §5.1](../design/client.md#put-a-saved-shelfs-id-in-the-url-and-an-unsaved-shelfs-conditions-in-the-query) |
| The list of Shelves names the default Shelf | [design.md §11.1](../design.md#name-the-default-shelf-in-the-list-of-shelves) |
| `default-shelf-id` is done | [default-shelf-id](./default-shelf-id.md) |

### 4.2 Scope of Impact

The web client's timeline store, the cached list of Shelves and every reader of it, Shelf screen, list of Shelves, settings menu, conditions bar, frame, router, location helpers, and strings change; `ui-web/src/components/ShelfMonths.tsx` and its test are new, and `TimelinePage.tsx`, `TimelineSidebar.tsx`, and their tests are removed.
The web URLs are visible from outside: `/shelves/{id}` and `/search` gain `month`, and `/timeline` and `/timeline/{libraryId}` become redirects, so old bookmarks keep working. The row of the Unsaved Shelf in [terms.md](../terms.md#2-term-list) lists the query keys of `/search`, so step 7 adds `month` to it. The daemon and the API do not change.

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Read the timeline over a Scope and a Filter | - | Not started |
| [2](#s-2) | Carry `month` and `defaultShelfId` | - | Not started |
| [3](#s-3) | Show the timeline Layout in the Shelf screen | 1, 2 | Not started |
| [4](#s-4) | Offer the timeline Layout only for images and videos | 3 | Not started |
| [5](#s-5) | Put the years and months under the open Shelf | 3 | Not started |
| [6](#s-6) | Redirect the timeline URLs and remove the timeline screen | 2, 3, 5 | Not started |
| [7](#s-7) | Confirm in a browser and update the current state | 4, 6 | Not started |

<a id="s-1"></a>
### Step 1. Read the Timeline over a Scope and a Filter

**Locations to change**
[timeline.ts#L405](../../ui-web/src/library/timeline.ts#L405), [timeline.ts#L441](../../ui-web/src/library/timeline.ts#L441), [timeline.ts#L474](../../ui-web/src/library/timeline.ts#L474), [timeline.ts#L498](../../ui-web/src/library/timeline.ts#L498), [timeline.ts#L516](../../ui-web/src/library/timeline.ts#L516), [timeline.ts#L524](../../ui-web/src/library/timeline.ts#L524), [timeline.ts#L538](../../ui-web/src/library/timeline.ts#L538), and [timeline.test.ts](../../ui-web/src/library/timeline.test.ts#L1).

**What to do**
Give the store and the months query a Scope and a Filter and send them as they are; key them by both. Take the status and the scans over the Libraries of the starts. Reread the stores and months whose starts include a changed Library.

**Completion condition**
Tests show the cursor and the months requests carrying a Shelf's Scope and Filter, the status over the Libraries of its starts, and a store reread after a change to one of them.

<a id="s-2"></a>
### Step 2. Carry `month` and `defaultShelfId`

**Locations to change**
[location.ts#L172](../../ui-web/src/location.ts#L172), [location.ts#L231](../../ui-web/src/location.ts#L231), [router.tsx#L214](../../ui-web/src/router.tsx#L214), [shelves.ts#L22](../../ui-web/src/library/shelves.ts#L22), and their tests.

**What to do**
Add `month` (`YYYY-MM`, dropped otherwise) to the Unsaved Shelf's query and to the saved Shelf's URL beside `view`. Keep the list of Shelves in the cache together with the default Shelf's id that `GET /shelves` and `PUT /shelves/order` return, so every reader of `shelvesQuery` takes the Shelves from that pair; creating and replacing keep the id, reordering takes the one returned, and deleting the default Shelf drops it, as the daemon names it only while it exists.

**Completion condition**
Tests show the round trip of `month` in both URLs, a malformed month dropped, the default id kept after a create and a reorder, and dropped after the default Shelf is deleted.

<a id="s-3"></a>
### Step 3. Show the Timeline Layout in the Shelf Screen

**Locations to change**
[ShelfPage.tsx#L366](../../ui-web/src/pages/ShelfPage.tsx#L366), [ShelfPage.test.tsx](../../ui-web/src/pages/ShelfPage.test.tsx#L1), [TimelineGrid.tsx](../../ui-web/src/components/TimelineGrid.tsx#L58), and the strings.

**What to do**
When the resolved Layout is `timeline` and the kind names only images, videos, or both, list the Shelf with the timeline grid and the timeline viewer on the store of step 1, anchored at `month`, write the month being viewed into the URL without pushing, and show the aggregation notice, the polling of Client Design §3.10, and "今すぐ更新". The operations of other Shelves stay, without Ctrl or ⌘ plus A.

**Completion condition**
Page tests show the timeline grid for a Shelf of images and videos and the grid for one whose kind names folders, the anchor from `month`, the replaced URL after scrolling, the notice while aggregating, and the scan from "今すぐ更新".

<a id="s-4"></a>
### Step 4. Offer the Timeline Layout Only for Images and Videos

**Locations to change**
[SettingsMenu.tsx#L44](../../ui-web/src/components/SettingsMenu.tsx#L44), [ShelfConditionsBar.tsx#L216](../../ui-web/src/components/ShelfConditionsBar.tsx#L216), and their tests.

**What to do**
Let the menu offer "タイムライン" beside the grid and the list when its screen allows it, and hide the sort while it is chosen. The Shelf screen allows it when the kind names only images, videos, or both, and the bar disables the other kinds while it is chosen.

**Completion condition**
Tests show the choice in a Shelf of images and none in folder view or in a Shelf without kinds, no sort while it is chosen, and the other kinds disabled in the bar.

<a id="s-5"></a>
### Step 5. Put the Years and Months Under the Open Shelf

**Locations to change**
New `ui-web/src/components/ShelfMonths.tsx` and its test, from [TimelineSidebar.tsx#L31](../../ui-web/src/components/TimelineSidebar.tsx#L31). [ShelfList.tsx#L52](../../ui-web/src/components/ShelfList.tsx#L52), [AppShell.tsx#L29](../../ui-web/src/components/AppShell.tsx#L29), and their tests.

**What to do**
Render the years and months of the open Shelf one level below its row in the shape of the tree, expanding the year of the month being viewed, or the newest year when there is none, and that year again when the month moves. The Shelf screen gives the frame its Scope, Filter, the month being viewed, and what pressing a month does; an Unsaved Shelf gets the row "検索" at the top of the list.

**Completion condition**
Component tests show the rows under a saved Shelf and under "検索", the counts, the expanded year following the month being viewed, a press calling back with the month, and the rows in the narrow drawer.

<a id="s-6"></a>
### Step 6. Redirect the Timeline URLs and Remove the Timeline Screen

**Locations to change**
[router.tsx#L260](../../ui-web/src/router.tsx#L260), [router.tsx#L268](../../ui-web/src/router.tsx#L268), [router.test.ts](../../ui-web/src/router.test.ts#L1), [TimelinePage.tsx#L56](../../ui-web/src/pages/TimelinePage.tsx#L56), [TimelineSidebar.tsx#L31](../../ui-web/src/components/TimelineSidebar.tsx#L31), [AppShell.tsx#L29](../../ui-web/src/components/AppShell.tsx#L29), and the code that writes `timelineLibraries` in [preferences.ts](../../ui-web/src/library/preferences.ts#L52).

**What to do**
Before `/timeline` loads, read the list of Shelves and replace the URL as completion condition 6 states; do the same for `/timeline/{libraryId}`. Remove the timeline screen, its left area, the frame's props for them, and the web client's writing of `timelineLibraries`, which only the daemon reads now.

**Completion condition**
Router tests show `/timeline` going to the default Shelf with `month` and `view`, to the Unsaved Shelf when no default Shelf is named, including after the default Shelf is deleted, and `/timeline/{libraryId}` going to its Unsaved Shelf; no source file imports the removed modules.

<a id="s-7"></a>
### Step 7. Confirm in a Browser and Update the Current State

**Locations to change**
[client.md §6.1](../design/client.md#61-current-code), [timeline.md §10](../design/timeline.md#10-current-state-and-remaining-work), [terms.md](../terms.md#2-term-list), and [plans.md](../plans.md#2-plan-list).

**What to do**
Run the browser rows of §6, describe the timeline Layout of a Shelf in place of the timeline screen, add `month` to the query keys in the row of the Unsaved Shelf in terms.md, and mark this plan done.

**Completion condition**
Every observation of §6 matches, neither design document describes the timeline screen or `TimelineSidebar` as current, the row of the Unsaved Shelf in terms.md lists `month`, and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1, 2, 4 | `cd ui-web && npx vitest run src/library/timeline.test.ts src/location.test.ts src/pages/ShelfPage.test.tsx` | The tests for the requests over a Scope and a Filter, `month`, the grid fallback, and the aggregation notice pass |
| 3 | `cd ui-web && npx vitest run src/components/ShelfMonths.test.tsx src/components/ShelfList.test.tsx src/components/AppShell.test.tsx` | The tests for the rows under a Shelf and under "検索" pass |
| 5 | `cd ui-web && npx vitest run src/components/SettingsMenu.test.tsx src/components/ShelfConditionsBar.test.tsx` | The tests for offering the timeline Layout and disabling the other kinds pass |
| 6 | `cd ui-web && npx vitest run src/router.test.ts src/library/shelves.test.ts` | The redirect tests and the tests of the default id pass |
| 1 to 6 | playwright-cli at 1440x900 and 390x844 on the web client served by a daemon whose Libraries and state directory are fresh copies under `$AGENT_TEMP_DIR`: open `/timeline`, scroll, press a month, reload, rename the default Shelf and open `/timeline` again, switch a Shelf of images to the timeline Layout and back, open `/timeline/{libraryId}`, press "今すぐ更新", and read the requests | Each behaves as its condition states, and the bodies of `POST /entries` and `POST /entries/months` carry the Shelf's Scope and Filter |
| 7 | `rg -n "TimelinePage\|TimelineSidebar\|timelineLibraries" ui-web/src` and `rg -n "TimelinePage\|TimelineSidebar" docs/design` | The first prints only the generated `schema.d.ts`, and the second prints nothing |
| 7 | `cd ui-web && npm run lint && npm run typecheck && npm test && npm run build` | All exit with 0 |

The new tests protect the following.
The store tests protect that a Shelf's Scope and Filter reach the timeline requests unchanged.
The redirect tests protect old bookmarks of the timeline.
The months tests protect that jumping in time follows the open Shelf.
