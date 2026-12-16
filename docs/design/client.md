# Client Design

## 1. About This Document

This document covers how the web client shows a Library and what they request from the server and when, and defines the screen structure, how listings and thumbnails are requested, the viewer, Entry operations, the behavior of display preferences, and the reasons for adopting them.
The intended readers are developers and AI agents who implement or review the clients.
It assumes the vocabulary of [terms.md](../terms.md).
The definitions of words are not in this document.

Note that the web client's interface is shown in English or Japanese (§3.11). Where this document quotes the text of buttons, menus, and messages, it quotes the Japanese text, with an English gloss.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | Screen structure, behavior of tiles and the viewer, how listings and thumbnails are requested, the Shelf screen and search, folder settings, the screens for Entry operations, display preferences, the Settings page, reasons for adoption, deferred items |
| [design.md](../design.md) | Pxna's overall scope, how the web client is served, carrying sessions, conventions for mutating APIs, constraints common to clients |
| [Web UI Design](./web-ui.md) | The rules every screen of the web client follows: how state is shown, keyboard and text input, errors and notifications, targets on narrow screens, truncated text, and motion |
| [Listing and Search Design](./listing.md) | How the server sorts, filters, and cuts listings from snapshots |
| [Thumbnail Design](./thumbnail.md) | How the server generates and caches thumbnails, sprite sheets, and display images |
| [Image Socket Design](./image-socket.md) | The connection that carries thumbnails, sprite sheets, and display images, request classes, delivery, revalidation |
| [Video Playback Design](./video.md) | The server-side mechanisms for media info of images and videos, direct playback, and transcoded playback |
| [Timeline Design](./timeline.md) | What is listed in the timeline, timeline dates, the server's aggregation and reading |
| [terms.md](../terms.md) | Definitions of terms |
| [issues.md](../issues.md) | Clear defects confirmed in code and handling policies |
| [daemon/openapi.yaml](../../daemon/openapi.yaml) | The authoritative paths, schemas, and status codes of the APIs the client calls |
| [daemon/sockets/image.schema.json](../../daemon/sockets/image.schema.json) | The authoritative messages of the image socket |

The entry point of the design document family is [design.md](../design.md).

### 1.2 Tense of This Document

§1 through §5 describe the completed form in the present tense.
The gap between the current code and the completed form, and the remaining work in dependency order, are gathered in §6.
If you want to know what works now, read §6 first.

## 2. Responsibilities and Boundaries

