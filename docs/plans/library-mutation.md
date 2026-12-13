# Reflect Confirmed Library Changes

## 1. About This Plan

Move change tracking out of storage and operation callers in six reviewable phases.
Each step leaves the workspace buildable and independently testable.

### 1.1 Document Responsibilities

| Document | What it covers |
| --- | --- |
| this document | Baseline, migration order and acceptance checks |
| [design.md](../design.md#11-division-of-responsibility-between-documents) | Family map and [cross-service boundary](../design.md#keep-library-change-delivery-in-the-daemon) |
| [Library Mutation Design](../design/library-mutation.md#2-responsibilities-and-boundaries) | Ownership, event contract, ordering, visibility and failure handling |
| [Storage Layer Design](../design/storage.md#83-publishing-a-file-and-resolving-conflicts) | Publication and conflict policy |
| [Thumbnail Design](../design/thumbnail.md#51-invalidating-a-selection) | Selection cache and in-flight work |
| [terms.md](../terms.md#2-term-list) | Vocabulary and naming |

### 1.2 Creation Date and Target Commit

Created 2026-12-13 against `def3cc554ec487991ac9271dcb41e2bdaa27ea28`.
Source links refer to this revision.

## 2. Purpose and Completion Criteria

After a write, users can browse the entries that actually changed and find their metadata at the right paths, even when a tree operation stops partway through.
Editing one folder leaves unrelated representative thumbnails reusable.

### 2.1 Completion Criteria

1. Every successful publication reports its actual name and replacement status, even if removing the source fails.
2. A visible change survives cancellation, caller disconnect and failure to construct the response. Skips and discarded staging emit no changes. Interrupted tree replacement retains confirmed removals and leaves concurrent additions intact.
3. After a partial operation, all affected Libraries reflect changes in listings and indexes. Metadata follows confirmed moves and later writes survive path reuse during inline delivery.
4. An affected server-side selection cannot be reused or republished after invalidation. Unrelated selections and flights remain reusable.
5. Metadata writes follow commit order. Successful responses and terminal states observe their own completion boundary.
6. Overload delays new commits without dropping effects. Worker failure releases waiters and closes admission. Graceful shutdown drains accepted work within the deadline.
7. The Rust workspace passes its standard checks and storage exposes no browse generation or invalidation hook.

### 2.2 Non-goals

- Limit selection tests to the daemon. [Stale thumbnails on screen](../issues/representative-thumbnail-stale.md) also involve client behavior beyond this migration.
- Keep the path-keyed rating and tag store. The [content identity migration](../design/rating-tags.md#62-changes-to-entries) has a separate data model and rollout.
- Keep external change detection on existing versions, expiry and aggregation. External writers do not take the daemon lock.
- Exclude durable replay and tree-wide rollback. The [failure contract](../design/library-mutation.md#6-failure-and-shutdown) covers in-process delivery.

## 3. Current State

[DaemonState](../../daemon/entrypoints/daemon/src/state.rs#L107) constructs a shared [LibraryMutation](../../daemon/entrypoints/daemon/src/service/mutation.rs#L26) with a public storage handle.
It [creates missing parents](../../daemon/entrypoints/daemon/src/service/mutation.rs#L161), [calls services directly](../../daemon/entrypoints/daemon/src/service/mutation.rs#L61) and checks for missing paths after the operation.
[Transfer preparation](../../daemon/entrypoints/daemon/src/service/mutation/operation.rs#L358) includes both requested paths before publication.
[The recursive walk](../../daemon/entrypoints/daemon/src/service/mutation/operation.rs#L474) removes directories directly and [races a file operation against cancellation](../../daemon/entrypoints/daemon/src/service/mutation/operation.rs#L500).

[Publish](../../daemon/modules/engine/src/core/nfs/staging.rs#L42) carries a destination or a skip.
[The cross-device fallback](../../daemon/modules/engine/src/service/storage.rs#L296) propagates a source deletion error without the successful publication.
[RepresentativeSelection](../../daemon/modules/engine/src/core/thumbnail/selection.rs#L98) reads [the global generation](../../daemon/modules/engine/src/service/storage.rs#L154) and a local revision.
[The candidate retry](../../daemon/modules/engine/src/core/thumbnail/generator.rs#L457) clears all selections.

[Rating writes](../../daemon/entrypoints/daemon/src/interface/features/rating_tags.rs#L51) and [Shelf writes](../../daemon/entrypoints/daemon/src/interface/features/shelves.rs#L49) call their services directly.
Even [listing Shelves](../../daemon/modules/engine/src/service/shelves.rs#L167) can create a default.

Planned paths and a global counter cannot identify which entry changed, preserve a partial result or order a delete against a later write at the same path.

## 4. Change Approach

Establish reliable single-entry outcomes first, then close write bypasses and move reactions into inline observers.
Keep the old selection hook until its replacement passes the race tests. Order commands as soon as observers apply individual changes. Preserve that order when switching to independent workers.

### 4.1 Assumed Decisions

| Decision | Authoritative source |
| --- | --- |
| Record the actual publication and any partial move | [Storage §5.3](../design/storage.md#53-write-operations-and-stagingfile), [§8.4](../design/storage.md#84-move) |
| Use one scoped boundary and serialize commits across Libraries | [Library Mutation §2](../design/library-mutation.md#2-responsibilities-and-boundaries), [§3](../design/library-mutation.md#3-recording-changes) |
| Commit recursive removals individually and project effects into every matching root | [Library Mutation §3.3](../design/library-mutation.md#33-replacing-a-conflicting-tree), [§3.4](../design/library-mutation.md#34-overlapping-library-roots) |
| Deliver ordered facts to five observers and await completion | [Library Mutation §4](../design/library-mutation.md#4-dispatch-and-completion) |
| Detach only affected representative selections | [Thumbnail §5.1](../design/thumbnail.md#51-invalidating-a-selection) |
| Order commands with changes and keep reads direct | [Library Mutation §5](../design/library-mutation.md#5-commands-and-read-visibility) |
| Bound admission and stop writes on worker loss | [Library Mutation §6](../design/library-mutation.md#6-failure-and-shutdown) |

### 4.2 Scope of Impact

Engine storage outcomes, single-flight support and thumbnail selection change together with daemon mutation callers, state construction, the five observers, metadata handlers and shutdown.
Update Rust callers and fixtures with each internal interface change.
The wire contract, configuration, persistent formats and client remain compatible.
Queue pressure can increase write latency. Timeline additions still appear through background aggregation.

## 5. Steps

| No. | Content | Depends on | Status |
| --- | --- | --- | --- |
| [1](#s-1) | Record the design and acceptance plan | | done |
| [2](#s-2) | Preserve publication outcomes | 1 | not started |
| [3](#s-3) | Close write bypasses | 2 | not started |
| [4](#s-4) | Dispatch changes inline | 3 | not started |
| [5](#s-5) | Replace the browse generation | 4 | not started |
| [6](#s-6) | Run bounded observers and preserve command order | 5 | not started |

<a id="s-1"></a>
### Step 1. Record the design and acceptance plan

**Locations to change**
[Design map](../design.md#11-division-of-responsibility-between-documents), [mutation contract](../design/library-mutation.md#2-responsibilities-and-boundaries), adjacent designs, [glossary](../terms.md#2-term-list), [plan list](../plans.md) and this document.

**What to do**
Document the target behavior, its differences from the baseline and a verification procedure for each outcome.

**Completion criterion**
Both indexes lead to the new documents, all references resolve and the document review passes with no Rust changes.

<a id="s-2"></a>
### Step 2. Preserve publication outcomes

**Locations to change**
[Staging publication](../../daemon/modules/engine/src/core/nfs/staging.rs#L175), [copy and move](../../daemon/modules/engine/src/service/storage.rs#L260), [transfer](../../daemon/entrypoints/daemon/src/service/mutation/operation.rs#L489) and [upload publication](../../daemon/entrypoints/daemon/src/service/mutation.rs#L235).

**What to do**
Separate cancellable preparation from final publication. Return the actual destination, prior entry kind and any source removal error.
Keep rename-first moves, no-replace conflict policies and atomic overwrite. Adapt callers to consume partial results before returning errors.
Protect the irreversible unit from dropped callers. Stage the shared commit lock in the existing daemon entry point before moving it in Step 3.

**Completion criterion**
The publication tests distinguish creation from replacement, including a symlink destination, and retain the actual destination after an injected source removal failure.

<a id="s-3"></a>
### Step 3. Close write bypasses

**Locations to change**
[State construction](../../daemon/entrypoints/daemon/src/state.rs#L107), [mutation entry point](../../daemon/entrypoints/daemon/src/service/mutation.rs#L26), [entry handlers](../../daemon/entrypoints/daemon/src/interface/features/entries.rs#L89), [operations](../../daemon/entrypoints/daemon/src/service/mutation/operation.rs#L130), [conflict removal](../../daemon/entrypoints/daemon/src/service/mutation/operation.rs#L565) and [upload commit](../../daemon/entrypoints/daemon/src/service/mutation/upload.rs#L98).

**What to do**
Introduce `LibraryMutationService::execute` and the scoped `LibraryMutation`. Keep storage private.
Route direct writes, single-source rename, intermediate parents, merge, recursive deletion, conflict removal and upload publication through the scope.
Use separate commits for each created parent, each removal and the final publication. Stop on a changed target or a nonempty directory.
Compute the physical endpoint mapping for all Libraries. Recheck prepared identities and serialize final effects. Supervise commit and completion independently of the caller.
Feed the existing reactions through a temporary adapter using confirmed outcomes only.

**Completion criterion**
A call-site audit finds no visible filesystem writes in handlers, traversal or upload code outside the scope. Fault injection at every exit preserves prior effects exactly once. Concurrent additions survive interrupted replacement.

<a id="s-4"></a>
### Step 4. Dispatch changes inline

**Locations to change**
Add `daemon/entrypoints/daemon/src/service/mutation/change.rs` for `LibraryChange` and `daemon/entrypoints/daemon/src/service/mutation/dispatcher.rs` for `LibraryChangeDispatcher`.
Replace [direct calls](../../daemon/entrypoints/daemon/src/service/mutation.rs#L61) and [operation finalization](../../daemon/entrypoints/daemon/src/service/mutation/operation.rs#L733).
Adapt [snapshots](../../daemon/entrypoints/daemon/src/service/listing/snapshot.rs#L234), [timeline](../../daemon/entrypoints/daemon/src/service/timeline.rs#L296), [rating and tag moves](../../daemon/modules/engine/src/service/rating_tags.rs#L255) and [Shelf moves](../../daemon/modules/engine/src/service/shelves.rs#L376).
Route [ratings and tags](../../daemon/entrypoints/daemon/src/interface/features/rating_tags.rs#L51), [Shelf and folder writes](../../daemon/entrypoints/daemon/src/interface/features/shelves.rs#L28) and [default Shelf creation](../../daemon/modules/engine/src/service/shelves.rs#L167) through the dispatcher.

**What to do**
Replace the adapter with `begin`, `on_change` and `on_complete` for Listing, Thumbnail, Timeline including NameIndex, RatingTag and Shelf.
Use a temporary serial chain shared by changes, lifecycle messages and metadata commands.
Under the commit lock, append a completion handle and capture its predecessor. Release the lock before waiting for that predecessor.
A supervised task then runs the inline callbacks or command, returns the result and signals the next handle. Never wait for an entire operation before allowing the next message.
Keep accepted work alive on disconnect. On an unexpected task exit, fail the chain and wake its waiters.
Apply the endpoint mapping in all five observers, with the generation hook covering every thumbnail view until Step 5.
Confine `ListingInvalidation` to Listing. Cover [folder settings after a copy](../issues/copy-keeps-replaced-folder-settings.md) with a route test.
Separate whole-subtree moves from folder-only moves and preserve path-keyed metadata behavior.

**Completion criterion**
Recorded observer sequences match [the change table](../design/library-mutation.md#31-facts-at-the-commit-point). A skipped child keeps its source folder settings and a merge preserves destination-only children.
Pause delete delivery, recreate the path and submit a rating or setting. Neither can overtake the delete. The new value survives after release.
Equal and nested roots reflect the change in both indexes, listings, marks and settings.

<a id="s-5"></a>
### Step 5. Replace the browse generation

**Locations to change**
[Selection](../../daemon/modules/engine/src/core/thumbnail/selection.rs#L52), [generator](../../daemon/modules/engine/src/core/thumbnail/generator.rs#L343), [flight cleanup](../../daemon/modules/engine/src/base/util/single_flight.rs#L53), [storage](../../daemon/modules/engine/src/service/storage.rs#L138) and [daemon wiring](../../daemon/entrypoints/daemon/src/state.rs#L119).

**What to do**
Connect the Thumbnail observer to path-based eviction and detachment. Guard initial version reads, publication and cleanup by active lookup identity.
Remove the storage handle from `RepresentativeSelection`, the generation and revision fields from `SelectionKey`, the revision from `SelectionState` and both storage methods. Narrow candidate retries to the stale target.
Preserve archive flight behavior, version checks, expiry and capacity.

**Completion criterion**
A paused old lookup cannot republish a hit or miss or remove a newer flight. An unrelated folder still hits without a scan.

<a id="s-6"></a>
### Step 6. Run bounded observers and preserve command order

**Locations to change**
The dispatcher from Step 4, [rating and tag handlers](../../daemon/entrypoints/daemon/src/interface/features/rating_tags.rs#L51), [Shelf and folder handlers](../../daemon/entrypoints/daemon/src/interface/features/shelves.rs#L28), [default Shelf creation](../../daemon/modules/engine/src/service/shelves.rs#L167), [daemon state](../../daemon/entrypoints/daemon/src/state.rs#L107) and [shutdown](../../daemon/entrypoints/daemon/src/executor.rs#L102).

**What to do**
Replace the temporary chain with bounded per-observer FIFOs for both changes and commands. Reserve in fixed order, revalidate before commit and join per-operation acknowledgements.
Rerun the Step 4 path reuse tests against queued delivery. Preserve command errors and lazy write ordering.
Add observer recovery, worker supervision, admission closure, waiter release and deadline-bound draining.
Update implementation status in the affected designs.

**Completion criterion**
The ordering and lifecycle tests pass with a deliberately stalled consumer, a dropped requester, injected observer errors and a worker stopped after reservation.

## 6. Acceptance Verification

Run from `daemon/`. Add the named test groups in their respective steps. Each filter must select at least one test and every selected test must pass.
Use deterministic barriers and injected failures to control interleavings.

| Criterion | Command | Expected result |
| --- | --- | --- |
| 1 | `cargo nextest run --all-features mutation_publication` | Concurrent overwrites of a vacant path yield one creation then a modification. Fail, skip, alias, symlink, rename and cross-device removal failure preserve the correct files and outcome. |
| 2 | `cargo nextest run --all-features mutation_scope` | Cancel before and during commit, disconnect, a changed parent, a response lookup error and a failed replacement leave exactly the committed effects. Temporary writes and skips emit nothing. Replace a tree larger than queue capacity. Add a child before root removal or reclaim the vacant name before publication. The replacement fails, prior removals stand and the new entry survives. |
| 3 | `cargo nextest run --all-features mutation_observers` | Parent creation, copy, merge, whole-tree rename and partial cross-Library moves preserve expected settings, locations and marks. Check both indexes and metadata under equal and nested roots, including moves across a root boundary. Delay inline deletion, recreate and save new marks and settings. Later writes survive, and stale scans restore no deleted rows, archive identities or invalid summaries. |
| 4 | `cargo nextest run --all-features selection_invalidation` | Hits and misses under affected paths, nested archives and overlapping roots are detached during version reads and scans. Prefix siblings and unrelated flights survive. Retry, expiry, capacity and waiter cancellation still pass. |
| 5 | `cargo nextest run --all-features mutation_order` | Delete, recreate and rate the same path while an earlier scope is open. The rating survives. Tags, settings and default Shelf writes respect admission order. Reads can return during a pause. Terminal acknowledgement waits for observers and permits a pending scan. |
| 6 | `cargo nextest run --all-features mutation_lifecycle` | A full queue blocks before commit. Cancellation and disconnect during reservation release partial capacity and still finalize prior changes. A hung handler triggers admission closure. Long walks release reservations and scope state. Bounded retries advance after exhaustion. Panic and unexpected exit wake waiters, reject writes and leave reads available. Shutdown drains or reports deadline expiry. |
| 7 | `cargo make lint && cargo make test` followed by `rg -n -e 'browse_generation' -e 'invalidate_browse_caches' -g '*.rs' .` | Both Cargo tasks succeed. The search prints no matches and exits with status 1. |
