# Reflect Confirmed Library Changes

## 1. About This Plan

This plan moves the daemon from calling each dependent service after a write to recording what each write did and delivering it to ordered observers.
It also replaces the storage-wide browse generation with path-based invalidation of representative selections.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | Baseline, steps, completion criteria and acceptance checks |
| [design.md](../design.md#11-division-of-responsibility-between-documents) | The family map and the [cross-cutting decision](../design.md#keep-library-operations-and-change-delivery-in-the-engine) |
| [Library Mutation Design](../design/library-mutation.md#2-responsibilities-and-boundaries) | The scope, commits, delivery, commands, completion and failure handling |
| [Storage Layer Design](../design/storage.md#84-move) | Publication outcomes and moves across filesystems |
| [Thumbnail Design](../design/thumbnail.md#51-invalidating-a-selection) | Invalidating representative selections by path |
| [terms.md](../terms.md#2-term-list) | Vocabulary |
| [issues.md](../issues.md) | Confirmed defects |

### 1.2 Creation Date and Target Commit

Created 2026-12-14 against `9d83d6d`. Source links refer to this revision.

## 2. Purpose and Completion Criteria

After any write by the daemon, including one that stops partway, users find listings, thumbnails, timeline and search results, ratings, tags and folder settings matching the entries that actually changed.
A rating or setting saved right after a delete and recreation at the same path survives, and editing one folder leaves the representative thumbnails of unrelated folders reusable.

### 2.1 Completion Criteria

1. Every successful publication reports its actual destination and whether it replaced an entry, including when removing the source of a cross-filesystem move fails afterwards.
2. An operation records exactly the effects it committed, no more and no less, when it succeeds, skips, fails, is cancelled or loses its caller, and when a concurrent write interrupts the replacement of a folder.
3. After an operation, including one that stopped partway, every Library that sees an affected path, including through equal and nested roots, shows the change in its listings, timeline and name index, ratings, tags and folder settings.
4. A rating, tag or folder setting written after a delete and recreation at the same path survives even while the delete is still being applied, and reads answer during that time.
5. A change invalidates only the representative selections and running lookups of affected paths. A lookup that started before the change can neither store its result nor remove a newer lookup.
6. A full queue delays new commits without dropping changes. A failed observer worker wakes every waiter with an error and rejects new writes while reads continue. Shutdown drains accepted work within its deadline.
7. The Rust workspace passes its standard checks, storage exposes no browse generation, and no handler, walk or upload code writes to a Library outside the scope.

### 2.2 Non-goals

- Keying ratings and tags by content identity. It has its own data model in [Rating and Tag Design §6.2](../design/rating-tags.md#62-changes-to-entries).
- Detecting external changes differently. External writers keep the existing version, expiry and aggregation rules.
- Durable replay of undelivered changes, which is [deferred](../design/library-mutation.md#durable-recovery-of-undelivered-changes).
- Making the web client request tiles again after the daemon's own changes, which is T1 of [Thumbnail Design §11.2](../design/thumbnail.md#112-roadmap).

## 3. Current State

[DaemonState](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/state.rs#L107) shares one [LibraryMutation](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation.rs#L27) with a public storage handle between [OperationService](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L52) and [UploadService](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/upload.rs#L18).
[Parents are created](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation.rs#L181) and [rename candidates for folders are taken](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L556) with `tokio::fs`, and the walk calls storage directly to [rename](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L169), [transfer files](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L489), [remove a conflicting tree](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L565) and [delete trees](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L635).
[A file transfer races cancellation](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L500), so a cancelled publication can go unrecorded.

The walk collects requested paths in a `ListingInvalidation` and [finishes](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L733) with [apply_changes](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation.rs#L61), which advances the [storage browse generation](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/service/storage.rs#L154), discards snapshots, tells the timeline and [clears marks of paths found missing](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation.rs#L73).
[Moves are reassigned](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation.rs#L97) during the walk from the requested Library pair only.
[Publish](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/core/nfs/staging.rs#L42) has no replacement flag, and [move_file](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/service/storage.rs#L296) returns only the source removal error after publishing across filesystems.
[RepresentativeSelection](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/core/thumbnail/selection.rs#L98) keys selections by the global generation and its own revision, and [a candidate retry](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/core/thumbnail/generator.rs#L457) clears all of them.
[Rating writes](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/interface/features/rating_tags.rs#L53), [Shelf writes](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/interface/features/shelves.rs#L49) and [the lazy default Shelf](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/service/shelves.rs#L167) call their services directly.

Requested paths and a global counter cannot say which entry changed, keep a partial result, or order a delete before a later write at the same path.

## 4. Change Approach

First make storage report exact outcomes, and build the dispatcher and observers on their own.
Then switch every write to the scope in one step, so no adapter between old reactions and new changes is ever written.
Commands and selection invalidation follow, each replacing a direct call that the scope leaves in place.

### 4.1 Assumed Decisions

| Decision | Authoritative source |
| --- | --- |
| Record facts where the daemon writes, one change per commit | [Library Mutation §3.1](../design/library-mutation.md#31-one-commit-one-change), [§7.1](../design/library-mutation.md#71-decided) |
| One commit lock, path inspection without identity checks, a spawned task per commit | [Library Mutation §3.2](../design/library-mutation.md#32-commit-order-and-the-commit-lock) |
| Project changes into overlapping Libraries | [Library Mutation §3.3](../design/library-mutation.md#33-overlapping-library-roots) |
| One bounded queue per observer, slots reserved before the lock, completion per operation | [Library Mutation §4](../design/library-mutation.md#4-delivery-and-completion) |
| Metadata commands share the observer queues without the lock | [Library Mutation §5](../design/library-mutation.md#5-metadata-commands-and-read-visibility) |
| Close writes on worker failure, drain on shutdown | [Library Mutation §6](../design/library-mutation.md#6-failure-and-shutdown) |
| Publication reports replacement; a cross-filesystem move is prepared and committed separately | [Storage §5.3](../design/storage.md#53-write-operations-and-stagingfile), [§8.4](../design/storage.md#84-move) |
| Invalidate selections and running lookups by path | [Thumbnail §5.1](../design/thumbnail.md#51-invalidating-a-selection) |

### 4.2 Scope of Impact

Engine storage outcomes and thumbnail selection change together with the daemon's mutation services, state construction, metadata handlers and shutdown.
The HTTP contract, configuration and persistent formats do not change.
Synchronous writes and Operations finish after all observers have applied them, so a slow observer can add latency to writes. Timeline additions still appear through range aggregation.

## 5. Steps

| No. | Content | Depends on | State |
| --- | --- | --- | --- |
| [1](#s-1) | Record the design and the plan | | done |
| [2](#s-2) | Report publication outcomes | 1 | done |
| [3](#s-3) | Add the dispatcher and the observers | 1 | done |
| [4](#s-4) | Route every visible write through the scope | 2, 3 | done |
| [5](#s-5) | Send metadata writes as commands | 4 | done |
| [6](#s-6) | Invalidate representative selections by path | 4 | done |

<a id="s-1"></a>
### Step 1. Record the design and the plan

**Locations to change**
[Library Mutation Design](../design/library-mutation.md), [design.md](../design.md#810-reflecting-library-changes), the adjacent storage, listing, thumbnail, timeline and rating designs, [terms.md](../terms.md#2-term-list), [terms/library-mutation.md](../terms/library-mutation.md), [plans.md](../plans.md) and this document.

**What to do**
Write the target behavior and the decisions behind it, and this plan with a check for each criterion.

**Completion criterion**
The documents are reachable from `design.md`, `terms.md` and `plans.md`, all links resolve, the document review passes, and no Rust file changes.

<a id="s-2"></a>
### Step 2. Report publication outcomes

**Locations to change**
[Publish](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/core/nfs/staging.rs#L42) and [its policies](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/core/nfs/staging.rs#L175), [copy_file and move_file](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/service/storage.rs#L260) and their callers in [operation.rs](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L489) and [mutation.rs](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation.rs#L235).

**What to do**
Add `replaced` to `Publish::Published`, set by inspecting the final destination without following a link before an overwrite.
Split a copy into staging and publication, and a cross-filesystem move into a prepared copy and a commit that publishes and then removes the source, returning the publication with any removal error.
Report a rename across filesystems as a distinct error. Callers keep their current behavior using the new results.

**Completion criterion**
`mutation_publication` tests show creation and replacement apart, including over a symlink, and keep the actual destination after an injected source removal failure.

<a id="s-3"></a>
### Step 3. Add the dispatcher and the observers

**Locations to change**
New `daemon/entrypoints/daemon/src/service/mutation/change.rs` for `LibraryChange` and the Library view mapping, `.../mutation/dispatcher.rs` for `LibraryChangeDispatcher`, and one module per observer under `.../mutation/observer/`.
The observers call [snapshot invalidation](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/listing/snapshot.rs#L234), [the timeline](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/timeline.rs#L296), [rating moves and removal](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/service/rating_tags.rs#L255) and [Shelf moves and removal](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/service/shelves.rs#L336). Construct the dispatcher in [DaemonState](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/state.rs#L107) and join it in [shutdown](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/executor.rs#L102).

**What to do**
Implement the queues, slot reservation, completion with acknowledgement, the drop-safe completion slot, worker failure and draining.
Implement each observer's handling of §4.2 of the design, including the view rules for overlapping roots, with deletions applied as they arrive rather than by existence checks.
Until Step 6 the Thumbnail observer advances the browse generation. Nothing sends changes yet, so existing behavior is unchanged.

**Completion criterion**
`mutation_observers` tests feed changes to each observer, and through the dispatcher that `DaemonState` builds, and show the expected listings, both indexes, marks and settings under equal and nested roots, and `mutation_lifecycle` tests pass with a stalled observer, a panicking worker and a shutdown.

<a id="s-4"></a>
### Step 4. Route every visible write through the scope

**Locations to change**
[mutation.rs](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation.rs#L27), [operation.rs](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L52), [upload.rs](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/service/mutation/upload.rs#L107), the entry handlers that call them, and [state construction](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/state.rs#L107).

**What to do**
Add `LibraryMutationService::execute` and the `LibraryMutation` scope in `service/mutation/scope.rs` and its submodules, with the commit primitives, the commit lock, the spawned commit task and the limit on open scopes, and make storage private to the service. `mutation.rs` keeps only module declarations and re-exports. Upload staging and sweeps go through the service without recording.
Rewrite parent creation, rename, transfer, merge, conflicting tree removal, tree deletion and upload publication as sequences of commits, and wait for completion before the response or terminal state.
Delete `apply_changes`, `forget_missing`, `renamed`, `moved_across`, `folder_created`, `folder_left` and the walk's `ListingInvalidation`.

**Completion criterion**
`mutation_scope` tests pass, existing operation and route tests pass unchanged, and the second search of §6 criterion 7 finds no write outside the scope.
`mutation_observers` tests cover parent creation, copy, merge, whole-tree rename and partial cross-Library moves through the scope, with the expected settings, locations and marks in equal, nested and read-only nested Libraries.
A route test shows that a copy replacing an archive clears its folder settings, and the defect that recorded the gap and its row in [issues.md](../issues.md) are deleted.

<a id="s-5"></a>
### Step 5. Send metadata writes as commands

**Locations to change**
[Rating and tag handlers](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/interface/features/rating_tags.rs#L53), [Shelf and folder setting handlers](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/entrypoints/daemon/src/interface/features/shelves.rs#L28) and [the default Shelf creation](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/service/shelves.rs#L167), with the RatingTag and Shelf observers.

**What to do**
Send each write to its observer's queue after the existing validation and return the observer's result. Create the default Shelf through the same queue when a list needs it.

**Completion criterion**
`mutation_order` tests pass: with the delete's delivery paused, a recreated path's rating and folder setting survive and reads still answer.

<a id="s-6"></a>
### Step 6. Invalidate representative selections by path

**Locations to change**
[RepresentativeSelection](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/core/thumbnail/selection.rs#L51), [the candidate retry](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/core/thumbnail/generator.rs#L457), [the browse generation](https://github.com/omnius-labs/pxna/blob/9d83d6d69fb1a5ec6c8191dcd3d7926959c4453f/daemon/modules/engine/src/service/storage.rs#L138) and the Thumbnail observer.

**What to do**
Register running lookups per target, and invalidate held results, registrations and in-flight selections by path under one lock. Narrow the candidate retry to its target.
Remove the storage handle from the selection, the generation and revision from its keys and state, and `browse_generation` and `invalidate_browse_caches` from storage.

**Completion criterion**
`selection_invalidation` tests pass, and the existing selection tests for expiry, capacity, archive versions and waiter cancellation still pass.

## 6. Acceptance Verification

Run from `daemon/`. Each filter must select at least one test, and every selected test must pass.
Interleavings are controlled with barriers and injected failures, not with sleeps.

| Criterion | Command | Expected result |
| --- | --- | --- |
| 1 | `cargo nextest run --all-features mutation_publication` | Fail, skip, rename and overwrite of a vacant name, a file and a symlink report the right destination and `replaced`. A cross-filesystem move whose source removal fails reports the destination and the error, and both files remain. |
| 2 | `cargo nextest run --all-features mutation_scope` | Cancelling before and during a commit, dropping the caller mid-commit, a skip and a failed entry each leave exactly the committed changes recorded once. Replacing a folder whose contents gain an entry mid-way keeps the confirmed removals, keeps the new entry and publishes nothing. |
| 3 | `cargo nextest run --all-features mutation_observers` | Parent creation, copy, merge, folder rename, cross-Library and partial moves leave the expected listings, timeline and name index rows, marks and settings in equal, nested and read-only nested Libraries. |
| 4 | `cargo nextest run --all-features mutation_order` | With delete delivery paused, a recreated path's rating, tags and folder setting are written after the delete and survive its release; a listing request answers during the pause. |
| 5 | `cargo nextest run --all-features selection_invalidation` | After a change, an unrelated folder hits without a scan and a prefix sibling stays held. A lookup paused before its version read or its store does not publish, and a finishing detached flight leaves its successor registered. |
| 6 | `cargo nextest run --all-features mutation_lifecycle` | A full queue blocks a commit before the lock and releases it when drained. With as many scopes open as the limit allows and every observer stalled, each scope can still reserve a commit slot, and one more scope waits to open. A panicking worker wakes waiters with an error, rejects new scopes and commands, and leaves reads working. Shutdown drains pending messages or reports the deadline. |
| 7 | `cargo make lint && cargo make test`, then `rg -n -e 'browse_generation' -e 'invalidate_browse_caches' -g '*.rs' .` | Both Cargo tasks succeed. The search prints nothing and exits with status 1. |
| 7 | `rg -n -e 'storage\.(make_dir\|remove_file\|remove_dir\|rename\|copy_file\|move_file\|stage_copy\|stage_move\|create_staging\|sweep_staging)' -e 'tokio::fs::(create_dir\|remove_\|rename\|write\|copy)' -g '!**/scope.rs' -g '!**/scope/**' entrypoints/daemon/src/service/mutation.rs entrypoints/daemon/src/service/mutation entrypoints/daemon/src/interface/features` | Prints nothing and exits with status 1. Test fixtures write with `std::fs` and do not match. |
