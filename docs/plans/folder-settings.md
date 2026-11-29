# Save Folder Settings and Open Archives by Them

## 1. About This Plan

This work lets the owner save the display values of folder view for a folder and the folders under it from the settings menu, and opens an archive as a folder or in the viewer by how archives open, resolved over the display preferences, the folder settings, and a Shelf.
It is C17 of [Client Design §6.2](../design/client.md#62-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [Client Design §3.9](../design/client.md#39-display-preferences) | Resolving the values of a folder and of a Shelf, the switch "このフォルダ以下に保存", "リセット", and writing folder settings |
| [Client Design §3.4](../design/client.md#34-viewer) | Opening an archive in the viewer, "フォルダとして開く", and the tree |
| [Client Design §5.1](../design/client.md#save-folder-settings-from-the-settings-menu) | The decisions on saving folder settings, how an archive opens, and folder settings inside a Shelf |
| [design.md §6.5](../design.md#65-shelves-and-folder-settings) | `GET /folder-settings`, `PUT` and `DELETE` on `/libraries/{id}/entries/folder-settings`, and the daemon carrying them with its own changes |
| [terms.md](../terms.md#2-term-list) | Folder settings, Shelf, Unsaved Shelf, Layout |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-11-29 / Target commit `88397b0`

## 2. Purpose and Completion Conditions

A folder keeps its own look and sort, and a folder of books opens each book in the viewer, without the owner changing the display preferences for every folder.

### 2.1 Completion Conditions

1. The web client reads `GET /folder-settings` with the display preferences before it shows a listing, and reads them again when it finishes changing Entries; when they cannot be read, it runs without them, shows a toast, and until they are read shows neither the switch nor "リセット" and sends the menu's changes to the display preferences
2. Folder view resolves the Layout, the tile size, the thumbnail shape, the sort, and how an archive opens value by value from the current folder's settings, then the nearest folder above that sets the value, then the display preferences, the first three in the set in use; the grid, the list, the viewer's order, and the tile size shortcuts use the resolved values
3. In folder view, the settings menu's switch "このフォルダ以下に保存" starts on exactly in a folder with its own settings and is decided again on moving to another folder; while it is on, a change sends `PUT` with the folder's settings and only that value added, 500 ms after operations stop, and a failure returns the values and shows a toast; while it is off, changes go to the display preferences, and a value that a folder sets is disabled and names that folder, and neither the list's column headers nor the tile size shortcuts change it; while it is on, a value taken from a folder above names that folder; "リセット" is shown only for a folder with its own settings, sends `DELETE`, and turns the switch off, or keeps the settings and shows a toast when it fails
4. The settings menu shows how an archive opens, in folder view under the switch's rule and in a Shelf as a change of the Shelf
5. Opening an archive from the grid or the list, in folder view or in a Shelf, follows how an archive opens resolved for that archive: in a Shelf from the Shelf, then the folder settings at or above the archive's path, then the display preferences, and in folder view from the latter two; "viewer" pushes folder view of the archive with the viewer at the first image or video among its direct children in the archive's resolved sort, found by one `POST /entries` with only images and videos, and shows the archive's listing without the viewer when there is none or the request fails
6. An archive that resolves to the viewer has "フォルダとして開く" in its context menu, which pushes folder view of the archive without the viewer; the tree opens an archive as a folder whatever the setting
7. Client Design §6.1 describes folder settings and how archives open in the web client, and the lint, the type check, the tests, and the build of the web client pass

### 2.2 Non-Goals

- Removing the switch, the test bridge `listingApi.ts`, and the toolbar's search button, which are C18 of [Client Design §6.2](../design/client.md#62-roadmap).
- Opening an archive in the viewer on a narrow screen as a folder by anything but the tree, since a narrow screen has no context menu ([Client Design §3.4](../design/client.md#34-viewer)).
- Rereading the list of Shelves after the daemon carries Shelf starts with a rename or a move; this work rereads only the folder settings.
- Folder settings inside a Shelf for anything but how an archive opens, which [Client Design §5.1](../design/client.md#do-not-apply-folder-settings-inside-a-shelf-except-how-an-archive-opens) rejects.

## 3. Current State

The daemon serves the folder settings ([openapi.yaml#L416](../../daemon/openapi.yaml#L416), [openapi.yaml#L1421](../../daemon/openapi.yaml#L1421)), but no module of the web client reads or writes them, and the gate before the screens waits for the display preferences only ([PreferencesGate.tsx#L15](../../ui-web/src/components/PreferencesGate.tsx#L15)).
Folder view takes the tile size, the Layout, and the sort from the display preferences ([BrowsePage.tsx#L48](../../ui-web/src/pages/BrowsePage.tsx#L48)), and passes them to the list header ([BrowsePage.tsx#L274](../../ui-web/src/pages/BrowsePage.tsx#L274)) and the viewer ([BrowsePage.tsx#L312](../../ui-web/src/pages/BrowsePage.tsx#L312)).
The settings menu shows the Layout, the tile size, the thumbnail shape, the sort, and the language, without a switch or how an archive opens ([SettingsMenu.tsx#L43](../../ui-web/src/components/SettingsMenu.tsx#L43), [SettingsMenu.tsx#L83](../../ui-web/src/components/SettingsMenu.tsx#L83)).
Both screens open every archive as a folder ([BrowsePage.tsx#L199](../../ui-web/src/pages/BrowsePage.tsx#L199), [ShelfPage.tsx#L534](../../ui-web/src/pages/ShelfPage.tsx#L534)), and the context menu of a folder or an archive offers "Add to Shelf…" but no way to open it ([EntryMenu.tsx#L170](../../ui-web/src/components/EntryMenu.tsx#L170)).
After a change of Entries, the web client rereads the listings, the tree, and the timeline of the Library ([listing.ts#L514](../../ui-web/src/library/listing.ts#L514)), not the folder settings that the daemon carried.

## 4. Change Policy

Hold the folder settings in one cached list beside the display preferences, and resolve a folder's values and their sources from it with one function, so the screens, the menu, and opening an archive read the same answer. Changes in folder view go through one destination that the switch chooses, and the folder settings are written as the display preferences are, by a writer that sends the whole after a pause and restores the saved value on failure.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| Resolve display settings over the display preferences, the folder settings, and the Shelf | [design.md §11.1](../design.md#resolve-display-settings-over-the-display-preferences-folder-settings-and-the-shelf) |
| Decide how an archive opens by settings, not by Layout | [Client Design §5.1](../design/client.md#decide-how-an-archive-opens-by-settings-not-by-layout) |
| Do not apply folder settings inside a Shelf, except how an archive opens | [Client Design §5.1](../design/client.md#do-not-apply-folder-settings-inside-a-shelf-except-how-an-archive-opens) |
| Save folder settings from the settings menu, with the switch, the disabled values, and the reset | [Client Design §5.1](../design/client.md#save-folder-settings-from-the-settings-menu) |
| Opening in the viewer, "フォルダとして開く", and the tree | [Client Design §3.4](../design/client.md#34-viewer) |

### 4.2 Scope of Impact

The web client's preferences gate, Library refresh, folder view, Shelf screen, settings menu, entry context menu, and strings change, and `ui-web/src/library/folderSettings.ts` and its test are new.
The daemon, the API, and the URLs do not change; opening an archive in the viewer writes the existing folder view URL with `view`. No term is added.

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Read, resolve, and write the folder settings | - | Not started |
| [2](#s-2) | Resolve the values of folder view and route its changes | 1 | Not started |
| [3](#s-3) | Save folder settings from the settings menu | 2 | Not started |
| [4](#s-4) | Open archives by how archives open | 1 | Not started |
| [5](#s-5) | Offer "フォルダとして開く" | 4 | Not started |
| [6](#s-6) | Confirm in a browser and update the current state | 3, 5 | Not started |

<a id="s-1"></a>
### Step 1. Read, Resolve, and Write the Folder Settings

**Locations to change**
`ui-web/src/library/folderSettings.ts` (new) and its test, [preferences.ts#L66](../../ui-web/src/library/preferences.ts#L66), [PreferencesGate.tsx#L15](../../ui-web/src/components/PreferencesGate.tsx#L15), and [listing.ts#L514](../../ui-web/src/library/listing.ts#L514).

**What to do**
Add a query of `GET /folder-settings`, and a function that resolves a folder's values with the folder each value comes from, or the display preferences, for a Library, a path, and a set. Add a writer of one folder's settings that sends the whole with `PUT` 500 ms after changes stop, and restores the saved settings with a toast on failure, and a removal with `DELETE` that keeps the settings with a toast on failure. Let the gate wait for both queries, and on a failure of the folder settings cache an empty list marked as unread and show a toast. Reread the folder settings in the Library refresh.

**Completion condition**
Tests show resolution from the folder, from a folder above, and from the display preferences per value and per set, a path inside an archive resolved by its joined path, one `PUT` after a burst of changes, the restore and toast on a failed `PUT`, the kept settings and toast on a failed `DELETE`, the gate waiting for both, the unread empty list and toast on a failed read, and the reread after a change.

<a id="s-2"></a>
### Step 2. Resolve the Values of Folder View and Route Its Changes

**Locations to change**
`ui-web/src/library/folderSettings.ts`, [BrowsePage.tsx#L48](../../ui-web/src/pages/BrowsePage.tsx#L48), [BrowsePage.tsx#L274](../../ui-web/src/pages/BrowsePage.tsx#L274), [BrowsePage.tsx#L312](../../ui-web/src/pages/BrowsePage.tsx#L312), and their tests.

**What to do**
Add a hook for folder view that gives the current folder's resolved values with their sources, the switch's state, started from whether the folder has its own settings and decided again when the folder changes, and the functions that change a value: to the current folder's settings while the switch is on, to the display preferences while it is off, and not at all while it is off for a value that a folder sets. Take the Layout, the tile size, the thumbnail shape, and the sort of folder view from it, and send the list header's changes through it. The viewer's filmstrip size and swapping to the original image stay in the display preferences.

**Completion condition**
Tests show a folder with its own Layout and sort listed with them while the display preferences differ, a subfolder taking them, the viewer moving in the resolved sort, the switch's starting state with and without own settings and after moving folders, and a header click while the switch is off leaving a sort that a folder sets unchanged and naming that folder.

<a id="s-3"></a>
### Step 3. Save Folder Settings from the Settings Menu

**Locations to change**
[SettingsMenu.tsx#L43](../../ui-web/src/components/SettingsMenu.tsx#L43), [SettingsMenu.tsx#L83](../../ui-web/src/components/SettingsMenu.tsx#L83), [BrowsePage.tsx#L241](../../ui-web/src/pages/BrowsePage.tsx#L241), [ShelfPage.tsx#L619](../../ui-web/src/pages/ShelfPage.tsx#L619), the strings in `ui-web/src/i18n/locales`, and their tests.

**What to do**
In folder view, show the switch of step 2, the folder names beside values that come from folders, the disabled values while the switch is off, and "リセット", and hide the switch and "リセット" while the folder settings are unread, as Client Design §3.9 states. Send the menu's changes and the tile size shortcuts through the functions of step 2. Add how an archive opens to the menu, sent through those functions in folder view and to the Shelf's display values in a Shelf.

**Completion condition**
Tests show a change while on sending `PUT` with only the changed value added, a change while off going to the display preferences, a folder's value disabled and named while off and unchanged by the tile size shortcuts, a value from above named while on, "リセット" sending `DELETE` and turning the switch off, no switch while the folder settings are unread, and how an archive opens changing the Shelf in a Shelf.

<a id="s-4"></a>
### Step 4. Open Archives by How Archives Open

**Locations to change**
[BrowsePage.tsx#L199](../../ui-web/src/pages/BrowsePage.tsx#L199), [ShelfPage.tsx#L534](../../ui-web/src/pages/ShelfPage.tsx#L534), `ui-web/src/library/folderSettings.ts`, and their tests.

**What to do**
Resolve how the opened archive opens, from the Shelf first in a Shelf. For "viewer", send one `POST /entries` whose Scope is the archive alone and whose Filter has only images and videos, in the archive's resolved sort with one Entry per page, and push folder view of the archive with `view` at that Entry, or without `view` when there is none. A failure of that request opens the archive as a folder.

**Completion condition**
Tests show an archive opened as a folder by default, in the viewer by its folder's setting and by a Shelf's setting over its folder's, the request body of the search, the archive's listing without the viewer when it has no image or video and when the request fails, and back returning to where the archive was opened.

<a id="s-5"></a>
### Step 5. Offer "フォルダとして開く"

**Locations to change**
[EntryMenu.tsx#L170](../../ui-web/src/components/EntryMenu.tsx#L170), the strings, its test, and [Tree.test.tsx](../../ui-web/src/components/Tree.test.tsx#L1).

**What to do**
Add "フォルダとして開く" to the context menu of an archive that resolves to the viewer, in folder view and in a Shelf, pushing folder view of the archive. Leave the tree as it is, since it already opens archives as folders, and add a test that keeps it so while the archive resolves to the viewer.

**Completion condition**
Tests show the item for an archive that opens in the viewer, none for one that opens as a folder or for a folder, the folder view URL it pushes, and the tree opening such an archive as a folder.

<a id="s-6"></a>
### Step 6. Confirm in a Browser and Update the Current State

**Locations to change**
[client.md §6.1](../design/client.md#61-current-code) and [plans.md](../plans.md#2-plan-list).

**What to do**
Run the browser rows of §6, describe folder settings and how archives open in §6.1, and mark this plan done.

**Completion condition**
Every observation of §6 matches, §6.1 describes both, and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `cd ui-web && npx vitest run src/library/folderSettings.test.ts src/components/PreferencesGate.test.tsx` | The tests for reading, writing, the unread list, and rereading pass |
| 2 | `cd ui-web && npx vitest run src/library/folderSettings.test.ts src/pages/BrowsePage.test.tsx` | The tests for resolving per value and per set and for folder view's resolved values pass |
| 3 | `cd ui-web && npx vitest run src/pages/BrowsePage.test.tsx src/components/SettingsMenu.test.tsx` | The tests for the switch, where a change goes, the named and disabled values, the headers and the shortcuts, and "リセット" pass |
| 4 | `cd ui-web && npx vitest run src/components/SettingsMenu.test.tsx` | The tests for how an archive opens in folder view and in a Shelf pass |
| 5 | `cd ui-web && npx vitest run src/pages/BrowsePage.test.tsx src/pages/ShelfPage.test.tsx` | The tests for opening an archive by its resolved setting, without images, and after a failed search pass |
| 6 | `cd ui-web && npx vitest run src/components/EntryMenu.test.tsx src/components/Tree.test.tsx` | The tests for "フォルダとして開く" and the tree opening an archive as a folder pass |
| 1 to 6 | playwright-cli at 1440x900 and 390x844 on the web client served by a daemon whose Libraries, with a folder of ZIP archives of PNG files, and state directory are fresh copies under `$AGENT_TEMP_DIR`: turn the switch on in a folder and change the Layout and how an archive opens, move to a subfolder and to a sibling, reload, turn the switch off and try a value the folder sets, press "リセット", open an archive from that folder and from a Shelf, go back, use "フォルダとして開く", open an archive from the tree, and read the requests | Each behaves as its condition states, `PUT` and `DELETE` on `/libraries/{id}/entries/folder-settings` carry the folder and its values, and the `POST /entries` for an archive carries the archive as its only start and only images and videos |
| 7 | `cd ui-web && npm run lint && npm run typecheck && npm test && npm run build` | All exit with 0 |

The new tests protect the following.
The resolution tests protect the order of the layers per value and per set.
The menu tests protect where a change goes and that the menu offers no change that would do nothing.
The opening tests protect that a Shelf's setting wins over its archive's folder and that an archive without images still opens.
