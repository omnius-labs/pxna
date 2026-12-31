# Listing and Search Design

## 1. About This Document

This document covers the mechanism that sorts and filters the contents of folders and archives and returns them in pages, recursive listings over a Scope and a Filter, and name search, and defines snapshots, how freshness is kept, search matching, the name index, recursion limits, and the reasons for adopting them.
The intended readers are developers and AI agents who implement or review this concern.
It assumes the vocabulary of [terms.md](../terms.md).
The definitions of words are not in this document.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | Sorting and filtering of listings, snapshots, Scopes and Filters, name search, the name index, recursion limits, reasons for adoption, deferred items |
| [design.md](../design.md) | Pxna's overall scope, overall structure, how name order is compared, conventions for mutating APIs |
| [Storage Layer Design](./storage.md) | The driver operation that enumerates the Entries of folders and archives, archive identity and fingerprint |
| [Client Design](./client.md) | In what range and when listings are read, the Shelf screen and search |
| [Timeline Design](./timeline.md) | The aggregation whose walk updates the name index, and when it starts |
| [Rating and Tag Design](./rating-tags.md) | Conditions on ratings and tags, and the identifier of a filtered listing |
| [terms.md](../terms.md) | Definitions of terms |
| [issues.md](../issues.md) | Clear defects confirmed in code and handling policies |
| [daemon/openapi.yaml](../../daemon/openapi.yaml) | The authoritative listing API paths, parameters, schemas, and status codes |

The entry point of the design document family is [design.md](../design.md).

### 1.2 Tense of This Document

§1 through §8 describe the completed form in the present tense.
The gap between the current code and the completed form, and the remaining work in dependency order, are gathered in §9.
If you want to know what works now, read §9 first.

## 2. Responsibilities and Boundaries

This document covers the span from receiving the inside of a folder or archive that a checked `NestedPath` points to, to returning the Entries of the requested range as a response.
`listEntries` returns detail listings, and with `fields` of `summary` the summary listing that the advance display of direct children's names and kinds uses.
`listEntries` reads a Scope through a Filter (§5), and merges the listings of its locations into one sequence (§5.3); search is such a listing whose Filter has a name condition.
A recursive listing with conditions, or one whose Scope reads the insides of archives, is answered from the name index without walking the file system (§5.1, §5.2).