The client's role is to let the user view contents as a lineup of thumbnails while walking the Library's hierarchy.
It lets the user see at a glance what is in a folder without opening files one by one.
When an image or video is opened, it is displayed or played in the viewer.
The user also browses through the Shelves, which cut across the tree ([design.md §11.1](../design.md#browse-through-the-tree-and-shelves)).
The web client and the iOS app offer the same operations: browsing, the Shelves and search, the viewer, ratings and tags, creating folders, renaming, deleting, moving, copying, uploading, and downloading ([design.md §11.1](../design.md#give-the-web-client-and-the-ios-app-the-same-operations)).

The web client offers every operation on narrow screens (phone browsers) as well as on desktop browsers: a wide screen reaches them with the pointer and the keyboard, and a narrow screen by touch, through the selection mode, the long press, and dialogs (§3.1, §3.7).

The boundaries with other concerns are as follows.

| Matter | Authoritative source |
| --- | --- |
| Serving the web client from the daemon on the same origin | [design.md §10.1](../design.md#101-web) |
| How sessions are received and stored | [design.md §7.2](../design.md#72-sessions) |
| How locations are pointed at, which roots may be displayed, when to use `Range` and when uploads | [design.md §10.2](../design.md#102-constraints-common-to-clients) |
| Sync and async of mutating operations, the conflict policy, deletion, the state of Operations | [design.md §8](../design.md#8-conventions-for-mutating-apis) |
| Where display preferences are saved | [design.md §9.2](../design.md#92-where-state-lives) |
| How Shelves and folder settings are stored, read, written, and kept in step with the daemon's own changes | [design.md §6.5](../design.md#65-shelves-and-folder-settings) |
| Listing snapshots, the Scope and Filter of `listEntries`, name matching, recursion limits | [Listing and Search Design](./listing.md) |
| How representative thumbnails are chosen, size steps, output format, generation concurrency | [Thumbnail Design](./thumbnail.md) |
| Media info for images and videos | [Video Playback Design §3](./video.md#3-media-info) |
| Transcoded playback sessions and HLS delivery | [Video Playback Design §5](./video.md#5-transcoded-playback) |
| What is listed in the timeline, timeline dates, aggregation | [Timeline Design](./timeline.md) |

## 3. Screens

### 3.1 Web

The web client combines a file manager's skeleton with a photo app's way of showing things.
The skeleton is the tree, the breadcrumb, the toolbar, and the context menu, which handle walking the Library's hierarchy and management operations.
For the contents, thumbnails are the main attraction, viewed with large tiles, a viewer with a filmstrip, and an info panel that shows shooting info.
The color scheme follows the OS's light and dark setting.

On a wide screen, one screen is divided into the following regions.

```text
+----------------------------------------------------------------------+
| Toolbar (breadcrumb, search, operations, display menu, activity)     |
+------------------+---------------------------------+-----------------+
| [Library|Shelf]  | Search bar (while open)         | Info panel      |
|------------------|---------------------------------|  thumbnail      |
| Library tab:     | Grid or list                    |  name, size     |
|   tree           |  [tile] [tile] [tile] [tile]    |  shooting info  |
| Shelf tab:       |  [tile] [tile] [tile] [tile]    |                 |
|   Shelves, each  |                                 |                 |
|   with its tree  |                                 |                 |
|   or its months  |                                 |                 |
|==================|                                 |                 |
| Conditions panel |                                 |                 |
| (Shelf tab only) |                                 |                 |
|------------------|                                 |                 |
| Settings         |                                 |                 |
+------------------+---------------------------------+-----------------+
| Status bar (count, selected count and total size)                    |
+----------------------------------------------------------------------+
```

The left area holds the navigation, switched by the tabs "Library" and "Shelf" at its top, and the listing follows the tab, so the left area always shows the navigation of what is listed. The Library tab shows the tree of Libraries, and the listing shows folder view. The Shelf tab shows the list of Shelves with a button that creates one, and below it the conditions panel of the open Shelf, and the listing shows that Shelf (§3.6).
Switching the tab opens the place last opened in that tab: the Library tab the last folder, as `/` does, and the Shelf tab the Shelf and Shelf node last opened, saved per device in `localStorage` under `pxna.lastShelf`, or else the default Shelf, or else the first Shelf; with no Shelf, the Shelf tab shows the button that creates one and an empty listing. A URL opened directly chooses the tab by its path, and pressing the tab that is already selected opens nothing.
Because the navigation and the listing are laid out on one screen, the listing of contents is not interrupted by screen transitions when moving through the hierarchy or between Shelves.
The width of the left area and the info panel can be changed by dragging the handle at the border with the listing. The handles can also be moved with the left and right arrow keys. The width ranges from 160 to 480 CSS px for the left area and 240 to 640 CSS px for the info panel, and when changed it is saved per device in the browser's `localStorage` and restored the next time it is opened. Narrow screens show no handles.
The screen that lists a folder is called folder view, and opening a Shelf or a Shelf node shows its listing in the same place. The open folder, Shelf, or Shelf node is highlighted in the left area.
The toolbar has a search button, which opens the search bar above the listing of folder view or of a Shelf (§3.6).
The button does not stay marked while a search is open: it opens the search bar rather than indicating the current view, and the bar itself shows the search.
The breadcrumb at the left of the toolbar follows the logo directly, without reserving the width of the left area.
In folder view it lists the path below the Library and shows nothing at the Library root, because the tree already shows which Library is open.
On a wide screen, in a Shelf it shows the Shelf, the start that contains the open node, and the path from that start; each item leads to that place, and a Shelf with no open node shows only its name (§3.6). The narrow header keeps the Shelf's name in place of the breadcrumb.
The info panel can be collapsed, and while collapsed the listing extends to the right edge.
The toolbar ends with the display menu (§3.9) and, while the activity has an item, the activity button, which opens the activity sheet (§3.7).
The bottom of the left area holds the "設定" (Settings) row, which opens the Settings page (§3.12) whichever tab is selected.

The direct children of the folder selected in the tree are laid out in the listing as tiles or list rows.
The tree represents the Library's hierarchy, and lays out folders and archives with the same treatment.
An archive can be entered like a folder, so it is not distinguished even on the tree.

Double-clicking a listing tile moves into a folder or an archive, and opens an image or video in the viewer. A single click selects.
While the mouse is over a video tile, flipbook playback is performed (§3.3). A touch screen does not play it, since it has no hover and a long press opens the context menu.

At the top level of the tree, the Libraries that `GET /libraries` returns are listed.
The current position is represented by a URL of `/browse/{libraryId}/{Library-relative path}`, and the Entry open in the viewer is put in the `view` query as a path relative to the current folder. For a direct child Entry, it is its name.
A Shelf is at `/shelves/{id}`, with the Shelf node open in it in the query `node` (§3.6), and `/shelves` opens the place the Shelf tab last opened, by redirecting with `replace` as `/` does for the Library tab; with no Shelf it stays and shows the Shelf tab with the button that creates one. A Shelf spans Libraries, so its `view` carries the Library id followed by the Library-relative path. A search is carried in the query of either URL (§3.6).
A path the router does not know opens `/`.
Library-relative paths are percent-encoded per segment, and positions inside archives are also put in with the paths joined as they are ([design.md §11.1](../design.md#represent-paths-inside-archives-by-joining-paths)).
At `/`, the client opens the folder last opened in folder view, by redirecting with `replace` to that folder's `/browse/...` URL. The last folder is saved per device in the browser's `localStorage` under `pxna.lastFolder` as the Library id and the Library-relative path, on every folder view, without the viewer's `view` or `reveal`. When nothing is saved, or the saved Library no longer exists, it opens the root of the first Library that `GET /libraries` returns. When `GET /libraries/{libraryId}/entries/metadata?view=folder` answers `404` for the saved path other than `/`, it opens that Library's root; any other failure keeps the saved path and leaves the retry to folder view. When there is no Library, or the list cannot be read, `/` shows only the Libraries in the tree and nothing in the listing.

On a narrow screen, the left area is folded into a drawer, opened with the header's drawer button, that holds the same tabs, tree, list of Shelves, conditions panel, and Settings row, and the info panel becomes the info sheet (§3.8). Switching a tab in the drawer keeps it open on the other tab, because the owner is looking for a place there, while choosing a folder or a Shelf closes it.
The header holds the drawer button, the name of the place, the search button, the display menu, the "選択" (Select) button, and the activity button while the activity has an item.
Tapping a tile or list row once moves into a folder or an archive and opens an image or video in the viewer. A tap with Ctrl, ⌘, or Shift selects as on a wide screen, and a double tap does not open again.
"選択" enters the selection mode, in which a tap toggles the selection of a tile or row instead of opening it, and a bar at the bottom shows the count, the total size, and the operations on the selection; "完了" (Done) leaves the mode and clears the selection.
A long press on a tile, a list row, a tree item, or a Shelf's row opens the context menu that a right click opens on a wide screen, for that Entry or Shelf alone, and a long press on empty space in the listing opens the menu of the current folder ([Web UI Design §6.2](./web-ui.md#62-long-press)).
The narrow menus differ from the wide ones only where the touch entrances replace the pointer's: "移動…" (Move…) and "コピー…" (Copy…) on the sources take the place of cut, copy, and paste, whose destination the dialog chooses, an Entry's menu adds "情報" (Info), which opens the info sheet, and the current folder's menu adds "アップロード" (Upload), which the wide toolbar holds (§3.7, §3.8).
Search is opened with the header's search button, which shows the field for name terms in a row below the header (§3.6).

When opened without a session, the initial setup screen is shown if the owner is not registered, or the login screen if registered, and once done it returns to the URL that was about to be opened.

### 3.2 Tiles

The look of a tile is decided by the kind of Entry.

| Entry | What the tile shows |
| --- | --- |
| Image | The thumbnail |
| Video | The thumbnail of the first frame and a mark showing it is a video |
| Folders and archives | The representative thumbnail. A folder icon if the server returns `NotFound` |
| Files for which a thumbnail cannot be made | An icon showing the kind |

Images and videos are told apart by the `image/` and `video/` prefixes of the listing's `metadata.contentType` ([Thumbnail Design §3](./thumbnail.md#3-determining-the-target)).
The name is shown below the tile.
How a selected or focused tile looks follows [Web UI Design §3.2](./web-ui.md#32-selection) and [§3.3](./web-ui.md#33-focus).

Tiles are square, and the thumbnail shape is chosen in the display preferences between crop and whole display.
In crop, the thumbnail is cut out at the center so that it covers the tile (`resize=crop`).
In whole display, it fits in the tile preserving the aspect ratio, and the leftover part stays as the background (`resize=fit`).

The size of tiles is chosen from 5 levels by the display preferences' tile size.
On a wide screen, the minimum length of a tile's side is 96, 128, 176, 240, and 320 CSS px for each level, the number of columns that fit in the listing's width is found with that minimum, and then the columns are widened to fill the listing's width.
On a narrow screen, the levels are treated as numbers of columns (6, 5, 4, 3, 2 columns), and the tile's side is decided from the screen width.
Phone screen widths differ by model, so with a fixed size the number of columns and the right-edge margin would vary by model.
The thumbnails of a tile are requested at the smallest size step that covers the tile, and one generation also warms the smaller steps in both shapes ([Thumbnail Design §3](./thumbnail.md#3-determining-the-target)), so switching the shape or opening the viewer finds them in the cache.
The tile size is switched with the display menu (§3.9), and on a wide screen also with Ctrl or ⌘ plus the wheel, and with the `+` and `-` keys.

The listing can be switched between grid and list.
A list is a sequence of rows with columns for a small thumbnail, name, modification date, size, and kind, and can be sorted by the column headings.
Pressing a heading sorts ascending by that key, and pressing the current key reverses the direction.
A narrow screen's list uses rows with a small thumbnail and two lines of text. The name goes on the upper line and the modification date and size on the lower, and column headings are not shown. Sorting is chosen in the display menu.
While a normal Shelf's row lists locations in several Libraries, or a Shelf's search reads descendants, a "場所" (Location) column is added to a wide screen's list, and on a narrow screen's list the location is shown at the start of the second line (§3.6). The "場所" column does not sort.
On a wide screen, each column but the thumbnail's keeps a width of its own, and the space left over stays empty on the right, so the modification date stays next to the names however wide the listing is. A handle on the right edge of each heading changes the column's width by dragging or with the left and right arrow keys, and a double click on it returns the column to its initial width. The heading's context menu does the same without dragging: "幅を広げる" (Widen) and "幅を狭める" (Narrow) change the width by 40 px, and "初期幅に戻す" (Reset width) returns it to its initial width. The widths are saved per device in `localStorage` under `pxna.listColumns`, as an object from column to CSS px, and are shared by every list. When the listing is narrower than the columns, the name and the "場所" columns shrink first, down to nothing if need be, as the name column did before. The other columns keep their widths, so when their total is wider than the listing, as with both side panels open on the narrowest wide screen, the rows scroll sideways while the headings stay in place. The handle and the menu of a shrunk column start from the width it shows, which the handle tells assistive technology as its value. Narrowing stops at the column's minimum and does nothing to a column that shows no more than it, and widening a shrunk column, which has no room to grow, keeps its saved width, so "幅を広げる" is disabled for it.
A normal Shelf's direct listing in one Library, and the listing of a Shelf node, show no location, because the tree and the breadcrumb already name the place.
A list has no tiles, so the tile size operations (the menu's levels, wheel, and keys) are not shown. The thumbnail shape is applied to the rows' small thumbnails.
When switching between grid and list, as when moving between folders, the selection is cleared and the display returns to starting from the top of the listing.
The default sort order is the natural order of names, with folder-like Entries placed first.
Sorting can be chosen in the display menu, and the grid and list use the same order.
Separating and sorting are left to the server (`foldersFirst`, `sort`, `order`).
The web client's tree has the server narrow to only folder-like Entries (`foldersOnly`) and lists them.

If fetching a listing fails with the server's deadline expiry (`Timeout`), the client indicates that and shows an operation to reload, and does not reload automatically.
This is because an extraction that passed its deadline can give the same result when repeated ([design.md §11.1](../design.md#return-extraction-and-generation-deadline-expiry-as-504)).

### 3.3 Flipbook Playback

When starting flipbook playback, the client wants that video's sprite sheet.
It passes the same values as the tile's thumbnail for width, height, and shape (`resize`). This is because the server puts both into the cache with one generation only when the thumbnail and sprite sheet are requested under the same conditions ([Thumbnail Design §6.2](./thumbnail.md#62-generate-together)).
It divides the sprite sheet equally by the number of frames in the response, and switches the display position at a fixed interval.
When the thumbnail shape is whole display, each frame fits in a square preserving the aspect ratio.
Therefore, it finds the frames' aspect ratio from the dimensions of the sprite sheet it obtained, and shows one frame at a time in an element sized to fit within the tile's side.
When stopped, the display returns to the first frame.

The server also makes the sprite sheet at the time it generates the tile's thumbnail ([Thumbnail Design §6.2](./thumbnail.md#62-generate-together)).
Therefore, this request is returned from the cache and playback locations immediately.

### 3.4 Viewer

An archive always opens as a folder, from the tree, a listing, and a search alike, and the viewer opens from its images and videos as from a folder's; reading an archive as a book waits for a reader (§5.2 "Reading an Archive as a Book").

The image viewer first shows the server's display image, and if conditions allow, fetches the original image from the content API and swaps it in once it has been decoded.
When to fetch the original image is chosen in the display preferences.
With automatic swapping, it is fetched right after the display image is shown.
With swapping only on zoom, it is fetched only when zoomed in finer than the display image.
The defaults of the display preferences are automatic swapping on a wide screen and swapping only on zoom on a narrow screen.

At either timing, what is swapped in is limited to images whose `metadata.contentType` is a format the browser can display (JPEG, PNG, GIF, WebP, AVIF, BMP).
Fetching right after the display image is shown in automatic swapping is further limited to images of 30 MB or less.
Images over 30 MB are, even in automatic swapping, fetched when zoomed in finer than the display image.
No size limit is set on fetching at zoom because the user is requesting the fetch by the zoom operation.
Images in formats that cannot be displayed, and images that failed to decode, continue to be displayed and zoomed as the display image.

For the display image's width and height, when the original image is fetched right after the display image is shown, the screen size (CSS px) is requested as is, and otherwise the value multiplied by the pixel density is requested.
For an image swapped in immediately, the display image is a stopgap until the original image arrives, and does not need to be made at high resolution.
Other images keep the display image until zoomed, so it is matched to the number of the screen's pixels.
The server rounds up to size steps, so the client need not know the step values.

Zoom is done with the wheel, a touch pinch, or a double tap.
A double tap switches between the whole image and an enlarged view, and the enlarged view counts as zooming for the timing of fetching the original image.
While zoomed, dragging moves the display position.

In the viewer, left and right flicks or key operations move to the previous or next Entry of the current listing (including a Shelf's).
A downward swipe closes the viewer, the same as Esc: during full-screen display it ends only the full-screen display.
Flicks and the downward swipe are accepted only while the image is shown whole, so that they do not take over the drag of a zoomed image.
In the video viewer they are not accepted, so that they do not collide with the player's own controls.
The image area takes all touch gestures itself (`touch-action: none`, `overscroll-behavior: contain`), so the browser's pull-to-refresh and scrolling of the page do not start from it.
A flick is a horizontal movement of more than 50 CSS px within 300 ms, a downward swipe is a downward movement of more than 80 CSS px, and a double tap is two taps within 300 ms and 30 CSS px. A double tap at the whole view enlarges 2 times around the tapped point.
The order of previous and next follows the same sort as the listing.
When moving to an Entry on a page not yet read, that page is read.
The display images of one before and one after are requested in advance, so they are shown without waiting when moved to.
The shown image is wanted with the `interactive` request class and the ones before and after with `prefetch`, so the server starts the shown image first ([Image Socket Design §5](./image-socket.md#5-request-classes-and-order)).
The wants of images that are neither shown nor next to the shown image are dropped while loading. Besides the shown image and its neighbors, up to 6 more loaded display images are kept, the most recent first.
Moving to an image whose prefetch is still loading raises its want to `interactive`, so the server moves it ahead without starting it over.
The original images before and after are not requested in advance.
The targets of moving back and forth are the images and videos in the current listing, and Entries that are neither are skipped. Arrow keys pressed while focus is on the video player are left to the player.
When the destination is already known from back and forth movement, the filmstrip, or undo in rate mode, the viewer opens it at that position without waiting for the listing to be searched again, so neither "読み込み中…" (Loading…) nor a rebuilt filmstrip appears between Entries.
Opening the viewer pushes onto the URL history, and moving back and forth and closing do not.
The browser's back operation also closes the viewer, and even when a URL is opened directly with the viewer open, the same image appears. In folder view and in a Shelf outside the timeline Layout, the position of that Entry is found by asking the server with `locate` (§3.5), so an Entry on any page can be opened.

The viewer has three display modes, chosen with a switch of three choices in the header, on a narrow screen in the "その他" (More) menu: "標準" (Standard), "横連続" (Gallery), and "1 枚" (Focus). Standard is the viewer as described in the rest of this section.
The mode is saved per device in the browser's `localStorage` under `pxna.viewerMode` each time it is changed, and is restored the next time the viewer opens. When nothing is saved, or the value cannot be read, the viewer opens in standard mode.

Focus mode shows the same single image or video as standard mode with wider margins around it, and shows a position meter in place of the filmstrip. Zoom, the swap to the original image, the slideshow, rate mode, and video playback work as in standard mode.

Gallery mode lays out the images and videos of the current listing horizontally in the same order as the listing, with their own aspect ratios and the same height, and shows a position meter in place of the filmstrip. Entries that are neither images nor videos take no space.
The height is 75% of the display area's height, and the items are centered vertically, so that the neighbors of the open Entry stay on screen with margins around them. An extremely wide item is limited to 90% of the display area's width and fits inside that box preserving its aspect ratio.
Items are `fit` thumbnails requested at the longer side of the window at opening times the pixel density, under the same rules as the listing (§4), and the server's largest thumbnail size step limits their resolution. Display images and original images are not requested in this mode. An item takes its aspect ratio from the loaded thumbnail, and until then it is laid out as a square.
When sizes change, the open Entry stays at the center until the user scrolls. After the user scrolls, the position at the center of the display area stays in place instead.
Only a window of 250 positions on each side of the viewed place is laid out. It moves along when the display area comes within 50 positions of an end of the window, and when a move lands outside it. Scrolling has no scrollbar, so a position far away is reached with the position meter.
The wheel and the arrow keys scroll horizontally and move to the previous or next image or video respectively. When scrolling stops for 150 ms, the viewable item nearest the center becomes the open Entry, and the URL's `view` is replaced without pushing onto history. If the center is at an unread position, this waits until its page arrives.
Clicking an item brings it to the center and opens it, and double-clicking opens it in focus mode. A video shows its thumbnail with a mark, and flipbook playback runs while the mouse is over it (§3.3), so scrolling does not start a transcode.
Gallery mode has no zoom, slideshow, or rate mode. Switching to it stops a running slideshow and rate mode, and pressing `r` moves to focus mode and enters rate mode. Download, delete, full-screen display, and the close operations stay as in standard mode.
On a narrow screen, gallery mode lays out the items vertically instead, each as wide as the display area and as tall as its aspect ratio makes it, and a vertical swipe scrolls it; the item nearest the center becomes the open Entry as the wheel's scrolling does, a tap opens the item in focus mode, and the position meter runs along the right edge.

The position meter is a row of up to 48 thin bars at the bottom edge, or a column of them along the right edge in the vertical gallery of a narrow screen, which represent proportions of the current listing rather than one Entry each. The timeline Layout has no overall count, so it represents the range read. The bars grow near the open Entry's position, and clicking a bar moves to the image or video nearest that position, reading pages outward from it on both sides. At equal distances, the one after the position wins. Tab stops only at the open position's bar.

The filmstrip is at the bottom edge of the viewer in standard mode.
On a narrow screen, the side of a position is 40 CSS px whatever the filmstrip size, so that the strip takes little of the image's height, and a horizontal swipe on it scrolls it.
The filmstrip assigns the same width to every Entry of the current listing (including a Shelf's), and lays them out horizontally in the same order as the listing.
The side of one position is chosen from 5 levels by the display preferences' filmstrip size: 40, 48, 56, 72, and 96 CSS px, and the section is 8 CSS px taller than the side. The default is level 3 (56 CSS px).
Changing the level measures the positions again and scrolls until the open Entry is at the center again.
At image and video positions it shows thumbnails, highlights the open Entry, and moves to the clicked Entry.
At the positions of other Entries it shows a faint icon indicating the kind and does not accept clicks.
While the open Entry is being searched for, the filmstrip stays at the previous position instead of being rebuilt.
The overall width is decided from `totalCount`, and only the pages of the range that became visible by scrolling horizontally are read (§3.5).
When the open image changes, it scrolls until that position comes to the center.
Thumbnails use the crop shape and are wanted under the same rules as the listing (§4), at the side times the pixel density, so changing the level changes the requested size.
Tab stops only at the open position, and distant positions are moved to by clicking.

The viewer has its own settings panel, a popover opened from a button with the sliders icon in the header and drawn inside the outer frame element of `Modal`.
It holds the settings that only the viewer uses: the filmstrip size, in wide-screen standard mode only, and the swapping to the original image, for images outside gallery mode only.
The button is shown only when the panel would have a control: in wide-screen standard mode for an image or a video, in focus mode and on a narrow screen for an image. A video in focus mode or on a narrow screen, and every Entry in gallery mode, have neither setting, so they have no button.
On a narrow screen the button is next to the "その他" (More) menu, and on a wide screen it is with the other header buttons.
While the panel is open, the viewer's moving back and forth and closing with Esc are not accepted, so Esc closes only the panel and the slider's arrow keys change only the slider. The panel's Tab is left to the popover's own focus scope, and `Modal` does not move the focus ([Radix's nested layers](../knowledge/radix-nested-layer-events.md)).

The image viewer has a slideshow and full-screen display through the Fullscreen API.
The slideshow advances to the next image 5 seconds after the display image appears, and stops at the last image.
When moving back or forth midway, the 5 seconds are counted again from the image moved to.
Even for an image whose display image could not be read, it advances to the next once 5 seconds have passed since the failure was known.
The slideshow's automatic movement stops at videos as well as images. When it arrives at a video it starts playback automatically, does not advance in 5 seconds, and advances to the next after playing to the end. When it becomes known that playback is impossible, such as when the video's information cannot be read, it advances without stopping. It stops after the last video finishes playing. A slideshow can be started only from an image, and even while it is at a video, the operation to stop the slideshow is shown.
The image and video viewer has rate mode, used to record ratings.
It is entered with the header button or `r`, and exited by pressing again. While in it, ← records bad and moves to the next Entry, → records good and moves to the next Entry, and ↓ records unrated (`none`) and moves to the next Entry. Rating and moving are done in one key operation, and it moves without waiting for the record to complete.
↑ undoes the last of these operations: it returns to the Entry that was rated and writes back the rating it had before. Undo goes back one operation at a time, newest first, and the history is kept only while the viewer is open. The rating before an operation is taken from the cache, or read from the server before the record is sent. If that read fails, the record is still sent, and undoing that operation fails with a toast. Records to the same Entry are sent in order, so an undo does not overtake the record it undoes.
During rate mode, four buttons laid out in a cross like the arrow keys are shown at the bottom right of the display area, and do the same as the keys. For a video they are raised above the player's controls.
The next Entry stops at videos as well as images. At the last Entry it does not move and only records the rating.
The open Entry's rating is shown beside the name. For an Entry that is not rated, a guide to the keys is shown. A saved rating is also shown when reopened.
It is not used at the same time as the slideshow, and starting one stops the other. When saving a rating fails, a toast notifies.
While a confirmation dialog and the "その他" (More) menu are open, key operations are not accepted.
On a narrow screen, rate mode is entered and left from the "その他" (More) menu and is operated with the four buttons, which are large enough for a thumb ([Web UI Design §6.1](./web-ui.md#61-target-sizes)).
Full-screen display targets the whole viewer, and in browsers that cannot use the Fullscreen API, the entrance is not shown.
Esc during full-screen display ends only the full-screen display, and does not close the viewer.
Closing the viewer also ends full-screen display.
On narrow screens, these two are placed in the "その他" (More) menu.

Downloading and deleting the open image can also be done from the viewer's buttons, which a narrow screen puts in the "その他" (More) menu (§3.7).
The viewer's "情報" (Info) button opens the info sheet of the open Entry over the viewer on every screen width (§3.8).
Delete goes through the same confirmation dialog as the listing before being sent, and the slideshow is stopped at the moment the dialog is shown.
The result of deletion is shown in the activity (§3.7), which stays after the viewer closes.
The viewer is modal, so the key operations of §3.7 do not work inside the viewer.
While a confirmation dialog, the "その他" (More) menu, and the viewer settings panel are open, moving back and forth and the key operation of closing the viewer with Esc are also not accepted.
After deletion completes, it moves to the next image, or the previous image if there is no next, or closes the viewer if neither exists.
While the next range is being loaded, delete cannot be chosen. While preparing and during the delete confirmation, the slideshow cannot be started. When the slideshow is stopped, automatic movement in the middle of loading is also canceled.
The destination is decided from the current listing before the confirmation dialog is shown. After deletion the listing is reread and positions shift, so it is held by relative path, not by position.

The video viewer receives media info from the server and judges whether it is a codec it can play.
The web client judges with `HTMLMediaElement.canPlayType`.
If it can play, it plays the content API directly, and if not, it creates a transcode session and plays HLS.
For browsers on the web client that cannot play HLS, hls.js is used.
When closing the viewer, it requests the end of the transcode session ([Video Playback Design §5.1](./video.md#51-transcode-sessions)).

### 3.5 Loading Listings

Folder view and every Shelf are read through one paged listing store: folder view with `listEntries` over one location, and a Shelf with `listEntries` over a Scope built from its locations, exclusion patterns, type, and search ([Listing and Search Design §3](./listing.md#3-sorting-and-filtering)), by `offset` in the grid and the list and by cursor in the timeline Layout (§3.10).
The rest of this section describes the grid and the list; the timeline Layout reads by cursor as §3.10 describes.
The web client's listing finds the overall number of rows from the first page's `totalCount`, and reserves that height in advance.
The position and length of the scrollbar correspond to the whole listing, not to what has been loaded.
Therefore, even if you jump to the end with the scrollbar, it can be displayed by reading only the page at that position.

Pages are requested 200 items at a time, by `offset`.
What is requested is only the pages containing the visible rows and the rows in the prefetch margin of one screen in the direction of scrolling.
At the position of pages not yet read, only the tile's frame is shown.
Requests for pages that have left the screen and also left the prefetch margin are canceled.

A page's response carries the snapshot's id ([Listing and Search Design §4.2](./listing.md#42-extracting-a-page)).
When a page arrives whose id differs from the pages already loaded, the listing is regarded as changed, the other pages are discarded, and the pages in the visible range are read again.
At this time the scroll position is kept, and the overall height changes by the amount `totalCount` changed.

When the client needs the position of an Entry whose page it has not read, it asks the server with `locate` in place of `offset` ([Listing and Search Design §4.5](./listing.md#45-locating-an-entry)). This is the case for the Entry named by the viewer's `view` when a URL is opened directly in folder view or a Shelf, and for the Entry that "Show in folder" names with `reveal`.
The client sends the Entry's path relative to the listed folder in folder view, and in a Shelf its Library id and Library-relative path ([Listing and Search Design §4.5](./listing.md#45-locating-an-entry)). A viewer URL's `view` and the Entry paths the client holds include the folder or the Library, so the client converts them first.
The page it receives is kept as the page at its `offset`, so the grid and the viewer use it without another request, and the Entry's position is that offset plus its place in the page. The snapshot's id is compared as for any page.
An answer of `NotFound` means the Entry is not in the listing under its present sort and filters, so the viewer shows "Not found." and "Show in folder" reports that the Entry was not found. The timeline Layout does not use `locate` and reads the range around the Entry (§3.10).

When sorting or a Shelf's conditions are changed, the display returns to starting from the top of the listing.
The selection is held by Entry path. When a range selection (Shift-click and arrow keys, Ctrl or ⌘ plus A) spans pages not yet read, those pages are read first and the selection is made after reading finishes.
While loading, progress is shown, and it is canceled when the snapshot's id changes.
This is so that the selected count and the total size count all the Entries in the range.
A selection holds the Entry's path, and the size, the kind (file or folder), and the changeability at the time of selection. The total size can be counted regardless of whether it remains on a loaded page. The kind and changeability are held so that deletion and the like can decide the request's destination and the menu's state regardless of whether it remains on a loaded page.
When the snapshot's id changes and when the sort is changed, the selection is left as paths and only the start of the range is discarded. This is because positions change.
The selection is cleared when moving between folders, when switching between grid and list (§3.2), when a Shelf's conditions change (§3.6), and when the web client finishes changing Entries (§3.7).
When the web client itself performs a mutating operation, at the point it finishes (for an Operation, at the point it completes), that Library's listing and tree are reread. The displayed range is switched to the new snapshot while still showing the old contents.
The server also discards snapshots at the same point ([Listing and Search Design §4.3](./listing.md#43-freshness)), so the reread listing reflects the change.

The web client's tree displays from the first page of the expanded level, and additionally reads the pages needed for the visible range and expansion operations.
The rows it draws are limited to the visible range and the prefetch margin, and not all items are put in the DOM.
When a deep path whose position is unknown is explicitly opened, pages needed to display the ancestors are searched in order until found.
Unconfirmed nodes are displayed as expandable. Confirming whether there are children follows the rule of §5.1.

### 3.6 Shelves and Search

A Shelf is opened from the list of Shelves in the Shelf tab, and its listing takes the place of a folder's: in the grid or the list for a normal Shelf, and in the timeline Layout for a timeline Shelf (§3.10).
Its Shelf type, locations, exclusion patterns, Shelf filter, and display values are read from the daemon ([design.md §6.5](../design.md#65-shelves-and-folder-settings)), so the URL `/shelves/{id}` carries only `node`, `view`, `month` in the timeline Layout, and the queries of a search.

The row of every Shelf expands under it, whether or not it is open: a timeline Shelf to its years and months (§3.10), and a normal Shelf to its locations, each shown by its Library name and Library-relative path, which expand to the folders and archives under them as the Library tree does (§3.5). Several Shelves can be expanded at once, opening a Shelf expands it, and which Shelves are expanded is saved per device in `localStorage` under `pxna.expandedShelves` as an array of ids; an id that no longer names a Shelf is ignored. An exclusion pattern and what it excludes are not in this tree, which leaves them out itself, since the listing of a folder's direct children does not take exclusion patterns ([API Design §3.3](./api.md#33-scope-and-filter)). The check of whether a folder has children ([API Design §6.4](./api.md#64-child-probe)) does not take them either, so a folder whose only child folder an exclusion pattern matches is shown as expandable and opens to nothing. A location under another location of the same Library is shown only under that one, and a location that an exclusion pattern matches, or that is under a folder it excludes, is not shown.
A Shelf that is not open shows its tree or months for looking and moving: pressing a node opens that Shelf at the node, and pressing a month opens it at that month. Its context menu, drag and drop, and the operations that change Entries are shown only for the open Shelf.
Pressing a normal Shelf's row lists the direct children of every location, and pressing a timeline Shelf's row lists its timeline. Pressing a normal Shelf node lists the direct children of that node: the node is the only location, and the exclusion patterns and the Shelf filter are the Shelf's. A search in a Shelf reads descendants and, in a normal Shelf, takes whether it reads the insides of archives from the search bar.
The node is put in `node` as the Library id followed by the Library-relative path with the leading `/` removed, and opening one pushes onto history. A node that no longer names a folder or archive is listed as a missing location.
In a normal Shelf, opening a folder or an archive in the listing moves to it as a Shelf node.

The conditions panel lines up, from the top, three groups.
The first is "種別" (Type), which holds "通常" (Normal) and "タイムライン" (Timeline).
The second is "対象" (Target), which holds the locations and the exclusion patterns under "除外パターン" (Exclusion patterns).
The third is "絞り込み" (Narrowing), which holds the kinds first, as the condition used most, then the rating choice (すべて (All), 良い (Good), 悪い (Bad), 未評価 (Unrated)), then the tags.
Each of these three puts its label on a line of its own, as the locations and the exclusion patterns do, so that a narrow panel does not separate a label from its choices. The kinds and the rating wrap their choices below the label. The tags are one button below the label that shows the chosen words as the search bar's buttons do (§3.6) and opens the words the user has created in the same popover as the search bar's, so the field stays one line however many words there are; while the user has created no word, the field says so instead.
The panel has no choice of descendants or archives and no field for name terms: a normal Shelf's listing without a search always shows direct children, a timeline Shelf always reads descendants and the insides of archives, and a name is searched in the search bar and never saved. A normal Shelf's search reads descendants and takes the archive choice from the bar.
The locations are a list whose items have × and whose "追加…" (Add…) opens a popover with the tree of every Library, where each folder and archive has a checkbox, so they can be in several Libraries. When no location is checked, the locations are the roots of every Library, and saving the Shelf writes those roots as its locations.
The exclusion patterns are a list of glob strings, each with × and an editor, and a field adds one. They are matched as [Listing and Search Design §5.3](./listing.md#53-listing-several-locations) describes, without regard to case, against Library-relative paths; a pattern whose first segment is a Library name applies only to that Library, and one starting with `**/` applies to every Library even when a folder has the same name as a Library. A new Shelf starts with the six default patterns of [design.md §6.5](../design.md#65-shelves-and-folder-settings), and a Shelf saved before this change has no patterns.
A timeline Shelf offers only images and videos among the kinds, so choosing "タイムライン" keeps only those of the chosen kinds, or names both when none of them is chosen. Changing the type also removes from the URL what the chosen type does not use: choosing "タイムライン" removes `node`, and choosing "通常" removes `month` and keeps `node`. When it removes one, it keeps the search and removes `view` too.
The panel is separated from the list of Shelves by a handle that changes its height, by dragging or with the up and down arrow keys, and folds into its heading. Its height and whether it is folded are saved per device in `localStorage`, as the widths are (§3.1).
The Layout, the sort, the tile size, and the thumbnail shape are in the display menu (§3.9).

"Shelf に追加…" (Add to Shelf…) in the context menu of a folder or archive, in the Library tree or the listing, adds it as a location of a Shelf chosen from a list, whose last item, "新しい Shelf…" (New Shelf…), creates a Shelf with that location.

A change in the conditions panel applies to the listing at once and shows "保存" (Save) and "元に戻す" (Revert) in the panel; "保存" replaces the Shelf whole.
Moving between the nodes of the Shelf keeps the changes, and leaving the Shelf without saving, for another Shelf, the Library tab, or another URL, asks whether to discard them.
The button that creates a Shelf asks for a name and a Shelf type in a dialog, creates the Shelf, and opens it with the conditions panel unfolded. A normal Shelf starts with the roots of every Library, their default exclusion patterns, and no descendants, so its first listing reads only the Libraries' direct children. A timeline Shelf starts as the default Shelf does, with the roots of every Library, their default exclusion patterns, their descendants, the insides of archives, and images and videos. "新しい Shelf…" uses the same dialog and puts its folder as the only location.
A Shelf is renamed and deleted from its context menu in the list of Shelves, and reordered by dragging it in the list or by "上へ移動" (Move up) and "下へ移動" (Move down) in the same menu. The first Shelf has no "上へ移動" and the last no "下へ移動".

The toolbar's search button, and `/` pressed outside input fields and dialogs on a wide screen, open the search bar above the listing of folder view or of a Shelf and focus its field for name terms. Where there is no listing to search, as in the Shelf tab with no Shelf, the button is disabled.
The bar holds the field for name terms and, in this order, the kinds, the rating, the tag words, and, in folder view, "サブフォルダを含めない" (Do not include subfolders) and "アーカイブの中も探す" (Also look inside archives), and, in a normal Shelf, "アーカイブの中も探す" alone. A timeline Shelf's bar has neither, because its Scope always reads descendants and the insides of archives. The "×" at its right end closes it and clears the search.
On a wide screen, the conditions other than the name terms are buttons after the field: "種類" (Kinds), "評価" (Rating), "タグ" (Tags), and "範囲" (Scope), which holds the two choices of the Scope. Each button shows its condition's value, such as "すべて" (All), "指定なし" (Any), "標準" (Default), or the chosen values, with the first two and the number of the others when there are more, and is filled while its condition is in effect, so what narrows or widens the listing is seen without opening it. A button opens its choices in a popover, one choice per line; the tags' popover has a field that shows only the words containing what is typed, ignoring case, and the popovers of the tags and the kinds end with "選択を解除" (Clear) while any is chosen.
When the listing is too narrow for one line, the field and the buttons wrap a whole button at a time, and the "×" stays at the right end of the first line.
In folder view, a search lists from the current folder: it is the only location, its descendants are read unless "サブフォルダを含めない" is on, the insides of archives are read when "アーカイブの中も探す" is on, and the bar's conditions are the Filter.
The insides of archives are read only along with the descendants, so while "サブフォルダを含めない" is on, "アーカイブの中も探す" is disabled and shown unchecked, and the listing does not read the insides of archives. Its value stays in the URL (`archives=1` with `flat=1` is a valid URL), so turning "サブフォルダを含めない" off brings it back.
In a Shelf, a search narrows what the Shelf's row or the open node lists: the locations and exclusion patterns stay the Shelf's, a normal Shelf's search reads descendants, and the Filter joins the Shelf filter and the search's so that both hold, with the search's name terms, the tag words of both, and the kinds that both allow. A timeline Shelf's search always reads descendants and the insides of archives; a normal Shelf's search reads the insides of archives when "アーカイブの中も探す" is on. The bar does not offer a choice that the Shelf filter already decides against: no rating choice when the Shelf has one, and only the Shelf's kinds when it names kinds. A rating, or a kind that the Shelf does not name, in the URL of such a Shelf is ignored, so a hand-written URL cannot widen what the Shelf lists.
Until the bar has a name term, a rating, a tag, or a kind, the listing is the folder's or the Shelf's as it is, whatever "サブフォルダを含めない" and "アーカイブの中も探す" are.
A normal Shelf's "アーカイブの中も探す" starts off, is kept in the draft of the search, not in the Shelf: it is put in the URL as `archives=1` and is gone from the URL when the search closes.

A search is put in the query of the URL of the folder or the Shelf.

| Query | Meaning |
| --- | --- |
| `q` | The name terms |
| `rating` | Filtering by rating. `good`, `bad`, `none` (unrated) |
| `tag` | Filtering by tag, repeated for each word. Entries with all the words match |
| `kind` | A kind, repeated for each: `folder`, `archive`, `image`, `video`, `other`. If omitted, the default of [Listing and Search Design §5](./listing.md#5-name-search) |
| `flat=1` | In folder view, do not read the descendants of the current folder |
| `archives=1` | In folder view or a normal Shelf, also read the insides of archives found under the current folder or the Shelf's locations |

Entered terms are shown on screen immediately and are put in the URL when they stop for 300 ms, and the other conditions are put in the URL immediately. Changing a search replaces the URL without pushing onto history.
Terms that are only whitespace are treated as no terms. Queries that the place's URL does not use are ignored: `flat` in a Shelf's URL, `archives` in a timeline Shelf's URL, and the queries of the earlier forms of search, such as `start`, `lib`, `layout`, and `deep`.
Moving to another folder, Shelf node, or Shelf, and switching the tab, close the bar and clear the search. Reload and the browser's back operation open the bar again with the search of the URL. The bar is open while the URL has any of the queries, even when the values are all dropped, so clearing the last condition does not close it; a bar opened with nothing entered has no query to restore, so a reload closes it.
"このフォルダ内を検索" (Search in this folder) in the context menu of a tree folder or of empty space in the listing opens that folder in folder view with the search bar open; from the folder already open, it starts from an empty bar. The request belongs to that move: when the move does not happen, as when the question of discarding a Shelf's changes is answered with "編集を続ける", or ends in another place, a later visit to the folder does not open the bar, and choosing the item again asks anew.
In a Shelf, `/` focuses the field for name terms of the bar, opening it if it is closed. Rate mode (§3.4) can be used in a Shelf's viewer, which allows narrowing to "未評価" (Unrated) and rating one after another.

While a normal Shelf's row has locations in several Libraries, or a Shelf's search reads descendants, each Entry's parent folder is shown below the tile's name, in the "場所" (Location) column of a wide screen's list, and at the start of the second line of a narrow screen's list.
A normal Shelf's direct listing in one Library and the listing of a Shelf node show no location, because the tree and the breadcrumb already name the place.
When the listing has one location, as folder view, a Shelf node, and a normal Shelf of one location have, it is a path relative to the location, and an Entry directly under the location is shown as "."; otherwise it is the Library name followed by the Library-relative path of the parent folder.
Opening a folder from a search in folder view moves to it in folder view. Opening an archive moves into it, as in folder view (§3.4).
Opening an image or video opens a viewer that moves back and forth among the Entries of the listing.

Delete, download, move, copy, rename, and "Show in folder" can be done in a Shelf, on a wide screen with cut and copy and on a narrow one with "移動…" and "コピー…" (§3.7). Changeability is decided per Entry from the `readonly` of its Library and of the Entry, and an operation is not offered when any selected Entry cannot be changed (§3.7). A selection spanning Libraries is deleted with one request per Library, and cut and copy keep the Entries grouped by Library.
While a normal Shelf's node is open, that node is the current folder: new folder, paste, and upload go into it as in folder view. Dropping Entries on a node of a normal Shelf's tree or on a folder tile moves or copies them into it as in folder view (§3.7). An Entry put there that the Shelf's conditions do not keep is not listed.
The Shelf's row and a timeline Shelf have no current folder, so new folder, paste, and upload are not shown there.
The context menu of a node in a normal Shelf's tree offers what the menu of a Library tree folder offers, with "Show in folder": new folder, paste, "このフォルダ内を検索", "Shelf に追加…", and, except at a Library's root, rename and delete. "Show in folder" on a node opens its parent folder in folder view and selects the node, or opens the Library's root for a node that is the root. A location of the tree is judged by its Library for the whole tree under it, and by its own folder and its kind for its row: a location in a read-only Library or in a read-only folder refuses drops and shows the four items that change a folder disabled (Rename and Delete are not in the menu at a Library's root), and a location that is an archive refuses drops and shows "New folder" and "Paste" disabled, as the Library tree's menu does for an archive, while its rename and delete act on the archive file.
Entries of a normal Shelf's listing are dragged as in folder view (§3.7), from a selection within one Library onto a node or a folder tile of that Library, and a selection that spans Libraries is moved with cut and paste instead. The Entries of a timeline Shelf are not dragged, since it has no tree and no folder tile to drop on.
Files dropped from the OS go into the open node when they land on the listing, and into that folder when they land on a folder tile of the listing, as in folder view; the Shelf's row takes none.
Renaming, moving, or deleting the open node, or a folder above it, does not change `node`: the Shelf lists a path that names no folder as a missing location, and the tree under the row is read again with the Library ([§5.1](#shelves-allow-operations-up-to-renaming-and-putting-entries-in-an-open-node)).
A search in folder view keeps the current folder, so its operations are those of folder view.
The info panel shows the Library name in addition to the Library-relative path.
"Show in folder" opens the selected Entry's parent folder in folder view, selects that Entry, and scrolls to the display position; for an Entry inside an archive, it opens the folder inside that archive.
When the web client finishes changing Entries, the Shelves that list a changed Library and their trees are reread.

On narrow screens, the conditions panel is at the bottom of the left drawer, below the list of Shelves, and the button that creates a Shelf is with the Shelves in the drawer. The header's search button shows the field for name terms in a row below the header, and the other conditions of the search are in a sheet opened from that row, whose button shows the number of the other conditions that narrow the listing: the rating, each tag word, the kinds together, and "サブフォルダを含めない" while the search has a name term, a rating, a tag, or a kind, since alone it lists the folder as it is; "アーカイブの中も探す" widens the listing and is not counted. Renaming, deleting, and reordering Shelves, "Shelf に追加…", and putting Entries in a node are done from the context menus that a long press opens; a narrow screen does not drag, so it reorders Shelves with "上へ移動" (Move up) and "下へ移動" (Move down), and puts Entries in an open node with "移動…" and "コピー…", whose dialog starts at that node (§3.1, §3.7). The exclusion patterns are edited in the panel, and a normal Shelf's search offers "アーカイブの中も探す" in its search conditions.
When any condition of a Shelf or a search changes, the selection is cleared. This is so that Entries that became invisible do not remain in the status bar's count and total size.
Opening a Shelf pushes onto history, so the browser's back operation can return to the screen before it.

A rating or tags list the images and videos under the locations that satisfy them, combined with the name terms, the kinds, and the Scope ([Rating and Tag Design §7.1](./rating-tags.md#71-filtering-listings)).
A filtered listing is not reread when a rating or tag is given. The re-given result is reflected the next time the listing is opened and when the server returns a different identifier.

The first page of a recursive Shelf or search does not return until the server's query of the name index, or its walk, finishes ([Listing and Search Design §5.2](./listing.md#52-answering-recursive-listings-with-conditions)).
In the meantime it indicates that the listing is being read, and the request is canceled when a condition is changed or the listing is left.
The server stops the work when all requests waiting for it have been cut ([Listing and Search Design §4.1](./listing.md#41-the-unit-that-is-built)).
When the response names locations walked because the name index did not answer, "索引を作成中のため、結果が不完全な場合があります。" (The index is being built, so the results may be incomplete.) is displayed above the results.
When it names locations cut off, it indicates that the result is partial and urges moving those locations down.
When it names missing locations, it lists them above the results and, in a Shelf, leads to editing it in the conditions panel ([Listing and Search Design §5.3](./listing.md#53-listing-several-locations)).
A listing that does not read the insides of archives does not look inside the archives under its locations; "アーカイブの中も探す" does, and a location that is an archive is always read inside.

Reload and the browser's back operation can return to the same Shelf, Shelf node, and search.

### 3.7 Entry Operations

Entry operations are done on every screen width: a wide screen reaches them with the pointer and the keyboard, and a narrow screen by touch, through the selection mode and its bar, the long press, and the dialogs below (§3.1).
A dialog or a confirmation stays open when the screen width changes, and requests already sent continue.
The entrances to operations are the context menu of tiles, list rows, tree items, and empty space in the listing, the toolbar, and key operations, and on a narrow screen the bar of the selection mode, with the context menu opened by a long press.
In `readonly` Libraries and inside archives, changing operations are made unselectable in the menu and toolbar ([design.md §8.6](../design.md#86-archives-and-readonly)).
Whether something can be changed is judged from the logical OR of the Library's `readonly` and the target Entry's `metadata.readonly`. For the destination of a new folder, it uses the metadata of the current folder read with `view=folder`. While the metadata is being fetched and on failure, creating at the destination is made unselectable. If the server returns 403 for reasons such as the fetched value being stale, a toast notifies.

| Operation | Key operation | Request sent |
| --- | --- | --- |
| New folder | ⌥⇧N | Create a folder |
| Rename | F2 | A move into the same folder |
| Delete | ⌘⌫, Delete | Move files and folders to the trash |
| Cut, copy, paste | ⌘X, ⌘C, ⌘V | move, copy |
| Upload | None | A one-shot write or an upload session |
| Download | None | The content API |

⌘ is read as Ctrl except on macOS, and ⌥ as Alt except on macOS.
The new-folder key is not ⌘⇧N because that is the key Chrome and Edge reserve to open an incognito window, and a web page cannot cancel it.

Rename and new folder are done in a modal dialog for entering a name. The dialog shows the target's Library-relative path for rename and the Library-relative path of the destination folder for a new folder, and places focus in the name input field. For renaming a file, it starts with the part up to the extension selected. Enter or "変更する" (Rename) / "作成する" (Create) sends the request, and Esc or "取り消す" (Cancel) closes it. When the name is empty, contains `/`, is `.` or `..`, or is unchanged in a rename, the send button cannot be pressed, and the text below the input field says why, except for a name that is still empty or unchanged in a rename ([Web UI Design §5](./web-ui.md#5-errors-and-notifications)). When the daemon rejects the name, because an Entry of the same name exists or the name is invalid, the reason is shown below the input field; other failures, such as a destination that cannot be changed, are shown in a toast. Either way the dialog stays open and the input can be corrected. After creating, the listing is reread, and the created folder appears at its position in the order.
The dialog can be opened wherever the target is in the listing, so even if the target is outside the virtualization's rendered range, no scrolling or position search is done.
When a new folder, rename, or delete succeeds, the selection is cleared.
For a folder in the tree, new folder (created inside that folder), rename, and delete can be done from the menu, and the first two open the same dialog. Library root items do not show rename and delete.
Key operations are not made to work inside input fields and dialogs (including confirmation dialogs). Some environments change the character when ⌥ is pressed, so the new-folder key is judged by the physical position of the pressed key (`KeyN`).
Delete is confirmed with a dialog that shows the number of targets and that they move to the trash, and then sent.
A deletion that includes folders states in the dialog that the contents move to the trash along with them, and is sent with `recursive=true`.
A selection mixing files and folders is sent as one request per Library, which names each target with its `view` ([design.md §8.1](../design.md#81-namespaces)).
The trash of each Library is opened from the Library's menu. It lists the Entries in the trash, restores a chosen Entry to its original path, and empties the trash. The trash is not shown in the tree, the listing, or any Shelf. Restoring and emptying are confirmed in a dialog, and become Operations when they can take long.

Cut and copy remember the selected Entries' Library and path in a clipboard inside the web client.
The OS clipboard is not used.
Paste targets the current folder or the folder that was right-clicked.
Cut cannot be chosen for a selection that includes read-only items. Copy can be chosen even for read-only ones.
Cut Entries are shown faintly until the paste request is accepted, and assistive technology is told that they are cut ([Web UI Design §3.4](./web-ui.md#34-other-states)). A selection of files and folders is one request, so an accepted request removes all of its items from the clipboard, and a request rejected immediately keeps them all. The result of a paste, its failures, skips, and cancellations included, is shown in the activity whether it finished before the response or ran as an Operation, and the items to retry are chosen again.
Pasting across Libraries is also possible, and the move in that case runs in the background ([design.md §8.2](../design.md#82-determining-sync-and-async)).

Dragging selected Entries and dropping them on a tree folder or a folder tile moves them, and dropping while holding ⌥ (Alt) copies them.
Archives and `readonly` Libraries do not become drop targets. A drag that includes read-only items allows only copying with ⌥ (Alt) pressed. A drag is of one Library's Entries and drops on a folder of that Library; in a Shelf too, a selection spanning Libraries does not start a drag (§3.6).
During a drag, the listing scrolls at its top and bottom edges, and staying for 1 second over a closed folder in the tree opens that folder. The tree holds names only, so the details of the folder under the pointer are asked for during a drag, and the drop is refused until they say that it can be changed.

A narrow screen moves and copies through "移動…" (Move…) and "コピー…" (Copy…) in the context menu and the selection bar, which open a dialog for choosing the destination, and offers neither the clipboard nor drag and drop.
The dialog walks the Libraries and their folders as the tree does, starting at the folder that holds the first source, and "ここに移動" (Move here) or "ここにコピー" (Copy here) sends the request to the folder it shows, after the same check of names as a paste.
It does not offer as the destination an archive, a `readonly` Library, a source, or a folder under a source that is moved; the same part chooses locations in the conditions panel (§3.6).

Uploads are done by dropping files or folders from the OS onto the listing or a folder tile, or from the toolbar's file or folder selection; a narrow screen has "アップロード" (Upload) in the menu of the current folder, which picks files with the browser's file selection.
Files of 32 MiB or less use a one-shot write, and larger files use an upload session sending 16 MiB at a time ([design.md §8.7](../design.md#87-uploads)).
For a folder, the folder is first created at the destination, and then the files inside are sent.
At most 2 files are sent at the same time.

Download targets only one file, and opens the content API's URL as a link with the `download` attribute.
It is same-origin, so the session cookie is attached as is.

For paste, drop, and upload, before sending, it checks whether an Entry with the same name exists directly under the destination.
If the number of Entries to send is 50 or fewer, it requests the destination's listing with `query` for each name, and treats it as a conflict if there is an Entry whose name matches exactly.
If it exceeds 50, it reads the whole destination listing and compares.
Hidden items are also matched, and identical names among the Entries to send are also treated as conflicts. If matching the destination fails, nothing is sent.
If there are conflicts, it shows the number and names of the conflicts and asks only once among "置き換える" (Replace), "両方残す" (Keep both), "スキップ" (Skip), and "中止" (Abort).
The chosen policy (`overwrite`, `rename`, `skip`) is applied to all Entries when sending.
When the copy destination includes the source itself, only "両方残す" and "中止" are shown, and it is duplicated under another name. The original item is not overwritten. A move to the same location, and a move or copy to under the source folder itself, are rejected before sending.
If there are no conflicts, it is sent with the default `fail`.
A conflict that arose between the check and the send is reported as a failure by `fail`.

The result of a paste, a drop, an upload, and a deletion is shown in the activity, whether it finished before the response or continues as an Operation, and is never notified by a toast; a name dialog keeps its own errors, and other notices stay toasts (§5.1 "Report the Results of Operations and Uploads Only in the Activity").
The activity button at the end of the toolbar is shown while the activity has an item. It shows the number of unread items, turns while an item runs, and is marked in `destructive` while a finished item has failures; pressing it opens the activity sheet, from the right edge on a wide screen and from the bottom on a narrow one.
The activity sheet lists running and finished Operations and uploads, and the results of pastes, drops, and deletions that finished before the response or were rejected. A running item shows its progress and the cancel operation, and a finished one, whether an Operation, an upload, or a result of a request, shows the skipped count and the failed Entries and their reasons.
The state of running Operations is requested every second to advance it.
Starting an operation does not open the sheet, so the listing stays in view; the button appears or changes instead.
Items in the activity have a read state. When the sheet is opened, the items lined up at that time become read and are shown faintly. The number on the button counts only unread items, and is not shown when it is 0. Finished items can be removed from the list with the item's ×. Operations and uploads in progress are not made faint even when read, and cannot be removed until they finish. Read state and removal are kept only while the page is open, and on reload, the Operations reread from the server line up anew.

After reload, Operations are reread with `GET /operations` and returned to the activity.
Uploads cannot continue sending after a reload, because the browser holds the files being sent.
For that reason, if the page is about to be closed during an upload, the browser's confirmation is shown.

### 3.8 Info Panel

The info panel is placed to the right of the listing on a wide screen and shows the details of the selected Entry.
Its width can be changed with the handle at the left edge (§3.1), and it is opened and closed with a toolbar button.
The height of the thumbnail frame can be changed from 96 to 640 CSS px with the handle at its bottom edge (drag or the up and down arrow keys), and it is saved per device like the width (initial 224). The side of the requested thumbnail is the smallest of 256, 384, 512, and 640 CSS px that covers the larger of the frame's width and height, and it is not requested again while the size is still changing.
The open/closed state is saved in the browser, and when opened for the first time it is in the open state (§5.1).
When nothing is selected, it guides that details appear when an Entry is selected.

When one Entry is selected, it shows a larger thumbnail, name, kind, size, modification date, and Library-relative path.
For folders and archives, it shows the representative thumbnail and the same items except size.
For files of kinds whose thumbnail cannot be shown, it shows the kind's icon.
For images and videos, it also shows media info.
For images, it shows the dimensions and shooting info (shooting date and time, camera, lens, focal length, aperture, exposure time, ISO sensitivity), and for videos, the duration, resolution, and codecs ([Video Playback Design §3](./video.md#3-media-info)).
The dimensions of an image are shown with the width and height swapped when the media info's `rotation` is 90 or 270 degrees.
For shooting info, it shows only the items Exif has, and shows no items when it has none.
The camera combines the maker name and the model name into one, and when the model name starts with the first word of the maker name, the maker name is not repeated.
When media info could not be read, a sentence says it could not be read.
When multiple Entries are selected, it shows the count and the total size.

The larger thumbnail and media info are requested only when the info panel is open and the selection has not changed for 200 ms.
When the selection changes, the want already sent is dropped.
This is so that, when moving the selection by clicking in succession, the server is not made to read ffprobe or Exif and generate large thumbnails for each Entry passed by.
The name, kind, size, and modification date are shown from the Entry the selection holds, without waiting for requests (§5.1).

When one image or video is selected, the rating and tags are shown below the media info.
The rating is display only, and giving it is done in the viewer's rate mode (§3.4).
For tags, the attached words are listed, and each can be removed with its ×. Entering a word in the input field and pressing Enter attaches it. While typing, the words created so far that are not attached are shown as completions, and a word not in the list is created as a new word as it is.
Each time a word is attached or detached, the Entry's whole tags are saved, and when saving fails, a toast notifies and the original words are kept. The Enter that confirms IME conversion does not attach.
Ratings and tags too are requested, like media info, only when the selection has not changed for 200 ms.
The rules for words and storage are authoritative in [Rating and Tag Design](./rating-tags.md).

The info sheet shows the same contents for one Entry where the info panel is not in view: on a narrow screen, opened with "情報" (Info) in the context menu, and on every screen width, opened with the viewer's "情報" button for the open Entry (§3.4).
It rises from the bottom on a narrow screen and from the right edge over the viewer on a wide one, and it requests the larger thumbnail, media info, the rating, and the tags when it opens, since the Entry does not change while it is open.
On a narrow screen in the selection mode, the selection bar shows the count and the total size that the info panel shows for several Entries.

### 3.9 Display Preferences

Display preferences are saved on the server.
The web client reads them at startup with `GET /preferences`, and writes the whole back with `PUT /preferences` each time they are changed.
If they have never been saved, the server returns the defaults.
Until reading finishes, the listing is not shown, and only the screen skeleton is shown.
If the listing were shown first with defaults, the tile size and shape would change after reading and thumbnails would have to be requested again.
When they could not be read, it runs with the defaults and notifies by a toast.
Even if the display preferences cannot be read, browsing is not stopped.
The shape and ranges of the set of values are defined by `openapi.yaml` and validated by the server.
A `PUT` that contains an out-of-range value is rejected with 400, and the saved values do not change.
A set saved with how an archive opens, which earlier versions held, is read without it, and the next `PUT` saves the set without it. `filmstripSize` is required. A set saved before it existed cannot be read, so `GET /preferences` fails with `SerdeError`, the web client runs with the defaults, and the next `PUT` saves the new shape. Deleting only the saved preferences row also resets it; the state directory holds users and ratings and is not deleted.
The ranges and the values of the enums are written in the contract, so the generated router rejects when it reads the body, a value out of range with 400 and an unknown value of an enum with 422 ([design.md §4.4](../design.md#44-error-model-and-http-mapping)). The body of these rejections is a `Problem` whose `code` is `InvalidRequest`, and the web client judges the rejection from the status code alone.

The display preferences have two sets: for wide screens and for narrow screens.
The web client decides which set to use by the screen width (768 CSS px), and switches sets when the width changes.
Only sorting does not depend on the screen width, so it is held once outside the sets.

| Value | Per set | Default (wide / narrow) |
| --- | --- | --- |
| Tile size (5 levels) | Yes | 3 (176 CSS px) / 3 (4 columns) |
| Thumbnail shape (crop, whole display) | Yes | Crop / Crop |
| Layout (grid, list) | Yes | Grid / Grid |
| Swapping to the original image (automatic, only on zoom) | Yes | Automatic / Only on zoom |
| Filmstrip size (5 levels) | Yes | 3 (56 CSS px) / 3 (saved, not used) |
| Sorting (key and direction) | No | Name ascending |

The key and direction of sorting are the same as the values the listing API's `sort` and `order` take.
The values are changed in two places: the listing's values in the display menu, a drop-down menu opened from the button with the sliders icon in the toolbar, and the viewer's values in the viewer's settings panel (§3.4).
The display menu lists the Layout, sorting, the tile size as its five levels, and the thumbnail shape, in that order, the Layout, the tile size, and the shape being those of the set currently in use, each as a group of choices, and choosing one changes the value at once; in folder view, the folder settings' switch and "リセット" (Reset) come last.
The menu holds only these values; the language and the update notice are on the Settings page (§3.12).
The viewer's panel shows the filmstrip size and the swapping to the original image of the set currently in use.
The narrow set has a filmstrip size because the shape of a set is one, but the narrow screen's filmstrip has a fixed side (§3.4), so the value is saved and neither used nor edited.
The other set is changed from a screen of that width. The menu does not show which set it changes.
The menu shows only the choices of values that are in effect at that point.
When the Layout is the list, the tile size choice is not shown.
Making ineffective values selectable would show the user an operation that does nothing when changed.
Values that are not shown also round-trip as the saved values when written back.
Writing back is sent together when operations have stopped for 500 ms.
If writing back fails, the on-screen values are returned to the saved values and a toast notifies.
If writing back without rereading values another device saved first, the old whole that device had would be overwritten.
There is one owner, and situations of changing display preferences in succession from multiple devices are few, so detecting conflicts by version is not provided.

The timeline is the Layout of a timeline Shelf, which the Shelf type sets (§3.6, §3.10), so the menu does not offer it: a normal Shelf, folder view, and folder settings offer the grid and the list only, and a timeline Shelf shows no Layout choice. A timeline Shelf keeps its saved grid or list for the time its type is changed back to normal.
The display preferences also hold `timelineLibraries`, outside the sets, which is read only to create the default Shelf ([design.md §6.5](../design.md#65-shelves-and-folder-settings)).

Folder settings hold the same values for a folder and the folders under it, in the same shape, with any value left unset ([design.md §6.5](../design.md#65-shelves-and-folder-settings)).
They are read at startup together with the display preferences, and read again when the web client finishes changing Entries, since the daemon carries them with renames and moves. When they cannot be read, it runs without them and notifies by a toast; until they are read, the menu shows neither the switch nor "リセット" and sends its changes to the display preferences, because a write replaces a folder's whole settings and would drop values the client has not read.
In folder view, the display menu has "このフォルダ以下に保存" (Save for this folder and below). It starts on in a folder that has its own settings and off in one that has none, and is decided again when the current folder changes.
While it is on, a change in the menu saves only that value in the current folder's settings, a per-set value in the set in use, and leaves the folder's other values as they are; turning it on saves nothing by itself.
While it is off, the changes go to the display preferences, and a value that the current folder or a folder above sets is shown, since it is in effect, but cannot be changed: the menu names that folder beside it, and turning the switch on lets the value be saved for the current folder.
The list's column headers and the tile size shortcuts follow the same rule: while the switch is off, they do not change a sort or a tile size that a folder sets, and the headers name that folder.
While it is on, a value the current folder takes from a folder above is named the same way.
"リセット" (Reset) is shown when the current folder has settings, removes them, and turns the switch off; when the removal fails, the settings stay and a toast notifies.
Writing a folder's settings is sent, as the whole of that folder's settings, when operations have stopped for 500 ms, and a failure returns the folder's values to the saved ones and notifies by a toast, as for the display preferences.
A folder's values are resolved value by value: from its own settings, then the nearest folder above it that sets the value, then the display preferences.
In a Shelf, the Layout, the sort, the tile size, and the thumbnail shape are resolved from the display preferences and the Shelf, without folder settings.
The menu's changes in a Shelf become its changes to save (§3.6). A search changes none of these values.

### 3.10 Timeline Layout

The timeline Layout shows a timeline Shelf's Entries in one sequence in descending order of timeline date, read through `listEntries` ([Listing and Search Design §4.6](./listing.md#46-pages-in-timeline-date-order)).
Every timeline Shelf has it, and its Filter's kind names only images, videos, or both (§3.6); the default Shelf Timeline is one (§5.1).
What is listed, the timeline dates, the order across Libraries, and the server's aggregation are authoritative in [Timeline Design](./timeline.md).

The month being viewed is carried in the `month` query (`YYYY-MM`), put in the URL by scrolling without pushing onto history.

The row of every timeline Shelf expands to the years and months with counts over its locations, exclusion patterns, and Shelf filter, whether or not it is open, and a search narrows the counts with the listing (§3.6).
The years and months take the same shape as the folder tree: rows have the tree's height, a year is a node one level below the Shelf that can be expanded and collapsed, and its months are one level below it, with the counts lined up at the right edge.
At first only the year of the month being viewed, or the newest year when there is none, is expanded. When the month being viewed moves into another year, that year is expanded too. Which years are expanded is kept only while the screen is open and is not saved.
Pressing a month rereads from that month's newest Entry. Pressing the month being displayed again also rereads.
The month being viewed by scrolling is highlighted.
On a narrow screen, the same rows are in the left drawer's Shelf tab.

The listing is a grid, and the order is fixed to newest first.
Every time the day changes, a heading with the date and day of the week (2025年5月3日（土）, Saturday, May 3, 2025) is inserted and the row is broken.
Tile size and thumbnail shape follow the same layers as other Layouts (§3.9).
The display menu does not show sorting.

The timeline Layout does not reserve the overall height in advance.
If the visible rows and the rows in the margin of one screen above and below have not yet been read, the continuation in that direction is read 200 items at a time.
The range read is held as one contiguous range, and Entries farther than 1000 items from the viewed position are discarded. When returning to the discarded side, it rereads from the cursor of the Entry at the discarded boundary.
When the continuation above is added and when distant Entries are discarded, the position of the Entry being viewed is kept. Even if row breaks change through reassembling rows, the row containing the Entry that was being viewed is found and the position is restored.
When a month is chosen and when opened from the URL's `month`, the range already read is discarded and reread from that month.
Going back or forward in history to another `month` also rereads from it; only the `month` that scrolling writes leaves the range as it is.
Thumbnails are wanted under the same rules as folder view (§4).

While the server is aggregating any of the Libraries of the Shelf's locations, "集計中" (Aggregating) and the number of files processed, summed over them, are shown, and per-month counts held in advance are reread every 10 seconds; counts the server makes on request, for a Scope of folders, a Scope that does not read descendants or has exclusion patterns, or a name, rating, or tag condition, a search's included, are reread only with the listing ([Timeline Design §7](./timeline.md#7-reading)).
Entries added by aggregation are not automatically inserted into the already loaded grid. Added Entries appear when "今すぐ更新" (Update now) is pressed and on the reread when a month is chosen again.
The "今すぐ更新" button makes the server start aggregation of those Libraries.

The operations are those of other Shelves (§3.6). Range selection is limited to the loaded range, and Ctrl or ⌘ plus A is not provided.
When it finishes changing Entries, the per-month counts are reread with the listing.

The viewer moves to the previous and next images and videos in timeline order. The range the viewer holds also discards Entries farther than 1000 items from the open Entry and the filmstrip's range. The filmstrip does not read beyond 3000 items from the open Entry. This is to avoid holding everything between the open Entry and distant positions, since the range read is one contiguous range.
The filmstrip lines up the Entries of the range read and reads the continuation when scrolled to the end.
When opened directly from the URL's `view`, the range containing that Entry in the center is read.

The Entry of a file that vanished externally remains listed until the server's next aggregation.
That tile becomes an icon showing the kind, the same as files whose thumbnail cannot be made.

### 3.11 Languages

The web client is shown in English or Japanese. English is the default and the base of the translations.
When the user has not chosen a language, it follows the browser's language list in order and uses the first language it supports, or English if none matches.
The "一般" (General) section of the Settings page offers Auto, English, and 日本語 (§3.12). The choice is saved per device in the browser's `localStorage` under `pxna.language`, and Auto removes it.
The choice is read before the first render, so the screen does not flash in another language, and it also applies to the login and setup screens, which are shown before the server's display preferences are available.
Strings live in [en.ts](../../ui-web/src/i18n/locales/en.ts) and [ja.ts](../../ui-web/src/i18n/locales/ja.ts). The type checker requires `ja.ts` to have the same keys as `en.ts`, and a test requires the same placeholders.
Counts use plural keys: English has `_one` and `_other`, and Japanese has only `_other`. Dates and the names of months follow the language.
Strings are read with `t` at render time, so changing the language rebuilds the whole screen. Open menus and other transient state are lost, and server state stays in the `QueryClient`.
The `detail` of an API error is English text for logs. The client shows a translation chosen by the error's `code` and falls back to `detail` only when the response has no `code`.
The daemon and the API are not translated.

### 3.12 Settings

The Settings page at `/settings` holds what is not the appearance of a listing or the viewer, and is opened from the "設定" (Settings) row at the bottom of the left area, or of the drawer on a narrow screen.
The row has the gear icon, which nothing else uses, so that the icon names only this page; the display menu and the viewer's panel use the sliders icon (§3.9, §3.4).
The page takes the place of the left area and the listing below the toolbar, and the toolbar's back button, like the browser's back operation, returns to the URL the page was opened from.

The page has four sections, each a group of rows with a heading, the layout the iOS app's Settings screen uses.

| Section | Rows |
| --- | --- |
| "アカウント" (Account) | The signed-in user, and "ログアウト" (Log out) |
| "キャッシュ" (Cache) | For thumbnails and sprite sheets and for display images, the budget of the image cache, chosen from 128 MiB, 256 MiB, 512 MiB, 1 GiB, and 2 GiB, and the space it takes now |
| "一般" (General) | The language (§3.11) |
| "バージョン情報" (About) | The versions of the web client and the daemon, and, when `GET /version` knows a newer release, its notice with a link to the release ([design.md §9.5](../design.md#95-updates)) |

The budgets start at the defaults of §5.1 "Keep Received Images in IndexedDB and Revalidate Them" and are saved per device in `localStorage` under `pxna.imageCacheBudgets`, since the cache is the browser's; a smaller budget drops the least recently used images beyond it at once.
While a newer release is known, the Settings row carries a dot, so that the notice is seen without opening the page.
The page shows no display preference, which the display menu and the viewer's panel change where their effect is seen.

## 4. Thumbnail Requests

The client receives thumbnails, sprite sheets, and display images only through the image socket ([Image Socket Design](./image-socket.md)).
One image socket client per tab gathers the wants of every part: the grid, the list, the timeline, the filmstrip, flipbook playback, the info panel, and the viewer's display images.
Each part tells it which images it needs now, with a request class and an order within the class.
The socket client merges an image that several parts want, the same Library, path, kind, width, height, and shape, into one item with the highest class and the smallest order, and sends the changes of the merged set to the server.
The server decides from this set what to generate and send next ([Image Socket Design §5](./image-socket.md#5-request-classes-and-order)), so the client neither limits how many images it asks for at once nor cancels requests.

A listing wants the thumbnails of only the visible tiles and the tiles in the prefetch margin around them.
The prefetch margin is one screen in the direction of scrolling.
Visible tiles are `visible` and tiles in the margin are `prefetch`, and within each class tiles nearer the center of the screen get a smaller order.
When a tile leaves the screen and the prefetch margin, the listing stops wanting it, and the socket client drops the item unless another part still wants it.

The width and height requested are the tile's display size multiplied by the pixel density.
The server rounds up to size steps, so the client need not know the step values.
When the tile size or the thumbnail shape is changed, the visible tiles are wanted again with the new values.
On a wide screen, the tile's display size that is the basis of the requested size uses the minimum length of a side of the tile size level.
On a narrow screen, it uses the screen width divided by the number of columns.
The actual size after widening columns to fill the listing's width can be larger than the minimum.
For that difference, the obtained thumbnail is shown enlarged.
It does not want again merely because the listing's width changed and columns widened, and wants with the size at the time the folder was opened or the tile size was changed.
This is so that wants do not change in succession while the width is being changed.
The output format is not specified and is left to the server's configuration ([Thumbnail Design §4.2](./thumbnail.md#42-shape-and-output-format)).

The socket client keeps the images it receives in IndexedDB, by the same Library, path, kind, width, height, and shape, with the image's `ETag`.
When a part wants an image the cache holds, the socket client shows it at once and wants the item with that `ETag`. On `unchanged` it keeps the image, and on a new image it replaces the image in the cache and on screen ([Image Socket Design §7](./image-socket.md#7-revalidation)).
Thumbnails and sprite sheets have a budget of 256 MiB and display images one of 512 MiB, and each drops its least recently used images beyond the budget, so opening many display images does not push out the listing's thumbnails.
Logging out deletes the cache, because its images show the Library to whoever uses the browser next.
The socket client turns an image into a blob URL for the parts, and releases the URL when no part wants the image any more.

A tile whose item failed with the server's deadline expiry (`Timeout`) becomes an icon showing the kind, like files whose thumbnail cannot be made, and is not wanted again while that folder is displayed.
As with the failure of a listing, this is because repeating can hit the same deadline expiry.
When the socket closes, the socket client reconnects and sends its whole set again; items that were not answered are wanted again with new ids ([Image Socket Design §3](./image-socket.md#3-connection)).
When the server closes the socket because the session ended, the web client returns to login, and when it closes it for a contract error, the tiles that were not answered become icons.

The exception is right after the daemon's own change.
When the listing is reread after a change made through Pxna, the shown and failed states of folder and archive tiles are discarded, and the tiles in the request targets are wanted again with the `ETag` of the image the cache holds.
A representative can change with the contents, and the server compares the want with the representative chosen now, so it receives the new representative ([Thumbnail Design §10.1](./thumbnail.md#representative-revalidation)).
Image and video tiles are not wanted again, because their thumbnails change only when the file itself is replaced, and the next want revalidates them.

## 5. Design Decisions

### 5.1 Decided

#### The Web Client Combines a File Manager's Skeleton with a Photo App's Presentation

**Decision**
The web client puts a tree on the left, a grid or list in the center, a collapsible info panel on the right, and a status bar at the bottom, and puts the breadcrumb, the search button, display switches, and operations on the toolbar at the top (§3.1).
Tiles make large thumbnails the main attraction, and the viewer has a filmstrip.

**Reason**
In a desktop browser the screen is wide, and the folder hierarchy and contents can be shown at the same time.
Operations that walk the hierarchy and operations that view the contents can be moved between without screen transitions.
Pxna is used both for viewing the images and videos on a home server and for managing files, so it has both the skeleton needed for management and the presentation for viewing.

**Rejected alternative 1**
A method leaning toward a file manager such as Finder or Explorer, centered on dense display and management operations.
Management is easy, but as a screen for viewing images and videos the thumbnails are small and there is too much information, so we rejected it.

**Rejected alternative 2**
A method leaning toward a photo app, with minimal UI parts and the tree placed in a collapsible sidebar.
It suits viewing, but management operations come second and a Library with a deep hierarchy is hard to walk, so we rejected it.

#### Give Narrow Screens Every Operation of Wide Screens, Reached by Touch

**Decision**
A narrow screen offers every operation a wide screen offers: Entry operations, uploads, the info of an Entry, and the viewer's modes, filmstrip, and rate mode (§3.1, §3.4, §3.7, §3.8).
It reaches them by touch, with the selection mode, the long press, the dialog that chooses a destination, and the info sheet, where a wide screen uses multiple selection with the pointer, drag and drop, the clipboard, and keys.
Flipbook playback is the exception, because a touch screen has no hover and the long press opens the context menu (§3.3).

**Reason**
The owner opens Pxna from a phone browser as well as from the iOS app, and the iOS app gets every operation too ([design.md §11.1](../design.md#give-the-web-client-and-the-ios-app-the-same-operations)), so a phone browser that only browsed was the one place where a file seen could not be acted on.
The operations stay the same; only their entrances change with the width, so the rules of §3.7, the requests, and the activity are shared.

**Rejected alternative 1**
Browsing, search, and the viewer only, without Entry operations, on a narrow screen.
It was the earlier form and avoided a second way of operating, but it left the phone browser behind the iOS app, so it gave way.

**Rejected alternative 2**
A method that targets only desktops.
One layout would suffice, but there would be no way to view the Library from a phone, so we rejected it.

#### Show Archives in the Tree Too

**Decision**
The web client's tree also lists archives, with the same treatment as folders.

**Reason**
An archive is an Entry that can be entered like a folder, and if one can move into it from the grid but not from the tree, operations would change depending on the place.

#### Make Tiles Square and Switch Between Crop and Whole Display

**Decision**
Tiles are square, and whether to crop the thumbnail or fit the whole preserving the aspect ratio is chosen in the display preferences (§3.2).

**Reason**
Without changing the listing API, portrait or landscape images whose edges should not be cut can also be seen whole.
The tile sizes are uniform, so virtual scrolling can be done by row, and the row height can be decided before loading.

**Rejected alternative 1**
A method that packs rows while preserving the aspect ratio (justified).
It gives the look closest to a photo app, but the aspect ratio of each image is needed before drawing.
Putting dimensions in the listing response would require reading each file's header at every listing, ffprobe for videos, and extraction inside archives, so we rejected it.

**Rejected alternative 2**
A method with crop only.
It is the simplest, but the edges of portrait and landscape images are cut and the contents are hard to tell apart, so we rejected it.

#### Choose the Tile Size from 5 Levels

**Decision**
The size of tiles is chosen from the 5 levels of tile size, and switched with the display menu's five choices, the wheel, and key operations (§3.2).
On a wide screen, the level's value is the minimum length of a tile's side, and columns are widened to fill the listing's width.

**Reason**
Thumbnails need to be requested again only when the level is changed, and a change of level is one choice, so requests do not go out in succession.
Five levels can cover from a small display for surveying the listing to a large display for comparing images one by one.
If columns are widened to fill the listing's width, no imbalance of margin remains between tiles and at the right edge regardless of the listing's width.

**Rejected alternative 1**
A method with a slider that changes the size continuously.
The operation is smooth, but a device to thin out requests while it is being moved would be needed, so we rejected it.
A slider over the five levels was the form of the settings menu, and gave way to choices when the menu became a drop-down of choices (§3.9).

**Rejected alternative 2**
A method with three levels: small, medium, and large.
It is the simplest, but the difference between levels is large and it is hard to choose a column count that fits the screen width, so we rejected it.

**Rejected alternative 3**
A method that on a wide screen makes the level's value a fixed length of a tile's side.
The tile sizes would be uniform per level, but if the listing's width is not a multiple of the columns, a margin remains between tiles or at the right edge, so we rejected it.

#### Reserve the Listing's Overall Height in Advance and Read Only the Pages in the Visible Range

**Decision**
The web client's listing reserves the overall height with the first page's `totalCount`, and reads only the pages in the visible range and the prefetch margin by `offset` (§3.5).

**Reason**
Even for a large folder, it can be displayed by reading only the page jumped to with the scrollbar, with no wait to read the pages in between in order.
The scrollbar's length represents the whole listing, so one can tell roughly where one is.

**Rejected alternative**
Infinite scroll that reads the next page when nearing the end.
The previous implementation took this form, and it needs only to point at the continuation of a page with a cursor, but jumping to the end means reading all pages in order, and the scrollbar represents only the length of what has been loaded, so we rejected it.

#### When a Range Selection Spans Unread Pages, Read First and Then Select

**Decision**
When a range selection by Shift-click and arrow keys, or Ctrl or ⌘ plus A, spans pages not yet read, those pages are read first and the selection is made after reading finishes (§3.5).

**Reason**
In a listing that reserves the overall height in advance, for Entries on off-screen unread pages, neither the name nor the path is at hand.
The selection is held by Entry path, and the status bar's count and total size, and the delete, move, and copy to be added, use those paths.
If a range is selected after holding all its paths, the Entries one thought were selected do not go missing.

**Rejected alternative**
A method that selects only the loaded Entries.
The implementation is simple, but Ctrl or ⌘ plus A and Shift-click at a position jumped to by scrolling would select only some Entries.
It would cause the mistaken operation of deleting thinking everything was selected and having only some deleted, so we rejected it.

#### Put the Entry Open in the Viewer in the URL as a Path Relative to the Current Folder

**Decision**
In folder view, the `view` query carries a path relative to the current folder, not the Entry's name. For an Entry directly under, it has the same value as the name (§3.1).
A Shelf has no current folder and spans Libraries, so its `view` carries the Library id followed by the Library-relative path (§3.6, §3.10).

**Reason**
A Shelf can include Entries of the same name in different folders and Libraries. With the name alone, the Entry to open from the URL cannot be decided as one.
With a relative path, the URLs of direct Entries in folder view do not change.

**Rejected alternative 1**
A method that carries the absolute value of the Library-relative path in `view`.
The Entry would be decided as one, but the form of the URLs of direct Entries would also change, and existing URLs would need to be reinterpreted, so we rejected it.

**Rejected alternative 2**
A method that carries only the name and takes the first of Entries with the same name.
The implementation is minimal, but it would open the wrong one of images of the same name in different folders (such as `IMG_0001.jpg`), so we rejected it.

#### Ask the Server Where an Entry Opened by URL Is

**Decision**
When a viewer URL names an Entry in folder view or in a Shelf outside the timeline Layout, and when "Show in folder" names one, the client asks the server for the Entry's page with `locate` and keeps the returned page as the page at its `offset` (§3.5).

**Reason**
The client reads only the pages it needs, so an Entry named by a URL may be on a page it has not read. The server holds the sequence the pages are cut from, so it finds the position with one request, and the page it returns is one of the pages the grid reads by `offset`, so it is shared without a request.
The viewer opened by a reloaded or shared URL then works the same wherever the Entry is in a large folder ([Locate an Entry from Its Position in the Snapshot](./listing.md#locate-an-entry-from-its-position-in-the-snapshot)).

**Rejected alternative 1**
Reading pages in order until the Entry is found.
It needs no API change, but the number of requests grows with the position, so we rejected it for the reasons of the server-side decision.

**Rejected alternative 2**
Putting the position in the URL as well as the name.
It needs no request, but an Entry added or removed before it changes the position, so the URL would open another Entry or none, and the server's snapshot is the only place that knows the current position, so we rejected it.

#### Make Name Input a Modal Dialog and Show the Target's Path

**Decision**
New folder and rename enter the name in the same modal dialog, on every screen width. The dialog shows the target's Library-relative path (§3.7).

**Reason**
The selection remains even when scrolled, and the listing is virtualized. With in-place editing, one needed to scroll to find a target outside the rendering range, and for a new folder to add a provisional tile outside the order.
With a dialog, it can be opened regardless of whether the target is rendered, and the implementation of listing virtualization and of editing can be kept separate.
Wherever it is opened from, in the listing or the tree, the same input and rules apply, and since the dialog can show the target's path, mix-ups are prevented.

**Rejected alternative 1**
A method that keeps in-place editing (the previous method).
The operation is light, but both the listing and the tree would need editing parts, and scrolling to targets outside the rendering range would be needed, so we rejected it.

**Rejected alternative 2**
A method where rename is in place and only new folder uses a dialog.
There would be two kinds of operation and the explanation of the rules would be doubled, so we rejected it.

#### Rate Mode Bundles Rating and Moving into ← → ↓, and Undoes with ↑

**Decision**
In rate mode, → is used for recording good and moving to the next Entry, ← for recording bad and moving to the next Entry, and ↓ for recording unrated and moving to the next Entry. ↑ undoes the last of these operations, returning to that Entry and writing back its previous rating. Recording does not make moving wait (§3.4). The same four operations are also buttons laid out in a cross.

**Reason**
Sorting is work of looking at images one by one and deciding, so if rating and moving to the next were separate operations, the operations would double in proportion to the number of images.
The left and right keys are assigned to the two-choice rating, and both advance to the next Entry. The ordinary meaning of ← → as "move back and forth" is replaced only during rate mode, so the direction of rating and the direction of moving do not coincide. A separate operation for entering is prepared so that it is not mistaken for ordinary movement.
By moving without waiting for the record, communication delay does not become a delay in consecutive operations.
Because every rating key advances, a wrong key moves past the Entry at once. Undo returns to it and restores the rating in one operation, without leaving rate mode.
The buttons mirror the arrow keys so that the assignment can be read from the screen, and rating can be done with the mouse alone.

**Rejected alternative 1**
A method that puts the rating keys at another position such as number keys and leaves moving to the existing keys.
The inputs would not be mixed, but two operations would be needed for rating and moving, so we rejected it.

**Rejected alternative 2**
A method where ↑ moves to the next Entry without rating (the previous method).
A mistake could only be fixed by leaving rate mode, moving back, and rating again, so we rejected it.

**Rejected alternative 3**
A method where undo only returns to the previous Entry without writing back its rating.
The wrong rating would stay unless rated again, and an Entry that should be unrated could not be restored without another key, so we rejected it.

#### Use shadcn/ui for Parts Such as Menus and Dialogs

**Decision**
shadcn/ui is used for menus, context menus, dialogs, toasts, popovers, sliders, and tooltips.
shadcn/ui is used in the form of bringing into the repository the code of parts that wrap Radix primitives with Tailwind.
The tree, grid, list, and viewer are built in-house.

**Reason**
Entry operations need context menus, confirmation dialogs, notifications, and nested menus, and writing key operations, focus management, and position adjustment at screen edges in-house would be the largest amount of implementation.
shadcn/ui places the parts' code in the repository, so look and behavior can be fixed directly, and Tailwind's way of writing can be used as is.
It is not used for virtualized parts, so the part library's internal virtualization and TanStack Virtual do not collide.
The viewer has its own full-screen key operations and drawing, so it is opened as the browser's modal as is.

**Rejected alternative 1**
A method that keeps building all the parts in-house.
The previous implementation followed this policy, and dependencies do not increase, but menu key operations, focus management, and position adjustment would be written in-house, so we rejected it.

**Rejected alternative 2**
A method based on Base UI made by MUI.
The usage is the same as shadcn/ui, but it is newer than Radix and there are fewer examples to refer to when assembling parts, so we rejected it.

#### Switch the Color Scheme by Looking Directly at prefers-color-scheme

**Decision**
The web client's color scheme follows the OS's light and dark setting with a small function that looks at `prefers-color-scheme` and toggles the `dark` class of `<html>` (§3.1).

**Reason**
What it follows is only the OS setting, and there is no switch the user chooses on screen.
So a theme part with a storage location and a switching mechanism is not needed.
If `next-themes`'s `ThemeProvider` is used, React 19 prints an error to the console that the `script` element it renders is not executed.

**Rejected alternative**
A method that switches with `next-themes`'s `ThemeProvider`.
It would be convenient if the user is later allowed to choose light and dark, but for now it only emits the error above and gains nothing, so we rejected it.

#### Do Move and Copy with the Clipboard and Drag and Drop

**Decision**
On a wide screen, move and copy are done with cut, copy, and paste using a clipboard inside the web client, and with drag and drop to the tree or folder tiles; on a narrow screen, with a dialog that chooses the destination (§3.7).

**Reason**
On a wide screen they can be used with the same operations as Finder or Explorer, and if the destination folder is visible on screen, one drop suffices.
For a distant folder, cut, then open that folder and paste.
A narrow screen has no room to show what the clipboard holds while the owner walks to the destination, and a drag has to start from a long press that already opens the context menu, so a dialog finishes the move without leaving the place, as the Files app of iOS does; its tree is the part the conditions panel already uses for locations.

**Rejected alternative 1**
A method with only cut, copy, and paste.
It avoids handling drag in the virtualized listing and tree (auto-scroll at the edges, auto-expansion of the tree), but even a move to a visible folder would need three operations, so we rejected it.

**Rejected alternative 2**
The dialog for choosing the destination on wide screens too.
It would give one way on every width, but on a wide screen the destination is usually in the tree beside the listing, where a drop is one operation, so we rejected it.

**Rejected alternative 3**
The clipboard on narrow screens too.
The way would match the wide screen, but the owner would carry a hidden state across screens, which would need a banner of its own, so we rejected it.

#### Check Name Conflicts Before Sending and Ask Only Once

**Decision**
For paste, drop, and upload, whether an Entry of the same name exists directly under the destination is checked before sending, and if there are conflicts, the policy is asked only once and applied to all Entries (§3.7).

**Reason**
When there are no conflicts nothing needs to be asked, and even with conflicts, one choice lets it be sent as a single operation.
A conflict arising between the check and the send is caught by the default `fail` as a failure.

**Rejected alternative 1**
A method that first sends with `fail`, and has only the failed Entries choose a policy and be sent again.
There would be no race between check and send, but one copy would be split into two operations and the display of results would also split in two, so we rejected it.

**Rejected alternative 2**
A method that has the policy for conflicts chosen first at every paste.
The implementation is simple, but one more operation would be added even when there are no conflicts, so we rejected it.

#### Keep Each Request's Result in Mixed Moves and Copies

**Decision**
A selection mixing files and folders is one request. A terminal Operation in the response is kept as the result and a running one is handed to the activity. Cut removes the items when the request is accepted and keeps them all when it is rejected immediately. If another cut or copy is performed during the operation, that new content is not changed by the response of the earlier request.

**Reason**
The API's endpoints are split by kind, and a mixed selection cannot be sent in a single request. Even if partially successful, the user needs to be able to confirm the remaining failures and the accepted operations. Keeping accepted items allows resending, and emptying the whole would require reselecting the items rejected immediately. Individual failures after acceptance are checked in the activity, and the items to retry are chosen again.

**Rejected alternative**
A method that waits for the Operation's completion and restores the items not moved. It would need additional processing to reconcile partial failures inside folders with the top-level sources, so we rejected it.

#### Copy to the Same Place Is Limited to Duplication Under Another Name

**Decision**
When the copy destination includes the source itself, it is confirmed with "両方残す" (Keep both) and "中止" (Abort). Only duplication under another name is allowed, and the original item is not overwritten. A move to the same place, and a move or copy to under the source folder itself, are rejected.

**Reason**
Pasting into the same folder can duplicate, while the deletion of the original item and recursive copy into oneself must be prevented.

#### Apply the Conflict Policy to Bringing In Folders Too

**Decision**
The top-level name being brought in is matched only once, and the chosen policy is also applied underneath. Creating a folder has no conflict, so the web client decides the creation destination. `overwrite` merges into an existing folder, and if there is a file of the same name, deletes it and creates the folder. `rename` creates it under an available other name and uses that name for the destinations underneath. `skip` does not send the existing folder or what is underneath, and shows skipped in the activity. `fail` and a conflict at creation time are notified as failures.
Empty folders are also brought in, and the creation result is shown in the activity. If canceled during creating a session, it discards after receiving the identifier, and after sending a commit it waits for the response and notifies the publication result. Folders already created and files already sent are not rolled back on failure or cancellation midway.

**Reason**
Even if a folder is renamed, files underneath should not be sent into a folder of the original name, and the chosen conflict policy must be kept across the whole bring-in. The API accepts conflict only for publishing files, so the client supplements creating folders.

#### Keep Each Request's Result in Mixed Deletions

**Decision**
Deleting files and folders is one request per Library, and even if one Library's request fails, the others' Operations are kept. For a deletion that finished before the response, the listing is reread; the result of every request, a failed request or a terminal Operation with failures included, is shown in the activity.

**Reason**
There is no mechanism to cancel two requests together. Reporting only the failure of one would leave the user unable to confirm the progress or result of the other.

**Rejected alternative**
A method that discards the results on the first failure loses sight of Operations already accepted, so we rejected it.

#### The Slideshow Plays a Video to the End Before Advancing

**Decision**
The slideshow's automatic movement also stops at videos, and a video is played to the end before advancing to the next (§3.4).

**Reason**
If videos were skipped, a folder mixing images and videos could not be viewed as a flow.
Videos vary in length, so cutting at the same 5 seconds as images would advance to the next without it being seen.

**Rejected alternative 1**
A method that skips videos and flows only images (the previous method).
The implementation is small, but in folders containing videos, only the videos would need to be opened by hand, so we rejected it.

**Rejected alternative 2**
A method that advances videos to the next in 5 seconds too.
They could not be seen to the end, which does not suit the slideshow's purpose, so we rejected it.

#### Gather Display Preferences into a Display Menu and a Viewer Panel

**Decision**
The Layout, sorting, the tile size, and the thumbnail shape are placed in a single display menu, a drop-down menu opened from the toolbar's button with the sliders icon, on both wide and narrow screens. The menu changes only the set currently in use (§3.9).
Settings that are not about the appearance, such as the language and the update notice, are on the Settings page instead (§3.12).
The settings that only the viewer uses, the filmstrip size and the swapping to the original image, are placed in the viewer's settings panel (§3.4), not in the display menu.

**Reason**
When display settings line up on the toolbar, they compete for width with the breadcrumb, the search button, and the operations. Display settings are not changed often, so folding them into a menu is not a problem.
Wide and narrow screens use the same part, so implementations per screen width need not be separated.
A gear promises settings of any kind, and the popover behind it had come to hold the language and the update notice beside the appearance, in sliders, switches, and selects of different shapes; a menu of choices with the sliders icon holds only the appearance, so the icon and the contents say the same.
A separate view menu and settings screen showed the same values in two places, and the user had to know which entrance held which value.
The swapping to the original image and the filmstrip size only matter while the viewer is open, and the viewer is modal, so the listing's menu cannot be reached from it. Placing them in the viewer lets the user see the effect of a change while changing it.
Each value still has one entrance.

**Rejected alternative 1**
A method that lines them up on the bar on wide screens and makes a menu only on narrow screens.
Operation would take one step, but the bar gets crowded and the parts are kept in two ways, so we rejected it.

**Rejected alternative 2**
A method that keeps, next to the menu, a settings screen that shows the wide and narrow sets side by side (the previous method).
The other set could be changed from any device, but the menu and the screen overlapped in most values, so we rejected it.

**Rejected alternative 3**
The popover behind the gear with all its controls, under the sliders icon.
It was the form before the display menu and needed the least change, but the language and the update notice would stay among the appearance, so it gave way.

#### Change the Width of the Tree and Info Panel by Dragging, and Save It per Device

**Decision**
The tree and the info panel change width by moving the handle at the border with the listing by dragging or keys, and the width is saved per device in the browser's `localStorage`. Values beyond the range are clamped into the range.

**Reason**
The suitable width changes with the depth of the Library's hierarchy, the length of names, and the screen size.
Like the open/closed state, it is a per-device way of viewing, so it is saved in the browser, not in the server's display preferences.

**Rejected alternative**
A method that saves the width in the server's display preferences.
It would be consistent across devices, but the same width does not suit devices with different screen sizes, so we rejected it.

#### Give the List's Columns Their Own Widths, Changed by Dragging and Saved per Device

**Decision**
On a wide screen, every column of the list but the thumbnail's has a width in CSS px, changed by dragging the handle on the right edge of its heading, with the arrow keys, or from the heading's context menu, and saved per device, and the space left over stays empty on the right (§3.2).

**Reason**
The name column used to take every width the other columns left, so on a wide screen the modification date, the size, and the kind sat far from the names they belong to, and no width could be changed.
Giving each column its own width keeps the columns next to each other, as file managers do, and the owner sets the name column to the length of the names in the Libraries.
The suitable widths change with the screen, so they are saved in the browser, as the widths of the tree and the info panel are.

**Rejected alternative 1**
Keeping the name column as the one that takes the rest, and letting only the other columns change their widths.
It changes less, but the gap between the names and the dates stays, so we rejected it.

**Rejected alternative 2**
Letting the last column, the kind, take the rest.
No empty space would remain on the right, but the kind column would become wide for its short values, and its handle would be far from its text, so we rejected it.

#### Choose the Language by the Browser and Save the Choice in the Browser

**Decision**
The language follows the browser's language list unless the user chooses one, and the choice is saved per device in `localStorage` (§3.11). The daemon and the API are not translated; the client translates API errors by `kind`.

**Reason**
The language is a per-device way of viewing, and the browser's language already differs per device.
`localStorage` can be read synchronously before the first render and works on screens shown before sign-in, which the server's display preferences cannot.
Translating in the client keeps the daemon and the API contract unchanged.

**Rejected alternative 1**
A method that saves the language in the server's display preferences.
It would follow the user across devices, but it needs an API change, cannot be read before sign-in, and delays the first render.

**Rejected alternative 2**
A method where the daemon translates error messages by `Accept-Language`.
It would need internationalization on the Rust side for messages that are mostly shown as short notices, so we rejected it.

#### Activity Becomes Read When Opened, and Finished Items Can Be Removed

**Decision**
When the sheet is opened, the items lined up at that time become read and are shown faintly, and only the number of unread ones is shown on the activity button. Finished items can be removed with ×, and items in progress remain until they finish (§3.7).

**Reason**
If finished items stay lined up, they cannot be told apart from new results and the number on the button does not decrease.
If items in progress could be removed, the cancel operation would be lost.

**Rejected alternative**
A method that removes them automatically after a fixed time.
They would vanish before being read, so we rejected it.

#### Show the Progress of Operations and Uploads in a Sheet Opened from the Toolbar

**Decision**
Operations, uploads, and the results of pastes, drops, and deletions that finished before the response or were rejected are lined up in the activity sheet, running items with their progress and cancellation and finished ones with their failed Entries (§3.7), and the sheet is opened from the activity button at the end of the toolbar, which is shown while the activity has an item and marks unread, running, and failed items (§3.7).

**Reason**
The progress of large copies and uploads is visible, and they can be canceled midway.
Even after a reload, the state can be restored from the Operations remaining on the server.
A button in the toolbar is in the same place on every screen width, while a narrow screen has no status bar for a button and no room for an overlaid panel, and the sheet covers the listing only while the owner looks at it.

**Rejected alternative 1**
A method that only notifies start, completion, and failure by toasts.
It is enough for small operations, but the progress of large copies and uploads is unknown and they cannot be canceled, so we rejected it.

**Rejected alternative 2**
A method that shows the number running in the status bar and opens details on click.
It does not occupy the screen, but with the number alone one cannot know which operation has progressed how far and which Entries failed until opening it, so we rejected it.

**Rejected alternative 3**
A collapsible panel overlaid at the bottom right, collapsed into a button at the edge of the status bar.
It was the earlier form and kept progress in sight, but it covered the corner of the listing while open and had no place on a narrow screen, so it gave way.

#### Report the Results of Operations and Uploads Only in the Activity

**Decision**
The results of pastes, drops, uploads, and deletions, whether they finished before the response or ran as Operations, are shown only in the activity, and their start, completion, and failure are not notified by toasts. Other notices, such as a failed save of the display preferences or of a Shelf, stay toasts ([Web UI Design §5](./web-ui.md#5-errors-and-notifications)).

**Reason**
A result told in a toast and kept in the activity is told twice, and toasts of a long run of operations piled up over the listing.
The activity keeps a result, with its failed Entries, until the owner has read it, and the button's mark says that there is something to read.
Notices that are not results of operations have no list to stay in, and a toast is where the owner sees them without looking for them.

**Rejected alternative 1**
No toasts at all, with each notice shown where its operation was made.
Every notice would have a fixed place, but a failed save in the conditions panel would be hidden in the closed drawer of a narrow screen, so we rejected it.

**Rejected alternative 2**
A toast for a result that finished before the response, and the activity for the rest.
It was the earlier form and told quick results at once, but whether a result was a toast or an item depended on timing the owner cannot see, so it gave way.

#### Put the Settings That Are Not Display on a Settings Page Opened from the Bottom of the Left Area

**Decision**
The Settings page holds the account, the image cache, the language, and the versions with the update notice, in sections of rows, and is opened from the "設定" (Settings) row with the gear icon at the bottom of the left area or the drawer (§3.12).
The toolbar has no user menu; logging out is on the page.

**Reason**
These settings are changed rarely and are not about what is on screen, so they need no place in the toolbar, and a row at the bottom of the left area is in the same place on every screen width and in both tabs.
Sections of rows with their values beside their names, as the iOS app's Settings screen has, read at a glance and grow by a row.
With the gear naming only this page, the owner knows where each kind of setting is from its icon alone.

**Rejected alternative 1**
A user menu at the right of the toolbar that holds "設定" and "ログアウト".
The left area would hold only places, but the toolbar would get one more button, so we rejected it.

**Rejected alternative 2**
A third tab beside "Library" and "Shelf".
The tabs change the listing with the left area ([Switch Between the Libraries and the Shelves with Tabs in the Left Area](#switch-between-the-libraries-and-the-shelves-with-tabs-in-the-left-area)), and Settings has no listing, so we rejected it.

**Rejected alternative 3**
The language and the update notice in the display menu, as the settings menu held them.
It was the earlier form and needed no page, but it mixed settings that are not about the appearance into the appearance, so it gave way.

#### Select by Touch in a Selection Mode, and Open an Entry's Menu by a Long Press

**Decision**
On a narrow screen, "選択" (Select) in the header enters the selection mode, in which taps toggle the selection and a bar at the bottom holds the operations on the selection, and a long press opens the context menu of one Entry (§3.1, §3.7).

**Reason**
A tap opens an Entry, so selecting needs a mode in which a tap means something else, and the button names the mode before it is entered, as the Photos and Files apps of iOS do.
A long press is the touch counterpart of a right click, so the context menu of a wide screen serves one Entry without entering the mode.

**Rejected alternative 1**
A long press that selects the Entry and enters the selection mode.
It needs no button, but acting on one Entry would go through the mode and a bar, so we rejected it.

**Rejected alternative 2**
The long-press menu only, without multiple selection.
It is the simplest, but many photos could not be moved or deleted together, so we rejected it.

#### Show an Entry's Details in an Info Sheet Where the Info Panel Is Not in View

**Decision**
The info sheet shows the contents of the info panel for one Entry: on a narrow screen from the context menu, and on every screen width from the viewer's "情報" (Info) button (§3.4, §3.8).

**Reason**
A narrow screen has no room for the panel beside the listing, and the panel is hidden behind the viewer on a wide screen, so details would otherwise be out of reach exactly where an Entry is looked at.
One part serves both places, with the requests of the panel made once when the sheet opens, since its Entry does not change while it is open.

**Rejected alternative**
Showing details only in the info panel of a wide screen.
It was the earlier form, deferred until the panel had been used, but it left the narrow screen and the viewer without details, so it gave way.

#### Save Display Preferences on the Server and Hold Two Sets by Screen Width

**Decision**
Display preferences are saved on the server as a set of values whose shape and ranges are defined in `openapi.yaml`, and hold two sets, for wide screens and narrow screens (§3.9).

**Reason**
From whichever device they are opened, the same kind of screen gets the same display.
The suitable values for tile size and swapping to the original image differ with the screen width and the connection, so one set cannot match each kind of device.
The shape and ranges are placed in the API's contract, so the server can validate values.
The cost is that every time a value is added, a change to the contract and the server is needed.

**Rejected alternative 1**
A method that saves to localStorage per browser.
No server change is needed, but values would not be consistent across devices, so we rejected it.

**Rejected alternative 2**
A method that saves only one set, and on narrow screens the web client applies fixed rules (such as the original image only on zoom).
The mechanism is the simplest, but the user cannot choose the values for narrow screens, so we rejected it.

**Rejected alternative 3**
A method that takes the server's values as defaults and allows overriding per device with localStorage.
It is flexible, but it is hard for the user to see which values are in effect, so we rejected it.

**Rejected alternative 4**
A method in which the server saves JSON as is per kind of client without validating the contents.
Only the web client would need to change to add values, but the web client would hold the migration and validation of the shape and could not share the definition with other clients, so we rejected it.

#### The Viewer First Shows the Display Image

**Decision**
The image viewer first shows the display image the server shrank (§3.4).
By the wide-screen default, it then fetches the original image, and if it is in a format the browser can display and is 30 MB or less, swaps it in once it has been decoded.
Images over 30 MB are fetched when zoomed in.
By the narrow-screen default, the original image is fetched only when zoomed in.
Which to use can be chosen in the display preferences per screen width.

**Reason**
The display image is small, and the wait right after opening is short.
Formats the client cannot display can also be seen through the display image the server converted.
Desktops are often used on LAN connections, the transfer of several MB for an original image finishes soon, and detail lost to shrinking and compression of the display image can be seen as it is.
On a phone, fetching the original photo as is would mean waiting for a transfer of several MB per image.
To decide what to swap in, the web client holds the list of formats the browser can display.
This list is not the formats the server can read but the list of the web's standard image formats, and does not change even when the server's support grows.

**Rejected alternative 1**
A method that fetches the original image from the start.
The server's work would not increase, but displaying large photos would be slow and formats that cannot be displayed would remain, so we rejected it.

**Rejected alternative 2**
A method that fetches the original image, and fetches a converted image only when the format is one the client cannot display.
The long wait right after opening a large photo would remain, so we rejected it.

**Rejected alternative 3**
A method that fetches the original image only on zoom and raises the size steps and quality of the display image.
Behavior would be the same regardless of format, but the display image never becomes the same as the original image, and the server's conversion load and cache capacity would increase, so we rejected it.

**Rejected alternative 4**
A method that switches to the original image with a viewer button.
The user could decide the transfer volume, but an operation would be needed every time a photo is flipped, so we rejected it.

#### Give the Viewer Three Display Modes

**Decision**
The viewer switches between standard, gallery, and focus modes with a switch of three choices in its header, in the "その他" (More) menu on a narrow screen, and the mode is saved per device (§3.4). The listing's grid keeps its square tiles. On a narrow screen, gallery mode scrolls vertically.

**Reason**
Opening a file is already where the user chooses to look at contents instead of managing them, so the presentation that shows works large belongs in the viewer, and the listing's management skeleton stays intact. Every entrance shares the viewer, so folder view and every Shelf get the modes without separate work.
The header stays visible in every mode, so the way back and the current mode are always on screen, at the cost of some margin.
The mode follows how a device is used and carries no meaning for the Library, as with the info panel's open/closed state, so saving it per device needs no change to the daemon or the API.
A phone held upright has height to spare and a swipe scrolls vertically, so the narrow gallery stacks the items full width, which shows them larger than the grid of the listing.

**Rejected alternative 1**
The modes on wide screens only.
It was the earlier form and waited for a touch layout, but it gave way when narrow screens got every operation of wide ones ([Give Narrow Screens Every Operation of Wide Screens, Reached by Touch](#give-narrow-screens-every-operation-of-wide-screens-reached-by-touch)).

**Rejected alternative 2**
A presentation mode of the listing that hides the tree, the info panel, and the status bar.
It needs no viewer change, but tiles stay square and the management skeleton has to be restored for every operation, so we rejected it.

**Rejected alternative 3**
Entering a gallery with a button and `g`, with a small toggle at the bottom right and no header.
It gives the most margin, but the way back is hidden and there are two levels of switching, so we rejected it.

**Rejected alternative 4**
Choosing the display mode in the viewer settings panel.
It adds no buttons, but it takes too many operations to compare modes while viewing, so we rejected it.

#### Lay Out Gallery Mode from Loaded Thumbnails

**Decision**
Gallery mode uses `fit` thumbnails, takes each aspect ratio from the loaded thumbnail, and lays out unread items as squares (§3.4).

**Reason**
The listing API does not return dimensions, and adding them would require reading every file's header at every listing ([Make Tiles Square and Switch Between Crop and Whole Display](#make-tiles-square-and-switch-between-crop-and-whole-display)). Only the items near the viewed position need an aspect ratio, and the thumbnail that is requested for display anyway has it, so no API changes.
Thumbnails are also much lighter than display images when several are visible at once. Their limit of 1024 pixels can look soft on a high-density screen, and focus mode is one double click away for looking closely.
Sizes change as thumbnails arrive, so the layout is kept by a position rather than by the first value it had (§3.4).
Each change recalculates the layout, and Chromium limits an element's width to 33,554,428 CSS px ([Chromium's width limit](../knowledge/chromium-scrollable-width.md)), which about 54,000 items of 600 CSS px with their gaps reach. So only a window around the viewed place is laid out, which keeps the cost of a recalculation fixed however long the listing is, and the position meter reaches the rest.

**Rejected alternative 1**
Adding dimensions to the listing response.
The layout would not move at all, but the cost is the one that kept justified tiles out, so we rejected it.

**Rejected alternative 2**
Requesting media info for the items near the viewed position.
No listing API changes, but each image needs another request that reads Exif, and a video needs ffprobe, only to place it, so we rejected it.

**Rejected alternative 3**
Laying out every position of the listing, as the filmstrip does.
A scrollbar could then jump anywhere, but its cost grows with the listing at every thumbnail, and positions past the browser's limit could not be reached, so we rejected it.

#### Keep Gallery Mode for Viewing, and Keep Video Playback Out of It

**Decision**
Gallery mode has no zoom, slideshow, rate mode, or inline video playback. Focus mode has all of them (§3.4).

**Reason**
Rate mode's arrow keys and the wheel's zoom would collide with moving and scrolling through items, and resolving them for several visible images would change what those operations mean. Focus mode already has them, one key or double click away.
Playing a video when it reaches the center would start a transcode just by scrolling past, so a video stays a thumbnail with flipbook playback until it is opened.

**Rejected alternative**
Every operation in gallery mode.
It is the most flexible, but it needs a target for zoom and a key scheme of its own, and the viewing itself gains little, so we rejected it.

#### Gather Every Image Want of a Tab in One Image Socket Client

**Decision**
One image socket client per tab merges the image wants of every part and sends them on one image socket (§4).

**Reason**
The listing, the filmstrip, the list, the info panel, the timeline, and the viewer each had their own queue, limited to 4 requests, and none saw what the others asked for. The same image was asked for in two sizes by the listing and the filmstrip, and the server decoded it twice, and the queues and the display images shared the browser's six connections to the daemon ([Image Socket Design §9.1](./image-socket.md#91-decided)).
With one client, the same image wanted by two parts is one item, and the server receives every want of the tab and merges them by source.

**Rejected alternative**
Letting each part open its own socket. The parts would keep their own state, but the server would see several connections and the tab would hold several sockets.

#### Keep Received Images in IndexedDB and Revalidate Them

**Decision**
The socket client keeps received images in IndexedDB with their `ETag`, with separate budgets for thumbnails and sprite sheets (256 MiB by default) and display images (512 MiB by default), which the Settings page changes per device (§3.12), drops the least recently used beyond the budget, revalidates each kept image when it is wanted, and deletes the cache on logout (§4).

**Reason**
The browser's HTTP cache does not keep what a WebSocket carries. Without a cache of its own, every reload and every new tab would transfer every image again. IndexedDB holds blobs with the fields needed to find and evict them, which the Cache API, keyed by request, does not.
Separate budgets keep the larger display images from pushing out the listing's thumbnails.

**Rejected alternative 1**
One budget for every kind. It is simpler, but opening many display images in the viewer would evict the listing's thumbnails.

**Rejected alternative 2**
Leaving eviction to the browser's storage quota. It needs no code, but the cache could take much of the device's storage, and what is evicted could not be controlled.

#### Line Up All the Listing's Entries in the Filmstrip

**Decision**
The filmstrip assigns the same width to every Entry of the current listing, lays them out in the same order as the listing, and reads only the pages of the range that became visible (§3.4). The width is the same for every Entry and is chosen from 5 levels by the filmstrip size.
Images and videos show thumbnails and can be moved to by clicking, and at the positions of other Entries, an icon showing the kind is shown.

**Reason**
A search can name any kind (§3.6), and in a Shelf `totalCount` counts every Entry the Filter keeps, so a listing can hold Entries other than images and videos.
How many images there are and where they are in the listing is not known until all pages are read.
If the filmstrip's positions are aligned with the listing's order, the overall width is decided from `totalCount` alone, and as with the listing, it can be displayed by reading only the page jumped to by scrolling (§3.5).
The width is not varied by Entry kind because the positions of Entries on unread pages are computed without knowing their kind.
Other Entries are not made targets for moving by click, to align with the rule limiting the targets of moving back and forth to images and videos (§3.4).
The cost is that in ranges where other Entries continue, only icons line up.
The number of images and videos is not known, so it also does not indicate which number the open Entry is.

**Rejected alternative 1**
A method that places the open image in the center and lines up only a few images before and after.
Picking from the loaded pages suffices and the cost on opening does not depend on the listing's size, but the only means of moving to a distant image would be repeating back and forth movement, so we rejected it.

**Rejected alternative 2**
A method that reads all pages when the viewer opens and lines up only images.
Only images would line up and which number could be shown, but for a listing of 50,000 items each opening would issue 250 requests, so we rejected it.

#### The Web Client Represents the Current Position with the URL Path

**Decision**
The web client puts the current Library and Library-relative path, or the open Shelf, in the URL path, and the Entry open in the viewer, the Shelf node, and a search in the query (§3.1).

**Reason**
Reload, bookmarks, and the browser's back operation can return to the same place.
Represented by path, the URL has the same shape as the Library's hierarchy, and the place is understood by reading it.
The daemon returns `index.html` for the web client's routes ([design.md §10.1](../design.md#101-web)), so representing by path needs no addition on the serving side.

**Rejected alternative 1**
A method that represents the position only by query string.
The daemon's fallback to `index.html` would not be needed, but the Library-relative path would become one percent-encoded value, and it would be hard to read the place from the URL, so we rejected it.

**Rejected alternative 2**
A method that does not put the position in the URL and holds it only in the screen's state.
No router would be needed, but on reload it would return to choosing a Library, and the back operation could not return to the previous folder, so we rejected it.

#### Generate the Web Client's API Types from openapi.yaml

**Decision**
The web client calls the API with types generated from `openapi.yaml` by openapi-typescript and openapi-fetch, which uses them.
The generated types are placed in the repository, and CI checks that there is no diff against the regenerated result.

**Reason**
As with the daemon, `openapi.yaml` is kept as the authoritative contract, and discrepancies between the contract and the web client can be detected by type checking and CI.
Only types are generated, and the runtime processing remains a thin wrapper around `fetch`.
Passing an `AbortSignal` to cancel a request and receiving responses as blobs can also be done as they are.

**Rejected alternative 1**
A method that generates a TypeScript API client with the same openapi-generator as the daemon.
The generator version could be aligned, but the output is large and class-centered, and the hand-written routes (file content) would end up being called directly with `fetch` anyway, so we rejected it.

**Rejected alternative 2**
A method that generates even TanStack Query hooks (orval).
The description of calls would shrink, but the generated output and its configuration would grow, and hand-written routes could not be handled in the same form, so we rejected it.

**Rejected alternative 3**
A method of writing the types and calls by hand.
Dependencies would not increase, but discrepancies with `openapi.yaml` could not be detected mechanically, so we rejected it.

#### Use TanStack Parts for the Web Client's State, Routing, and Virtual Scrolling

**Decision**
The web client holds data fetched from the server with TanStack Query, the correspondence between URLs and screens with TanStack Router, and the listing's virtual scrolling with TanStack Virtual.
The look is written with Tailwind, and the parts and key operations of the tree, grid, list, and viewer are built in-house.
Non-virtualized parts use shadcn/ui ("Use shadcn/ui for Parts Such as Menus and Dialogs" in this section).

**Reason**
TanStack Query handles per-folder listing caches, loading pages, sharing the same listing between the tree and the listing, and discarding everything at once on a 401, with ready-made mechanisms.
TanStack Router can check URL paths and queries with types.
TanStack Virtual returns the displayed range and scroll direction as they are, so the values passed to the image wants (§4) and page requests (§3.5) are easy to assemble.
We build the tree, grid, and list in-house so that, combined with virtual scrolling, they do not collide with the virtualization that a part library holds internally.

**Rejected alternative 1**
A method of holding server data with SWR.
It is smaller, but handling of mutating requests and the discarding after them, and cancellation of requests, is weaker than TanStack Query, so we rejected it.

**Rejected alternative 2**
A method of handling URLs with React Router.
It has more users and information, but we would have to write the typing of queries ourselves, so we rejected it.

**Rejected alternative 3**
A method that virtualizes the grid with react-virtuoso.
It even provides additional page loading, but internal state such as scroll direction is hard to extract, and the values to pass to the image wants are hard to assemble, so we rejected it.

**Rejected alternative 4**
A method that builds the tree and dialogs with React Aria Components.
Accessibility and key operations could be delegated, but it has its own virtualization and is hard to use together with TanStack Virtual, so we rejected it.

#### Open the Web Client's Viewer as a Browser Modal

**Decision**
The web client's viewer is opened with `dialog.showModal()` and makes the background inoperable.
Tab and Shift+Tab cycle among valid operable elements, and after closing, focus is returned to the element from before opening if it remains.

**Reason**
If focus is on the background, the same arrow keys move both the listing and the viewer.
By using the browser's modal mechanism and handling the focus cycle and restoration in a shared part, the same key operations are kept for images and videos.

#### Draw the Viewer's Confirmation Dialogs, Menus, and Toasts Inside the Outer Frame Element

**Decision**
The viewer's confirmation dialogs, menus, info sheet, and toasts are drawn inside the outer frame element within the modal `dialog`.
The target of full-screen display is also made that outer frame element.
For the viewer's result toasts, a dedicated `Toaster` is placed inside the outer frame element.

**Reason**
While the browser's modal is open, elements drawn outside the `dialog` end up behind it and cannot be operated.
The `dialog` element itself cannot be made full screen, but an element that is its descendant can, and elements drawn inside it are also visible and operable in full screen ([Measurements of Chromium](../knowledge/chromium-modal-dialog-fullscreen.md)).
If aligned to the outer frame element, the header, filmstrip, confirmation dialogs, menus, info sheet, and toasts are seen in the same place in both modal and full screen.
In the confirmation dialogs and menus inside the outer frame, the Esc `keydown` reaches the viewer even after Radix handles it, and a Tab reaches the `Modal` cycle, so the viewer does not handle a `keydown` that has already been handled, and `Modal` does not handle a Tab inside ([Measurements of Radix](../knowledge/radix-nested-layer-events.md)).

**Rejected alternative 1**
A method that leaves the confirmation dialogs and menus drawn directly under `body`.
No change to the parts would be needed, but they would end up behind the viewer and could not be operated, so we rejected it.

**Rejected alternative 2**
A method that makes the modal `dialog` element itself full screen.
It would not need an added outer frame element, but the browser refuses it, so we rejected it.

#### The Info Panel Shows the Entry the Selection Holds and Requests Only Media Info

**Decision**
The selection holds a reference to the selected Entry.
The info panel shows the name, kind, size, modification date, and Library-relative path from that Entry, and requests only media info and the larger thumbnail (§3.8).

**Reason**
The selection holds the size and such at the time of selection, keyed by path (§3.5).
To look up an Entry from a path, one would have to search the listing's pages and check whether they are loaded, and when pages are discarded by a snapshot change, only the selection would remain.
If the selection holds a reference, items can be shown right after selecting, without adding requests, regardless of the state of the listing's data.
The Entry reference points to the same value as the listing's cache, so a copy of the Entry is not made for the selection.

**Rejected alternative 1**
A method that requests and shows the file's details from the selected path.
It can be obtained independently of the listing, but a request would go out each time one selects, and the display of items would wait for the request to complete, so we rejected it.

**Rejected alternative 2**
A method that looks up and shows the Entry of the selected path from the listing's data.
Requests would not increase, but the selection holds no position, so it would search the loaded pages exhaustively, and when pages are discarded by a snapshot change it would not be found, so we rejected it.

#### Save the Info Panel's Open/Closed State in the Browser

**Decision**
The info panel's open/closed state is saved in the browser's `localStorage`.
When opened for the first time, it is in the open state.

**Reason**
Whether one wants to keep it open differs with the device's screen size and way of use, and does not need to match the server's values.
Opening and closing is a preference for how to view the listing, and even if saving fails, browsing is not hindered.

**Rejected alternative 1**
A method that adds it to the display preferences and saves it on the server.
It would be consistent across devices, but it would need changes to the display preferences API and generated artifacts, and which of the wide and narrow sets to put it in would also have to be decided, so we rejected it.

**Rejected alternative 2**
A method that does not save and returns to the open state at every reload.
The implementation is the simplest, but a user who wants to use it collapsed would have to collapse it again at every reload, so we rejected it.

#### The Timeline Does Not Reserve the Overall Height and Reads the Continuation

**Decision**
The timeline Layout sets no upper limit on count, does not reserve the overall height in advance, and reads the continuation above and below according to scrolling (§3.10).

**Reason**
If images inside archives are also listed, the count can reach millions.
If the overall height were reserved, one element's height would exceed the browser's limit and the end could no longer be displayed.
Jumping to distant periods is covered by the list of years and months.
The decision that the folder view's listing reserves the overall height ("Reserve the Listing's Overall Height in Advance and Read Only the Pages in the Visible Range" in this section) is not applied to the timeline.

**Rejected alternative 1**
A method that puts an upper limit of around 200,000 items and reserves the overall height as in folder view.
The current listing part could be used as is, but the part beyond the limit would be cut off, and in Libraries with many archives the whole could not be surveyed, so we rejected it.

**Rejected alternative 2**
A method that sets the upper limit at several hundred thousand items, which does not reach the height limit.
The current structure could mostly be used, but with small tiles and on narrow screens the limit would come first, so the count limit would have to be held per screen condition, and we rejected it.

#### Put Daily Headings in the Timeline

**Decision**
The timeline Layout's grid inserts a heading and breaks the row each time the day changes (§3.10).

**Reason**
The presentation is the same as a photo app's, and when the photos are from is understood at a glance.
The cost is that when days with few photos continue, there are many empty rows and headings.

**Rejected alternative 1**
A method that inserts a heading each time the month changes.
Tiles would be packed and the granularity would match the list of years and months, but the day taken would be checked in the info panel or viewer, so we rejected it.

**Rejected alternative 2**
A method that inserts no headings and lines up tiles without a break.
It is the densest, but when the photos are from could be known only from the highlight in the list of years and months, so we rejected it.

#### The Timeline Is Grid Only and Ordered Newest First

**Decision**
The timeline Layout is a grid, and the order is fixed to newest first (§3.10).

**Reason**
The timeline is a listing for viewing, and old periods can be jumped to from the list of years and months.
The timeline's parts can be kept to one.

**Rejected alternative 1**
A method that allows switching between newest first and oldest first.
One could view from the oldest in order, but the list of years and months and the direction of the headings would also have to be switched to match, so we rejected it.

**Rejected alternative 2**
A method that also allows choosing a list with columns for name, date and time, location, and size.
It would be easy to tell apart by location, but the timeline's parts would become two, the grid and the list, so we rejected it.

#### The Timeline's Filmstrip Reads the Continuation

**Decision**
The filmstrip of the viewer opened from the timeline Layout lines up the range read and reads the continuation when scrolled to the end (§3.10).

**Reason**
The timeline has no upper limit on count, so the structure that decides the overall width from `totalCount` ("Line Up All the Listing's Entries in the Filmstrip" in this section) cannot be used.
If the same loading as the grid is used, one can move to distant photos with the same operation as folder view.

**Rejected alternative 1**
A method that does not show the filmstrip when opened from the timeline.
The implementation is small, but to move to a distant photo one would have to close the viewer and choose again from the grid, so we rejected it.

**Rejected alternative 2**
A method that lines up only a few images before and after the open image.
Reading the continuation would not be needed, but it becomes the same as the method rejected because there would be no means of moving to distant images in folder view, so we rejected it.

<a id="tree-progressive-disclosure"></a>
#### Show the Tree in Stages and Limit the Child-Presence Check to the Visible Range

**Decision**
The tree updates its display in units of pages, and virtualizes and draws only the visible range and the prefetch margin.
The state of focus, selection, expansion, and scrolling is held by Entry path. When moving off screen by keyboard, the destination is displayed and then focused.
This change is introduced using the existing listing API, and does not make the design of the summary listing or the persistent index a precondition.

Unconfirmed nodes are displayed on the premise that they have children. Expansion by click reads the normal child listing, and is not made a two-stage process of waiting for the child probe and then requesting the listing.
The background probe targets only visible rows, cancels requests that left the screen, and eliminates duplicates. What is checked is whether there are folder-like children (including archives) lined up in the tree.
The dedicated shallow probe stops at the first matching Entry. Limits are set on the scanned count and the elapsed time, and when a limit is hit or it fails, it is left unconfirmed. A finding of none is settled only when the direct children could be checked to the end.
A listing snapshot is not built for the child check, and the all-pages listing API is not substituted. An archive is not extracted merely because of a probe, and if there is no existing index it stays unconfirmed.
Probes are placed at the lowest rank of the background budget. Authorization, the handling of hidden Entries, and invalidation after updates are aligned with listings.

**Reason**
In a tree of about 20,000 folders, about 19 seconds of processing was observed even after communication of all items ([measurement record](../measurements/2026-10-15-browse-performance.md#4-left-tree)).
The change that limits the amount of DOM generation to the displayed range can proceed independently of the listing API's full scan.
If the existing display of treating unconfirmed nodes as expandable is maintained, there is no need to examine the children of all nodes first. Limits on the visible range and on probes prevent the background check from becoming another large scan.

**Rejected alternative**
A method that requests child listings for all fetched folders and settles the expansion arrows first.
The child check alone would add requests and full scans proportional to the number of folders, so we do not adopt it.

<a id="summary-detail-hydration"></a>
#### Show Names First and Fill In Needed Details Later

**Decision**
For name order and kind order of direct children, the summary listing is used, and for size order, modification-date order, and recursive search, the existing detail listing is used. The query keys and snapshots of summary and detail are not mixed.
The grid and list read details in batches from the visible range and prefetch pages, and the tree reads the names needed for display first. Unfinished work that left the screen, and responses of a previous snapshot, are canceled.
Sizes and dates not yet fetched are displayed as not fetched. While metadata is unknown, mutating operations are not permitted, and it is judged by combining the Library's and archive's readonly with the readonly of the Entry that could be fetched.
Selecting by name and opening operations do not wait for details. For the display classification of images and videos, the extension is used as a hint only while details are not fetched, and after fetching, the server's contentType is followed. The archive hint always uses the server's value. Targets used by the info panel and the change menu have their details read with priority, and after fetching, the selection's attributes are also updated by path. If any are unfetched in the total, it is not displayed as a complete total size.
Adding details does not change the order by name and kind. When the kind or archive hint changes, the target listing is updated.
An authenticated capabilities query that does not depend on the target path is read first, and only when the feature is not provided does it fall back to the detail listing. A 404/405/501 of the capabilities query itself is treated as an old daemon, but errors of the listing and details after it answered that the feature is provided are not hidden by the fallback. Authentication, permission, and ordinary I/O errors are also not treated as compatibility issues.

**Reason**
It separates the first display from stat on all items while avoiding the wrong display of placeholder sizes or writable.

<a id="visible-child-probes"></a>
#### Check Whether There Are Children Shallowly, Only for Visible Rows

**Decision**
An unconfirmed folder-like Entry is displayed as expandable. Click reads the normal child listing immediately and does not wait for the probe to complete.
What is checked in the background is only visible rows, and requests that left the visible range are discarded if not yet sent and canceled if sent. The web client sends probes one request at a time, and uses backoff with an upper limit of 0.5 to 30 seconds for unconfirmed responses.
If there is an existing fresh summary index, the probe uses the count of folder-like children; otherwise, it uses a dedicated shallow enumeration that stops at the point it finds the first folder-like child. Archive hints are also counted as children, but it does not descend through symlinks.
It does not substitute reading all pages of the normal listing API. The handling of hidden Entries and authentication and boundaries are aligned with the normal listing.

A probe after authentication and path syntax validation is limited to at most 128 Entries and a response wait of 50 ms, including boundary checking and worker waiting, and returns unconfirmed if a slot cannot be obtained, the count or time is exceeded, or it fails midway. Empty is settled only when the target's direct children could be checked to EOF.
A blocking syscall that exceeded the time is not treated as forcibly stopped; the shared slot is held until it actually returns, and it does not move on to the next Entry.
An archive is checked only when an already opened index can be used, and expansion or building a new heavy index is not started merely for a probe.
Unknown versions and local updates within the last 2 seconds return unconfirmed and the result is not retained. When reflecting our own changes, the server's probe results are also invalidated. Retention is at most 4096 targets and 30 seconds, and is discarded if the version changes.
Check results are tied to the source's version, and the web client discards them if the parent listing's snapshot changes. The server attaches the remaining validity time maxAgeMs to the response, and the web client does not retain results beyond it. The validity is measured from receiving the response, and a retained result resent does not get a new 30 seconds. After expiry, visible rows are checked again. The maxAgeMs of unconfirmed is 0.
If capabilities' childProbes is false, or the capabilities query is not provided in an old daemon, it does not probe, stays unconfirmed, and uses the normal child listing.

**Reason**
Unconfirmed is not misjudged as empty, and folder checks of all 20,000 items do not become new background load.

#### Add Double Tap and a Downward Swipe to the Viewer's Touch Operations

**Decision**
In addition to left and right flicks and pinch, the viewer accepts a double tap to switch zoom and a downward swipe to close (§3.4).
Flicks and the swipe are accepted only while the image is shown whole, and not in the video viewer.
The gestures are recognized with the Pointer Events the viewer already uses for dragging, without adding a gesture library.

**Reason**
A narrow screen fetches the original image only on zoom by default, and a double tap reaches the enlarged view with one hand.
A downward swipe closes the viewer without reaching for the button at the top of a phone screen.
Taking the gestures in the image area keeps them from starting the browser's pull-to-refresh, which a downward swipe would otherwise collide with.
Limiting flicks and the swipe to the whole view keeps them from competing with dragging a zoomed image, and keeping them off videos keeps them from competing with the player's seek bar.
The set of gestures is small, so recognizing them in the existing pointer handling does not need a dependency.

**Rejected alternative 1**
A method that implements only left and right flicks and pinch.
There would be fewer gestures to tell apart, but reaching the enlarged view and closing would need two fingers or the button at the top, so we rejected it.

**Rejected alternative 2**
A method that also moves back and forth among videos with flicks.
Movement would be the same for images and videos, but a horizontal drag on the seek bar would be taken as a flick, so we rejected it.

#### Enter Through the Libraries and the Shelves

**Decision**
The top-level entrances of every client are the Libraries, the Shelves, and the settings.
Search is not an entrance of its own: it narrows what the folder or the Shelf being viewed lists ([Search Narrows What Is Being Viewed, for the Moment](#search-narrows-what-is-being-viewed-for-the-moment)).
A default Shelf named Timeline is created whose locations are the Libraries chosen in `timelineLibraries` that still exist, or every Library at its creation when none is saved or none remains, with the six default exclusion patterns, the insides of archives read, images and videos in its Shelf filter, and the Shelf type timeline ([design.md §6.5](../design.md#65-shelves-and-folder-settings)).
The owner can edit and delete it like any other Shelf.
This replaces the switch of three choices between folder view, the timeline, and search mode.

**Reason**
The two entrances follow the two ways of browsing ([design.md §11.1](../design.md#browse-through-the-tree-and-shelves)).
With the default Shelf, an owner who only wants to look through photos by date sees the timeline from the first use, without composing anything.
It can be changed like any Shelf, because Pxna does not keep anything in the owner's way that the owner cannot change.

**Rejected alternative 1**
Keeping search and the timeline at the top level and letting each be saved as a Shelf.
The present screens would stay, but three entrances would show what is one concept, so we rejected it.

**Rejected alternative 2**
Shelves only, with no default Shelf.
It is the purest form, but an owner would have to build a timeline before seeing one, so we rejected it.

**Rejected alternative 3**
Keeping the timeline's Libraries in the display preferences as the chosen ones.
It saved the choice without a URL, but it gave way when the timeline became a Shelf, whose locations hold the choice.

#### Open an Archive as a Folder, and Keep Layouts Apart from Opening

**Decision**
The Layouts are the grid, the list, and the timeline.
Whether a listing shows folders and archives as tiles or a flat set of files follows the Scope's choice of descendants.
Opening an archive always shows its contents as a folder, and no setting opens it in the viewer (§3.4).

**Reason**
What is listed and how it is arranged are then two settings that do not overlap, and what opening does is fixed.
Opening the viewer at an archive's first page saved one tap over opening the archive and its first image, but it needed a setting resolved over three layers, "フォルダとして開く" (Open as folder) to undo it, and a separate path in both clients that pushed the archive's listing under the viewer; that cost more than the tap.
Reading an archive as a book is a reader's work, which waits for its own design (§5.2 "Reading an Archive as a Book").
A shelf of books is a Scope of several folders in the grid, and larger covers come from the tile size and shape the grid already has.

**Rejected alternative 1**
How an archive opens as a display setting, resolved over the display preferences, the folder settings, and the Shelf, opening the viewer at the first page.
It was the earlier form and opened a shelf of books in the viewer from any client, but it gave way for the cost above.

**Rejected alternative 2**
"ビューアで開く" (Open in viewer) in the context menu of an archive, without a setting.
It would keep one tap for a reader, but most of the separate path would stay for it, so we rejected it.

**Rejected alternative 3**
A bookshelf Layout that shows covers and opens archives in the viewer.
It is easy to explain, but it would mix how Entries are arranged with what opening does, so we rejected it.

**Rejected alternative 4**
Separate Layouts for a grid of folders and a flat grid.
They would repeat the Scope's choice of descendants and allow contradictory pairs, so we rejected it.

#### Switch Between the Libraries and the Shelves with Tabs in the Left Area

**Decision**
The left area has the tabs "Library" and "Shelf": the Library tab holds the tree of Libraries and the listing shows folder view, and the Shelf tab holds the list of Shelves with the button that creates one and the conditions panel, and the listing shows the open Shelf (§3.1).
The tab and the listing change together.
The toolbar has no switch between modes.

**Reason**
Each tab gives its navigation the full height of the left area: the tree of a Library and the tree under a normal Shelf both grow deep, and the conditions panel needs room below the Shelves.
Changing the listing with the tab keeps what the left area shows and what the listing shows the same, so a Shelf's conditions are never shown beside a folder's listing.
Each tab opens the place last opened in it ([Open the Place Last Opened When the Tab Is Switched](#open-the-place-last-opened-when-the-tab-is-switched)), so moving between a folder and a Shelf stays one press.

**Rejected alternative 1**
The tree of Libraries above and the list of Shelves below in one column, with the conditions in a bar above the listing.
It was the earlier form and kept both in sight, but a normal Shelf's tree and the conditions would have shared the height with the Library tree, so it gave way to the tabs.

**Rejected alternative 2**
Tabs that change only the left area and leave the listing as it is.
The owner could look at the Library tree while a Shelf is listed, but the conditions panel would disappear while its Shelf is still listed, or stay beside a listing the tab does not name, so we rejected it.

**Rejected alternative 3**
The toolbar's switch of three choices between folder view, the timeline, and search mode.
It was the earlier form and showed the current mode at a glance, but it gave way when the timeline and search became Shelves.

#### Open the Place Last Opened When the Tab Is Switched

**Decision**
Switching to the Library tab opens the folder last opened in folder view, and switching to the Shelf tab opens the Shelf and the Shelf node last opened, both saved per device in `localStorage`; without a saved Shelf that still exists, the Shelf tab opens the default Shelf, or else the first Shelf (§3.1).
Each tab is a link to its own entrance, `/` and `/shelves`, which redirect to that place, so the place is decided in one spot per tab and a tab can be opened in another browser tab.
The tab already selected is not followed again, so pressing it does not move the owner from a place opened by hand to the saved one.

**Reason**
Both tabs follow one rule, and the last folder was already saved for `/`; the Shelf tab gets the same kind of entrance.
A device keeps its own place, as it keeps the widths of the left area and the info panel.

**Rejected alternative 1**
Remembering the last Shelf only while the browser tab is open.
Less would be saved, but the two tabs would remember in different ways, and a reload would lose the Shelf, so we rejected it.

**Rejected alternative 2**
Opening no Shelf and showing only the list of Shelves.
It is predictable, but every switch would need one more press before anything is listed, so we rejected it.

#### List a Normal Shelf's Direct Children, and Expand Every Shelf's Tree

**Decision**
A normal Shelf's row lists the direct children of its locations, and a Shelf node lists the direct children of that node; the listing reads no descendants and keeps no name condition. A timeline Shelf reads descendants and the insides of archives by its type (§3.6).
The tree under a normal Shelf's row opens from every Shelf, open or not, to its locations and the folders and archives under them, without the exclusion patterns. Several Shelves can be expanded at once, opening a Shelf expands it, and the expanded ids are saved per device in `localStorage` under `pxna.expandedShelves`. A Shelf that is not open shows its tree for looking and moving only, and pressing a node opens that Shelf at the node; a timeline Shelf's row opens to its years and months in the same way, and pressing a month opens it at that month (§3.10).

**Reason**
A normal Shelf is a way to browse a set of folders, so the direct children of the place being looked at are what a folder view would show, and the tree is where the owner goes deeper.
Not reading descendants keeps the listing quick, keeps the location column from repeating a folder on every tile, and removes the partial-result notice that a cut-off walk shows.
Expanding a Shelf that is not open lets the owner compare what several Shelves hold before opening one, without giving an unopened Shelf a current folder or a draft.

**Rejected alternative 1**
Reading descendants in a normal Shelf, as it did before.
The listing would show Entries from every depth, need the location column, and stop at the recursion limit with a partial-result notice, so it gave way.

**Rejected alternative 2**
Only the open Shelf's row expanding.
It is simpler, but the owner could not look inside another Shelf without opening it, so we rejected it.

**Rejected alternative 3**
Expanding a Shelf by opening it.
It is one press, but the owner could not look inside a Shelf without leaving the current one, so we rejected it.

**Rejected alternative 4**
A tree whose folders open in folder view.
A Shelf would be a set of bookmarks, and its conditions would be lost as soon as a folder is opened, so we rejected it.

**Rejected alternative 5**
Sending the exclusion patterns with the request that reads a folder's children, so that the daemon leaves them out.
The tree would need no filter of its own, but the summary listing the tree reads would key its snapshots by the patterns too, and the check of whether a folder has children would still count them, so we rejected it for a filter in the tree.

#### Edit a Shelf's Conditions in a Panel Below the List of Shelves

**Decision**
A Shelf's type, locations, exclusion patterns, and Shelf filter are edited in the conditions panel below the list of Shelves in the Shelf tab, which changes its height and folds; a change applies to the listing at once, and "保存" (Save) and "元に戻す" (Revert) are shown while the Shelf has changes (§3.6).
On narrow screens, the panel is at the bottom of the left drawer.

**Reason**
The conditions belong to the Shelf, so the panel shows them below the Shelf's row, where the owner chose the Shelf, and the listing keeps its height.
A search, which is not saved, has its own bar above the listing ([Search Narrows What Is Being Viewed, for the Moment](#search-narrows-what-is-being-viewed-for-the-moment)), so what is saved and what is not are edited in different places.
The same panel in the drawer means a narrow screen has no arrangement of its own to learn.

**Rejected alternative 1**
A bar above the listing that folds into one row, with the name terms in a row below the header and the rest in a sheet on narrow screens.
It was the earlier form and sat with the listing it narrows, but it took height from the listing and held both what is saved and what is searched, which became separate, so it gave way to the panel.

**Rejected alternative 2**
A panel below the tree in the Library tab too, which shows the folder settings.
The bottom of the left area would always hold the settings of what is listed, but the folder settings would move out of the display menu, where they are changed with the values they save ([Save Folder Settings from the Display Menu](#save-folder-settings-from-the-display-menu)), so we rejected it.

**Rejected alternative 3**
Putting the conditions in the left area in place of the tree, as search mode did.
The conditions had the full height of the left area, but the Libraries and the other Shelves would disappear while a Shelf is edited, so it gave way.

**Rejected alternative 4**
Editing a Shelf in a dialog.
The listing would not change while a Shelf is edited, but the effect of a change would be seen only after closing the dialog, so we rejected it.

#### Group a Shelf's Conditions by Type, Target, and Narrowing

**Decision**
The conditions panel shows three groups: "種別" (Type) with the Shelf type, "対象" (Target) with the locations and exclusion patterns, and "絞り込み" (Narrowing) with the kinds, rating, and tags (§3.6).
The group headings are not collapsible; the panel as a whole still folds.

**Reason**
The panel had grown into one column in which a saved condition, a scope choice, and a search term sat together, and the owner could not tell which choices decided what was read from which choices narrowed it.
Separating the type, the target, and the narrowing matches the order in which a Shelf is composed, and leaves the whole panel foldable for the screens that need the height.
The name term was removed because a name is a search that is not saved, so the narrowing group holds only what a Shelf keeps.

**Rejected alternative 1**
One ungrouped column, with separators only.
It would add less structure, but the three kinds of choice would still run together, so it gave way.

**Rejected alternative 2**
A collapsible section for every setting.
It would let each section be closed, but the owner would open and close sections to reach a handful of fields, and the panel already folds as a whole, so we rejected it.

#### Choose Locations from a Tree and Type Exclusion Patterns

**Decision**
A Shelf's locations are chosen in a popover with the tree of every Library, where each folder and archive has a checkbox. "Shelf に追加…" (Add to Shelf…) in a folder's or archive's context menu adds it as a location of a chosen Shelf (§3.6).
A Shelf's exclusion patterns are typed into a list in the panel as glob strings, with an editor and × for each; a pattern whose first segment is a Library name applies to that Library, and any other pattern applies to every Library. The context menu has no "無視リストに追加" (Add to ignore list).

**Reason**
A Shelf names folders spread over Libraries, so the locations are chosen in any Library, and the tree is the shape in which the owner already finds folders.
A pattern such as `**/@eaDir/**` has to leave out a folder of the same name wherever it appears, which a tree of places cannot say without choosing every occurrence. A pattern is a string the owner can read and change in one place, and it does not move with the tree ([Listing and Search Design §5.3](./listing.md#53-listing-several-locations)).
Adding a location from the menu starts from the folder the owner is looking at, which is how a Shelf grows while walking the tree.

**Rejected alternative 1**
Choosing a location only while one Library is searched, as search mode did.
It kept the request simple, but it gave way when a Scope came to have locations in several Libraries.

**Rejected alternative 2**
Adding locations only from the context menu.
There would be no tree in a popover, but removing or reviewing the locations of a Shelf would have no place, so we rejected it.

**Rejected alternative 3**
Excluding by places chosen from the tree, as the earlier ignore list did.
A particular folder was easy to exclude, but every folder of a name such as `@eaDir` had to be chosen again wherever it appeared, and a move had to reassign the places, so the patterns gave way.

#### Show the Shelf, Its Start, and the Path in the Breadcrumb

**Decision**
The wide toolbar's breadcrumb follows the logo directly, and in a Shelf it shows the Shelf's name, the start that contains the open node, and the path from that start; each item before the last leads to that place, and a Shelf with no open node shows only its name (§3.1, §3.6). The narrow header keeps the Shelf's name alone.
The start is the deepest location of the Shelf in the same Library that contains the node; when it is the Library root, the Library name stands for it, and when no location contains the node, the Library root stands for the start. The logo no longer reserves the width of the left area, so the breadcrumb starts where the logo ends rather than at the edge of the listing.

**Reason**
A Shelf spans locations and Libraries, so the Shelf's name alone does not say where the listing is, and the Library name alone would lose which Shelf is open.
Starting the path at the start keeps the breadcrumb short while still allowing every level above the listing to be reached, as folder view's breadcrumb does.
The fixed width left a gap between the logo and the breadcrumb that carried no meaning, and the breadcrumb needs the room when a Shelf's path is long.

**Rejected alternative 1**
Showing only the Shelf's name.
It is short, but the path of the open node would be readable only from the tree, so we rejected it.

**Rejected alternative 2**
Showing the Library name and the full Library-relative path.
It is unambiguous, but it repeats the start's path and grows long, so the start-relative form gave way.

**Rejected alternative 3**
Keeping the logo at the width of the left area.
It aligned the breadcrumb with the listing, but the gap was what the owner noticed, so we rejected it.

#### Put a Shelf's id in the URL, and Its Node and a Search in the Query

**Decision**
A Shelf is at `/shelves/{id}` with only `node`, `view`, `month`, and the queries of a search in the query, and a search in folder view is in the query of the folder's `/browse/...` URL (§3.1, §3.6).
A path the router does not know opens `/`.

**Reason**
A Shelf is the daemon's, so its URL stays the same when it is edited, and a shared or reloaded URL shows its current conditions.
A search exists only in its URL, so reload and the back operation return to the same listing.
Pxna has one owner, who rarely keeps old URLs, so a path that is no longer known goes to the last folder instead of being translated.

**Rejected alternative 1**
Putting every condition in the URL of a Shelf too.
A URL would show exactly what was seen, but it would disagree with the Shelf as soon as the Shelf is edited elsewhere, so we rejected it.

**Rejected alternative 2**
Replacing the old URLs of search and the timeline, `/search`, `/search/{libraryId}`, `/timeline`, and `/timeline/{libraryId}`, with the listings they showed.
It was the earlier form and kept old bookmarks working, but each old form needed a translation and tests of its own, and a search over several locations has no present form to go to, so it gave way.

#### Do Not Apply Folder Settings Inside a Shelf

**Decision**
In a Shelf, the Layout, the sort, the tile size, and the thumbnail shape are resolved from the display preferences and the Shelf, without folder settings (§3.9).

**Reason**
A Shelf's listing spans folders, so no one folder's Layout, sort, or tile size could apply to it.

**Rejected alternative**
Applying the folder settings of the Shelf's location.
It would carry a folder's look into a Shelf of that folder, but with several locations there is no one folder to take them from, so we rejected it.

#### Make the Timeline a Shelf Type

**Decision**
A Shelf has the Shelf type normal or timeline, saved with it and changed in the conditions panel.
A timeline Shelf lists in the timeline Layout, names only images, videos, or both in its Filter's kind, and shows its years and months under its row; a normal Shelf lists in the grid or the list and shows its folders as a tree.
Folder view and folder settings offer the grid and the list only (§3.6, §3.9, §3.10).

**Reason**
The two kinds of Shelves are browsed in different ways, by date and by folder, and the left area shows each one's own navigation, so which kind a Shelf is belongs to the Shelf rather than to a display value.
Saving the type keeps the left area from changing when a value of the display menu changes.
The timeline order lists images and videos only ([Listing and Search Design §4.6](./listing.md#46-pages-in-timeline-date-order)), and folder view lists the direct children of every kind.

**Rejected alternative 1**
Taking the kind of a Shelf from its Layout, the timeline Layout being offered in a Shelf of images and videos.
It was the earlier form and stored nothing new, but choosing another Layout in the display menu would swap the tree under the Shelf for its months, so it gave way.

**Rejected alternative 2**
A Shelf type fixed when the Shelf is created.
The type would never change under the owner, but a Shelf made with the wrong type would have to be made again, so we rejected it.

**Rejected alternative 3**
Offering the timeline in folder view, over the images and videos of the folder.
It would be one choice in the same menu, but the folders and other files of the listing would disappear when it is chosen, so we rejected it.

#### Show a Timeline Shelf's Years and Months Under It in the Left Area

**Decision**
The row of every timeline Shelf in the list of Shelves expands to its years and months in the shape of the tree, whether or not it is open, and pressing a month rereads from that month (§3.10).

**Reason**
The list of years and months is the way to jump in time, and it belongs to the Shelf, so it sits under the Shelf, where the left area already shows the levels of a tree.

**Rejected alternative 1**
A popover from the toolbar that lists the months.
It would leave the left area as it is, but the months would be hidden while scrolling and the month being viewed would be seen only after a press, so we rejected it.

**Rejected alternative 2**
Replacing the tree with the years and months, as the timeline did.
It was the earlier form, but it gave way when the left area came to hold the navigation.

#### Save Folder Settings from the Display Menu

**Decision**
In folder view, the display menu has "このフォルダ以下に保存" (Save for this folder and below); while it is on, the menu's changes are saved as the current folder's settings, the menu names the folder a value is taken from, and "リセット" (Reset) removes the current folder's settings (§3.9).
The switch starts on exactly in a folder that has its own settings, a change saves only the changed value, and while the switch is off a value that a folder sets cannot be changed from the menu, the list's column headers, or the tile size shortcuts.

**Reason**
The values are the ones the menu already changes, so saving them for a folder is a choice of where they go, not a second editor.
Naming the folder a value comes from tells the owner where to change it.
Starting the switch from whether the folder has settings shows where a change will go before it is made, and saving only the changed value leaves the rest to follow the folders above and the display preferences.
A change to a value that a folder sets would be saved in the display preferences and change nothing on screen, so the menu does not offer it (§3.9).

**Rejected alternative 1**
A dialog for folder settings opened from a folder's context menu.
It could show every value at once, but the owner would edit the same values in two places, so we rejected it.

**Rejected alternative 2**
Keeping the switch on across folders while the tab is open.
It saves the habit of turning it on, but moving to another folder and changing a value would give that folder settings without the owner choosing to, so we rejected it.

**Rejected alternative 3**
Saving a change, while the switch is off, in the folder whose value it is.
It reaches the value in one step, but changes every folder under that one from a menu opened somewhere below it, so we rejected it.

#### Search Narrows What Is Being Viewed, for the Moment

**Decision**
A search narrows what folder view or the open Shelf lists, and is opened with the toolbar's search button or `/`.
In folder view it lists from the current folder, reading descendants unless "サブフォルダを含めない" (Do not include subfolders) is on; in a normal Shelf it keeps the Shelf's locations and exclusion patterns, always reads descendants, and takes "アーカイブの中も探す" (Also look inside archives) from the search bar; in a timeline Shelf it always reads descendants and the insides of archives; in both it joins the Shelf filter so that both hold.
It is put in the query of the URL, cleared when another folder, Shelf node, or Shelf is opened, and never saved (§3.6).

**Reason**
A search usually means a search where the owner is, and keeping it on the URL of that place leaves the owner there, while reload and the back operation still return to it.
A Shelf is what the owner keeps on purpose, so a search that is never saved keeps the two apart: typing a term never gives a Shelf changes to save.
Joining the two Filters keeps a search inside its Shelf, and not offering a choice the Shelf decides against keeps a search from widening a Shelf without the owner noticing.
Clearing it on a move means a listing is never narrowed by a search the owner did not make there.

**Rejected alternative 1**
Search as an Unsaved Shelf at `/search`, opened with the one last used, which "Shelf として保存" (Save as Shelf) turned into a Shelf.
It was the earlier form, with one concept for search and Shelves, but searching left the folder being viewed, and composing a Shelf and searching were the same state, so it gave way.

**Rejected alternative 2**
A search in a Shelf that replaces the Shelf's Filter.
The owner could look past the Shelf's own conditions for a moment, but the search would no longer narrow the Shelf, so we rejected it.

**Rejected alternative 3**
Keeping a search while moving between folders.
Many folders could be looked through narrowed to "未評価" (Unrated), but a folder opened later would be narrowed without the owner seeing why, so we rejected it.

**Rejected alternative 4**
A search of the direct children of the current folder only.
It is the filter of a file manager and is quick, but a deep Entry would be found only by moving to its folder, while "サブフォルダを含めない" gives the same in one press, so we rejected it.

**Rejected alternative 5**
A search of the whole Library from any folder.
It would give the same result anywhere, but it would have nothing to do with the folder being viewed, so we rejected it.

**Rejected alternative 6**
"Shelf として保存" in the search bar, which makes a Shelf of the current folder and the search.
A search could become a Shelf in one step, but it would be a second way to make a Shelf with rules of its own for what the folder and the switches become, so we rejected it.

**Rejected alternative 7**
Reading a rating or a kind of a Shelf's URL that the Shelf decides against as it is, which lists nothing for a kind the Shelf does not name and lets a rating replace the Shelf's.
It would follow the URL to the letter, but a hand-written or old URL would either widen the Shelf or show an empty listing with a bar that has no way to say why, so we rejected it and ignore what the bar does not offer.

#### Show the Search Conditions of a Wide Screen as Buttons That Open Popovers

**Decision**
On a wide screen, the search bar shows the kinds, the rating, the tags, and the Scope as buttons that show their values and open their choices in popovers, and wraps a whole button at a time when the listing is too narrow (§3.6).

**Reason**
The bar used to line up every choice after its label in one row that wrapped anywhere, so a label could end one line with its choices on the next, and a line could start in the middle of one condition and end in the next.
The tag words grow with the owner's tags, so a bar that shows every word cannot stay on one line however it is arranged.
A button per condition keeps the bar to one line in most widths, keeps what is in effect visible as the button's value and fill, and, when it does wrap, wraps units that cannot be read apart.

**Rejected alternative 1**
Keeping every choice in the bar, with each condition as a unit that does not break inside and separators between the units.
It needs no extra click, but the unit of the tags would still outgrow one line as the words grow, so we rejected it.

**Rejected alternative 2**
Two fixed lines, the field on the first and the conditions on the second.
The layout would not move, but it takes a second line even when no condition is used and leaves the tags as wide as before, so we rejected it.

**Rejected alternative 3**
One button that opens every condition, as the narrow screen's sheet does.
It is the most compact, but shows only the number of conditions in effect, not which, so we rejected it.

#### Create a Shelf by Naming It and Choosing Its Type

**Decision**
The button that creates a Shelf asks for a name and a Shelf type and saves the Shelf at once: a normal Shelf with the roots of every Library, their default exclusion patterns, and no descendants, and a timeline Shelf with the locations, exclusion patterns, and Filter that the default Shelf has. "新しい Shelf…" (New Shelf…) does the same with its folder as the only location. The Shelf is then edited in the conditions panel (§3.6).

**Reason**
Every Shelf is saved, so no Shelf exists on one screen only.
A normal Shelf without descendants reads only the direct children of the Libraries, so its first listing is quick before the owner chooses the locations.

**Rejected alternative**
A Shelf composed as a draft and saved when it is ready, as an Unsaved Shelf was.
Nothing would be saved until the owner is satisfied, but a Shelf with no row in the list would need its own row, URL, and Layout rules, so we rejected it.

#### Shelves Allow Operations Up to Renaming, and Putting Entries in an Open Node

**Decision**
In a Shelf, delete, download, cut, copy, rename, and "Show in folder" can be done, also on a selection that spans Libraries.
While a normal Shelf's node is open, new folder, paste, and upload go into it, and dropping Entries on a node of its tree or on a folder tile moves or copies them there, from a selection within one Library and into a folder of that Library. The Shelf's row and a timeline Shelf, which have no current folder, offer neither new folder, paste, nor upload (§3.6).
Renaming, moving, or deleting the open node or a folder above it leaves `node` as it is, and the Shelf lists it as a missing location.

**Reason**
While looking through a Shelf, one can delete a failed photo, save one locally, put one in the clipboard to move it, and fix a name, without moving to folder view.
A node names one folder, so it can be a destination as the current folder of folder view is, and a shelf of books can be organized while it is walked.
An Entry put in a node that the Shelf's conditions do not keep is not listed, which is the cost of organizing inside a Shelf.
Operations that need a destination cannot decide it on the Shelf's row, whose locations are several.
The Entries that the tree and the folder tiles take have to be dragged from the Shelf's listing, since the Library tree is in the other tab, so a normal Shelf's listing is dragged as folder view's is, within one Library.
`node` is a place in the URL like folder view's path, which folder view does not rewrite when its folder is renamed, moved, or deleted, so a Shelf keeps it as well, and the missing location it lists is the state that §3.6 already designs.
In the timeline Layout the order is decided by timeline date, so a rename does not move an Entry far; among Entries with the same timeline date they are ordered by path, so positions may swap.

**Rejected alternative 1**
Only browsing in a Shelf and doing all operations in folder view.
The implementation is the smallest, but to delete an unwanted photo one would have to move to folder view each time, so we rejected it.

**Rejected alternative 2**
Up to delete, download, cut, and copy, without rename.
It avoids name editing in a Shelf, but one would have to move to folder view merely to fix a name, so we rejected it.

**Rejected alternative 3**
Up to renaming everywhere in a Shelf, with nothing put in it.
It was the earlier form, when a Shelf had no nodes, and nothing put in a Shelf could go unlisted, but organizing a shelf of books would mean moving to folder view for each folder, so it gave way.

**Rejected alternative 4**
New folder, paste, and upload in an open node, without drops on the nodes.
There would be less to build, but the tree under a Shelf would look like the Library tree and refuse what the Library tree accepts, so we rejected it.

**Rejected alternative 5**
Dragging a selection that spans Libraries, with a source per Library, onto a node of any Library.
Cut and paste already sends the Entries of each Library in turn, but a drag would move Entries between Libraries in the background without the clipboard's step, and folder view's tree refuses a drop from another Library, so we kept the drag within one Library and left cross-Library moves to cut and paste.

**Rejected alternative 6**
Rewriting `node` to the new path when the web client renames or moves the open node or a folder above it.
It would keep the listing, but a change by the daemon's own work, by another client, or by a move of a folder that is only an ancestor of a location could not be followed in the same way, and folder view does not follow its own folder either, so we rejected it for the missing location of §3.6.

### 5.2 Deferred

#### Whether to Show Counts on Folder Tiles

**Current state**
The tiles of folders and archives show only the representative thumbnail and the name.
The listing response does not have the number of Entries inside a folder.

**Why not decide now**
To show counts, the contents of each folder in the level being listed would have to be counted, and the cost of displaying one level would increase by the number of folders.
Whether counts are needed for viewing cannot be known until the screen has been used.

**Conditions for deciding**
When, after actually using it, situations arise repeatedly in which one wants to know the amount of contents before opening a folder.

#### Whether to Download Multiple Entries at Once

**Current state**
The web client's download targets only one file and fetches from the content API (§3.7).
There is no API that fetches multiple files and folders together.

**Why not decide now**
To fetch together, we would need to decide an API that bundles the selected Entries into a ZIP or similar and returns it as a stream, whether to compress, and how to handle Entries inside archives.
We do not know how much demand there is for taking things out together to local.

**Conditions for deciding**
When situations of taking multiple files or folders out to local arise repeatedly in actual use.

#### Reading an Archive as a Book

**Current state**
An archive opens as a folder, and its images and videos are viewed with the viewer of §3.4, one Entry at a time in the order of the archive's listing.
There is no reading direction, no two-page spread, and no way to resume at the page last read.

**Why not decide now**
How a book is read depends on the book: right-to-left or left-to-right, single pages or spreads, and a cover that stands alone; whether these come from the archive, from the folder settings, or from the owner each time is not chosen.
Resuming needs a reading position per archive, and whether it is stored by the daemon like folder settings, so that the phone and the desktop share it, or per device, is open, as is how a position survives an outside rename of the archive.
The iOS app reads books too ([design.md §11.1](../design.md#give-the-web-client-and-the-ios-app-the-same-operations)), so the reader should be designed once for both clients.

**Conditions for deciding**
When the Shelves are built and reading books in the viewer of §3.4 is the main use that falls short, or before either client builds a reader.

## 6. Current State and Remaining Work

### 6.1 Current Code

Summary listings and detail completion are implemented in [entries.ts](../../ui-web/src/library/entries.ts) and [listing.ts](../../ui-web/src/library/listing.ts). Support is confirmed with capabilities, and names and kinds are displayed first. The existence of children for visible rows is checked one request at a time by [ChildProbeQueue](../../ui-web/src/library/childProbes.ts). It cancels on leaving the screen and on snapshot change, and returns to unconfirmed after the remaining TTL. Waiting for a probe does not stop normal expansion.

The web client is a Vite SPA that the daemon serves from `[web] dir`.
It has initial setup and login, the toolbar (breadcrumb, search button, user menu), the left area with the tabs "Library" and "Shelf", the grid and list, the status bar, selection, the image socket client, flipbook playback of videos, and the image viewer.
The video viewer chooses direct playback or HLS from media info, and on closing ends playback and the transcode session.
The screen skeleton lines up the toolbar, the left area, the listing, and the status bar on a wide screen (the left area and the info panel change width with [ResizeHandle.tsx](../../ui-web/src/components/ResizeHandle.tsx)), and folds the left area into a drawer on a narrow screen ([AppShell.tsx](../../ui-web/src/components/AppShell.tsx)). The left area starts with the tabs "Library" and "Shelf" ([AppShell.tsx](../../ui-web/src/components/AppShell.tsx)), which are links to `/` and `/shelves`; a Shelf screen selects the Shelf tab and every other screen the Library tab, and pressing the selected tab opens nothing. The Library tab holds the tree, and the Shelf tab holds the Shelves that `GET /shelves` returns with the button that creates one, which asks for a name and a Shelf type in [NewShelfDialog.tsx](../../ui-web/src/components/NewShelfDialog.tsx) ([ShelfList.tsx](../../ui-web/src/components/ShelfList.tsx)), the tree or the years and months under every Shelf's row, and below them the open Shelf's conditions panel; the list keeps the default Shelf's id that `GET /shelves` returns. `/shelves` opens the Shelf saved under `pxna.lastShelf` as `{"id": …}` ([shelfReturn.ts](../../ui-web/src/library/shelfReturn.ts)) while it exists, else the default Shelf, else the first Shelf, and with none shows the Shelf tab with a hint; a saved Shelf's screen saves its id. The narrow drawer holds the same tabs, list, and panel, stays open when a tab is switched in it, until the destination mounts however long it takes to load, also when the question of discarding a Shelf's changes holds the navigation and "破棄" lets it go on, but not when "編集を続ける" cancels it or the drawer is closed first; the button that creates a Shelf leaves it open; opening a Shelf expands it, and pressing a node of a Shelf that is not open opens that Shelf there. The color scheme follows the OS's light and dark setting.
Display preferences wait for loading at the entrance of authenticated screens, and run with defaults if they cannot be read. Changes are written back as a whole when they have stopped for 500 ms, and on failure return to the saved values.
From the toolbar's settings menu ([SettingsMenu.tsx](../../ui-web/src/components/SettingsMenu.tsx)), the listing display, the grid's tile size, and the thumbnail shape can be chosen for the set currently in use, and so can sorting and how an archive opens, which are outside the sets. Wide and narrow screens are separate sets, and they switch when the screen width crosses 768 CSS px. The list's set does not show the tile size choice.
The folder settings are read at the same entrance and after each change of Entries, resolved, and written in [folderSettings.ts](../../ui-web/src/library/folderSettings.ts); when they cannot be read, they are held as unread, and nothing writes them. Folder view takes its Layout, tile size, thumbnail shape, sort, and how an archive opens from the current folder resolved over them, and its settings menu has "このフォルダ以下に保存" and "リセット", names the folder a value comes from, and disables, like the list's column headers and the tile size shortcuts, a value that a folder sets while the switch is off (§3.9).
Opening an archive from the grid or the list, in folder view or in a Shelf, follows how it opens, resolved from the Shelf, then the folder settings at or above it, then the display preferences; in the viewer, one `POST /entries` of images and videos finds its first one, and "フォルダとして開く" in the context menu of such an archive opens it as a folder ([EntryMenu.tsx](../../ui-web/src/components/EntryMenu.tsx)). The tree opens archives as folders (§3.4).
The listing's data is held per page by [library/listing.ts](../../ui-web/src/library/listing.ts). It reserves the overall height from the first page's `totalCount`, and reads the pages containing the visible rows and one screen of prefetch rows in the scrolling direction, 200 items at a time by `offset`. It shows frames at unread positions and cancels requests for pages that left the targets.
The grid lines up square tiles following the tile size level. The list, on a wide screen, has the 5 columns of small thumbnail, name, modification date, size, and kind with sort headings, whose widths [listColumns.ts](../../ui-web/src/library/listColumns.ts) reads, saves, and turns into the grid template shared by the headings and the rows, with a [ResizeHandle.tsx](../../ui-web/src/components/ResizeHandle.tsx) on the right edge of each heading and a context menu on the heading, both following `nextColumnWidth` of listColumns.ts for a column that has shrunk, and on a narrow screen shows no headings and lines up two-line rows of the name and "更新日時 · サイズ" (modification date · size). On a narrow screen, a single tap on a tile or list row opens it ([useEntryInteraction.ts](../../ui-web/src/library/useEntryInteraction.ts)).
When the folder, sorting, listing display, or a Shelf's conditions change, the display returns to starting from the top. When a page with a different snapshot id arrives, the other pages are discarded and the needed range is reread, keeping the scroll position.
Range selection reads unread pages first, shows progress in the status bar, and selects after reading finishes. Loading is canceled by another operation, a folder move, or a snapshot change. It holds the selected paths and the size, kind, and changeability at the time of selection, so the count and total size, the destination of operations, and the selectable state can be decided regardless of the pages being loaded. On sorting and snapshot change only the location is discarded, and on changes of the folder, listing display, or a Shelf's conditions the selection is cleared.
A Shelf at `/shelves/{id}` is one screen in [ShelfPage.tsx](../../ui-web/src/pages/ShelfPage.tsx). Its type, its scope and filter, and display values are read from `GET /shelves` ([shelves.ts](../../ui-web/src/library/shelves.ts)), and its URL carries `node`, `view`, `month`, and the queries of a search (§3.6, [location.ts](../../ui-web/src/location.ts)). A Shelf's Layout, sort, tile size, and thumbnail shape are taken value by value from the Shelf and then the display preferences, the Layout being the grid or the list, and a timeline Shelf lists in the timeline Layout whatever it sets. In a Shelf, the settings menu ([SettingsMenu.tsx](../../ui-web/src/components/SettingsMenu.tsx)) and the list's sort headings show and change the Shelf's values instead of the display preferences, and the changes go into its draft. A Shelf spans Libraries, so its Entries carry `/{libraryId}{Library-relative path}` as their path, and it shares the grid, list, viewer, selection, info panel, and Entry operations of §3.6.
The conditions panel ([ShelfConditionsPanel.tsx](../../ui-web/src/components/ShelfConditionsPanel.tsx)) is in the Shelf tab below the list of Shelves and holds three groups: "種別" (Type) with the Shelf type; "対象" (Target) with the locations as a list with × whose "追加…" opens a popover with the checkbox mode of [Tree.tsx](../../ui-web/src/components/Tree.tsx) over every Library, and the exclusion patterns as editable glob strings with an add field and ×; and "絞り込み" (Narrowing) with the kinds, the rating, and a button that opens a checkbox per tag word in a popover. Choosing the timeline type keeps only the images and videos among the chosen kinds, or names both when none is chosen. The panel has no subfolder choice, no archive choice, and no name field. Its handle on the top edge changes the height of its body, 280 CSS px at first and 96 to 640, by dragging and with the up and down keys, and its heading folds it; the height and whether it is folded are saved in `localStorage` under `pxna.conditionsHeight` and `pxna.conditionsFolded` ([conditionsPanel.ts](../../ui-web/src/library/conditionsPanel.ts)). A Shelf applies a change to the listing and holds the whole Shelf value, its type included, as a draft; a Shelf just created opens with the panel unfolded, once ([conditionsPanel.ts](../../ui-web/src/library/conditionsPanel.ts)); while the draft differs from the saved value, the panel ends with "保存", which replaces the Shelf whole, and "元に戻す", and leaving the Shelf asks whether to discard the draft, through the router's blocker for navigations and a `beforeunload` listener for reloading and closing; moving the viewer within the Shelf does not ask. A failed save keeps the draft and shows a toast.
The search bar ([SearchBar.tsx](../../ui-web/src/components/SearchBar.tsx)) is above the listing of folder view and of a Shelf, and is opened by the toolbar's search button ([Toolbar.tsx](../../ui-web/src/components/Toolbar.tsx)) and by `/` on a wide screen, which [useSearchBar.ts](../../ui-web/src/library/useSearchBar.ts) holds with the rule that moving to another place closes it. It uses the fields of the conditions panel: on a wide screen it puts the kinds, the rating, the tags, and, in folder view and a normal Shelf, the Scope choices in popovers opened by the `ConditionButton`s that show their values after the field for name terms, with the fields' `bare` layout and the tags' `TagsChoices`, which the tags of the panel and of the narrow sheet open too, in an area that wraps a whole button at a time beside the "×"; on a narrow screen it puts the field in a row below the header and the other conditions in a sheet whose button shows their number. The search is read from and written to the URL by `searchConditions` and `browseHref` and `shelfHref` in [location.ts](../../ui-web/src/location.ts), name terms after 300 ms ([useDebouncedParam.ts](../../ui-web/src/library/useDebouncedParam.ts)) and the other conditions at once, replacing the URL. Folder view lists a search through `fetchFolderSearchPage` in [entries.ts](../../ui-web/src/library/entries.ts), whose Entries keep their Library-relative paths, so the operations of the current folder stay; a normal Shelf lists its direct children with the search joined by `shelfListing` in [shelves.ts](../../ui-web/src/library/shelves.ts), whose search reads descendants and takes the archive choice from the bar, and a timeline Shelf reads descendants and the insides of archives; the search is never part of its draft. "このフォルダ内を検索" in the context menus of the tree and of the listing (`searchInFolder` in useSearchBar.ts) moves to the folder with a token in the history state of that move, and the bar of the place that the token names opens once when it shows that location; a move that is cancelled by a blocker, or that ends elsewhere, leaves a token that no location carries, and only the latest request is kept. Back, forward, and reload onto the entry open nothing, since the token is used once. When the folder is already shown, the move replaces its location.
The paged listing store in [listing.ts](../../ui-web/src/library/listing.ts) reads either a folder or a Shelf (`ListingSource`), and the Scope and Filter built from a Shelf are sent to `listEntries` through `fetchShelfPage` in [entries.ts](../../ui-web/src/library/entries.ts), which turns each Entry's path into the keyed path and keeps the walked, cut-off, and missing locations. Grid, List, and the viewer take the source; the viewer moves among the Shelf's Entries. While a normal Shelf's row has locations in several Libraries, or a Shelf's search reads descendants, the parent folder is shown below the name in the grid, in the "場所" (Location) column in a wide screen's list, and at the start of the second line in a narrow screen's list; a normal Shelf's direct listing in one Library and the listing of a Shelf node show no location. The parent folder is relative to the location, with "." for a direct child, when there is one location, and otherwise the Library name followed by the Library-relative path. During a recursive Shelf's first page, "検索中…" (Searching…) is displayed, and if there are no results, "一致する項目がありません。" (No matching items.) is displayed. Opening a folder or archive result of a search in folder view moves to that position in folder view without the search.
The Shelf commands in [shelves.ts](../../ui-web/src/library/shelves.ts) create, replace, delete, and reorder Shelves and put the daemon's answers into the cached list, so the left area follows without a reread; a failed command changes nothing and shows a toast. On a wide screen, a Shelf's context menu in the left area renames it, through the name dialog and a replace of the whole Shelf, and deletes it after a confirmation, and dragging a Shelf in the list, or "上へ移動" and "下へ移動" in its menu, reorders it with the same request; the first Shelf has no "上へ移動" and the last no "下へ移動". "Shelf に追加…" in the context menu of a folder or an archive, in the tree and in the listing of folder view and of a Shelf ([ShelfMenu.tsx](../../ui-web/src/components/ShelfMenu.tsx)), adds it as the last location of the chosen Shelf, a location already present not being added again, or, with "新しい Shelf…", opens the same dialog as the create button and creates a Shelf whose only location it is, without its descendants if the type is normal. A saved normal Shelf's tree ([ShelfTree.tsx](../../ui-web/src/components/ShelfTree.tsx)) is the tree with the Shelf's locations as its roots, leaving out what its exclusion patterns exclude; pressing a node pushes `node` onto the Shelf's URL and lists from it with the Shelf's draft conditions, opening a folder in the listing, or an archive that opens as a folder, does the same. A Shelf that is not open shows its tree for looking and moving only: a press opens that Shelf at the node, and the tree offers no context menu, drag, or drop. A narrow screen offers neither the context menus nor the dragging.
While a normal Shelf's node is open it is the current folder of the Shelf's listing: the toolbar's new folder, paste, and upload buttons, the keys, and files dropped on the listing go into it, as do Entries and files dropped on a folder tile of the listing or on a node of the tree, which refuse a read-only Library, a read-only folder, and an archive as folder view does, and the Entries of a normal Shelf's listing are dragged from a selection within one Library. A node's context menu is the Library tree folder's with "Show in folder". Each location below a Library's root is read as its Library lists it, to know its kind and whether it is read-only itself, and is taken as read-only until it is read. The tree holds names only, so a node's details are asked for while an Entry is dragged over it. The Shelf's row and a timeline Shelf show none of new folder, paste, and upload, and a search open in a node does not change the current folder.
The tree reads folder-like Entries in order by `offset` and shows children after fetching all pages. When the snapshot's id changes, it rereads from the start.
The image and video viewer also uses the same listing data, and finds the Entry that `view` of a directly opened URL points to with `locate`, so an Entry on any page opens (§3.5). Moving to the previous and next Entries stops at images and videos and skips the rest, and moves in one operation after finishing reading unread pages too. When the destination is known, it is opened at that position without waiting for the search. In standard and focus modes, the display images of the image before and after in the loaded range are prefetched; gallery mode wants no display images, only `fit` thumbnails and, while the mouse is over a video, that video's sprite sheet. The original image is fetched at a timing decided from the format, size, and the display preferences' value for swapping to the original image, and the size of the display image request is also decided by the same result ([viewer.ts](../../ui-web/src/viewer/viewer.ts)). Zoom is done with the wheel, a pinch, or a double tap, and flicks and the downward swipe are recognized from pointer samples in [gestures.ts](../../ui-web/src/viewer/gestures.ts) and connected in the image viewer of [Viewer.tsx](../../ui-web/src/components/Viewer.tsx); a mouse keeps dragging an enlarged image.
The wide-screen viewer's header switches between standard, gallery, and focus modes ([displayMode.ts](../../ui-web/src/viewer/displayMode.ts)), with the gallery in [GalleryStrip.tsx](../../ui-web/src/components/GalleryStrip.tsx) and [gallery.ts](../../ui-web/src/viewer/gallery.ts), and the position meter in [PositionMeter.tsx](../../ui-web/src/components/PositionMeter.tsx) and [positionMeter.ts](../../ui-web/src/viewer/positionMeter.ts).
In standard mode the wide-screen image and video viewer has the filmstrip at the bottom edge ([Filmstrip.tsx](../../ui-web/src/components/Filmstrip.tsx)), whose item side follows the filmstrip size, and the image viewer has the header's slideshow, full-screen, download, and delete buttons. The header's gear opens the viewer settings panel ([ViewerSettings.tsx](../../ui-web/src/components/ViewerSettings.tsx)) with the filmstrip size and the swapping to the original image. Rate mode's buttons and undo history are in [Viewer.tsx](../../ui-web/src/components/Viewer.tsx). On narrow screens, the slideshow and full-screen are placed in the "その他" (More) menu, the gear of an image has only the swapping to the original image, and the filmstrip, download, and delete are not shown. Confirmation dialogs, menus, and toasts are drawn inside the outer frame element of `Modal`, and full-screen display is also performed on that element (§5.1).
Parts are built with Tailwind, the shadcn/ui parts in `ui-web/src/components/ui`, and in-house code.
The tests that mock the API client answer `POST /entries` in the shapes of the contract; [entryPages.ts](../../ui-web/src/testing/entryPages.ts) builds the pages for most of them.
On a wide screen, from the listing's context menu and the toolbar, one can create folders, rename, delete, and download a single file. Creating, renaming, and deleting can also use key operations. In the tree too, one can create inside, rename, and delete the right-clicked folder. Creating and renaming are done in the modal dialog of [NameDialog.tsx](../../ui-web/src/components/NameDialog.tsx), which shows the target's path. Whether something can be changed is decided by the logical OR of the Library's `readonly` and the Entry's or the current folder's `metadata.readonly`. After success, that Library's listing and tree are reread.
Delete in the current code removes files permanently; the trash and its screen in §3.7 are not implemented.
[clipboard.ts](../../ui-web/src/library/clipboard.ts) holds the targets of cut and copy across authenticated screens. They can be operated with the menu and Ctrl or ⌘ X, C, and V, and during cut the targets in the grid and list are shown faintly. Paste targets the current folder, or a tile or tree folder, and transfer to another Library is also possible.
[TransferProvider.tsx](../../ui-web/src/components/TransferProvider.tsx) checks the destination's writability and Entries of the same name, and if there are conflicts, asks the policy only once. It sends files and folders in one request, notifies a paste that finished before the response and rereads the listing and tree, and hands a running Operation to the activity panel.
Internal drag moves to the same Library's tree and folder tiles, and copies when Alt is pressed. It rejects destinations that are readonly or archives, scrolls at the listing's edges, and expands closed tree folders after 1 second.
[upload.ts](../../ui-web/src/library/upload.ts) sends the toolbar's file and folder selection and OS drops in a queue of at most 2. Files of 32 MiB or less are written directly, and larger files send 16 MiB chunks. Folders are created first, and the conflict policy is also applied to what is underneath. For OS folders, it reads from the same reader until an empty batch, and does not drop the tail of what is underneath ([Measurements of Chromium](../knowledge/chromium-directory-reader.md)). A session is discarded when canceled, and the listing and tree are reread once per published file.
The activity panel is shown overlaid at the bottom right and shows the progress, state, and failures and skips of Operations and uploads. Operations are updated every second only while running, and return even after a reload. Uploads show the number of bytes sent and can be canceled while waiting and sending. When collapsed it becomes a status bar button and shows the unread count. The items lined up when it is opened become read and are shown faintly, and finished items can be removed with ×. During an upload a leave confirmation is registered, and it is released when a terminal state is reached. On narrow screens, the entrances to operations and the panel are not shown.
Thumbnails, sprite sheets, and display images are received only over the image socket (IC2): one client per tab ([image.ts](../../ui-web/src/sockets/image.ts)) merges the wants of the grid, list, timeline, info panel, filmstrip, and viewer into items with a class and an order, and keeps received images in IndexedDB with the budgets of §4 ([cache.ts](../../ui-web/src/images/cache.ts)). A part subscribes with [useImageWants](../../ui-web/src/images/wants.ts) or [DisplayImages](../../ui-web/src/viewer/displayImages.ts) and gets a blob URL. A cache hit is shown at once and wanted again with its `ETag`, so an unchanged file costs no image transfer. The per-part `ThumbnailQueue`, `fetchThumbnail`, and `loadDisplayImage`, and the browser's HTTP cache of thumbnails, are gone. Logging out clears the cache.
The image socket client does not yet discard the states of folder and archive tiles after the daemon's own changes.
A recursive Shelf, which is a timeline Shelf or a normal Shelf with a search, gives Grid and List `expectIndex`, and above the results [ListingNotices.tsx](../../ui-web/src/components/ListingNotices.tsx) shows the notice of §3.6 when a page names walked locations, which are only locations walked because their Library's index is not usable, the partial-result notice when it names cut-off locations, and the missing locations with their Library names.
To the right of the listing on a wide screen, the info panel ([InfoPanel.tsx](../../ui-web/src/components/InfoPanel.tsx)), which can be opened and closed with a toolbar button, is placed.
The open/closed state is saved in the browser's `localStorage`, and is open when first opened.
When one item is selected, the name, kind, size, modification date, and Library-relative path are shown from the Entry the selection holds, without a request.
Size is not shown for folders and archives.
When multiple items are selected, the count and total size are shown.
The larger thumbnail and media info are requested only when the selection has not changed for 200 ms, and when the selection changes, the request already sent is canceled.
For images, it shows the dimensions with the rotation applied and the items of shooting info that Exif has, and for videos the duration, resolution, and codecs.
A Shelf in the timeline Layout (§3.10) shows a grid with daily headings ([TimelineGrid.tsx](../../ui-web/src/components/TimelineGrid.tsx)) read by cursor over its Scope and Filter, with `month` in its URL written by scrolling without pushing onto history; every timeline Shelf's row in the list of Shelves expands to its years and months ([ShelfMonths.tsx](../../ui-web/src/components/ShelfMonths.tsx)), whether or not it is open, as on a narrow screen in the drawer, and pressing a month opens that Shelf at the month. While aggregation runs in a Library of its locations, the notice and the polling of §3.10 run, and the toolbar's "今すぐ更新" starts aggregation of those Libraries.
Loading is held by `TimelineStore` in [library/timeline.ts](../../ui-web/src/library/timeline.ts), which reads a Scope and a Filter as they are and points to Entries by absolute positions based on the start of the range first read, so even when reading is added toward the front, the positions of the selection and the viewer do not move.
The viewer and filmstrip run on a `TimelineStore` that has the same `Listing` shape, and use the same parts as the folder view listing.
A path that [router.tsx](../../ui-web/src/router.tsx) does not know, including the earlier `/search` and `/timeline` URLs, opens `/`. `/` opens the folder saved by [folderReturn.ts](../../ui-web/src/library/folderReturn.ts) in `localStorage`, and "Show in folder" is received by `reveal` in the folder view URL.
Timeline Entries carry `/{libraryId}{Library-relative path}` as their path, so the selection, the viewer, and the positions in the range tell Entries of different Libraries apart without change; the API helpers turn that path back into the Library and the Library-relative path with `entryAddress` in [location.ts](../../ui-web/src/location.ts).
Ratings and tags are read and written by the queries and saving in [ratingTags.ts](../../ui-web/src/library/ratingTags.ts). In the info panel, [EntryTags.tsx](../../ui-web/src/components/EntryTags.tsx) handles displaying the rating and attaching and detaching tags. The viewer's rate mode is handled by [Viewer.tsx](../../ui-web/src/components/Viewer.tsx), shared by the viewers of folder view and the Shelves in every Layout.
The tree subscribes with [useTreeListing.ts](../../ui-web/src/library/useTreeListing.ts) to levels that are expanded and whose ancestors are not closed, and shares the page and generation management of [listing.ts](../../ui-web/src/library/listing.ts).
It generates only the rows in the visible range, and makes unfetched positions frames that have height. For key operations toward off-screen, it reads the destination page and then focuses.
The dedicated background probe for checking the presence of children is not yet implemented. It is follow-up work that follows the rules in §5.1 for the visible range, shallow probing, and load limits.

### 6.2 Roadmap

The order is provisional.
Only the dependencies must be respected.

| No. | Content | Dependencies assumed |
| --- | --- | --- |
| C11 | Discard the states of folder and archive tiles and want them again when the listing is reread after the daemon's own change (§4) | None |
| C14 | Open the trash of a Library, restore a chosen Entry, and empty the trash, and change the delete confirmation to say that targets move to the trash | M25 of [design.md §12.2](../design.md#122-roadmap) |
| C24 | Put the "設定" row at the bottom of the left area and the drawer, build the Settings page with its four sections and the budgets of the image cache, replace the settings menu with the display menu, move the language and the update notice to the page, remove the user menu, and change the viewer's settings button to the sliders icon (§3.9, §3.12) | None |
| C25 | Remove how archives open: the choice in the display menu, its resolution, the push of an archive's listing under the viewer, and "フォルダとして開く" (§3.4, §3.9) | M44 of [design.md §12.2](../design.md#122-roadmap) |
| C26 | Replace the activity panel and its status bar button with the activity button and sheet, and show the results of pastes, drops, uploads, and deletions only in the activity (§3.7) | None |
| C27 | Give narrow screens the selection mode and its bar, the long-press menu, the dialog that chooses a destination, uploads, and the info sheet, and add the viewer's "情報" button (§3.1, §3.7, §3.8); delete on a narrow screen waits for C14 | C24, C26 |
| C28 | Give the narrow viewer the three modes with the vertical gallery, the filmstrip, rate mode with its buttons, and download and delete in the "その他" menu (§3.4) | C27 |

C11 corresponds to part of M20, C14 to M25, C24 and C26 to C28 to M45, and C25 to M44 of [design.md §12.2](../design.md#122-roadmap).
M13, which corresponds to C8b, M14, which corresponds to C9a and C9b, M15, which corresponds to C10, M17, which corresponds to the timeline screen, M19, which corresponds to C12, M24, which corresponds to C13, M30, which corresponds to C15 to C18, and C19 to C22, which make up M36, are complete; M37, which makes up the direct children, the expansion, the grouped conditions, the exclusion patterns, the breadcrumb, and the search archive choice, is complete too, and so is C23, part of M39, which added "上へ移動" and "下へ移動" to a Shelf's context menu.

For confirmed defects, see [issues.md](../issues.md).
