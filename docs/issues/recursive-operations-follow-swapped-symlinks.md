# Recursive Operations Follow a Symlink Swapped in After the Listing

**Severity: medium** (confirmed by reproduction; reachable without an owner action; the window is narrowed but not closed)

Investigated 2026-10-25 / Target commit `4f071e1`. Narrowed on 2026-12-30.

One item of [issues.md](../issues.md). Found by the security audit of 2026-10-24 and confirmed there by an independent reproduction.

## Symptom

Recursive copy, move and delete decide the type of each child, then act on it through its path. If a child is replaced by a symbolic link between those two moments, the operation follows the link and acts on the target outside the Library. A folder replaced this way has the files of the link's target deleted or copied.

## Locations

- [walk.rs#L632](../../daemon/modules/engine/src/service/library/mutation/walk.rs#L632) — `children()` lists a folder and rejects a child whose `symlink_metadata` is not a file or a directory
- [walk.rs#L537](../../daemon/modules/engine/src/service/library/mutation/walk.rs#L537) — `transfer_entry` reads the child again with `SymlinkPolicy::NoFollow` and refuses a link
- [walk.rs#L685](../../daemon/modules/engine/src/service/library/mutation/walk.rs#L685) — `delete_tree` does the same
- [walk.rs#L635](../../daemon/modules/engine/src/service/library/mutation/walk.rs#L635) — `children()` opens a folder by its path after that read, and follows a link that replaced it
- [walk.rs#L614](../../daemon/modules/engine/src/service/library/mutation/walk.rs#L614) — `transfer_entry` copies a file by its path after that read, and follows a link that replaced it
- [scanner.rs#L324](../../daemon/modules/engine/src/service/timeline/scanner.rs#L324) — a scan reads every archive of a chunk inline before it reads the media of the same chunk, which widens the window for a swap

## Cause

A path is resolved again by every call that takes it, so what a check accepted is not necessarily what the next call opens.

The first form of this defect read each child again with a call that follows links. The window then lasted from the listing of a folder until the walk reached the child, which is the time to process every sibling before it. The audit reproduced it by replacing a child after the listing, and the recursive delete removed the file outside the Library. That read no longer follows links, so a child replaced in that window is refused with `UnsupportedType`, and the link is left where it is.

What remains is the window between that read and the call that opens the child. A parent folder replaced during the walk is followed too, because only the last segment of a path is read without following. The scan of the timeline has not been changed.

## Impact

A lower-trust principal that can create symbolic links and rename them inside a Library can make the daemon delete or copy files outside the Library root, with the permissions of the daemon user. The owner does not have to act. The principal now has to hit the short window after the read of the child itself, or replace a parent folder.

## Handling Policy

Open each child relative to the already-open parent directory and refuse to follow links at that moment. The first candidate is `openat2(RESOLVE_NO_SYMLINKS)`; where it is unavailable, `O_NOFOLLOW` on the opened descriptor followed by `fstat`. The read without following, which is in place now, is the minimum fallback.

The tests of `walk.rs` replace a child after the listing and assert that the operation fails and that the outside file survives. A test for the rest has to replace the child, or its parent, after that read.
