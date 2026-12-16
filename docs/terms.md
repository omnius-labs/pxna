# Pxna Terms

This document is the single source of truth for Pxna-specific vocabulary.
Design rationale, implementation status, defects, and external behavior are each covered by their own documents.

## 1. About This Document

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | Definitions of terms, spelling, aliases, boundaries with neighboring terms, reasons for names |
| [design.md](./design.md#11-division-of-responsibility-between-documents) | Design rationale, invariants, implementation boundaries |
| [issues.md](./issues.md) | Clear defects confirmed in the code |

[design.md](./design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

## 2. Term List

| Term | Scope | Identifier | External representation | Refers to | Aliases not used |
| --- | --- | --- | --- | --- | --- |
| ConflictPolicy | all | `ConflictPolicy` | `conflict` | How to handle an existing entry at the destination (fail, skip, overwrite, rename) | - |
| Engine service | all | `omnius_pxna_engine::service` | - | A feature entry point that enforces the same rules for every caller | - |
| [Entry](#t-entry) | all | `FsEntry` | `FileSystemEntry` | Collective name for a file, folder, or symbolic link in a Library | file |
| [EntryRef](#t-entry-ref) | all | `EntryRef` | `libraryId`, `path`, `view` | A Library id, a Library-relative path, and the View that chooses between an archive file and its root | entry address |
| View | all | - | `view` | Which face of a path a request means: `file` or `folder`. For an archive, `file` is the archive file and `folder` is its root | archive mode |
| Image socket | all | `ImageSocket` | `/api/v1/sockets/image` | The WebSocket, one per browser tab, through which a client wants thumbnails, sprite sheets, and display images and receives them | thumbnail socket, image channel |
| [Library](#t-library) | all | `LibraryConfig` | `libraryId` | One directory the daemon exposes | root |
| [Library-relative path](#t-library-relative-path) | all | `LibraryRelativePath` | `RelativePath` | A path with which a client points at a location, treating the Library root as `/` | - |
| Operation | all | `Operation` | `operation` | The progress state of a mutating operation whose duration is proportional to the content size | job |
| Repository | all | `repo` | - | A feature's private adapter for storing and retrieving its data | - |
| Rotation | all | `rotation` | `rotation` | For images in formats read with ffmpeg, the counterclockwise angle by which the stored image is rotated for display. Internally one of 0, 90, 180, or 270 degrees; returned as an image field of the media info, separately from width and height, only when it is not 0 | - |
| Session | all | `Session` | `AuthSession` | The server-side authentication state created by login or initial setup and referenced by a cookie or a bearer token | login state |
| Session token | all | `SessionToken` | `accessToken`, `__Host-pxna_session` | The unguessable random string a client sends to refer to its session | access token |
| Thumbnail | all | `ThumbnailGenerator` | `thumbnail`, `variant=thumbnail` | A reduced image generated from an Entry for a tile in a listing. For a video, it is made from the first frame | preview |
| [Timeline](#t-timeline) | all | `TimelineService` | `timeline` (a Layout and a Shelf type), "Timeline" (the default Shelf) | The Layout of a timeline Shelf, which shows the images and videos of a Scope through a Filter in one sequence in descending order of timeline date without folder hierarchy | flat view, chronological view |
| Use case | all | `usecase` | - | A daemon workflow that coordinates services or tracks an Operation across requests | application service |
| Upload | all | `Upload` | `upload` | A server-side session for sending a large file in parts | transfer |
| Owner | all | `UserRole::Owner` | `owner` | Pxna's only user, registered once by initial setup | administrator |
| Natural order | all | - | - | A name ordering that compares runs of digits as numbers and everything else without distinguishing case | - |
| Folder-like Entry | all | - | `foldersFirst`, `foldersOnly` | A collective name for an Entry whose `kind` is `folder` and an Entry whose file detail `archive` is true | - |
| Trash | all | - | - | A reserved hidden folder at the root of a Library where deleted Entries are moved, so they can be restored until the owner empties it | deleted folder |
| Shelf | all | `ShelfService`, `Shelf` | `/api/v1/shelves`, `/shelves`, `/shelves/{id}` (web URL) | A saved way to browse the tree that holds a Shelf type, its locations and exclusion patterns, a Shelf filter, and display values. It names folders and rules, never member Entries, and the daemon keeps it for every client | bookmark, album, collection |
| Shelf type | all | `ShelfType` | `type` of a Shelf (`normal`, `timeline`), "種別" (Type) | Which of two kinds a Shelf is: a normal Shelf, which shows the folders under its locations as a tree and lists their direct children in the grid or the list, or a timeline Shelf, which lists descendants in the timeline Layout and shows its years and months | Shelf mode, Shelf Layout |
| Commit | library-mutation | - | - | A filesystem effect on one entry that the engine performs under its commit lock and records as at most one Library change | transaction |
| Library change | library-mutation | `LibraryChange` | - | What one commit did to the tree, with its actual paths and the Libraries that see them | event, planned change |
| Library change dispatcher | library-mutation | `LibraryChangeDispatcher` | - | The component that owns one ordered queue per observer and reports when an operation has been applied | event bus |
| [Library mutation](./terms/library-mutation.md#t-library-mutation) | library-mutation | `LibraryMutation` | - | The scope of one operation through which every visible write is committed and recorded | Writer |
| Library mutation service | library-mutation | `LibraryMutationService` | - | The shared service that opens a Library mutation for each operation and waits until its changes are applied | - |
| Metadata command | library-mutation | - | - | A rating, tag, Shelf or folder setting write sent to the queue of its observer, whose result returns to the caller | - |
| Observer | library-mutation | `LibraryChangeObserver` | - | A consumer that keeps one service's state in step with Library changes, one per queue: Listing, Thumbnail, Timeline, RatingTag and Shelf | subscriber, listener |
| Shelf scope | listing | `ShelfScope` | `scope` of a Shelf (`locations`, `excludePatterns`) | The locations and exclusion patterns a Shelf saves; its type decides whether descendants and the insides of archives are read | - |
| Shelf filter | listing | `ShelfFilter` | `filter` of a Shelf (`rating`, `tags`, `kinds`) | The conditions a Shelf saves: rating, tags, and kinds. It has no name condition, and a search joins its own conditions to it | - |
| Folder settings | all | `FolderSetting` | `/api/v1/libraries/{id}/entries/folder-settings`, "このフォルダ以下に保存" (Save for this folder and below) | Display settings saved for one folder and inherited by the folders under it, applied between the display preferences and a Shelf | per-folder preferences |
| Background work | all | - | - | Work the daemon starts on its own and no request waits for, such as aggregation | job |
| Distribution | all | `Distribution` | `distribution` (`docker`, `windows`, `source`) | The form in which a build of the daemon is delivered, which decides where its bundled components are and how an update is applied | platform, edition, flavor |
| Tray | all | - | `pxna.exe` | The Windows executable that starts and supervises the daemon, keeps an icon in the notification area, and applies updates | launcher, agent |
| Compose bundle | all | - | `pxna-<tag>-compose.tar.gz` | The archive attached to each Release that holds `compose.yaml` and the files around it, so the image runs without a clone | compose kit |
| block | storage | `ArchiveBlockId` | `-` | The unit extracted in one decode. One entry for ZIP and non-solid 7z | - |
| ResolvedStoragePath | storage | `ResolvedStoragePath` | - | A value that holds the resolved driver, the path within the namespace, and the archive identity for the duration of a request | - |
| ArchiveIdentity | storage | `ArchiveIdentity` | `-` | A SHA3-256 value that identifies one archive | archive key |
| ArchiveIndex | storage | `ArchiveIndex` | `-` | An index that holds the entries in an archive in path order | directory tree |
| ArchiveOptions | storage | `ArchiveOptions` | `[storage.archive]` | Settings for archive processing limits and cache capacity | - |
| ArchiveRuntime | storage | `ArchiveRuntime` | `-` | The archive reader's limits, the process-wide semaphore, the index cache, and the extraction cache | archive context |
| EntryCacheKey | storage | `EntryCacheKey` | `-` | A SHA3-256 value that identifies one entry in an archive in the extraction cache | - |
| extraction cache | storage | `ExtractionCache` | `-` | A persistent LRU cache that keeps extracted entries across restarts | - |
| [Archive](./terms/storage.md#t-archive) | storage | `FileStorageArchive` | `archive` | A ZIP or 7z archive file and its read namespace | compressed folder |
| [FileStorageDriver](./terms/storage.md#t-file-storage-driver) | storage | `FileStorageDriver` | `-` | An operation contract bound to one filesystem namespace | storage backend |
| lease | storage | `Lease` | `-` | A hold that prevents the physical file of a `MaterializedFile` from being deleted while in use | - |
| MaterializedFile | storage | `MaterializedFile` | `-` | A cloneable file handle that holds a physical path and a lease together | temporary file |
| [NestedPath](./terms/storage.md#t-nested-path) | storage | `NestedPath` | `-` | The engine-internal path that represents archive nesting | archive path |
| rank | storage | `NestedPath::rank` | `-` | The number of archive boundaries a `NestedPath` contains. 0 is a local path | - |
| OpenedFile | storage | `OpenedFile` | `-` | A value that holds an opened file handle and its lease at the same time | file handle |
| fingerprint | storage | `SourceFingerprint` | `-` | The pair of the outermost local file's size and its modification time in seconds and nanoseconds | - |
| StagingFile | storage | `StagingFile` | `-` | An unpublished write target placed in the same directory as the destination | temporary file |
| StorageService | storage | `StorageService` | `-` | The engine's storage component that resolves a `NestedPath` and selects a driver | storage manager |
| Listing snapshot | listing | `ListingSnapshot` | `snapshot` | The sequence of Entries obtained by scanning a listing target once, kept in memory so that pages can be cut from it | listing cache |
| Capabilities query | listing | `Capabilities` | `getCapabilities` | A query that returns whether the daemon provides an optional browsing API, separately from the success or failure of a target path | connection status |
| Summary listing | listing | `SummaryPage` | `listEntries` with `fields=summary` | A listing that returns, page by page, the names, kinds, and archive hints of direct children without waiting for detailed attributes | detail listing |
| Detail batch | listing | `EntryDetail` | `listEntryMetadata` | A read operation that returns the current attributes of up to 200 explicitly given paths, with per-item success or failure | attribute index |
| Browse index | listing | `SummaryIndex` | `[listing] summary_index_capacity_bytes` | Derived state that reuses summary listings of already browsed direct children across restarts after checking their version and expiry | search index |
| Name index | listing | `NameIndex` | - | Derived state, updated by aggregation and the daemon's own changes, that holds the normalized names of a Library's non-hidden Entries, the insides of archives included, and answers recursive listings with conditions or over the insides of archives | search index |
| Child probe | listing | `ChildProbe` | `probeFolderChildren` | An operation that checks the expansion hint of a visible row with a shallow enumeration that stops at the first folder-like child | recursive check |
| Recursive listing | listing | - | `recursive=true` | A listing over a Scope that reads the descendants of its locations and returns the Entries the Filter keeps, from the name index or by walking | subtree search, global search |
| Locate | listing | - | `locate` (a request parameter) | A listing request parameter that names an Entry and returns the page holding it, in place of the page at an `offset`; in `listEntries` it names the Entry by its Library id and Library-relative path. It is distinct from the web client's `Listing.locate`, which finds an Entry only among the pages already read | find position, seek |
| Scope | listing | - | `scope` (`locations`, `excludePatterns`, `recursive`, `insideArchives`) in the request of `listEntries` | The part of a listing request that names what is read: one or more locations, the exclusion patterns, whether descendants are included, and whether the insides of archives are read | range, source |
| Exclusion pattern | listing | - | `excludePatterns` of `scope` (a glob string, optionally prefixed with a Library name), "除外パターン" (Exclusion pattern) | A glob pattern matched without regard to case against Library-relative paths in a Scope; an Entry that matches it, or that is under a folder it excludes, is not read or listed, and a pattern that names a folder and ends in `/**` excludes that folder and everything under it | excluded place, ignore list, blacklist |
| [Location](./terms/listing.md#t-location) | listing | `ScopeLocation`, `ShelfLocation`, `TimelineLocation` | `locations` of `scope` (an object of a Library id and a Library-relative path) | One pair of a Library and a Library-relative path in a Scope, from which a listing reads | start, root, source folder |
| Missing location | listing | - | `missingLocations` of `warnings` | A location whose folder or Library no longer exists, or that names a file that is neither a folder nor an archive, which `listEntries` skips and names in its response | missing start, broken location |
| Filter | listing | - | `filter` (`query`, `rating`, `tags`, `kinds`) in the request of `listEntries` | The conditions by which a listing keeps Entries: name, rating, tags, and kind | criteria |
| Activity | client | - | "アクティビティ" (Activity) | The list of the progress and results of Operations and uploads, and of pastes, drops, and deletions that finished before the response or were rejected, shown in the activity sheet that the toolbar's activity button opens | activity panel, transfer panel |
| Display menu | client | - | the toolbar's button with the sliders icon | The drop-down menu that changes the Layout, the sort, the tile size, and the thumbnail shape of the listing, and where folder settings are saved | settings menu, view menu |
| Settings page | client | - | `/settings`, "設定" (Settings) | The web page, opened from the bottom of the left area, that holds the account, the image cache, the language, and the versions, and no display preference | preferences page |
| Selection mode | client | - | "選択" (Select) | The state of a narrow screen in which a tap toggles the selection of an Entry instead of opening it, with a bar of the operations on the selection | edit mode |
| Info sheet | client | - | "情報" (Info) | The sheet that shows the info panel's contents for one Entry, on a narrow screen and over the viewer | details popup |
| Info panel | client | - | `pxna.infoPanelOpen` (a `localStorage` key) | The web display, placed to the right of a listing, of the details and media info of the selected Entry | inspector |
| Narrow screen | client | - | - | A web screen whose width is under 768 CSS px | mobile layout |
| Wide screen | client | - | - | A web screen whose width is 768 CSS px or more | desktop layout |
| Original image | client | - | - | The image file itself in a Library, which the content API returns | full-size image |
| Tile | client | - | - | The display unit of one Entry arranged in a grid | cell |
| Tile size | client | - | - | The specification of tile size in a listing, chosen from five levels in the display preferences | thumbnail size |
| Flipbook playback | client | - | - | A display that cycles through the frames of a sprite sheet on a tile | preview playback |
| Slideshow | client | - | - | A display, inside the viewer, that automatically advances the open Entry at a fixed interval | autoplay |
| Rate mode | client | - | the viewer's "Rate mode" button, `r` | A state inside the viewer where ← records bad and moves to the next Entry, → records good and moves to the next Entry, ↓ records unrated and moves to the next Entry, and ↑ undoes the last of these | triage mode |
| [Viewer](./terms/client.md#t-viewer) | client | `Viewer` | `view` | The web screen that displays and plays images and videos in full screen. What it offers around them depends on its display mode | image display mode, slideshow mode |
| Filmstrip | client | - | `filmstripSize` | A display, placed at the bottom edge of the viewer in standard mode, that lays out the Entries of the current listing horizontally in the same order as the listing. Its item side is chosen from 5 levels on a wide screen and fixed on a narrow one | - |
| Display mode | client | - | `pxna.viewerMode` (a `localStorage` key), "Standard", "Gallery", "Focus" | The way the viewer presents Entries, chosen from standard mode, gallery mode, and focus mode | viewer layout |
| Gallery mode | client | - | `gallery` | The viewer's display mode that lays out images and videos in one line with their own aspect ratios, horizontally on a wide screen and vertically on a narrow one | strip mode |
| Focus mode | client | - | `focus` | The viewer's display mode that shows one image or video with wide margins and a position meter | margin mode |
| Position meter | client | `PositionMeter` | - | A row of thin bars at the bottom edge of the viewer in gallery and focus modes, or a column along the right edge in the vertical gallery of a narrow screen, which shows the open Entry's proportional position and moves on a click | scrubber |
| Folder view | client | - | `/browse/{libraryId}/…` | The web screen that lists the direct children of the folder selected in the Library tab's tree, or what a search keeps under it | dir mode |
| Shelf node | client | - | `node` (a query of `/shelves/{id}`) | A folder or archive in the tree under a normal Shelf, which the Shelf lists from with its own conditions when it is opened | Shelf folder, sub-Shelf |
| Conditions panel | client | - | - | The panel below the list of Shelves in the left area that shows and edits the open Shelf's type, Scope, and Filter | conditions bar |
| Search | client | - | "検索" (Search), the queries `q`, `rating`, `tag`, `kind`, `flat=1`, `archives=1` | A narrowing, for the moment, of what the open folder, Shelf, or Shelf node lists, carried in the query of its URL and never saved | Unsaved Shelf, temporary Shelf |
| Display preferences | client | `Preferences` | `/preferences` | The set of values for the web client's appearance and behavior that the owner chooses and saves on the server | settings |
| Layout | client | - | `layout` of the display values with `grid`, `list`, and, for a timeline Shelf, `timeline` | How a listing arranges its Entries: as a grid, a list, or the timeline | view, listing display |
| Image socket client | client | `ImageSocketClient` | - | The web client's one holder per tab of the image wants of every part, which merges them into items, keeps received images in IndexedDB, and talks to the image socket | thumbnail queue |
| Size steps | thumbnail | - | `[thumbnail] sizes`, `display_sizes` | The fixed set of values to which the server rounds up the width and height of thumbnails and display images | - |
| Companion | thumbnail | - | - | A thumbnail that one generation makes from the same decode as the requested image and stores as an ordinary cache entry: the smallest three size steps in both shapes, and, for a thumbnail or a sprite sheet request, the other shape at the requested size | - |
| Sprite sheet | thumbnail | `ThumbnailVariant::Sprite` | `variant=sprite`, `frameCount` | A single image that lays out a video's frame sequence in one row | - |
| Representative thumbnail | thumbnail | - | - | The thumbnail of the first image or video found by looking at the direct children of a folder or archive in natural order | - |
| Display image | thumbnail | `ThumbnailVariant::Display` | `variant=display` | The image the viewer shows first, which the server shrinks for the screen while preserving the aspect ratio | preview image |
| Frame sequence | thumbnail | - | - | Multiple frames taken from positions decided as ratios of a video's duration | - |
| Source job | thumbnail | `SourceJob` | - | The one generation of a source that decodes it once and answers every item for it, from every connection, that joined before it started | flight |
| Request class | image-socket | `RequestClass` | `class`: `interactive`, `visible`, `prefetch` | How urgently an item is wanted: shown now in the viewer, on screen, or expected soon | priority |
| Item | image-socket | `WantedItem` | `want`, `id` | One image a connection wants: a Library, a Library-relative path, the kind, the width and height, and the shape, with a request class, an order within it, and the `ETag` of a held image if any | request |
| Wanted set | image-socket | `WantedSet` | - | The items one connection of the image socket wants now, held by the server until each is answered or dropped | queue |
| Direct playback | video | - | - | Playing a video by fetching the original video file from the content API | - |
| Transcoded playback | video | - | - | Playing a video that the server serves while converting it to HLS | transcode playback |
| Transcode session | video | - | - | The server-side state that holds the ffmpeg process and segments for the transcoded playback of one video | - |
| Shooting info | video | `ImageExif` | `shooting` | The shooting date and time, camera, lens, focal length, aperture, exposure time, and ISO sensitivity read from an image's Exif | EXIF info |
| Media info | video | - | `entries/media` | The container, codec, duration, and resolution of a video, and the format, dimensions, and shooting info of an image, which the server examines and returns | - |
| Timeline date | timeline | `TimelineDate` | `timelineDate` | The date and time, without a time zone, by which the timeline orders Entries, decided from the shooting date and time or `creation_time` (or else the modification time) | - |
| Timeline date source | timeline | `TimelineDateSource` | `timelineDateSource` | Which of the shooting date and time, `creation_time`, the Entry's modification time, or the archive's modification time the timeline date came from | - |
| Timeline index | timeline | `TimelineIndex` | `state_dir/timeline/index.db` | A SQLite index, built by aggregation, that holds per Library the Entries to list in the timeline and their timeline dates | timeline cache |
| Aggregation | timeline | `TimelineScanner` | `/timeline/scans`, `/timeline/status`, `timelineScan` | The process that scans a Library, reads the timeline dates of images and videos, and reflects them in the timeline index, passing the names it enumerates to the name index | indexing, scan |
| [Rating](./terms/rating-tags.md#t-rating) | rating-tags | `Rating` | `rating`, `RatingValue` | The good or bad value a user gives to an image or video. The unrated state is represented as none | star, score |
| Vocabulary | rating-tags | `RatingTagService::tags` | `GET /tags/words` | The list of tag words the user has created so far. Words removed from Entries remain and serve as completion candidates while typing | tag list |
| Tag | rating-tags | `TagName` | `tags` | A word the user freely attaches to an image or video. Up to 32 per Entry, each word up to 64 characters, case-sensitive | label |
| Content hash | rating-tags | - | - | A full SHA3-256 of an Entry's bytes, used as the identity of ratings and tags. For an entry inside an archive, it is the hash of the extracted entry | content identity, content key |

## 3. Boundaries Between Neighboring Terms

<a id="t-use-case-vs-engine-service"></a>
#### Use case and engine service

**Boundary**
The use case keeps the Operation ID and progress available between requests. The engine service walks the tree and reports each outcome, even when the caller requests no Operation ID.

**What goes wrong if they are confused**
Putting the walk in a use case forces a second caller to reproduce conflict handling, partial results and cancellation points.

<a id="t-library-change-vs-metadata-command"></a>
#### Library change and metadata command

**Boundary**
A Library change reports an effect that has already happened on the filesystem. A metadata command asks its observer to perform a write that can still fail.

**What goes wrong if they are confused**
Treating a command as a notification returns success before a rating is saved. Retrying a filesystem operation because applying its change failed can perform it twice.

<a id="t-library-vs-entry"></a>
#### Library and Entry

**Boundary**
A Library is the unit of configuration that decides the exposed scope, and an Entry is a resource inside it.

**What goes wrong if they are confused**
If a Library is treated as an Entry, the exposed scope of host paths and the unit to which `readonly` applies leak into operations on individual files.

<a id="t-entry-vs-archive"></a>
#### Entry and Archive

**Boundary**
An Archive is a subset of the Entries that appear as files, and is not a kind of Entry.

**What goes wrong if they are confused**
If Archive becomes an independent kind, download, copy, delete, and filtering by `kind`, which target files, miss archives.

<a id="t-library-relative-path-vs-nested-path"></a>
#### Library-relative path and NestedPath

**Boundary**
A Library-relative path is the path relative to the Library root that a client sends and receives. A NestedPath is the sequence of the host's absolute path and paths inside archives after the Library service has resolved the Library boundary and archive boundaries.

**What goes wrong if they are confused**
If a NestedPath is built directly from client input, the checks of the Library boundary and archive boundaries are skipped. If a NestedPath is put in a response as is, the host's absolute path leaks.

<a id="t-materialized-file-vs-opened-file"></a>
#### MaterializedFile and OpenedFile

**Boundary**
A MaterializedFile represents a physical file and a lease, and an OpenedFile adds a `tokio::fs::File` opened from it.

**What goes wrong if they are confused**
If an OpenedFile does not hold the lease, the open file breaks in environments, including Windows, where a cache file in use cannot be deleted.

<a id="t-archive-index-vs-archive-runtime"></a>
#### ArchiveIndex and ArchiveRuntime

**Boundary**
An ArchiveIndex represents the contents of one archive, and an ArchiveRuntime represents the limits, semaphore, and caches that apply to the readers as a whole.

**What goes wrong if they are confused**
If the limits are included in the per-archive index, the process cannot limit extraction concurrency consistently.

<a id="t-browse-index-vs-name-index"></a>
#### Browse index and Name index

**Boundary**
The browse index holds summary listings of direct children that have been browsed, and checks each against the folder's version before reuse.
The name index holds the names of every non-hidden Entry of a Library, is updated by aggregation and the daemon's own changes, and is used only for recursive listings with conditions.
Both live under `state_dir/listing`.

**What goes wrong if they are confused**
If a folder listing is answered from the name index, external changes to that folder stay invisible until the next aggregation, although the browse index would have caught them with the folder's modification time.

<a id="t-thumbnail-vs-display-image"></a>
#### Thumbnail and Display image

**Boundary**
A thumbnail is the image shown on a tile in a listing. It is made from the thumbnail size steps and fits in the thumbnail capacity budget.
A display image is the image shown in the viewer. It is shrunk to the display size steps while preserving the aspect ratio and fits in the display capacity budget.
Both come through the image socket and the same conversion path, and the item specifies the kind.

**What goes wrong if they are confused**
If a display image is used for a tile, the transfer volume of a listing grows by an order of magnitude.
If a thumbnail is requested with the display budget, flipping through photos in the viewer evicts the listing's thumbnails from the cache.

<a id="t-display-image-vs-original-image"></a>
#### Display image and Original image

**Boundary**
A display image is an image the server shrinks and compresses for the screen, and the image socket carries it.
An original image is the image file itself in a Library, and the content API returns it.
The viewer shows the display image first and swaps in the original image when conditions allow.

**What goes wrong if they are confused**
If a display image is treated as the original image, detail lost to shrinking and compression does not come back when zoomed in, and downloads are also the shrunk image.
If original images are prefetched in place of display images, every flip of a photo adds a transfer of several MB for each neighboring image.

<a id="t-item-vs-source-job"></a>
#### Item and Source job

**Boundary**
An item is what one connection wants, and it ends when it is answered or dropped.
A source job is one generation of a source, which may answer items of several connections and companions nobody wanted yet.
Dropping an item removes only the item; the job stops only if it has not started and no item is left.

**What goes wrong if they are confused**
If dropping an item stopped its job, scrolling one tab would stop a generation that another tab or the viewer is waiting for.
If an item were kept until its job ends, a connection would hold every item of a long video job and could not tell the server that it no longer needs them.

<a id="t-tile-size-vs-size-step"></a>
#### Tile size and Size steps

**Boundary**
A tile size is a five-level value with which the user chooses, in the display preferences, the reference size at which the web client draws tiles. On a wide screen it is the minimum length of a tile's side, and on a narrow screen it is the number of columns.
Size steps are the values to which the server rounds up the width and height of thumbnails and display images, and they are decided by the server's configuration.
The web client calculates the requested width and height from the tile size, and the server rounds them up to size steps.

**What goes wrong if they are confused**
If the web client decides the tile size on the premise of size step values, changing the steps in the server's configuration makes the resolution of the web tiles and the thumbnails disagree.

<a id="t-session-vs-upload"></a>
#### Session and Upload

**Boundary**
A session is the authentication state that refers to the logged-in user, and it expires 30 days after creation.
An Upload is the in-progress state of sending one file in parts, and the design documents call it an "upload session".
It has nothing to do with authentication and expires 24 hours after creation.

**What goes wrong if they are confused**
If the expiry or discarding of an Upload is treated as session expiry, merely interrupting a split upload logs the user out.

<a id="t-timeline-date-vs-shooting-info"></a>
#### Timeline date and Shooting info

**Boundary**
The shooting date and time in the shooting info is a value read from an image's Exif, and some images do not have it.
Every Entry listed in the timeline has a timeline date, and for an Entry without a shooting date and time it is decided from `creation_time` or the modification time.

**What goes wrong if they are confused**
If the timeline date is shown on screen as the shooting date and time, an image without a shooting date and time is presented with its modification time as the shooting date and time.

<a id="t-viewer-vs-slideshow"></a>
#### Viewer and Slideshow

**Boundary**
The viewer is the whole screen that opens images and videos in full screen, and the slideshow is one feature inside it (automatic advance at a fixed interval).
Even when the slideshow is stopped, the viewer stays open.

**What goes wrong if they are confused**
If the screen is named "slideshow mode", even the use of looking at one image at a time by hand reads as part of automatic advance, and it becomes impossible to decide whether a new feature belongs to the viewer or to automatic advance.

<a id="t-shelf-vs-album"></a>
#### Shelf and Album

**Boundary**
A Shelf names folders and rules and lists whatever Entries they reach now, and an album holds a set of member Entries chosen one by one.
Pxna has Shelves and no albums ([design.md §2.1](./design.md#21-out-of-scope)).

**What goes wrong if they are confused**
If a Shelf is read as an album, adding an Entry to a Shelf by hand looks possible, and membership would have to be kept per Entry and follow every move, which is what Pxna avoids by keeping the files where they are.

<a id="t-search-vs-filter"></a>
#### Search and Filter

**Boundary**
A Filter is the part of a listing request, and of a Shelf, that keeps Entries by name, rating, tags, and kind.
A search is the web client's narrowing of the open folder, Shelf, or Shelf node for the moment: it is sent as a Filter, in a Shelf joined with the Shelf's own Filter so that both must hold, and it is never saved.

**What goes wrong if they are confused**
If a search is read as the Shelf's Filter, typing a term looks like editing the Shelf, and leaving the Shelf would either ask to discard a search or save it into the Shelf.

<a id="t-display-menu-vs-settings-page"></a>
#### Display menu and Settings page

**Boundary**
The display menu changes how the listing looks, and only that; the Settings page holds what is not the appearance of a listing or the viewer, such as the account, the image cache, the language, and the versions.

**What goes wrong if they are confused**
A value that changes the listing would be set on a page away from the listing, where its effect cannot be seen, or the language and the update notice would return among the appearance, which the display menu was made to keep apart.

<a id="t-layout-vs-display-mode"></a>
#### Layout and Display mode

**Boundary**
A Layout is how a listing arranges its Entries (grid, list, or timeline), and a display mode is how the viewer presents the open Entry (standard, gallery, or focus).

**What goes wrong if they are confused**
If they are treated as one setting, choosing the timeline would change the viewer, or gallery mode would be offered as a way to list a folder, and the display menu and the viewer's switch would compete for the same value.

<a id="t-scope-vs-term-scope"></a>
#### Scope and the Scope column

**Boundary**
A Scope is the part of a listing request that names what is read, and the Scope column of §2 says which concern a term belongs to (all, listing, client, and so on).

**What goes wrong if they are confused**
If the column is read as a listing's Scope, a term marked `listing` looks like something a Scope reads, and the locations of a Scope look like a concern.

<a id="t-view-vs-kind"></a>
#### View and kind

**Boundary**
`view` is part of a request and chooses which face of a path it means, while `kind` is the type of the Entry that comes back (`file`, `folder`, or `link`).
Only an archive has two faces: under `view=file` it is a `file` Entry with the archive hint, and under `view=folder` the same path is read as the folder of its root.
The web client's URL parameter `view`, which names the Entry the Viewer shows, is neither; it never reaches the API.

**What goes wrong if they are confused**
If `view` is read as `kind`, an archive file and its root look like the same Entry, and a request that omits `view` seems to need the Entry's kind first.

## 4. Individual Terms

<a id="t-entry"></a>
#### Entry

**Names by layer**
The engine's driver uses `FsEntry`, `StorageService` uses `NestedFsEntry`, which includes the outer path, and the API uses `FileSystemEntry`.

<a id="t-entry-ref"></a>
#### EntryRef

**Names by layer**
The API uses the schema `EntryRef` where a path has two faces. Where it has one, a request carries the Library id and the path alone, as `LibraryPath` in a body or as a path parameter and a query in a URL.

**Why this name**
The name is the address of an Entry, not an Entry's identity. A rename changes it, while ratings and tags are identified by the content hash ([Rating and Tag Design §6.1](./design/rating-tags.md#61-what-is-stored)); see [API Design §3.1](./design/api.md#31-entry-and-entryref).

<a id="t-library"></a>
#### Library

**Names by layer**
The configuration uses `[[libraries]]`, the daemon uses `LibraryConfig`, and the API uses the schema `Library`. A location is pointed at by the pair of `libraryId` and a Library-relative path.
The engine does not know about Libraries, and this word does not appear in engine identifiers.

<a id="t-library-relative-path"></a>
#### Library-relative path

**Names by layer**
The API uses `RelativePath`, and the daemon uses `LibraryRelativePath`, which is checked and split into segments.

<a id="t-timeline"></a>
#### Timeline

**Names by layer**
The daemon uses `TimelineService`, the API reads it as `listEntries` sorted by timeline date and keeps `/timeline/status` and `/timeline/scans` for aggregation, and the web client uses the Shelf type `timeline`, whose Shelves list in the Layout `timeline`, and the default Shelf "Timeline".

**Why this name**
"Flat view" was rejected because it expresses only that folder hierarchy was removed, and the name does not show that Entries are ordered by timeline date.
"Chronological view" reads naturally in Japanese, but it would make the Japanese term and the identifier word (`timeline`) differ, so it was rejected.
