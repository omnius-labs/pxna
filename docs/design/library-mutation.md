# Library Mutation Design

## 1. About This Document

This document covers how the daemon records its own changes to Library entries and keeps listings, thumbnails, indexes and user metadata in step with them.
The intended readers are developers and AI agents who add a mutating operation or a consumer of its changes.
It assumes the vocabulary of [terms.md](../terms.md).
The definitions of words are not in this document.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The mutation scope, the changes it records, how they reach observers, metadata commands, completion, failure and shutdown |
| [design.md](../design.md#11-division-of-responsibility-between-documents) | The family map, the [conventions for mutating APIs](../design.md#8-conventions-for-mutating-apis) and the [rules for Shelves and folder settings](../design.md#65-shelves-and-folder-settings) |
| [Storage Layer Design](./storage.md#8-copy-and-move) | Single-entry publication, conflict resolution and moves across filesystems |
| [Listing and Search Design](./listing.md#43-freshness) | Snapshot freshness and which snapshots a change discards |
| [Thumbnail Design](./thumbnail.md#51-invalidating-a-selection) | Representative selections and their in-flight lookups |
| [Timeline Design](./timeline.md#64-the-daemons-own-changes) | Index maintenance and range aggregation |
| [Rating and Tag Design](./rating-tags.md#62-changes-to-entries) | What ratings and tags are attached to |
| [terms.md](../terms.md) | Definitions of terms |
| [issues.md](../issues.md) | Confirmed defects |

### 1.2 Tense of This Document

§1 through §7 describe the completed form in the present tense.
The implementation status is gathered in §8.
If you want to know what works now, read §8 first.

## 2. Responsibilities and Boundaries

A single request can create parents, publish some entries and fail on others.
The services that derive state from the tree need to know exactly which of those effects happened, so every visible Library write passes through the engine's mutation scope.
The [daemon use case](../design.md#interface-and-use-cases) can track an Operation without participating in change delivery.

| Owner | Responsibility |
| --- | --- |
| `LibraryMutationService` | Holds the Library configuration, the storage handle, the commit lock and the dispatcher. `execute` opens one `LibraryMutation`, runs the caller's closure with it and waits for the observers to finish that operation. |
| `LibraryMutation` | Checks Library membership, writability, root protection and archive boundaries. Commits single-entry effects and records each as a Library change. |
| Engine Library service | Walks trees through the scope, applies conflict policy per entry, checks cancellation and reports progress, skips and failures. |
| Daemon Operation use case | Assigns the ID, starts the work, records progress and results, and forwards cancellation. It publishes a terminal result only after the engine returns. |
| `UploadService` | Manages sessions, offsets and staging files. It publishes a finished file through the scope. |
| `StorageService` | Resolves paths and drivers, stages bytes and performs single-entry operations. It reports what each operation did and knows nothing of Libraries, observers or caches. |
| `LibraryChangeDispatcher` | Owns one queue and one worker per observer, delivers changes and commands in queue order, and reports completion and worker failure. |
| Observers | Listing, Thumbnail, Timeline, RatingTag and Shelf. Each derives its own state from changes and owns its own recovery. |

Only `LibraryMutationService` holds the storage handle used for writes.
The engine lends the scope to the walk inside `execute`. The walk cannot return it, clone an owning handle or move it into a detached task.
Only the private commit task can hold the operation open after the walk ends (§3.2).
Otherwise a result holding the scope would prevent the very completion that `execute` awaits before returning that result.
Staging writes, sweeps of orphaned staging files and discarded uploads are not visible changes and are not recorded. A listing that includes hidden files can still show a temporary name.

## 3. Recording Changes

### 3.1 One commit, one change

The scope commits these effects: creating or removing a folder, removing a file, publishing a staged file, renaming, and moving or copying one file.
Each commit that changes the tree produces exactly one Library change, and a commit that changes nothing produces none.
Recursive deletion, removal of a conflicting tree and folder merges are sequences of these commits, so a stop at any point leaves exactly the confirmed prefix recorded.

| What the commit did | Library change |
| --- | --- |
| Published a file at a vacant name, including a renamed name after a conflict | `FileCreated` at the actual name |
| Replaced an existing file or link by publishing | `FileModified` at that name |
| Removed a file or link | `FileDeleted` |
| Created or removed a folder | `FolderCreated` or `FolderDeleted` |
| Renamed an entry or moved one file | `Moved` from the source to the actual destination, noting whether it replaced a file there. A folder rename covers its subtree |
| Removed a source folder after moving its children one by one | `FolderMoved` from the source to the destination folder, noting whether it merged into an existing folder. The children already have their own changes |
| Published the destination of a cross-filesystem move but failed to remove the source | `FileCreated` or `FileModified` at the destination. The move returns the removal error and both files remain |

A skip, a failed attempt and a cancellation before publication produce no change.
Copying leaves the source unchanged and so records only the destination.
A merge into an existing folder records no `FolderCreated` for it.
If children remain after a skip or failure, the source folder stays, so no `FolderMoved` is recorded and the folder keeps its metadata.

A change carries the operation it belongs to, the entry kind, and each endpoint as a physical path together with the Library views of §3.3.
Keeping the physical path lets an observer match its caches even after the source has disappeared.

### 3.2 Commit order and the commit lock

Two Libraries can expose the same directory, so every service handle in a daemon shares the same engine and commit lock.
Under the lock, the scope inspects what it needs, performs the effect and sends the change to every observer queue.
Because the lock is held until the change is queued, queue order equals commit order.

```mermaid
sequenceDiagram
    participant C as Caller
    participant M as LibraryMutation
    participant T as Commit task
    participant Q as Observer queues
    C->>M: commit request
    M->>Q: Reserve one slot per queue
    M->>T: Spawn with the reservations
    T->>T: Take the commit lock
    T->>T: Inspect and perform the effect
    T->>Q: Send the change
    T->>T: Release the lock
    T-->>M: Outcome
    M-->>C: Outcome
```

The slots are reserved before the lock is taken, so a slow observer delays new commits without ever holding the lock while it waits.

1. Copying bytes into staging, enumerating folders and other preparation run outside the lock and can be cancelled.
2. The scope reserves one slot in each observer queue. Waiting for a slot can be cancelled, which releases what was reserved.
3. A spawned commit task takes the lock, performs the effect and sends the change with the reserved slots. A commit that changes nothing returns its slots unused.
4. The caller awaits the task's outcome. If the caller is dropped, the task still finishes, so a started effect is always recorded exactly once.

The inspection that distinguishes `FileCreated` from `FileModified`, the choice of a free name for `rename`, and the vacancy check for a no-replace publication all happen under the lock.
They are exact among daemon writes because every daemon write takes the lock. An external writer can still change the destination between inspection and effect, and its changes are detected only by each reader's freshness rules.
The scope does not record or recheck file identities; a path that a concurrent daemon commit moved or replaced makes the effect fail or apply to the new entry at that path, as the filesystem decides.

A cross-filesystem move first tries a rename under the lock.
If the rename crosses filesystems, the scope releases the lock, stages a copy outside it and commits again.
That second commit publishes the destination and removes the source as one unit, so a cancellation never leaves an intended move as a copy. Other processes can see both files between the two actions.

Replacing a folder with a file removes the folder's contents depth first, one commit per entry, and then publishes the file without replacement.
If another commit adds an entry in the meantime, removing its parent fails because the folder is not empty, and the replacement stops with the confirmed removals kept.
If another commit takes the vacant name before publication, the no-replace publication fails as a conflict.
Replacing a file with a file uses the atomic overwrite of [Storage Layer Design §8.3](./storage.md#83-publishing-a-file-and-resolving-conflicts), and a folder onto a folder merges without removing the destination.

### 3.3 Overlapping Library roots

One physical entry can appear in several Libraries when their roots are equal or nested.
For each endpoint, the scope lists every configured Library whose root contains the physical path, as a Library id and a Library-relative path, including read-only Libraries.
Matching compares path components without following the final link, so a sibling sharing a text prefix is not matched.
This mapping grants no write permission; it only tells the observers where the effect is visible.

Listing, Thumbnail and Timeline apply a change to every view.
RatingTag and Shelf keep separate rows per Library and apply a move as follows.

1. The requested pair, from the source Library and path the caller named to the destination it named, carries its marks and settings even across Libraries.
2. Every other Library that sees both endpoints moves its own rows within itself.
3. A Library that sees only the source treats the move as a deletion there: it forgets marks and folder settings and keeps Shelf locations. A Library that sees only the destination does nothing more for that move.

A deletion clears marks and folder settings in every view and leaves Shelf locations in place.
For example, deleting `sub/x.jpg` through a Library rooted at `data` also clears the marks of `x.jpg` in a Library rooted at `data/sub`.
When a removed or moved subtree contains a configured root, that Library's whole view is treated as changed. The configuration itself never moves.

## 4. Delivery and Completion

### 4.1 Queues and completion

Engine construction rejects duplicate queue names, registers each observer once and freezes the set before accepting the first operation.
Opening an operation and reserving slots for its later commits must see the same queues. A late subscriber would receive changes without a completion slot.
Each observer has one bounded FIFO and one worker, shared by all operations.
Observers run concurrently with each other, while each processes its own queue strictly in order.
A message is a change, the completion of an operation, or a metadata command of §5.

The scope reserves one completion slot in every queue when it opens.
**The number of open scopes is limited below every queue's capacity, and every commit reserves the queues in one fixed order.**
Completion slots are held for the whole operation, so without the limit open scopes could fill a queue and leave their own commits no slot. With the limit and the fixed order, every queue keeps a slot that only a commit can take, and no two commits can each hold a slot the other waits for.
Opening a scope waits while the limit is reached.
Completion is sent once the scope and every commit task it started have ended, whether the closure returned, failed or was dropped.
Because the slot is already reserved, sending completion never waits, and it is sent from a synchronous drop without an asynchronous destructor.

An observer keeps per-operation state, created by the first change of that operation and finished by its completion.
`execute` waits until every observer has finished the completion of its operation before returning, including after a failure or cancellation.
A synchronous response and the terminal state of an Operation are therefore published only after all observers have applied that operation.
The initial response of a background Operation returns earlier, and range aggregation that an observer schedules can finish later.

### 4.2 Observer responsibilities

An old deletion applied late could erase metadata of a new entry at the same path.
Observers therefore apply deletions and moves as they receive them, and defer only work that remains safe after later changes.

| Observer | On each change | On completion |
| --- | --- | --- |
| Listing | Derives the affected snapshot targets: both endpoints, their ancestors up to each Library root, and the views of §3.3 | Discards those snapshots and persisted summaries |
| Thumbnail | Invalidates representative selections and in-flight lookups for the affected paths by the [selection rules](./thumbnail.md#51-invalidating-a-selection) | Nothing |
| Timeline | Removes rows of deleted and replaced entries, adjusts counts, and rekeys moves visible at both ends in one Library, together with the name index | Schedules range aggregation for surviving destinations |
| RatingTag | While marks are keyed by path, forgets marks at and under deleted or replaced paths and moves marks by the rules of §3.3. Under the [content identity](./rating-tags.md#62-changes-to-entries) of Rating and Tag Design, a path change moves nothing | Nothing |
| Shelf | Applies the [Shelf and folder settings rules](../design.md#65-shelves-and-folder-settings): clears settings at a removed, replaced or created path, keeps locations on deletion and carries settings and locations on moves | Nothing |

`FolderMoved` carries only the folder's own settings and locations; the destination's existing children and settings are kept, and on a merge the destination's settings win.
A folder rename is one `Moved` and is applied as one prefix change.
A copy and a move whose source removal failed never transfer source marks.

## 5. Metadata Commands and Read Visibility

A metadata write can race a filesystem change at the same path.
For example, a delete is followed by a new file at the same path and a rating on it; applying the delete's cleanup after the rating would remove the new rating.
Rating and tag writes therefore go to the RatingTag queue, and Shelf writes, folder setting writes and the lazy creation of the default Shelf go to the Shelf queue, as metadata commands.

The public engine operation validates its input, submits the write to its own queue and awaits the result.
The interface and use cases have access only to feature methods. The queue selector, command future and direct database writers stay private.
An observer applies its own changes through the feature's internal implementation. Calling the public queued method from that worker would make it wait on itself.
Commands do not take the commit lock.
A commit queues its change before returning. A command submitted after the commit returns follows that change, even if cleanup is still pending.
The command's error is returned to its caller, unlike an observer's failure to apply a change.
A command that panics fails its own request and does not stop the worker.
Queue order does not cover the interval between validation and submission (see [§7.2](#target-changes-between-validation-and-submission)).
When a worker fails, a command that is already queued on a healthy queue may have run although its caller receives the failure, because every waiter ends at the failure signal and writes are refused until restart.

Reads use their databases and snapshots directly and never wait on a queue.
During an operation a read can see part of it, and different observers can have reached different points, much as a read-committed transaction sees each commit separately.
After a command returns, a fresh read sees its write unless a later write replaced it.
After successful completion, a fresh read sees the updates each observer applied. Aggregation can still be running and §6 describes how failed updates are handled.
There is no snapshot across observers and no rollback of a partly successful walk.

## 6. Failure and Shutdown

A filesystem result and the health of derived state are separate.

- An observer that fails to apply a change handles it itself and moves on. Caches discard more broadly, Timeline schedules aggregation of the affected range, and RatingTag and Shelf repeat a write a bounded number of times only when running it again has the same result, as for forgetting rows. A move clears its destination before it carries the rows, so repeating it after a commit that took effect would clear them; it runs once. What remains is logged with the affected path and error. The filesystem result is unchanged.
- A worker that panics or exits closes the dispatcher. New scopes and commands fail at once, while reads stay available. A failure signal wakes every waiter with an error, whether it waits for a place, for room in a queue or for an operation to be applied, so none waits forever. A commit already running finishes its effect, and the operation reports that its changes may not have been applied. Restarting the daemon resumes writes.
- On graceful shutdown the dispatcher stops accepting new scopes and commands, lets running scopes send their completion, and the workers drain their queues before they are joined within the shutdown deadline. Work that does not finish in time is reported.

Delivery ends with the process. Neither a crash nor a forced stop is replayed after restart.

## 7. Design Decisions

### 7.1 Decided

#### Record facts where the daemon writes

**Decision**
The scope is the only producer of Library changes, and a change states what a commit did. Each observer decides what the change means for its own state.

**Reason**
A caller that knows only the requested paths cannot tell a skip from a renamed destination, or a full move from a partial one. Observers need different information with different lifetimes, and a new consumer should not require editing every write path.

**Rejected alternatives**
Passing a listing invalidation set to every consumer loses the kind and order of changes. Checking at the end whether paths still exist loses a deletion followed by a recreation. A storage-wide browse generation couples storage to one cache and discards unrelated selections.

#### One commit per single-entry effect

**Decision**
A commit performs one single-entry effect and produces at most one change. Tree operations are sequences of commits.

**Reason**
One slot per queue always suffices for a commit, so the only capacity rule is the limit on open scopes of §4.1, and a stop at any point leaves exactly the confirmed prefix. The rules for replacing a tree follow from the filesystem refusing to remove a folder that is not empty.

**Rejected alternatives**
Committing a whole tree replacement as one unit needs a capacity that no bounded queue can promise.

#### Serialize daemon writes by path inspection, not identity checks

**Decision**
One lock shared by all Libraries in the engine orders commits, and the scope inspects paths under it. It does not record or compare file identities between preparation and commit.

**Reason**
Every daemon write takes the lock, so inspection under the lock is exact among daemon writes. External writers are outside the guarantee and are handled by freshness rules, so identity checks would add cost without closing that gap.

**Rejected alternatives**
Locks per Library or per path need alias and nesting analysis and multi-lock ordering. Rechecking prepared identities and validation tokens at commit time was considered and dropped as complexity without a guarantee that path inspection lacks.

#### Order per observer and acknowledge per operation

**Decision**
Each observer has its own bounded queue. A commit reserves one slot per queue before taking the lock and sends under it. `execute` returns after every observer has finished the operation.

**Reason**
Independent queues let database and cache work overlap without letting a later write overtake an earlier change in the same store. A full queue throttles new commits without holding the lock or dropping changes.

**Rejected alternatives**
Running observers under the commit lock lets the slowest store block every write. One shared queue makes every observer wait for the slowest. An unbounded queue grows without limit when an observer stalls. Unordered background tasks can apply an old deletion after a new rating.

#### Let a spawned task own each commit

**Decision**
Each commit runs in a spawned task that holds the lock and the reservations. Completion is sent when the scope and all of its commit tasks have ended.

**Reason**
A disconnected caller drops its future, but a started filesystem effect must still be recorded. Spawning only the commit keeps preparation cancellable, and a pre-reserved completion slot can be filled from a synchronous drop.

**Rejected alternatives**
Running the whole operation in a supervised task changes how every synchronous write runs and still needs the same commit rules.

#### Route metadata writes through the observer queues

**Decision**
Rating, tag, Shelf and folder setting writes are metadata commands sent to the owning queue without the commit lock.

**Reason**
Queue order is the only order an observer sees, so putting commands in the same queue keeps a delete's cleanup from overtaking a later rating. The command follows every change already in that queue.

**Rejected alternatives**
Making commands wait until pending changes are applied needs progress tracking across queues and still lets a change slip in after the wait. Keying metadata by content identity removes the race for ratings but not for folder settings and Shelves, and belongs to a separate migration.

#### Preserve overlapping Library configurations

**Decision**
Project each change into every Library that sees it before delivery.

**Reason**
A physical deletion would otherwise leave a searchable name or a rating behind in a nested Library. Keeping metadata per Library avoids transferring one user's marks twice.

**Rejected alternatives**
Rejecting overlapping roots at startup would break existing configurations. Updating only the requested Library leaves the persistent indexes of the others stale.

#### Stop writes when an observer worker dies

**Decision**
A panicking or exited worker closes the dispatcher until restart, while reads continue.

**Reason**
Without a journal, a restarted worker cannot know which changes it lost, and continuing would add inconsistencies silently.

**Rejected alternatives**
Restarting the worker can repeat a panic on the same message and still loses queued changes. Detaching it lets metadata drift. Stopping the daemon also stops browsing and playback.

### 7.2 Deferred

#### Target changes between validation and submission

**Current state**
With path keys, a rating or tag request can validate a file, then queue its write behind a concurrent deletion. Cleanup can run first, leaving a mark at a vacant path when the write runs.
A later creation at that path could inherit the mark. This is a possible interleaving inferred from the code, distinct from writing a new rating after recreation.

**Why not decide now**
Ordering target validation with commits changes contention and the outcome of concurrent requests.
The [content identity design](./rating-tags.md#62-changes-to-entries) changes which marks need this protection. Moving the queue behind the service API preserves the current ordering contract.

**Condition for deciding**
Before changing that contract or migrating mark identity, pause a write after validation, delete the target, release the write and recreate the path. Decide which target may receive the mark and how to report a stale request.
Track this separately from the layer migration.

#### Durable recovery of undelivered changes

**Current state**
The delivery guarantee ends with the daemon process.

**Why not decide now**
A journal needs a recovery protocol for filesystem effects that can succeed before a durable record is written.

**Condition for deciding**
Revisit recovery if metadata transfers must survive a crash without manual repair.

#### Changes for the Trash

**Current state**
The changes of §3.1 describe physical removals. The [Trash](../design.md#84-deletion) is not built.

**Why not decide now**
Moving an Entry to the Trash, restoring it and emptying the Trash differ in which metadata should survive, and that depends on the Trash's own design.

**Condition for deciding**
Decide when the implementation of the Trash starts.

#### Detecting an observer that hangs

**Current state**
A worker that stops making progress without exiting holds back new commits once its queue fills, and the operations waiting on it do not finish.

**Why not decide now**
No observer performs unbounded work per message, and a timeout cannot tell a slow database from a hung one.

**Condition for deciding**
Decide when a hung observer is observed in operation.

## 8. Current State and Remaining Work

[LibraryMutationService](../../daemon/entrypoints/daemon/src/service/mutation/scope.rs) holds the storage handle that writes use, the commit lock and the dispatcher, and every visible write goes through the [LibraryMutation](../../daemon/entrypoints/daemon/src/service/mutation/scope.rs) that its `execute` opens.
[OperationService](../../daemon/entrypoints/daemon/src/service/mutation/operation.rs) walks the trees and calls the scope for each commit, [UploadService](../../daemon/entrypoints/daemon/src/service/mutation/upload.rs) publishes through it, and the synchronous writes of the entry handlers do too.
Each commit reserves its slots, runs in a task of its own under the lock and sends one change; a synchronous response and the terminal state of an Operation come after the observers have applied the operation.
[LibraryChangeDispatcher](../../daemon/entrypoints/daemon/src/service/mutation/dispatcher.rs) and the five observers under [mutation/observer](../../daemon/entrypoints/daemon/src/service/mutation/observer) run as designed in §4, and daemon shutdown drains them.

Rating and tag writes, Shelf and folder setting writes and the lazy creation of the default Shelf are sent as metadata commands to their observer queues and return the observer's result, while reads use their databases and snapshots directly.
The Thumbnail observer invalidates representative selections by the paths of each change, as in [Thumbnail Design §5.1](./thumbnail.md#51-invalidating-a-selection), and storage keeps no browse generation.

The original change-delivery steps are complete. The [daemon still registers observers](../../daemon/entrypoints/daemon/src/state.rs) and [handlers still submit commands](../../daemon/entrypoints/daemon/src/interface/features/rating_tags.rs).
Moving these responsibilities into the engine, restricting registration to construction and lending the scope remain outstanding.

See [issues.md](../issues.md) for confirmed defects.