The client jumps to any position by the scrollbar even for a large folder, and reads only the page at that position ([Client Design §3.5](./client.md#35-loading-listings)).
For that reason, the server does not rescan every time a page is requested, and has a form in which a page at any position can be returned at the same cost.
To open an Entry the client knows only by path, the server also returns the page that holds a named Entry (§4.5).

The boundaries with other concerns are as follows.

| Matter | Authoritative source |
| --- | --- |
| The procedure for building a `NestedPath` from a Library-relative path and checking the boundary | [design.md §4.3](../design.md#43-resolving-library-and-archive-boundaries) |
| The operation that enumerates Entries inside folders and archives, and the rule of not following symlinks | [Storage Layer Design §5.1](./storage.md#51-read-operations), [§4.4](./storage.md#44-symlinks-and-special-entries) |
| How name order is compared | [design.md §11.1](../design.md#compare-name-order-in-natural-order) |
| Mutating operations the daemon itself performs | [design.md §8](../design.md#8-conventions-for-mutating-apis) |
| In what range and when listings are read, the Shelf screen and search | [Client Design §3.5](./client.md#35-loading-listings), [§3.6](./client.md#36-shelves-and-search) |
| Returning a Library's images and videos in timeline-date order from an index built by aggregation | [Timeline Design](./timeline.md) |

### 2.1 What Is Not Built

- The name index has no scan of its own and does not watch file system notifications.
  It is updated by the walk of aggregation and by the daemon's own changes, so external changes appear in search at the next aggregation (§5.1).
- A recursive walk does not descend into archives.
  The insides of the archives in a Scope come from the name index, which aggregation fills (§5.1), so a request never opens every archive in its range.
  Only when an archive or a path inside one is a location does a listing walk the inside of that archive (§5.2).
- Search by file contents is not done, and search by metadata (such as EXIF) is deferred ([design.md §11.2](../design.md#searching-by-embedded-metadata)).
  Matching is by name alone, so the walk does not need to read Entry contents.
- The continuation of a cut-off recursive walk is not returned.
  This avoids holding the mid-walk state across requests (§6).

## 3. Sorting and Filtering

A listing is a sequence of Entries determined by the target (Library and `path`) and the following specifications.

| Specification | Meaning |
| --- | --- |
| `recursive` | If false, only direct children; if true, all Entries underneath are targets |
| `includeHidden` | If false, excludes Entries whose names start with `.` and the Entries inside them |
| `sort`, `order` | The sort key and direction. Names are compared in natural order, and ties are decided by path |
| `foldersFirst` | Places folder-like Entries first, each following `sort` and `order` within itself |
| `foldersOnly` | Returns only folder-like Entries |
| `query` | A name condition (§5) |

`totalCount` is the count after applying `foldersOnly`, `includeHidden`, and `query`.
With this value the client decides the overall height of the listing from the first page.

`listEntries` takes a Scope in place of the target, and a Filter in place of `query` and `foldersOnly`, whose kind chooses the kinds of Entries and which also carries the rating and tag conditions (§5).
It is one POST request to `/entries` whose JSON body carries everything: `scope` holds the locations, each an object of a Library id and a Library-relative path with its leading `/` (`/` for the root), the exclusion patterns as glob strings, and `recursive` and `insideArchives`, `filter` holds the name, rating, and tag conditions and the kinds, each kind one of `folder`, `archive`, `image`, `video`, and `other`, and the sort and the page sit beside them.
A Scope has at most 64 locations and at most 64 exclusion patterns, and more, or a location whose Library id is not of the form a configured Library id has or whose path is not a Library-relative path, or a pattern that is not a valid glob, is `InvalidInput`.
`sort` also takes the timeline date, `timeline_date`, which is read in descending order only: without `order` it is descending, and an ascending `order` with it is `InvalidInput`.
The sort of `listEntries` is a parameter of its own, so the sorts of the folder listings do not gain the timeline date.
Hidden Entries are always excluded from it.

## 4. Snapshots

### 4.1 The Unit That Is Built

At the first request for a listing, the server scans the target and keeps the resulting sequence of Entries in memory as a snapshot.
For later page requests, it responds from the snapshot without rescanning.

A snapshot is built for each combination of target, `recursive`, `includeHidden`, and, for `listEntries`, whether the insides of archives are read, because a walk and an answer from the name index hold different Entries for the same location (§5.2).
The target's version is held to check the freshness of the snapshot (§4.3).
The order by `sort`, `order`, and `foldersFirst` is computed only once per order inside the snapshot and kept.
`foldersOnly` and `query` are applied to the order on every request.
This way, the scan is needed only once even when the sort order is changed or the search terms are retyped.

A recursive listing answered from the name index is the exception.
Its snapshot holds only the Entries that match the conditions, and the conditions and the Filter's kind are part of the combination (§5.2).
Retyping the search terms queries the index again instead of rescanning.

Concurrent requests for the snapshot of the same combination are merged into one scan.
If all the requests waiting for a scan disconnect, the scan is stopped and the snapshot is discarded.

### 4.2 Extracting a Page

A page is specified by `offset` and `limit`, and cut out from the sequence after sorting and filtering are applied.
If `offset` exceeds the count, an empty page is returned.

The response has the page's Entries, the `offset` the page was cut at, `totalCount`, the snapshot's id, and whether the recursion was cut off (`truncated`, §6).
A response of `listEntries` lists the locations that were cut off (`cutOffLocations`) in place of `truncated`, and also the locations that were walked (`walkedLocations`) and the missing locations (`missingLocations`), each as it was given (§5.3).
The response of `listEntries` has one schema for both kinds of page: `totalCount`, `offset`, and the snapshot's id are present in the orders cut from snapshots, and the cursors of §4.6 in timeline-date order.
The snapshot's id is a value newly assigned each time a snapshot is built, and it changes if rebuilt even when the version is the same.

The client learns that the listing has changed by comparing the id of each page.
When the id changes, it discards the other pages read so far and reads again.
As long as only pages of the same id are joined together, Entries are neither duplicated nor missing between pages.

`listEntries` cuts pages this way for every sort except the timeline date, which §4.6 covers.

### 4.3 Freshness

On every request, the server checks whether the snapshot has gone stale.
If stale, it rescans and responds from a snapshot with a new id.
The client is not told that it has gone stale by the request, and learns of it from the change in id (§4.2).

A snapshot holds the target's version at the time of scanning, and is considered stale if it differs from the version at the time of the request.
The target's version is decided according to the kind of target as follows.

| Target | Version |
| --- | --- |
| Direct children of a local folder | The folder's modification time |
| Inside an archive | The archive's identity ([Storage Layer Design §7.3](./storage.md#73-cache-identity)) |
| A recursive listing | None |

Separately from this, any snapshot is considered stale once `snapshot_max_age_secs` has passed since it was built.
A recursive listing has no means of checking changes underneath with one stat, so freshness is checked by this elapsed time alone.

On POSIX-compliant file systems, a local folder's modification time changes when an Entry is created, deleted, or renamed among its direct children ([Directory modification time](../knowledge/posix-directory-mtime.md) in [knowledge.md](../knowledge.md)).
A change to the contents of an existing file, and a change inside a child folder, do not change the modification time.
These are not reflected in the listing's size and modification date until `snapshot_max_age_secs` has passed since the snapshot was built.

On file systems with coarse modification-time precision, a change right after a scan gets the same time as before the scan and may not show up as a version difference.
Therefore, if the difference between the time the scan started and the folder's modification time is less than 2 seconds, that snapshot is rebuilt on the next request.
If a Library is placed on an NFS mount, a change on another device may be delayed before showing up in the modification time because of the client's attribute cache ([NFS attribute cache](../knowledge/nfs-attribute-cache.md) in [knowledge.md](../knowledge.md)).
During that time, the old listing is returned.

The daemon's own mutating operations discard snapshots without waiting for the modification time.
The [Listing observer](./library-mutation.md#42-observer-responsibilities) collects the changed Entries of an operation and, when the operation completes, discards the snapshots whose targets are their ancestors (up to the Library root), regardless of whether they are recursive.
The response of a synchronous operation and the terminal state of an Operation come after this discard ([Library Mutation Design §4.1](./library-mutation.md#41-queues-and-completion)).
Ancestors are discarded and not only the parent because, in a change that writes while creating intermediate folders, the listing of the parent of the created folder also changes.

### 4.4 Capacity and Expiry

A snapshot is discarded once `snapshot_idle_secs` has passed since it was last used.
The total number of Entries held by all snapshots has an upper limit of `snapshot_capacity_entries`, and when exceeded, the ones with the oldest last-used time are discarded first.
A snapshot that alone exceeds the limit is not retained and is used only for that request's response.
That target is rescanned at every page request.

Detail listing snapshots are placed only in the process's memory. Summary listings are also reused from the browse index ([Design decisions](#persistent-summary-index)).
They disappear when the daemon is restarted and are rebuilt at the next request.

### 4.5 Locating an Entry

A page request can name an Entry with `locate` in place of `offset`.
The server finds the Entry's position in the sequence a page is cut from (§4.2), and returns the page that holds it.
The page starts at the largest multiple of `limit` that is not greater than the position, so a page found by `locate` is the page that the same `limit` and an `offset` would return, and the two kinds of page can be joined.
Every response cut by `offset` carries the `offset` it was cut at, which is how the client learns which page it received.

`locate` names the Entry by its Library id and its Library-relative path, as a location is named, in the summary listing too.
For `listEntries`, whose locations can be in several Libraries, `locate` names the Entry as a location is named: an object of its Library id and its Library-relative path.
`locate` together with `offset` is `InvalidInput`, and so is `locate` in timeline-date order, where `around` takes its place (§4.6).

The position is the Entry's place after `foldersOnly`, `includeHidden`, `query`, and the rating and tag conditions are applied, or after the Filter for `listEntries`, so an Entry that these leave out is not in the sequence.
A path that names no Entry of the sequence is `NotFound`.
Over several locations, the position is the number of Entries that precede the Entry in the merged order (§5.3), counted from the per-location listings without cutting the pages before it. The merged sequence is not a snapshot of its own, so the page is the one that the same `offset` returns over the same per-location snapshots, conditions, and order, and its id is the joined id of §5.3.
The cost is one pass over the matching Entries, as for a page at the end of the listing.

A `locate` request checks freshness as any request does (§4.3), so it may be answered from a rebuilt snapshot, and the client sees that from the id (§4.2).

### 4.6 Pages in Timeline-Date Order

When `listEntries` is sorted by timeline date, its pages are not cut by `offset` but read in the order of the timeline index, from its rows, or, for a location with a name, rating, or tag condition, from the order of its matches that the location's snapshot keeps ([Timeline Design §7](./timeline.md#7-reading)).
A page is pointed at by a cursor, the timeline date, Library id, and Library-relative path of the Entry at its edge, given as `after` or `before`, and the Entries after or before it are returned; the response carries the cursors of the pages on both sides, and a side with nothing further has none.
In place of a cursor, `month` starts at the newest Entry of that month, or of the next older month that has Entries, and `around` returns a page with the named Entry near its middle, named in the same form as `locate`.
Without any of them the page starts at the newest Entry.
At most one of `after`, `before`, `month`, and `around` is given, and they are accepted only in this order, where `offset`, `locate`, and `foldersFirst` are not.
An archive location reads every row under it in this order, the archives nested in it included ([Timeline Design §9.1](./timeline.md#read-every-row-under-an-archive-location)).
A cursor keeps its meaning only with the same Scope and Filter.

The response has neither `totalCount` nor `offset`, so the client does not reserve the overall height and reads the continuation as it scrolls ([Client Design §5.1](./client.md#the-timeline-does-not-reserve-the-overall-height-and-reads-the-continuation)).
Its Entries come from the index as of the last aggregation, and an Entry added by aggregation within the range already read appears when the client reads again.
In this order the kinds are images and videos only: a Filter that names no kind reads both, and one that names another kind is `InvalidInput`.
The missing locations are named in this order too (§5.3).
Without a name, rating, or tag condition, the response names no locations cut off or walked, because the timeline index has no recursion limit and no walk; while aggregation runs, it returns what the finished part holds, and the progress comes from the timeline's status ([Timeline Design §9.1](./timeline.md#show-results-from-the-part-where-aggregation-has-finished)).
With one, the candidates are the matches of the name index, so the locations cut off or walked are named as in §5.3 ([Timeline Design §7](./timeline.md#7-reading)).

## 5. Name Search

A recursive listing reads a Scope through a Filter.
The Scope is one or more locations, each a Library and a Library-relative path, the exclusion patterns, which leave out what they match (§5.3), and whether the descendants of the locations are read and whether the insides of archives are read.
When the insides are read, an archive is read like a folder, down to `max_nested_depth` ([Storage Layer Design §7.2](./storage.md#72-defaults)).
The Filter is a name condition, a rating condition, tag conditions, and a kind that chooses among folders, archives, images, videos, and other files, symbolic links among the other files, as the name index holds them (§5.1).
A recursive listing whose Filter names no kind returns every kind except folders, and, when the Scope reads the insides of archives, except the archives it reads like folders too (§8.1); a location walked because its Library's index is not usable reads none, so it returns archives like other files (§5.2).
The rating and tag conditions are described in [Rating and Tag Design §7.1](./rating-tags.md#71-filtering-listings).

When `query` is specified, only Entries whose names match the condition are returned.
An Entry matches if its name contains all of the terms obtained by splitting `query` on whitespace.
Before matching, both the name and the terms are normalized with NFKC, and lowercased with Unicode's lowercase mapping.

We normalize because a Library may contain both decomposed and composed names.
macOS's HFS Plus stores filenames in decomposed form, and APFS stores them in the normalization they had at creation ([macOS filename normalization](../knowledge/macos-filename-normalization.md) in [knowledge.md](../knowledge.md)).
If the "が" in a name is decomposed (か of U+304B and the voiced mark of U+3099) and the "が" in the term is composed (U+304C), comparing without normalization does not match.
NFKC also unifies full-width and half-width alphanumerics into the same characters.

Only the Entry's name is matched, and the parent's path is not included.
The name condition applies to a listing of direct children and to a recursive listing alike.
When a recursive listing with a name condition walks the file system, Entries that do not match the condition are also walked, so the time it takes is decided by the number of Entries underneath regardless of the condition.
The walked snapshot is built in the combination that does not include `query` (§4.1), so retyping search terms does not rescan.

### 5.1 Name Index

The name index holds, per Library, the kind and the normalized name of every Entry, the Entries inside archives down to `max_nested_depth` included, and the Library-relative path of every folder, so the path of an Entry is its folder's path and its own name.
Each folder's path is held once and its Entries refer to the folder, so the index grows by the Entries' names and not by repeating their paths.
Hidden Entries whose names start with `.`, and the Entries inside them, are not held, by the same rule as aggregation ([Timeline Design §3](./timeline.md#3-what-is-listed)).
An archive is held as an Entry, and the folders and Entries inside it are held under it with their paths joined to the archive's path ([design.md §11.1](../design.md#represent-paths-inside-archives-by-joining-paths)).
An archive that cannot be opened because it is password-protected, of unknown format, or exceeds limits is held as an Entry without contents, as aggregation records it ([Timeline Design §6.2](./timeline.md#62-archive-extraction)).
An archive keeps its kind as an Entry and also has a folder row at its own path, under which its folders and Entries are held, as a folder's are.
Each folder row records whether it is an archive or a folder inside one, so a listing that does not read the insides of archives leaves out the Entries under such folders.
The index records the `ArchiveIdentity` of each archive file of the Library whose entries it holds, apart from the timeline index, so that it can tell for itself which archives it still has to enumerate; a nested archive has no record of its own, because the identity of the archive file that holds it covers it ([Storage Layer Design §7.3](./storage.md#73-cache-identity)).
A record is removed with the archive's rows, whether a sweep, a delete, a change of kind, or a move to a hidden name removes them, and moves with the rows on a rename or a move.
It is derived state in SQLite under the listing state directory, separate from the authentication DB.

The index is updated at the same points as the timeline index.
Each time aggregation enumerates a folder, the rows of that folder's direct children are replaced with the enumerated names ([Timeline Design §6.1](./timeline.md#61-scanning-and-skipping-rereads)).
When aggregation rereads an archive because its `ArchiveIdentity` changed, all the rows under the archive are replaced with what it enumerates, as the timeline's rows of that archive are ([Timeline Design §9.1](./timeline.md#decide-archive-rereading-by-archiveidentity)).
When the timeline index skips an archive but the name index has no record of it or a different `ArchiveIdentity`, as after the name index is rebuilt, aggregation enumerates the archive's entries for the name index alone, which reads the archive's listing and extracts only the nested archives down to `max_nested_depth`, never an image or a video.
The rows and the record of an archive are written in one transaction of the name index after the timeline's rows of the archive are written, and not at all when the archive changed while it was read; an aggregation stopped between the two leaves the record missing, so the next aggregation enumerates the archive again.
A full aggregation records its generation in the rows it saw, and when the scan finishes, removes the rows in the scanned range that do not have it.
The rows under an archive that it skips because the `ArchiveIdentity` is unchanged count as seen, so they are kept.
The daemon's own changes delete the rows of a path that no longer exists and everything under it, and reassign the rows under a renamed or moved path to the destination, before the response ([Timeline Design §6.4](./timeline.md#64-the-daemons-own-changes)).
A rename or move to a hidden name or into a hidden folder deletes the rows instead, because the index holds no hidden Entries.
The index records the generation of each full aggregation. A generation that is not above the last one means the timeline index was recreated and the rows can no longer be compared with it, so the Library's rows are deleted and it waits for the aggregation that began.
Added Entries appear when range aggregation enumerates their folder.
External changes appear at the next full aggregation or manual aggregation.
An Entry deleted externally since then is dropped when a listing is built from the index (§5.2), and an Entry added externally is missing until then.
Aggregation takes the Library's lock while it lists a folder and queues its names, and the daemon's own changes take it to reach the index, so a listing made before a change is queued before it and never overwrites it.

An index of a Library becomes usable when a full aggregation of that Library has finished with it once, and this is recorded in the index file per Library.
Later aggregations update the rows in place, so the index stays usable while they run.
If reading, writing, or verifying the index fails, the process stops using it and returns to walking.
The file is checked with SQLite's quick integrity check in the background after startup, so a damaged file stops the index for the process without delaying startup.
At the next startup the file is verified again, and a Library whose record of usability is missing or whose file was discarded waits for a full aggregation ([Timeline Design §6.3](./timeline.md#63-when-aggregation-starts)).
A snapshot answered from the index is discarded by the daemon's own changes and after `snapshot_max_age_secs`, as other recursive listings are (§4.3).
A missing, corrupt, or unknown-format index is discarded and rebuilt by the next full aggregation, and does not affect the authentication DB.

The index holds the whole range above and has no capacity limit or LRU.
An index that has dropped part of a Library cannot tell a missing Entry from an Entry that does not match, so it could not answer a search.
Its size is proportional to the number of Entries, the Entries inside archives included.

A term of 3 or more characters is matched against a trigram index of the normalized names, and a shorter term is matched by comparing the normalized names of the candidates directly.
SQLite's trigram tokenizer matches no rows for a substring shorter than 3 characters ([SQLite FTS5 trigram](../knowledge/sqlite-fts5-trigram.md) in [knowledge.md](../knowledge.md)).
When all terms are shorter than 3 characters, the candidates are all rows under the location.
Names are stored already normalized by the rules of §5, so the trigram index compares them as they are and does not fold case or remove diacritics itself.
The meaning of a match is the same as in a walk.

### 5.2 Answering Recursive Listings with Conditions

A listing is answered from the name index when all of the following hold.

- `recursive` is true and `includeHidden` is false
- At least one of a name condition, a rating condition, or a tag condition is given, or the Scope reads the insides of archives
- The location is a local folder, not an archive or a path inside one
- The index of that Library is usable (§5.1)

These hold for each location of a Scope, so one location can be answered from the index while another is walked.
Otherwise the listing of the location walks the file system as before.
A location that is an archive or a path inside one always reads that archive's inside, whether or not the Scope reads the insides of archives, which applies only to archives found under the locations; in the orders cut from snapshots it is walked inside that archive, which is small and gives exact results, and in timeline-date order it is read from the timeline index ([Timeline Design §7](./timeline.md#7-reading)).
The walk of such a location reads the archives nested inside it like folders, down to `max_nested_depth`, when the Scope reads the insides of archives, and otherwise lists them as Entries, as a walk lists the archives under a folder; the inside of a nested archive that cannot be opened is not read, and the walk goes on, as the name index holds such an archive without contents (§5.1).
The response lists the locations that were walked because the index of their Library is not usable.
When only the last condition fails, the walked result may be cut off by the walk's count and has none of the Entries inside archives, so it returns archives like other files, and the client shows that the index is being built ([Client Design §3.6](./client.md#36-shelves-and-search)).
A walk taken for one of the other reasons is the intended answer and is not marked.

The snapshot holds only the matching Entries, sorted by the same rules as other snapshots.
The index holds names and kinds only, so the attributes that a detail listing returns are read from the file system for the matching Entries, with the same workers and limits as the detail batch.
A match whose Entry no longer exists is dropped at this point, so the results do not include Entries deleted since the last aggregation.
Beyond the index query, the cost of a search is therefore proportional to the number of matches, not to the size of the Library.
With a good, bad, or tag condition, the candidates are the paths under the location in the user's ratings and tags, kept only if the name index holds them, and then the name terms are applied.
Ratings and tags are a small part of a Library, so starting from them is cheaper than starting from the names.
With the unrated condition, the candidates are the image and video rows of the index under the location, minus the rated paths, so without name terms the number of matches can reach the limit of §6.
A rated path whose Entry has been deleted externally is not in the index and does not appear in the results.
The version of ratings and tags is part of the combination, so a snapshot with a rating or tag condition is rebuilt from the index when they are written ([Rating and Tag Design §7.1](./rating-tags.md#71-filtering-listings)).

### 5.3 Listing Several Locations

`listEntries` returns the Entries of every location of a Scope as one sequence, each with its Library id.
For each location, the listing with the Scope's choices and the Filter is built by the rules of §4, §5, and the two sections above, and the server merges these listings in the order of the sort.
The locations may be in one Library or in several, and any folder of a Library can be a location.
An Entry is listed once even when locations overlap: a location that another location already covers adds nothing, the same location given twice included, and an Entry reached from two locations is kept at its first location.
A location inside an archive is covered by another location only when the Scope reads the insides of archives, since otherwise the other location lists that archive as one Entry.
Entries are told apart by Library and path, so two Entries compare as equal only when they have the same path in different Libraries, and those are ordered by the position of their location in the Scope.
A location whose folder or Library no longer exists, that names a file that is neither a folder nor an archive, or whose path passes through such a file, is a missing location: it is skipped, the other locations are listed, and the response lists the missing locations as they were given, in every sort, the timeline date included.
A location that is an archive that cannot be opened, or a path inside one, is not missing, and fails the request as reading that archive fails.
When every location is missing, the result is empty and every location is named; a location given twice is named once.
Coverage is decided from the Scope alone, before any listing is built: a location inside an archive under a recursive location is dropped when the Scope reads the insides of archives, even while that location is walked because its Library's index is not usable, and the archive's insides are then missing from the result until the index is usable, while the covering location is named among the walked locations.
A location goes missing when its folder is deleted, through Pxna or outside it, or moved or renamed outside Pxna, or when its Library no longer exists ([design.md §6.5](../design.md#65-shelves-and-folder-settings)).

An exclusion pattern leaves out every Entry whose Library-relative path it matches, and every Entry under a folder it excludes, from the listing of every location: a walk does not descend into it, a query of the name index leaves out its rows, and the timeline-date order leaves out its rows ([Timeline Design §7](./timeline.md#7-reading)).
A pattern is a glob matched without regard to case against the Library-relative path without its leading `/`; `*` matches within one path segment, `**` matches across segments, `?` matches one character, and `[...]` and `{a,b}` select alternatives.
A pattern without a Library-name prefix applies to every Library, and a pattern whose first segment is exactly a configured Library name applies only to that Library; starting a pattern with `**/` forces the first form when a folder has the same name as a Library.
A pattern ending in `/**` excludes the folder named before it and everything under it, while a pattern that matches only some Entries under a folder leaves the folder itself; `**/cache/*.tmp`, for example, leaves the `cache` folder and its other files and excludes only the matching files.
A folder whose own path matches a pattern is excluded with everything under it, whether or not the pattern ends in `/**`, so a folder named `x.tmp` under `cache` matches `**/cache/*.tmp` and is excluded, while the `cache` folder itself does not match and remains.
A location that matches a pattern, or that is under a folder it excludes, adds nothing and is not missing. A pattern that matches nothing leaves nothing out and is not named in the response.
A pattern that matches a path inside an archive applies only where that archive's inside is read.
Each location's listing is built with the patterns that apply to its Library and path as part of the combination of §4.1, so the Entries left out count neither toward `totalCount` nor toward the recursion limit (§6).

The merged sequence is not kept as a snapshot of its own.
Each location's listing comes from the snapshot of §4.1 for that combination, which is shared with folder listings of the same target.
The response's snapshot id joins the identifiers of the per-location listings, including the version of ratings and tags while a rating or tag condition is given ([Rating and Tag Design §7.1](./rating-tags.md#71-filtering-listings)).
When any one of them is rebuilt, the id changes, and the client rereads as with other listings (§4.2).
Each page request merges the per-location orders again from the head, so the cost of cutting a page grows with `offset` and the number of locations, but no memory beyond the per-location snapshots is held.
In timeline-date order the pages come from the timeline index instead (§4.6).

`totalCount` is the number of Entries in the merged sequence.
The recursion limit of §6 applies to each location separately, and the response lists the locations that were cut off.

## 6. Recursion Limit

A recursive walk is cut off when the Entries put in the snapshot reach `recursive_max_entries`.
A cut-off snapshot lists only the Entries already walked and sets `truncated` in the response, or, for `listEntries`, names its location among the locations cut off (§5.3).
Which Entries become already walked is decided by the storage layer's walk order and has nothing to do with the sort order.

The limit is there to hold down memory and the wait until the first page.
In a recursive listing from the Library root, the snapshot would hold the Entries of the whole Library.
Without the limit, one search would use memory and wait time proportional to the size of the Library.

In a Scope of several locations, the limit is counted for each location separately, so the memory and the wait until the first page can reach as many times the single-location amount as there are locations (§5.3).
The Entries inside archives count toward the limit like any other Entries.

For a listing answered from the name index, the same `recursive_max_entries` limits the number of matching Entries put in the snapshot (§5.2).
Matching Entries are a part of the Entries underneath, so a search from the Library root is not cut off unless the conditions themselves match that many.
There is no walk to bound, and the query is stopped when all requests waiting for it disconnect, as with a scan (§4.1).

When the client receives `truncated`, or a location that was cut off from `listEntries`, it indicates that the result is partial and urges narrowing the Libraries or moving the location down ([Client Design §3.6](./client.md#36-shelves-and-search)).

## 7. Configuration

The listing configuration goes in the top-level `[listing]`.
Counts and times allow only positive values and are validated at daemon startup.

| key | Default | Applies to |
| --- | ---: | --- |
| `[listing] snapshot_idle_secs` | 600 | Time until an unused snapshot is discarded |
| `[listing] snapshot_max_age_secs` | 300 | Time from building a snapshot until it is considered stale |
| `[listing] snapshot_capacity_entries` | 500000 | Upper limit on the total number of Entries held by all snapshots |
| `[listing] recursive_max_entries` | 200000 | The count at which the recursive listing of one location is cut off (§6) |
| `[listing] summary_index_capacity_bytes` | 268435456 | Upper limit on the total persistent payload of the browse index |

`recursive_max_entries` must be smaller than `snapshot_capacity_entries`.
If it is the same or larger, a cut-off recursive snapshot alone would exceed the capacity, and would not be retained and would be rescanned at every page.

## 8. Design Decisions

### 8.1 Decided

#### Place Folder-Like Entries First in Folder Listings and Allow Filtering

**Decision**
`listEntries` places folder-like Entries first when `foldersFirst` is specified, and sorts the folder-like Entries and the rest each by `sort` and `order`.
When `foldersOnly` is specified, it returns only folder-like Entries.
Both default to false.
Whether something is an archive is determined by the `archive` hint in the file detail, without reading the file's contents.

**Reason**
The client's default order ([Client Design §3.2](./client.md#32-tiles)) places folder-like Entries first, and the web client's tree needs only folder-like Entries.
Listings are returned in pages, so if the client separated them after receiving, the order at the top would not be decided until all pages had been read.
We made the default false so that the order of calls that do not specify it does not change.

**Rejected alternative 1**
A method in which the client fetches all pages and then separates them.
The API would not change, but for a large folder the first display would wait for fetching all pages, so we rejected it.

**Rejected alternative 2**
A method in which a folder listing always returns folder-like Entries first.
There would be fewer specifications, but even when `sort=size` or the like is specified, folder-like Entries would come first and the specified order could not be obtained, so we rejected it.

**Rejected alternative 3**
A method that makes separating and filtering a single enumeration specification.
The contradiction of specifying both would no longer arise, but when another axis is added to ordering, the enumeration's values would multiply by the number of combinations, so we rejected it.

#### Cut Listings from a Snapshot of a Single Scan

**Decision**
At the first request for a listing, the target is scanned to build a snapshot, and the following pages are cut from the snapshot by `offset` (§4).
The response carries the snapshot's id, and there is no cursor.

**Reason**
The per-page scan goes away, and even for a folder of 100,000 items, the second and later pages do not pay the cost of a scan.
With `offset`, a page at any position can be returned at the same cost, so the client can read only the page it jumped to with the scrollbar.
Pages of the same snapshot are cut from the same sequence, so even if the folder changes externally between pages, neither duplicates nor omissions occur.
The change is conveyed to the client by the change in id.

**Rejected alternative 1**
A method that reads and sorts the whole target for each page and cuts out one page.
The previous implementation took this form and the server holds no state, but reading a folder of 100,000 items to the end with pages of 200 items would be 500 scans, so we rejected it.
If the position to cut is pointed at by a count from the top with this method, duplicates or omissions occur when Entries increase or decrease between pages.
The `offset` cut from a snapshot points to a position within the same sequence, so this problem does not occur.

**Rejected alternative 2**
A method in which the cursor holds the sort key and path of the last Entry of the page, and the next page is returned from after that Entry.
The previous implementation took this form, and neither duplicates nor omissions occur even if Entries increase or decrease between pages, but it can point only to the continuation, and jumping to the end means reading all pages in order, so we rejected it.
The per-page scan also remains.

**Rejected alternative 3**
A method that holds a snapshot and reads the continuation with a cursor.
The per-page scan goes away, but as with rejected alternative 2, one cannot jump to an arbitrary position, so we rejected it.

#### Locate an Entry from Its Position in the Snapshot

**Decision**
A page request can name an Entry with `locate` in place of `offset`. The server returns the page of the same snapshot that holds it, with the `offset` the page was cut at (§4.5). `listEntries` outside timeline-date order accepts it, its summary included, and every page cut by `offset` carries `offset`.

**Reason**
The position of an Entry is a property of the snapshot's sequence, which only the server holds, so asking for it costs one request however far down the Entry is.
Returning the page rather than only the position gives the client the position, the page, `totalCount`, and the snapshot's id from one snapshot in one response, so they cannot disagree. The page starts at a multiple of `limit`, so it is one of the pages the client already reads by `offset`.
A viewer URL that names an Entry deep in a large folder and the web client's "Show in folder" both need this lookup, and they share it.

**Rejected alternative 1**
A method in which the client reads pages in order until it finds the Entry.
It needs no API change, but it costs one request per 200 Entries before the Entry, so a viewer URL deep in a folder of 100,000 items would wait for hundreds of requests, and every page may meet a rebuilt snapshot on the way, so we rejected it.

**Rejected alternative 2**
A method in which the client reads several pages at once.
It is faster, but the number of requests still grows with the position, and requests that lose the race have to be canceled, so we rejected it.

**Rejected alternative 3**
A separate API that returns only the position, `totalCount`, and the snapshot's id.
The listing responses would not change, but the client needs a second request for the page, which can come from a rebuilt snapshot in between, and every listing parameter (sorting, filters, locations) would have to be defined twice, so we rejected it.

#### Check Snapshot Freshness by the Target's Version and Our Own Changes

**Decision**
On every request, we check the target's version (a local folder's modification time, an archive's identity) and rebuild if it changed.
Any snapshot is rebuilt once `snapshot_max_age_secs` has passed since it was built, and a recursive listing is checked by this elapsed time alone.
The daemon's own mutating operations discard the related snapshots (§4.3).

**Reason**
A folder's modification time changes with additions, deletions, and renames of direct children, so with one stat we can check whether the listing's rows have changed.
The daemon's own changes are reflected in the listing right after the change, regardless of the precision of the modification time.
Changes that the modification time does not catch (changes to file contents, changes inside child folders) also do not remain forever in a snapshot that keeps being used, because there is an upper bound on elapsed time.
Only a recursive listing has no means of checking changes underneath with one stat, so it is delimited by elapsed time alone.

**Rejected alternative 1**
A method that only expires after a fixed time from building.
The mechanism is the simplest, but during that time neither external changes nor the daemon's own changes are reflected in the listing, so we rejected it.

**Rejected alternative 2**
A method that rebuilds only when the client instructs an update and on the daemon's own mutating operations.
It also needs no stat on every request, but external changes would not be visible until the user updates, so we rejected it.

#### Treat Name Search as a Listing Condition

**Decision**
Name search is the name condition of a Filter, and search underneath is a Scope whose descendants are read.
`listEntries` applies the name condition to the listing of each location of a Scope and merges them (§5.3); the web client's search sends its conditions through it ([Client Design §3.6](./client.md#36-shelves-and-search)).
Search has no mechanism of its own apart from listings.

**Reason**
Search results can also use snapshots, sorting, `totalCount`, and extracting a page at any position as they are.
The client can display search results in the same grid and list as ordinary listings.
A walked snapshot is built in the combination that does not include `query`, so retyping search terms does not rescan.
A snapshot answered from the name index includes the conditions, so retyping costs one index query instead.
The cost is that the first page does not return until the walk or the index query finishes.

**Rejected alternative 1**
A streaming search API that sends found Entries in order.
The first results appear immediately, but the order changes as they arrive, so virtual scrolling and sorting would have to be built separately from ordinary listings, so we rejected it.

**Rejected alternative 2**
Keeping a search API (`searchEntries`) that waits until the scan finishes or `limit` items are reached and returns in scan order.
The previous implementation took this form, and no server change is needed, but there is no way to fetch the continuation and sorting is left to the client, so we rejected it.

#### List Several Locations by Merging Per-Location Listings on the Server

**Decision**
`listEntries` accepts a Scope of several locations in one or several Libraries, builds the listing of each location with the snapshots of §4.1, and merges them on the server.
The recursion limit is counted for each location (§5.3, §6).
The merged sequence has no snapshot of its own, and the response lists by value the locations that were cut off, the locations that were walked because the index was not usable, and the missing locations.

**Reason**
The client's virtual scrolling needs one sequence with `totalCount` and pages at any position ([Client Design §3.5](./client.md#35-loading-listings)), and only the server can cut such a page out of several locations without reading all of them.
Per-location snapshots are shared with folder listings, and the name index also answers per Library (§5.2), so building the merged sequence on them needs no second kind of snapshot.
Counting the limit per location keeps each location's result the same as when it is listed alone.
The cost is that a Scope of many large locations can hold as many truncated snapshots and wait as many walks as there are locations while the name index is not usable.
Merging again for every page keeps the memory that of the per-location snapshots, and the locations named in the response tell the client which part of the result is partial, so it can say which folder to narrow or which Library is still being indexed.

**Rejected alternative 1**
A method in which the client calls the single-location listing of each location and joins the results.
No server change would be needed, but there is no overall order or `totalCount` for the joined sequence, so a page in the middle could not be read without reading everything before it, and we rejected it.

**Rejected alternative 2**
A method that counts the recursion limit over all the locations together.
The memory bound would stay that of one listing, but a location walked later would lose its results depending on the order of the walk, so we rejected it.

**Rejected alternative 3**
Choosing several Libraries with the root of each as the location, and a folder as the location only for one Library, as `listSearchEntries` did.
The request was simpler, but a Shelf names folders spread over several Libraries, such as the output folders of an image generator next to a shelf of books, so it gave way to a Scope of locations.

**Rejected alternative 4**
Keeping the merged sequence as a snapshot of its own.
A page deep in the sequence would cost no more than the first, but every Entry would be held twice, in the per-location snapshots and in the merged one, so we rejected it.

**Rejected alternative 5**
Telling only whether any location was cut off or walked.
The response would be smaller, but the client could not say which location made the result partial, so we rejected it.

<a id="name-index"></a>
#### Answer Recursive Searches from a Library-Wide Name Index Updated by Aggregation

**Decision**
A recursive listing with name, rating, or tag conditions, or one whose Scope reads the insides of archives, is answered from the name index, which aggregation's walk and the daemon's own changes update (§5.1, §5.2).
External changes appear in search at the next aggregation.
The browse index keeps holding only already-browsed summary listings of direct children, and the timeline index is not substituted for name listings.

**Reason**
The design assumes Libraries of 10 million Entries or more.
A walk costs time in proportion to the Entries underneath, and a search from the Library root also has to be cut off by count.
Answering without touching the file system is the only way to keep a search from the root within a second at that scale.
Aggregation already walks every non-hidden folder once a day by default, so the index needs no scan of its own.
Reflecting external changes at the next aggregation is the same promise the timeline makes ([Timeline Design §2.1](./timeline.md#21-what-is-not-built)).
The timeline index holds only images and videos, so it cannot answer searches that include folders and other files.

**Rejected alternative 1**
A method that reuses the browse index during a recursive walk, checking each folder's modification time with one stat and reusing its saved names.
Freshness would stay as exact as now and nothing new would follow external changes, but a search from the root still needs one stat and one lookup per folder.
At an average of 10 Entries per folder, that is about a million stats per search at the assumed scale, which takes minutes, so we rejected it.

**Rejected alternative 2**
A method that walks when the range under the location is small and uses the index when it is large.
Small searches would always be current, but the same terms would give different results depending only on the location, and both paths would have to be tested for agreement, so we rejected it.

**Rejected alternative 3**
The previous method of scanning at request time for every recursive search.
It always returns the current state, but at the assumed scale a search from the root waits for the whole Library and is cut off by count, so it is replaced.

**Rejected alternative 4**
A method in which the name index has its own periodic walk.
It would not depend on aggregation's interval, but it would double the daily full walk of the NAS, so we rejected it.

#### Read the Attributes of Matching Entries from the File System

**Decision**
The name index holds no sizes or times, and a listing answered from it reads the attributes of the matching Entries from the file system before building the snapshot (§5.2).

**Reason**
A detail listing returns size, modification time, and readonly as required fields, and sorting by size or date needs them.
Reading them for the matches only keeps them current and drops Entries deleted since the last aggregation.

**Rejected alternative 1**
A method that stores sizes and times in the name index.
No file system access would be needed, but they would be as old as the last aggregation and the index would grow, so we rejected it.

**Rejected alternative 2**
A method that returns results from the index without those attributes.
It would change the required fields of the existing listing contract, which the summary listing decision kept for existing clients ([summary-listing](#summary-listing)), so we rejected it.

#### Match Names in the Index with Trigrams and Compare Short Terms Directly

**Decision**
Terms of 3 or more characters are matched through a trigram index of the normalized names, and shorter terms by comparing the normalized names of the candidates (§5.1).

**Reason**
Terms of 3 or more characters, which narrow results well, return from the index without reading every row.
Japanese terms are often 1 or 2 characters, and the trigram index cannot match those, so they are compared directly.
A search with only such terms costs as much as rejected alternative 1 and no more.

**Rejected alternative 1**
A method that compares the normalized names of all rows under the location for every term.
It needs the least disk, but every search reads all the rows, so we rejected it.

**Rejected alternative 2**
A method that keeps all normalized names in memory and compares them in parallel.
It would be fast for every term, but at the assumed scale it keeps 400 MB or more resident on the NAS, so we rejected it.

#### Walk While the Name Index Is Not Usable

**Decision**
While the index of a Library is not usable, recursive listings with conditions walk the file system as before, and the response tells that the index did not answer (§5.2).
The walk does not descend into archives, so until the index is usable a Scope that reads the insides of archives lists none of them.

**Reason**
It follows the same rule as the browse index: when derived state cannot be used, the listing returns to enumeration.
The first full aggregation of a large Library can take hours, and search keeps working during that time.
The insides of archives are what the index adds, and the notice that the index is being built already tells the owner that the result is partial.

**Rejected alternative 1**
A method that refuses recursive search until the index is usable.
The results would always come from one source, but search would be unavailable for hours after adding a Library, so we rejected it.

**Rejected alternative 2**
A method that answers from the part of the index built so far.
It would be fast, but the user could not tell which part of the Library the results cover, so we rejected it.

**Rejected alternative 3**
A walk that also opens the archives in its range while the index is not usable.
The results would include the insides of archives, but the walk would extract every archive in the range, which the index exists to avoid, and would be cut off by count sooner, so we rejected it.

#### Normalize Names with NFKC and Match in Lowercase

**Decision**
Before search matching, both the name and the terms are normalized with NFKC and lowercased with Unicode's lowercase mapping (§5).

**Reason**
Decomposed filenames created on macOS can be found with terms typed in composed form.
Differences between full-width and half-width alphanumerics also do not cause misses.
The lowercase mapping is in Rust's standard library, and NFKC normalization can be done with a crate already included in the dependencies, so no dependency needs to be added for matching.

**Rejected alternative 1**
A method that lowercases the name and terms without normalizing and then compares.
The previous `searchEntries` took this form, and it does not distinguish upper and lower case of letters, but it misses decomposed names and full-width alphanumerics, so we rejected it.

**Rejected alternative 2**
A method that uses Unicode case folding instead of the lowercase mapping.
Pairs that do not become the same under lowercase mapping, like German ß and ss, could be regarded as the same, but a crate for folding would be added to the dependencies, so we rejected it.

#### Cut Off Recursive Walks by Count

**Decision**
A recursive walk is cut off when the Entries put in the snapshot reach `recursive_max_entries`, and responds with only the Entries already walked and sets `truncated` (§6).
For a listing answered from the name index, the same limit counts matching Entries.
The limit is counted per location of a Scope, and the Entries inside archives count like any other.

**Reason**
Even in a recursive listing from the Library root, memory and the wait until the first page stay within the limit.
Even when cut off, the results for the range already walked are returned, so the user can move the starting point down and search again.
A snapshot from the name index holds only the matching Entries, so counting matches bounds the same memory without cutting off a search merely because the Library is large.

**Rejected alternative 1**
A method that sets a deadline for the walk and fails with a 504 `Timeout` once it passes.
It would match the rule for extraction and generation deadline expiry, but the results for the range already walked would not be returned either, so we rejected it.

**Rejected alternative 2**
A method with no limit that walks until the client disconnects.
It is expected to fit at the scale of a personal NAS, but the snapshot's memory would have no upper limit, so we rejected it.

<a id="summary-listing"></a>
#### Make the Summary Listing of Direct Children a Separate Response from the Existing Detail Listing

**Decision**
The summary listing is chosen explicitly with a new API. Each item has only the Library-relative path, the name, the kind, and the archive hint by extension, and size, time, and readonly are not filled in with placeholder values.
The target is limited to direct children, and name order and kind order, ascending and descending, foldersFirst, foldersOnly, includeHidden, name conditions, and offset and limit can be used. Ordering and filtering follow the existing rules.
Recursion, size order, and modification-date order use the existing detail listing. The items and required-ness of the existing API are not changed, and existing clients continue to use the detail listing.

Local enumerates from names and file_type, and in environments where the kind cannot be obtained, falls back to the necessary attribute query. We do not unconditionally guarantee that all stat calls can be omitted on VirtioFS.
A symlink is returned as a link, and the kind and path of the target are read in the detail. Non-UTF-8 and special Entries are not silently excluded.
The archive's summary enumeration uses the existing archive index, and does not extract each file merely to get names.

Detail fetching is a read-only batch of 1 to 200 paths, and the path syntax of the whole request and duplicates after normalization are checked before I/O. Across all Libraries and all requests, at most 4 items are resolved at the same time. Separately from this item admission slot, the leaf's local attribute fetch takes one of the slots for the reads of one entry, which are apart from those of a listing ([shared budget](./storage.md#listing-work-budget)).
Each result returns the normalized path and either `detail` (the existing detail Entry) or `error` (a failure code), in input order. A leaf symlink is not followed and the same link detail as in listings is returned. A failed item is also not removed from the initial listing on its own, and can be retried.
The path goes through the same boundary resolution as the existing ones. Aliased libraries and host paths are not mixed into the response, and authentication and authorization are the same as the existing APIs.

The summary listing's snapshot identifies the sequence of names and kinds. Even when details arrive, the order, total, and snapshot do not change.
When names and kinds disagree with the details, it is re-read as an update, and pages or details of different snapshots are not mixed. The name snapshot does not guarantee the freshness of metadata.

**Reason**
It separates the first page from the detail fetching of all items, and avoids breaking old clients by turning the existing required metadata into missing values.
To keep pages at any position, even on the summary path the enumeration and sorting of direct children complete before the first page is returned.

**Rejected alternative**
Putting 0 and false into the required metadata of the existing FileSystemEntry would misrepresent sizes and changeability, so we do not adopt it.
A partial listing in first-come order cannot maintain the same snapshot sequence as offset, so we do not adopt it.

<a id="persistent-summary-index"></a>
#### Persist the Browse Index as Rebuildable Derived State

**Decision**
Only summary listings of direct children are saved in SQLite under the dedicated state's listing directory. The key includes the Library id, the configured root, the normalized path, and includeHidden, and is separate from recursive and detail listings.
What is saved is the sequence of names and kinds, the normalized names for matching, the indexes for name order and kind order, the target's version, the creation time, the format version, and a verification value of the contents. Authorization information and Entry readonly are not saved.
At request time, the current boundary is resolved, and the local folder's modification time or the archive identity and snapshot_max_age_secs are checked. Entries with an unknown version, a future time, a local update within the last 2 seconds, or an expiry are not reused.
External changes that this check cannot detect have the same limits as the existing freshness rules, and we do not promise immediate detection of changes with spoofed modification times or of the file system's attribute cache.

The in-memory summary listings and the persistent side each have a count limit of snapshot_capacity_entries. The total persistent payload is up to summary_index_capacity_bytes (the default is 256 MiB) and 1 item up to 64 MiB, discarded in order of oldest use.
An empty listing also consumes one retention slot, so that the number retained is not unbounded with empty folders alone. On restart, capacity is rechecked with the current settings.
This is a budget for payload, and does not guarantee that the physical file including SQLite's pages, free space, and journal has the same number of bytes. A listing that cannot be retained is still returned for that request.
Persistent writes are limited to 1 running and 1 waiting, and if full, persisting that result is omitted. It does not make the first response wait. Concurrent scans of the same target are merged, and if all waiters leave, the unfinished enumeration is canceled.

When reflecting our own changes, the in-memory and persistent names are invalidated for the same range of ancestors. Generations are checked so that a stale scan or write does not put its result back.
If reading, writing, invalidating, or verifying the persistent side fails, persistent use is stopped for that process and it returns to enumeration. At startup as well, writability and format are checked, and an unusable index is not trusted merely by reading.
A missing, corrupt, or unknown-format index does not affect the authentication DB, and only the dedicated derived state is discarded and rebuilt. Old builds can ignore this storage location.

Listings and details are for reference display, and for operations that open or change, the existence and kind of the entity, authorization, and readonly are revalidated through the existing paths.

**Reason**
It skips enumeration and natural-order sorting after a restart, and avoids being unable to browse because of an index failure.
It keeps the checks of maximum age and version and does not become a cache that returns stale displays forever. The cost is that the first enumeration and sorting after the expiry remain.

#### Index the Entries Inside Archives Too

**Decision**
The name index also holds the Entries inside archives, down to `max_nested_depth`, and aggregation's walk fills it with them.
A Scope says whether a listing reads the insides of the archives under its locations; when it does not, such an archive is one Entry, while a location that is an archive is always read inside (§5.2).
This replaces the rule of §2.1 that neither a recursive walk nor the name index descends into archives.

**Reason**
A Scope that reads inside archives has to be answered for every Filter and every sort, not only for images and videos in timeline-date order, which is all the timeline index holds.
Aggregation already opens every archive in its range to read timeline dates ([Timeline Design §6.2](./timeline.md#62-archive-extraction)), so adding the names of what it enumerates costs index size, not extraction.
The reason for the old rule, not building the indexes of all archives in the walk, no longer holds once aggregation builds them anyway.

**Rejected alternative 1**
Answering a Scope that reads inside archives only for images and videos, from the timeline index.
No index would grow, but the files inside archives could not be listed by name or size, and other files inside them not at all, so we rejected it.

**Rejected alternative 2**
Walking the insides of archives at request time.
No index would be needed, but a recursive listing would open every archive in its range and be cut off by count, so we rejected it.

#### List the Entries of a Scope Through One API

**Decision**
One listing API, `listEntries`, takes a Scope, a Filter, and a sort that includes the timeline date, and replaces `listSearchEntries` and `listTimelineEntries`.
The per-month counts of the timeline become a separate aggregate that takes the same Scope and Filter.
Its pages are cut by `offset` from snapshots, and by cursor in timeline-date order ("Cut Pages by Offset, and by Cursor in Timeline-Date Order" below).

**Reason**
Switching a Shelf between the grid and the timeline then changes only the sort, so a client keeps one store for every Shelf.
The two APIs it replaces have no clients but the web client and the iOS app, which follow the contract they are built against.

**Rejected alternative 1**
Keeping the two APIs and sharing only the schemas of the Scope and the Filter.
Their paging could stay as it is, but each client would keep two stores and call another API whenever a Shelf changes its Layout, so we rejected it.

**Rejected alternative 2**
Adding `listEntries` and keeping the old APIs for a while.
Moving over would be gradual, but there is no outside client to keep them for, so we rejected it.

#### Cut Pages by Offset, and by Cursor in Timeline-Date Order

**Decision**
`listEntries` cuts pages by `offset` from snapshots for every sort except the timeline date, with `totalCount` and `locate` (§4.2, §4.5).
In timeline-date order it reads the timeline index by cursor, starts at a month or around an Entry, and returns no `totalCount` (§4.6).
The timeline date is read newest first only, the order the timeline Layout shows.
The grid and the list therefore reserve the overall height, and the timeline Layout reads the continuation.

**Reason**
A listing cut from a snapshot is bounded by the folder's size for direct children and by the recursion limit per location for a recursive listing, so its overall height can be reserved and the scrollbar can jump anywhere, which a large folder needs ([Client Design §3.5](./client.md#35-loading-listings)).
A sequence in timeline-date order can reach millions of Entries with the insides of archives, which exceeds the height a browser can reserve, and a cursor follows its index without skipping rows, at the same cost anywhere for a Library root, while an `offset` costs time in proportion to the rows it skips ([Timeline Design §9.1](./timeline.md#point-at-a-pages-position-with-a-cursor)).
Jumping in time is done by month, in the web client's list of years and months and in the iOS app's sheet of them.
The two forms meet in one API, so a client switches a Shelf's Layout by changing the sort and keeps one store that reads either form.

**Rejected alternative 1**
Cutting every page by cursor.
The paging would be one form, but a large folder could no longer be jumped through by the scrollbar, so we rejected it.

**Rejected alternative 2**
Cutting every page by `offset`, the timeline included.
The client's loading would be one form, but positions in the timeline index shift while aggregation adds rows, skipping rows costs more time the further the position, and the height of millions of Entries cannot be reserved, so we rejected it.

#### Carry a Scope and a Filter in the JSON Body of One POST Request

**Decision**
`listEntries` and `listEntryMonths` are POST requests whose JSON body carries the Scope and the Filter, and for `listEntries` also the sort and the page (§3).
A location, `locate`, `around`, and every location the response names are objects of a Library id and a Library-relative path, and the Scope and the Filter have the shapes a saved Shelf holds them in ([design.md §6.5](../design.md#65-shelves-and-folder-settings)).
A saved Shelf is read by sending its Scope and Filter, not its id.

**Reason**
A Shelf holds its locations as objects, so a client sends the Scope and the Filter of a Shelf as it saved them, and the contract types every location and Entry it names instead of leaving a string for the server to split.
Sending the Scope and the Filter reads a saved Shelf, a Shelf being edited, and a search the same way, so the server has one path and a Shelf's changes can be read before they are saved.
The `Origin` check that a POST meets applies only to requests with a session cookie, which the web client sends from the same origin with its `Origin`, and not to bearer requests ([design.md §8.5](../design.md#85-csrf)), so a read by POST is answered as a read by GET was.

**Rejected alternative 1**
A GET request whose query carries each location as one value of a Library id followed by a Library-relative path.
A read would stay a GET, but every location would be a string the server parses and a client builds from each saved Shelf, so we rejected it.

**Rejected alternative 2**
A GET request whose query carries the Library ids and the paths of the locations as two parameters repeated in the same order.
A location would need no parsing, but a location would be two values matched by position, so we rejected it.

**Rejected alternative 3**
A GET request whose query carries the Scope and the Filter as JSON in one value.
The types would be the body's, but the URL would be long and unreadable in logs, so we rejected it.

**Rejected alternative 4**
Reading a saved Shelf by its id.
The request would be short, but there would be two ways to read a Shelf, and a Shelf being edited could not be read until saved, so we rejected it.

#### List Only Files Recursively Unless the Filter Asks for Folders

**Decision**
A Filter's kind chooses among folders, archives, images, videos, and other files.
A recursive listing whose Filter names no kind returns every kind except folders, and folders appear only when the kind names them.
A listing of direct children returns every kind, as before.

**Reason**
A recursive Shelf is a flat set of files, such as the books under a shelf or the images under output folders, and folders mixed into it would only interrupt it.
Naming folders in the kind still finds a folder by its name, which is the way back to the tree.

**Rejected alternative 1**
Always including folders, as subtree search did.
Folders could be found by name without asking, but every flat set would carry them, so we rejected it.

**Rejected alternative 2**
Never returning folders from a recursive listing.
The rule would be simpler, but a folder could no longer be found by name, so we rejected it.

#### Read Archives Like Folders When a Scope Reads Their Insides

**Decision**
When a Scope reads the insides of archives, an archive is read like a folder: a recursive listing returns it only when the Filter's kind names archives, and returns the Entries inside it.
When the Scope does not read the insides, an archive is one Entry and is returned by default like other files.
While such a Scope is walked because the name index is not usable, archives are returned like other files, since the walk reads none of their insides (§5.2).

**Reason**
Reading the insides makes the archive a container of the flat set, as a folder is, so listing it beside its own pages would interrupt the set in the same way as folders would.
Naming archives in the kind still finds an archive by its name.

**Rejected alternative**
Always returning the archive itself as well.
An archive could be found without asking, but every book's archive would sit among its pages, so we rejected it.

#### Hold an Archive That Cannot Be Opened as an Entry Without Contents

**Decision**
The name index holds an archive that cannot be opened, because it is password-protected, of unknown format, or exceeds limits, as an Entry without contents, and a listing does not tell that some archives could not be read (§5.1).

**Reason**
Aggregation already records such an archive without inner Entries and does not reread it until its `ArchiveIdentity` changes ([Timeline Design §6.2](./timeline.md#62-archive-extraction)), so the name index follows the same record.
The archive itself still appears and can be opened from the tree, where the error is shown.

**Rejected alternative**
Telling in the response that some archives in the Scope could not be read.
The owner would know the result is partial, but the response would need a list that grows with the Scope, for archives the owner cannot open anyway, so we rejected it.

#### Replace the Rows Under an Archive When Its ArchiveIdentity Changes

**Decision**
When aggregation rereads an archive because its `ArchiveIdentity` changed, the name index replaces all the rows under the archive, and the daemon's own renames and moves reassign them without rereading (§5.1).
The name index keeps its own record of the `ArchiveIdentity` of each archive it holds, and an archive it has no record of, or a different one, is enumerated for it even when the timeline index skips the archive.

**Reason**
It is the rule of the timeline index ([Timeline Design §9.1](./timeline.md#decide-archive-rereading-by-archiveidentity)), and both indexes decide by the same `ArchiveIdentity`, so they agree on what an archive holds.
Replacing leaves no rows of Entries removed from the archive.

Each index is derived state that can be discarded and rebuilt alone (§5.1), so a name index rebuilt beside a timeline index that skips every unchanged archive would otherwise never hold their insides.
Enumerating an archive reads its listing and extracts only its nested archives, so filling the name index costs far less than rereading the timeline dates, which extracts every image and video.

**Rejected alternative 1**
Updating only the rows that changed.
Fewer rows would be written for a large archive that changed a little, but an archive changes as a whole file and is enumerated in full anyway, so we rejected it.

**Rejected alternative 2**
Relying on the timeline index's record alone, and raising the version of the extraction rules when the name index needs the insides again.
No second record would be kept, but every archive would be extracted again to reread timeline dates that have not changed, so we rejected it.

#### Mark the Folders of Archives in the Name Index

**Decision**
Each folder row of the name index records whether it is an archive or a folder inside one, and a listing that does not read the insides of archives leaves out the Entries under such folders (§5.1).

**Reason**
A Scope chooses whether a listing reads the insides of archives (§5), so every query of the index needs the choice, and a mark on the folder row answers it in the same query without reading anything else.

**Rejected alternative**
Telling the insides apart by the timeline index, where an Entry inside an archive has a path that differs from its local file.
No column would be added, but the two indexes are separate files, and only images and videos have timeline rows, so we rejected it.

#### Walk a Location That Is an Archive

**Decision**
A location that is an archive or a path inside one reads that archive's inside whether or not the Scope reads the insides of archives (§5.2).
In the orders cut from snapshots, the grid's and the list's, it is listed by walking inside that archive, even when the name index holds it; in timeline-date order it is read from the timeline index.
The archives nested inside it are read like folders when the Scope reads the insides of archives, and are listed as Entries otherwise.

**Reason**
Naming an archive as a location can only mean reading its pages, so the Scope's choice is for the archives found under folder locations, and the archives nested inside the location are found under it.
One archive is small, and the walk reads its current contents, which the index has only as of the last aggregation.
It is how a listing of an archive's inside worked before the index held archives.
Timeline-date order needs the timeline dates, which only aggregation reads by opening each image, so a walk could not order the archive's Entries by them.

**Rejected alternative 1**
Answering such a location from the name index in every order.
It would need no extraction, but the results would be as old as the last aggregation for a range that is cheap to read now, so we rejected it.

**Rejected alternative 2**
Requiring the Scope to read the insides of archives before an archive location reads its inside.
One rule would cover every archive, but an archive location without it would list nothing, which no owner means by naming the archive, so we rejected it.

#### List an Entry Once When Locations Overlap

**Decision**
An Entry reached from several locations of a Scope is listed once, and a location that another location already covers adds nothing (§5.3).

**Reason**
A Shelf is a set of Entries, and the owner may name a folder and one of its subfolders without thinking about the overlap; listing an Entry twice would count it twice in `totalCount` and show it twice.

**Rejected alternative**
Rejecting a Scope whose locations overlap as `InvalidInput`.
The rule would be explicit, but a Shelf could break when a folder is moved under another of its locations, so we rejected it.

#### List a Shelf Without Its Missing Locations

**Decision**
`listEntries` skips a location whose folder or Library no longer exists, returns the rest, and names the missing locations in the response (§5.3).

**Reason**
A Shelf of several folders is still useful when one of them is gone, and naming the missing ones lets the client lead the owner to fix the Shelf.

**Rejected alternative**
Answering `NotFound` when any location is missing.
The failure would be plain, but one folder renamed outside Pxna would make the whole Shelf unreadable, so we rejected it.

#### Leave Exclusion Patterns Out While Each Location's Listing Is Built

**Decision**
A Scope names exclusion patterns, and each location's listing is built without the Entries they match and the Entries under the folders they exclude, by the walk, the query of the name index, and the timeline-date order alike (§5.3).
A location's snapshot is keyed by the patterns that apply to its Library and path.

**Reason**
A folder is excluded because its contents are not wanted, such as a cache of thumbnails or an old copy, and often because it is large, so not reading it saves the walk and keeps its Entries from filling the recursion limit.
The patterns are part of what is read, so they belong to the Scope beside the locations, and the Filter keeps the meaning of what is kept of what is read.
Keying by the patterns that apply to the location lets a Scope without them share the snapshot of folder view.

**Rejected alternative 1**
Dropping the Entries the patterns match from the merged sequence after the listings are built.
The snapshots would not change, but a walk would still read the excluded folders, and `totalCount` and the recursion limit would count what is never shown, so we rejected it.

**Rejected alternative 2**
Exclusion patterns as a condition of the Filter.
They would join the other conditions, but a Filter keeps Entries one by one by their own attributes and could not stop a walk from descending, so we rejected it.

**Rejected alternative 3**
Excluding by folder places chosen from the tree, without patterns.
A particular folder would be easy to exclude, but every folder with a name such as `@eaDir` would have to be chosen again wherever it appears, so the patterns of §5.3 gave way.

#### Count the Entries Inside Archives Toward the Name Index's Targets

**Decision**
The Entries inside archives count toward the 10 million Entries the design assumes and toward the name index's targets per Entry, and the targets do not change (§8.2).
The index with archives is not measured before a user meets a slow case.

**Reason**
An Entry inside an archive is held in the same rows, with a folder row for each folder inside, as an Entry outside (§5.1), so the bytes per Entry and the cost of a query do not depend on where the Entry is.
Aggregation already enumerates every archive it opens, so the index adds writes, not extractions, to the first full aggregation.

**Rejected alternative**
Measuring a fixture of archives before the change.
It would confirm the targets with archives, but the 1-million-Entry measurement already holds per Entry, and the scripts would have to be written again, so we rejected it, as the deferred item on 10 million Entries does.

#### Serve the Listing at `/entries` and Its Per-Month Counts at `/entries/months`

**Decision**
`listEntries` is `POST /entries`, and the per-month counts over the same Scope and Filter are `listEntryMonths` at `POST /entries/months` (the method is that of "Carry a Scope and a Filter in the JSON Body of One POST Request" below), which returns the same `TimelineMonths` as the timeline's month API.

**Reason**
The API lists the Entries of any Scope, for a Shelf, a folder, and a search alike, so the path names what it returns, and the counts are an aggregate of the same listing, so they sit under it.
The month schema already holds months newest first with their counts, so a client keeps the one type it reads.

**Rejected alternative**
`/shelves/entries`.
It would group the listing with Shelves, but folder view and a search call it as well, and the path would suggest reading a saved Shelf by its id, which this API does not do ("Carry a Scope and a Filter in the JSON Body of One POST Request" above), so we rejected it.

#### Answer Both Kinds of Pages with One Response Schema

**Decision**
`listEntries` returns one schema, `EntryListing`, in every order (§4.2).
`totalCount`, `offset`, and `snapshot` are present in the orders cut from snapshots, and `previous` and `next` in timeline-date order; each item, a `ScopedEntry`, carries the Entry and its Library id, and in timeline-date order its timeline date and its source.
`cutOffLocations`, `walkedLocations`, and `missingLocations` are present in every order, and there is no `indexed`: `walkedLocations` names the locations walked because the index of their Library is not usable (§5.2).

**Reason**
A client switches a Shelf's Layout by changing the sort and keeps one store ("List the Entries of a Scope Through One API" above), so it decodes one type and reads the fields its order gives.
The search API's `indexed` is false for a walk that is the intended answer too, so a client could not tell from it which locations the notice of §5.2 is for.

**Rejected alternative**
Two schemas joined by `oneOf`.
Each order's fields would be required in its own schema, but every client would branch on the shape of the response to a request it made itself, so we rejected it.

#### Treat a Location That Names a Plain File as Missing

**Decision**
A location in a Library that is not configured, or that names a file that is neither a folder nor an archive, is a missing location like a deleted folder (§5.3).
A location whose Library id is not of the form a configured Library id has, or whose path is not a Library-relative path, is `InvalidInput` (§3).

**Reason**
A Shelf's location can turn into a plain file outside Pxna, as when a folder is replaced by a file of the same name, and a Library can be removed from the configuration; either way the location no longer reads anything, as a deleted folder does.
Such a location cannot come from a saved location, since the configuration accepts only Library ids of that form, so it is an error of the client.

**Rejected alternative**
`InvalidInput` for a location that names a plain file.
It would be explicit, but one file replaced outside Pxna would make the whole Shelf unreadable, which "List a Shelf Without Its Missing Locations" above avoids for folders, so we rejected it.

#### Accept at Most 64 Locations

**Decision**
A Scope has at most 64 locations, and more is `InvalidInput` (§3).

**Reason**
Each location can build a snapshot up to the recursion limit (§6), so a bound keeps the memory and the wait of one request bounded.
The locations of a Shelf are folders the owner picks one by one, and 64 leaves room for them.

**Rejected alternative**
No limit.
A Shelf would never meet one, but one request could build as many snapshots as it names, so we rejected it.

#### Give `listEntries` a Sort Parameter of Its Own

**Decision**
The sort of `listEntries` is a parameter of its own, which takes the sorts of the folder listings and `timeline_date`, and the folder listings keep theirs without the timeline date (§3).

**Reason**
A folder listing is cut from a snapshot in every order, and only `listEntries` reads the timeline index, so a shared parameter would offer the folder listings a value they could only reject.

**Rejected alternative**
Adding `timeline_date` to the shared sort parameter and rejecting it in the folder listings.
The contract would have one sort parameter, but it would promise the folder listings an order they do not have, so we rejected it.

#### Do Not Announce `listEntries` in the Capabilities

**Decision**
`/capabilities` has no field for `listEntries` or its per-month counts.

**Reason**
The capabilities let a client fall back when an optional browsing feature is absent ([openapi.yaml](../../daemon/openapi.yaml), `getCapabilities`), and `listEntries` is not optional: it replaces the search and timeline APIs ([design.md §12.2](../design.md#122-roadmap), M34), so a client has nothing to fall back to without it.

**Rejected alternative**
A field `entries`.
A client could tell a daemon from before `listEntries` apart, but it could only stop listing there, which the missing route already tells, so we rejected it.

### 8.2 Deferred

#### Whether to Reflect External Changes in Listings Immediately

**Current state**
Changes to the direct children of a local folder are reflected from the next request by modification time.
Changes to file contents, changes inside child folders, and changes delayed by the NFS attribute cache are not reflected until `snapshot_max_age_secs` has passed since the snapshot was built (§4.3).
The name index reflects external changes at the next aggregation (§5.1).

**Why not decide now**
Reflecting immediately would mean using per-OS file change notifications, and handling the case where notifications do not arrive would also be needed on network file systems.
Whether the modification time and the elapsed-time limit are enough cannot be known until it is used with a real operation Library.

**Conditions for deciding**
When situations where a stale listing is displayed because of changes the modification time and the elapsed-time limit cannot catch arise repeatedly in real operation.

#### Whether to Index Entry Positions

**Current state**
The server finds the position of the Entry named by `locate` with one pass over the matching Entries (§4.5). No index from path to position is held.

**Why not decide now**
An index would hold memory as large as the listing in each snapshot and would have to be rebuilt with it. The cost of the pass in the folders and searches in use cannot be known until it is measured.

**Conditions for deciding**
When `locate` requests on a Library in real operation repeatedly take long enough to be noticed on screen, for example when opening a viewer URL waits visibly.

#### Whether the Name Index Keeps Its Time and Size Targets at 10 Million Entries

**Current state**
The targets set for the name index are a first full aggregation at most 20% longer than without the index, an index file of at most 200 bytes per Entry, and, for a search from the Library root whose terms match at most 1,000 Entries, a p95 of the first page within 1 second for a term of 3 or more characters and within 5 seconds for terms of 2 characters or fewer, with a following page within 100 ms.
They were measured only at about 1 million Entries ([2026-11-07-name-index](../measurements/2026-11-07-name-index.md)), where all of them held: the aggregation took 1.07 times as long, the file was 167 bytes per Entry, and the p95 of the first page was 0.019 seconds for 4-character terms and 2.8 seconds for rare 2-character terms.
They have not been measured at the 10 million Entries the design assumes.
The Entries inside archives count toward those 10 million and toward the targets per Entry, because they are held in the same rows as other Entries (§5.1).
How many Entries the archives add depends on the owner's Library; as an estimate, 5,000 books of 200 pages add 1 million Entries, which at the measured 167 bytes per Entry is about 170 MB.
A search with only terms of 2 characters or fewer compares every row under the location (§5.1), so the record estimates that a cold one from the root of a 10-million-Entry Library takes longer than 5 seconds.

**Why not decide now**
At 1 million Entries every target holds, and the only case expected to miss one at 10 million is a search with only short terms.
The scripts that generated the fixture and drove the measurement were not kept, so measuring at 10 million means writing them again and finding a machine with enough free disk.
We spend that only once a user meets a slow case.

**Conditions for deciding**
When a user reports that a search or the first full aggregation of a Library is slow. Then measure at that Library's size against the targets above, and decide whether short terms need another way of matching.

## 9. Current State and Remaining Work

### 9.1 Current Code

The summary listing, the detail-fetching batch, and the persistent browse index are implemented in [summary.rs](../../daemon/modules/engine/src/service/listing/summary.rs) and below. The existing detail listing and required metadata are kept, and the summary listing holds names and kinds in separate columns. If the persistent side cannot be used, it returns to enumeration.

The listing of one location is a `ListingSnapshot` held by `ListingSnapshots` in [snapshot.rs](../../daemon/modules/engine/src/service/listing/snapshot.rs), whose orders `listEntries` merges and cuts pages from.
Sorting and name matching, the per-level walk that does not descend into hidden folders, and cutting off recursion are handled by [listing.rs](../../daemon/modules/engine/src/service/listing.rs).
A listing with `query` uses the same snapshots.

The `[listing]` configuration, checking freshness by the target's version and elapsed time, sharing the scan among concurrent requests, stopping the scan when all requests have disconnected, and discarding by capacity and expiry work according to the rules of §4 through §7.
`LibraryBrowser` reads snapshots, and the Listing observer discards the snapshots of the ancestors of the daemon's own changes when the operation completes.

The merge of whole Libraries in [search.rs](../../daemon/modules/engine/src/service/listing/search.rs), which the search API answered through, is kept only for the tests of the name index; `listEntries` merges its locations the same way (§5.3), and accepts rating and tag conditions in the Filter.

`listEntries` answers the orders cut from snapshots over a Scope and a Filter at `POST /entries` ([entries.rs](../../daemon/entrypoints/daemon/src/interface/features/entries.rs)), whose JSON body carries `scope` and `filter` built from a Shelf's scope and filter and the sort and the page beside them: up to 64 locations in one or more Libraries, each an object of a Library id and a path, `recursive` and `insideArchives`, the Filter's name, rating, tag, and kind, the sorts by name, kind, size, modification time, and timeline date, and pages by `offset` or by `locate` as an object of a Library id and a path, or by cursor in timeline-date order. `Scope` also holds `excludePatterns`, at most 64 glob strings that `ExcludePatternBook` resolves against the configured Library names: `LibraryBrowser::resolve_scope` does not resolve a location that a pattern matches or that is under a folder it excludes, so it adds nothing and is not missing, and each resolved location keeps the patterns that apply to its Library, which `ListOptions` carries into its snapshot's key and into the walk, the name index's matches, and the timeline. An Entry whose Library-relative path or an ancestor matches a pattern is left out and counts toward neither `totalCount` nor the recursion limit (§5.3); the name index filters its matches after the query, so it reads more rows than before to fill a page, and a pattern ending in `/**` also leaves out its folder. `ScopeLocation`, `Scope`, and `ResolvedScope` in [scope.rs](../../daemon/modules/engine/src/service/listing/scope.rs) build each location from its Library id and path, keep the path as given so that the response names the locations cut off, walked, and missing by it, and drop the locations that other locations cover, and `LibraryBrowser::resolve_scope` turns an unknown Library, a path that does not exist, and a plain file into missing locations. Each location has its own snapshot, keyed also by whether the insides are read; `ListOptions` carries the kinds, which a walk applies when it cuts a page and the name index applies in its query, so a recursive listing without a kind returns no folder and no archive that it read like a folder. An archive location is walked inside, and descends into nested archives down to `max_nested_depth` only with the insides ([listing.rs](../../daemon/modules/engine/src/service/listing.rs)). [merge.rs](../../daemon/modules/engine/src/service/listing/merge.rs) merges the per-location listings, which the search API uses too, and `ScopeResults` builds the response with `cutOffLocations`, `walkedLocations`, and `missingLocations`. `/capabilities` does not announce `listEntries`.

`listEntries` reads timeline-date order through `ScopeTimeline` in [scope.rs](../../daemon/modules/engine/src/service/timeline/scope.rs) (§4.6): `ListOptions::from_entries` accepts `sort=timeline_date`, which records the order and keeps the name order that the snapshots of a location with a condition are built and matched with, and answers `InvalidInput` for an ascending `order`, `offset`, and `foldersFirst`; the route answers `InvalidInput` for `locate`, for an anchor with another sort, for more than one of `after`, `before`, `month`, and `around`, and for a malformed one, and `NotFound` for an `around` outside the sequence. `ScopeTimeline` resolves the Scope as the other orders do and rejects a kind other than images and videos. Without a name, rating, or tag condition it reads the locations together from the timeline index: Library roots by the date order, every other location by the range of its path, with the kinds, `recursive`, and the insides left out by the local file, except that a location that is an archive or inside one reads every row under it. With one, each location's snapshot keeps the order of its matches by the dates of their rows (`ListingSnapshot::timeline`, keyed as the name index's answer is, one per snapshot), so the Entries are the snapshot's and the locations cut off and walked are named. The response is the same `EntryListing` with `previous` and `next` and the timeline fields of `ScopedEntry`, and `listEntryMonths` at `POST /entries/months` takes the Scope and the Filter of the same body and returns `TimelineMonths`. The `Origin` check of [design.md §8.5](../design.md#85-csrf) applies to both when the request carries a session cookie.

`locate` and the response's `offset` of §4.5 are implemented in [listing.rs](../../daemon/modules/engine/src/service/listing.rs) for the detail listing, in [summary.rs](../../daemon/modules/engine/src/service/listing/summary.rs) for the summary listing, and in [search.rs](../../daemon/modules/engine/src/service/listing/search.rs) for the search. The page is cut at a multiple of `limit` after the conditions are applied. The routes answer `InvalidInput` for `locate` with `offset`, for `locate` and `locateLibraryId` not given together in a search, and for a `locateLibraryId` outside `libraryIds`, and `NotFound` for an Entry outside the sequence. The web client asks with `locate` when the viewer URL or "Show in folder" names an Entry it has not read (Client Design §3.5).

The name index of §5.1 is implemented by `NameIndex` in [name_index.rs](../../daemon/modules/engine/src/service/listing/name_index.rs), one SQLite file `listing/names.db` under the listing state directory. Its `NameRepo` runs all of the SQL and owns the tables, its `NameWriter` applies the changes in order, and its `Health` stops the use of a file that failed. The file holds a row for every Entry, the Entries inside archives included, by its folder's id and its own name, a row for each folder and for each archive with its path, so a path is stored once per folder, and a contentless trigram table of the normalized names. A folder row has a column that is set when the folder is an archive or inside one, and a table records the `ArchiveIdentity` of each archive whose insides are held. `TimelineScanner` passes the direct children of every folder it enumerates with the scan's generation, sweeps what a scan did not see, and marks the Library usable after a full aggregation; `LibraryMutation` removes and moves rows before the response. A file that is corrupt, of another version, or marked broken by a failure while running is discarded at startup.
While `read_archive` reads an archive for the timeline it collects the folders and Entries inside it that are not hidden, nested archives down to `max_nested_depth` included, and writes them with the archive's record in one transaction after the timeline's rows, so an archive that cannot be opened is an Entry without contents. When the timeline skips an archive, the scanner keeps the rows under it if the name index's record has the same `ArchiveIdentity`, and otherwise reads the archive for the name index alone. A sweep, a delete, a change of kind, and a move to a hidden name remove the rows and records of an archive, and a rename moves them and updates the record with the identity the timeline recomputes. A file of an earlier format is discarded at startup and rebuilt by the next full aggregation.
A query of the index takes the set of kinds to return and whether the insides of archives are read, and leaves out every Entry whose folder row is an archive or inside one unless they are, with the condition in `NameRepo::push_filter`. The size of the index with archives is not measured ([§8.1](#count-the-entries-inside-archives-toward-the-name-indexs-targets)).
Changes go through one writer task in the order they are made: the folders of a scan are queued without waiting and written together in one transaction, while a rename, a delete, the sweep at the end of a scan, and the mark of usability return after they are applied.
`LibraryBrowser::snapshot` answers a recursive listing of §5.2 through [indexed.rs](../../daemon/modules/engine/src/service/library/indexed.rs), keys its snapshot by the conditions and the version of ratings and tags, reads the attributes of the matches from the file system, and drops those that have gone. The search API's `indexed` tells whether every searched Library was answered this way. Ratings and tags are still keyed by path here, so the candidates of §5.2 are paths; the content hash (M26) changes how they are found.

### 9.2 Roadmap

The order is provisional.
Only the dependencies must be respected.

| No. | Content | Dependencies assumed | State |
| --- | --- | --- | --- |
| L1 | Implement the name index, its update by aggregation and by the daemon's own changes, and answering recursive listings with name, rating, and tag conditions from it (§5.1, §5.2) | None | Done |
| L2 | Implement `locate` and the response's `offset` in the three listing APIs (§4.5) | None | Done |
| L3 | Hold the insides of archives in the name index, replace an archive's rows by `ArchiveIdentity`, and keep walks out of archives while it is not usable (§5.1, §5.2) | L1 | Done |
| L4 | Implement `listEntries` over a Scope and a Filter with pages by `offset` and by cursor, the locations cut off, walked, and missing, and `locate` in the form of a location (§3, §4.5, §4.6, §5.3) | L2, L3 | Done |
| L5 | Remove the search API that `listEntries` replaces (§8.1) once no client calls it | L4 | Done |
| L6 | Carry the Scope and the Filter of `listEntries` and `listEntryMonths` in a POST body, with locations and Entries as objects of a Library id and a Library-relative path (§3, §8.1) | L4 | Done |
| L7 | Take excluded places in the Scope of `listEntries` and `listEntryMonths`, and leave them out of the walk, the name index's answers, the timeline-date order, and the per-month counts (§3, §5.3, §8.1) | L6 | Done |
| L8 | Replace excluded places with glob exclusion patterns matched against Library-relative paths, including the Library-name prefix and the `/**` folder rule (§5.3, §8.1) | L7 | Done |

L1 corresponds to M19, L2 to M24, L3 to M27, L4 to M28, L5 to part of M34, L6 to part of M29, L7 to part of M35, and L8 to part of M37 of [design.md §12.2](../design.md#122-roadmap).

For confirmed defects, see [issues.md](../issues.md).
