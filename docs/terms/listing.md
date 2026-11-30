# listing Terms

Part of [terms.md](../terms.md).
This document holds the per-layer names and the reasons for the names of terms confined to listing.
The term list and the boundaries with neighboring terms are in the parent.

<a id="t-location"></a>
## Location

**Names by layer**
The daemon uses `ScopeLocation` for a location of a listing request, whose path is kept as it was given, `ShelfLocation` for a location a Shelf saves in normal form, and `TimelineLocation` for a location the timeline index reads.
The API uses `locations` of `scope`, each a `LibraryPath`, and names the locations that a listing cut off, walked, or could not find in `cutOffLocations`, `walkedLocations`, and `missingLocations` of `warnings`.
`sqlite.db` holds the locations of the Shelves in the table `shelf_locations`.
The web client uses `ShelfLocation`, and the URL of an Unsaved Shelf repeats the query `location`.
The English screen says "Locations", and the Japanese screen "起点".

**Why this name**
It was called a start, after the place a listing reads from, but "start" is also read as the verb and as the beginning of a range or a time, and the code and the documents use it in those senses too.
A location is already what the pair of a Library id and a Library-relative path points at ([terms.md](../terms.md#t-library)), and a location of a Scope is such a pair.
`root` collides with the root of a Library and of an archive, `source` with the source of a thumbnail, `origin` with the `Origin` check of the HTTP API, and `target` with the listing target that a snapshot scans.
The web client also names the position of a screen in its URL `BrowseLocation` and `UnsavedShelfLocation`; those are locations of the router, and the field of `UnsavedShelfLocation` that holds the locations of a Scope is `locations`.
