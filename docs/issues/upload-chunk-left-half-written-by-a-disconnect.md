# An Upload Chunk Cut Off by a Disconnect Stays Half Written and Corrupts the Committed File

**Severity: High** (not observed; needs a client that disconnects while a chunk is being written, then resends it)

Investigated 2026-12-06 / Target commit `a7096ce`

One item of [issues.md](../issues.md).

## Symptom

When a client disconnects while the daemon writes an upload chunk to the staging file, part of the chunk can stay in the staging file while the session still reports the old `committedSize`.
A client that resends the chunk from that offset appends it after the partial bytes, and the commit publishes a file that is longer than the declared size and has the partial bytes in the middle.
Nothing is logged.

## Location

- [upload.rs#L87](../../daemon/entrypoints/daemon/src/service/mutation/upload.rs#L87): `UploadService::write` awaits `StagingFile::write_all` inside the request.
- [upload.rs#L88-L94](../../daemon/entrypoints/daemon/src/service/mutation/upload.rs#L88-L94): the session is marked `aborted` only when `write_all` returns an error, and `committedSize` advances only after it returns.
- [staging.rs#L98-L106](../../daemon/modules/engine/src/core/nfs/staging.rs#L98-L106): `write_all` writes through a `BufWriter` in parts and adds to `len` only at the end.
- [upload.rs#L107](../../daemon/entrypoints/daemon/src/service/mutation/upload.rs#L107): the commit compares `committedSize` with the declared size, not the length of the staging file.

## Cause

A request is dropped when its client disconnects, and that stops `write_all` between two of its writes.
The session lock is released with the staging file still in the session, so it is neither aborted nor advanced, and nothing records that bytes were written.

## Impact

The commit publishes corrupted contents under the target path, with the conflict policy of the session.
It needs a disconnect in the short time a chunk of at most 32 MiB is being written, and a client that resends instead of reading `GET /uploads/{id}` and starting over.

## Handling Policy

Run the append of a chunk and the update of the session to their end, as the commit does, or mark the session `aborted` when the append is dropped, for example with a guard that the completed path disarms.
Also compare the length of the staging file with the declared size at the commit.
A test can hold the append with a new point of the engine's `test-hooks` feature and drop the request there.
