# Library Mutation Design

## 1. About This Document

This document describes how the daemon keeps browsing and user metadata in step with changes to Library entries.
It is for developers adding a mutation or a consumer of those changes.
This document assumes the vocabulary of [terms.md](../terms.md#2-term-list). It contains no term definitions.

### 1.1 Document Responsibilities

| Document | What it covers |
| --- | --- |
| this document | Mutation scope, confirmed changes, delivery order, visibility and failure handling |
| [design.md](../design.md#11-division-of-responsibility-between-documents) | Family map, [API conventions](../design.md#8-conventions-for-mutating-apis) and [Shelf semantics](../design.md#65-shelves-and-folder-settings) |
| [Storage Layer Design](./storage.md#8-copy-and-move) | Single-entry publication, conflict resolution and cross-device moves |
| [Listing and Search Design](./listing.md#43-freshness) | Snapshot freshness and invalidation ranges |
| [Thumbnail Design](./thumbnail.md#representative-selection-cache) | Selection keys, retention and in-flight invalidation |
| [Timeline Design](./timeline.md#64-the-daemons-own-changes) | Index maintenance and range aggregation |
| [Rating and Tag Design](./rating-tags.md#62-changes-to-entries) | Identity of rated and tagged content |

### 1.2 Tense of This Document

§1 through §7 describe the finished design in the present tense. §8 records implementation status.
If you want to know what works now, read §8 first.

## 2. Responsibilities and Boundaries

A single request can create parents, publish some entries and fail on others.
Every path to a visible filesystem change therefore passes through the same operation scope.

| Owner | Responsibility |
| --- | --- |
| `LibraryMutationService` | Owns the Library configuration, resolver, private storage handle, commit lock and `LibraryChangeDispatcher`. Opens one `LibraryMutation` per `execute` call and closes it on every exit. |
| `LibraryMutation` | Checks Library membership, root protection, writability, kind and archive boundaries. Commits each visible change and records its outcome. |
| `OperationService` | Plans the walk, chooses conflict policy, tracks progress, cancellation, skipped entries and individual errors. Calls the scope for each mutation, including recursive removal and merge. |
| `UploadService` | Manages sessions, offsets, chunks and temporary files. Hands the staged file to the scope for publication. |
| `StorageService` | Resolves storage paths and drivers, prepares bytes and performs single-entry operations. Reports physical outcomes without knowledge of Library ids, observers or browse caches. |
| `LibraryChangeDispatcher` | Delivers changes to independent observers and routes metadata commands to their owner. Tracks completion for each scope. |

The closure passed to `execute` receives only the scoped mutation interface for writes.
Creating an intermediate parent, removing a conflicting entry and removing an empty source directory all use it.
Read access for traversal gives callers no way to publish a staged file or to bypass recording.
Staging writes, sweeps and discarded uploads emit no Library change. A listing that includes hidden files may still expose temporary names.

## 3. Recording Changes

### 3.1 Facts at the commit point

A later read of a path may already describe a different Entry.
The scope captures the actual outcome while the change is serialized, before any fallible lookup for a response, progress update or subsequent entry.
Prepare the mapping from storage paths to Library paths before committing so that a chosen conflict name can always be recorded.

Each `LibraryChange` carries the operation identity, Library id, Library-relative path and entry kind.
Both endpoints of a move carry their own Library id and path.
Keep enough physical path information to match affected caches even when the source has disappeared.
Include the kind of a replaced entry when present.

| Observed effect | Change delivered |
| --- | --- |
| File published at a vacant name, including a conflict alias | `FileCreated` at the actual name |
| Existing entry replaced by a published file | `FileModified` at that name |
| File or link entry removed | `FileDeleted` for the entry itself |
| Directory created or removed | `FolderCreated` or `FolderDeleted` for each successful action |
| Rename or successful file move | One `Moved` with source, actual destination and replacement information. A directory rename covers its subtree. |
| Source directory removed after moving its children individually | One `Moved` marked as the folder alone, with its destination and whether it merged. Children already have their own changes. |
| Destination published but source removal failed | `FileCreated` or `FileModified` for the destination only. Return the removal error and keep both entries. |

Copying leaves the source unchanged. A skip, a failed attempt or cancellation before publication contributes no change for that attempt.
If removing a conflicting tree succeeds and its replacement fails, all successful removals still count.
An existing merge destination has no creation event.
If children remain after a skip or failure, the source folder keeps its identity and metadata.

### 3.2 Commit order

Two Library roots can expose the same directory.
One daemon-wide lock orders the final checks, filesystem effects and queue insertions across all Libraries.
It also orders admission of the commands in §5.
The order of reservations gives no right to publish ahead of another operation.

```mermaid
sequenceDiagram
    participant M as LibraryMutation
    participant D as Dispatcher
    participant S as StorageService
    participant O as Observers
    M->>S: Prepare outside the lock
    M->>D: Reserve capacity in fixed order
    M->>M: Acquire commit lock and recheck admission
    M->>S: Revalidate and commit one unit
    S-->>M: Actual effect and result
    M->>D: Enqueue confirmed effect using reservations
    M->>M: Release lock and unused capacity
    D->>O: Deliver in each queue's order
    M->>D: End scope after the last unit
    O-->>D: Acknowledge this scope
    D-->>M: Release completion waiter
```

A stalled observer can delay admission, but never holds the commit lock while it performs database work.

1. Walk, copy bytes and prepare staging outside the lock. Reserve the maximum number of slots the next indivisible unit can need in each affected queue, in one fixed observer order. Capacity must fit that unit. Split unbounded work into separate commits.
2. Under the lock, check worker health and cancellation again. Revalidate the source, destination parent and staged file against the prepared identities. If a parent was moved or replaced, discard or prepare again outside the lock. Check the destination entry without following its final symlink immediately before publication.
3. Commit and enqueue each confirmed effect to every subscribed queue using the reserved slots. A skip or failure consumes only the slots for real effects. Release unused reservations on every exit. Never wait for queue space, database work, an observer, a scan or an acknowledgement under the lock.
4. For a cross-device fallback, release the lock after the unsuccessful rename, stage the copy and repeat admission and validation. Final publication and the attempt to remove the source form one unit for cancellation and ordering. Other processes can see both files between these actions.

Only daemon writes participate in this order. External writers can race classification and remain subject to the normal freshness rules of each reader.

### 3.3 Replacing a conflicting tree

The number of entries in a conflicting directory can exceed every queue's capacity.
Commit each parent creation and each removal separately. Publish the replacement in a subsequent commit.
Each commit emits at most one change per observer, including all Library paths in §3.4 in the same message.
A lifecycle message or command takes its own slot. Require at least one slot per queue.

For a file replacing a directory, enumerate each directory outside the lock and remove children before their parent.
Recheck the identity of each candidate and its ancestors before removal. Do not chase replacements or restart enumeration to clear newly arrived entries.
On a changed identity, a nonempty directory, cancellation or an I/O error, stop replacing that entry and retain every confirmed removal. Report the failure or cancellation and finish delivery for the scope.
For example, if another operation creates `dst/c` after `dst/a` and `dst/b` were removed, the nonempty `dst` survives with `c`. The replacement file is never published.
If another entry claims the vacant name between removal and publication, fail that replacement as a conflict. Use a no-replace final publish for this case.
Ordinary file-over-file overwrite still uses atomic replacement. Two directories merge without first removing the destination.

### 3.4 Overlapping Library roots

One filesystem effect can appear at several Library-relative paths.
`LibraryMutationService` maps both physical endpoints to all matching configured roots, including equal, nested and read-only roots.
Match path components using the parent identity without following a final link. Capture the source mapping before removal, resolve the actual destination name at commit and deduplicate by Library id and relative path.
The mapping changes no write permissions. Never infer a metadata transfer from an uncertain alias.

All five observers use the same mapping. Listing invalidates each view and Thumbnail invalidates the physical targets once.
Timeline updates both indexes in every affected Library. A move visible at both ends in a Library permits a local rekey. A source-only view loses its rows and a destination-only view reconciles the destination.
When a changed subtree contains a configured root, invalidate that entire view and reconcile it at its configured path. Never relocate the configuration itself.

RatingTag and Shelf keep independent rows per Library. Apply the requested move to its explicit source and destination first.
For each other Library that sees both endpoints, move its own rows within that Library.
For remaining unpaired views, apply the corresponding disappearance or arrival, including replacement cleanup, without copying marks across Libraries.
Use each endpoint once. A deletion clears marks and folder settings in every matching view and leaves Shelf locations in place.
For a root covered by a subtree removal, clear its obsolete path metadata just as for a removed subtree.
For example, deleting `sub/x.jpg` through a Library rooted at `data` also removes `x.jpg` from both indexes and clears its marks in a Library rooted at `data/sub`.

## 4. Dispatch and Completion

### 4.1 Operation lifetime

An operation may outlive its HTTP request. A daemon-owned task supervises the scope, its active commit and finalization.
It calls `begin` once, sends each `on_change` in commit order, and sends `on_complete` once per observer after the last accepted change, including on error, cancellation or an empty operation.
Queue the lifecycle messages with the same capacity discipline as changes.
Each observer keeps its own state by operation id and releases it on completion.

Cancellation or disconnect can stop preparation and prevent the next commit.
While waiting for capacity, release partial reservations on cancellation. The supervisor still delivers completion for an opened scope, even if that requires waiting for capacity after the caller leaves.
After the irreversible unit starts, its owner finishes it and registers the result even if the caller drops its future.
It then closes the scope. No asynchronous cleanup depends on a destructor running to completion.

Each observer has one bounded FIFO and one consumer across operations.
Different observers run concurrently. An acknowledgement covers that operation's preceding changes and completion work on that queue.
A synchronous response or terminal Operation state waits for all its acknowledgements, including on partial failure or cancellation.
The initial response for a background Operation can return earlier.
A scheduled scan can finish later. No observer waits for a command sent to its own queue.

### 4.2 Observer responsibilities

Delayed destructive work could erase a new Entry at a reused path.
Apply deletions and transfers directly from ordered changes. Only coalesce work whose later execution is safe.

| Observer | On each change | By acknowledgement |
| --- | --- | --- |
| Listing | Derive `ListingInvalidation` locally from the affected endpoints. Include ancestors and matching overlapping roots. | Invalidate detail and summary snapshots and persistent summaries. Guard against a stale scan or pending write restoring them. |
| Thumbnail | Collect affected physical paths for representative selection. | Evict matching positive and negative results and detach matching flights under the [selection rules](./thumbnail.md#representative-selection-cache). |
| Timeline | Serialize timeline and name index updates with scan writes. Remove deleted and replaced rows, update counts and rekey same-Library moves, including archive identities. Remove the source rows for a cross-Library move. | Revalidate affected paths against current index state, protect newer rows with generation checks and schedule range aggregation for surviving destinations. |
| RatingTag | Apply the identity policy of [Rating and Tag Design](./rating-tags.md#62-changes-to-entries). For path keys, forget deleted paths and descendants and move rows only on confirmed moves, clearing replaced destination rows first. | Finish ordered updates. A copy or a failed source removal never transfers source marks. |
| Shelf | Apply [Shelf and folder rules](../design.md#65-shelves-and-folder-settings) per change. Preserve locations on deletion, clear obsolete settings on removal or replacement (including a copy over an archive) and carry moved locations and settings. | Finish ordered updates, including the folder itself exactly once when its source disappears. |

A folder-only move leaves destination children and their marks intact. Existing destination folder settings win on merge.
For a whole-subtree move, apply the prefix change once.
An observer can deduplicate dirty ranges within a scope. Queue bounds limit pending messages, while active scopes and dirty ranges also consume memory.
There is no shared history of every Entry in a tree walk.

## 5. Commands and Read Visibility

A change to user metadata can race a filesystem change even when both requests are synchronous.
Route rating and tag writes to RatingTag and Shelf creation, replacement, deletion, ordering and folder setting writes to Shelf.
Lazy creation of a default Shelf during a list request follows the same path.
Reserve capacity before taking the commit lock and enqueue only to the owning observer.
Validate any required target at admission. Resolve archives and inspect their entries outside the lock.
Under the lock, check only the outer file identity and a validation token invalidated by intervening daemon changes. Retry expensive validation outside the lock on a mismatch.
Keep the existing form-only validation for Shelf locations.

The caller awaits the command's own result after releasing the lock.
For example, deleting a file, creating another at its old path and rating the new file enqueue in that order.
Even if the delete operation ends last, its completion cannot remove the new rating.

Ordinary reads use their existing database or snapshot directly.
During a mutation a read may see a prefix of the work, and different observers may have reached different points.
After a successful command its write is visible to a fresh read, subject to later writes.
After mutation completion the acknowledged effects are visible, subject to §6 and background aggregation.
There is no atomic snapshot across observers or rollback of a partially successful walk.

## 6. Failure and Shutdown

A filesystem result and the health of derived state are separate concerns.

- On a recoverable observer error, retry only safe, idempotent work within its FIFO position and with a finite limit. A metadata move can clear the destination before transferring rows. Never repeat it after an uncertain database commit. Retry only after a confirmed rollback.
  Broaden cache invalidation or clear the cache if necessary. Schedule index repair by aggregation where possible.
- On exhaustion, log the operation, observer, affected path and error and advance the queue. Retain the scope until its completion message. A failed metadata transfer can remain unrepaired. Preserve the filesystem result. A command instead returns its own error to its caller.
- A panic or unexpected worker exit closes admission to Library mutations and ordered commands until restart. Wake blocked producers and completion waiters with an error. Detect failure even after a reservation or enqueue. Finish any irreversible unit in progress, report any effects whose delivery is uncertain and fail affected waits. Never acknowledge lost work. Reads that need no write remain available.
- A live worker stuck in a handler can also block admission and completion. Bound the wait for handler progress. On expiry, close admission and fail pending waits as for worker loss. Treat the in-flight outcome as unknown and never start a competing consumer.
- On graceful shutdown stop intake, cancel uncommitted work, let active commits and completion messages drain, then join consumers within the shutdown deadline. On expiry report unfinished work. Neither a crash nor a forced stop provides durable replay.

## 7. Design Decisions

### 7.1 Decided

#### Record facts at the mutation boundary

**Decision**
The scope is the sole producer of Library changes. Each observer decides how those changes affect its state.

**Reason**
A caller that knows the intended paths still cannot distinguish a skip from a renamed destination or a partially successful move. Consumers need different information and different lifetimes.

**Rejected alternatives**
Passing a listing invalidation set to all consumers loses the order and kind of changes. Rechecking existence at the end loses deletions followed by recreation.

#### Preserve overlapping Library configurations

**Decision**
Project each confirmed change into all affected views before delivery.

**Reason**
A single physical deletion can otherwise leave a searchable name or a rating behind in a nested Library. Keeping each view's metadata independent also avoids transferring one user's marks twice.

**Rejected alternatives**
Rejecting overlapping roots at startup would invalidate existing configurations. Invalidating only the listing and thumbnail caches would leave persistent indexes stale.

#### Order per observer and acknowledge per operation

**Decision**
Use bounded queues with shared admission order and operation-specific completion.

**Reason**
Independent consumers can overlap database and cache work without allowing a later write to overtake an earlier change in the same store. The slowest queue can throttle new commits.

**Rejected alternatives**
A single inline chain ties every commit to all observers. Unordered background tasks can apply an old deletion after a new rating. A shared operation-wide change set retains the whole walk and delays ordered transfers.

### 7.2 Deferred

#### Durable recovery of undelivered changes

**Current state**
The delivery guarantee ends with the daemon process.

**Why not decide now**
A journal requires a recovery protocol for filesystem effects that can succeed before a durable record is written.

**Condition for deciding**
Revisit recovery if metadata transfers must survive a crash without manual repair.

## 8. Current State and Remaining Work

[LibraryMutationService](../../daemon/entrypoints/daemon/src/service/mutation/scope.rs) supervises one scope per write operation.
[OperationService](../../daemon/entrypoints/daemon/src/service/mutation/operation.rs) plans the walk and reports progress. The scope rechecks the selected entries and parents, commits each filesystem effect under the daemon lock and records the actual endpoints.
[UploadService](../../daemon/entrypoints/daemon/src/service/mutation/upload.rs) can append chunks and discard staging. It hands publication to the scope.

The [temporary adapter](../../daemon/entrypoints/daemon/src/service/mutation/scope/adapter.rs) collects effects until scope completion and calls the existing services after the lock is released.
It includes overlapping views in path invalidation. Metadata moves still use the requested Library pair, and cleanup still checks for missing paths.
Ordered observers, metadata command ordering and path-specific thumbnail invalidation remain to be introduced.
The path-keyed implementation in [Rating and Tag Design §9.1](./rating-tags.md#91-current-code) remains the compatibility baseline for this change.

The deletion events in this migration cover physical removals. When [Trash](../design.md#84-deletion) is introduced, distinguish removing an Entry from the visible tree, restoring it and emptying the Trash before mapping those operations to changes.

The order is provisional. Only the dependencies are binding.

| No. | Work | Depends on |
| --- | --- | --- |
| 1 | Report actual single-entry effects and protect publication from cancellation | Existing conflict policies |
| 2 | Route visible writes through the scoped boundary | 1 |
| 3 | Move reactions to ordered inline observers | 2 |
| 4 | Invalidate representative selections by path | 3 |
| 5 | Run observers independently while retaining command order | 4 |

See [issues.md](../issues.md) for confirmed defects.
