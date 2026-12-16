# Move Library Execution into the Engine

## 1. About This Plan

Move the checked Library APIs and their state into the engine. Keep the daemon responsible for transport, process lifetime and tracking Operations.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | Feature moves, cutover, safety tests and acceptance |
| [design.md](../design.md#11-division-of-responsibility-between-documents) | Family map and [service boundaries](../design.md#41-responsibilities-and-dependencies) |
| [Library Mutation Design](../design/library-mutation.md#2-responsibilities-and-boundaries) | Commit order, scope lifetime, observers and failures |
| [Storage Layer Design](../design/storage.md#82-division-of-responsibility) | Split between tree walks and single-entry publication |
| [terms.md](../terms.md#2-term-list) | Vocabulary |

### 1.2 Creation Date and Target Commit

Created 2026-12-16 against `b3d7eab`. Links identify the original code. Follow the symbols into `usecase/` after the prerequisite moves them.

## 2. Purpose and Completion Criteria

An engine caller can browse, edit metadata, transfer a tree and resume an upload without running the server. A web client sees the same results through the daemon.

### 2.1 Completion Criteria

1. Engine-only calls resolve Library and archive paths, reject forbidden writes and produce the same browse and timeline results as daemon calls.
2. Saved user data survives reopening the database. A failed multi-row update leaves the previous set intact.
3. Callers can resume or discard uploads and close or expire video sessions without a daemon. Resources are reclaimed.
4. A caller without an Operation ID can stop a tree walk and observe the committed subset, progress, conflicts and failures.
5. An external engine caller cannot retain a mutation scope, register a late observer, select a queue or call a raw metadata or Library writer.
6. Every affected view receives committed changes in order. Metadata commands follow earlier changes and failures or cancellation leave no waiter stranded by a stopped worker.
7. The same HTTP and socket clients, configuration and state files work after the move. The dependency lint and existing suite pass without exceptions for the migration.

### 2.2 Non-Goals

Keep path-based ratings, existing publication semantics, symlink policy, observer recovery and process-local delivery.
The [validation race](../design/library-mutation.md#target-changes-between-validation-and-submission) and [content identity](../design/rating-tags.md#62-changes-to-entries) remain separate work.

## 3. Current State

[State construction](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/state.rs#L113) assembles five observers. [Rating](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/interface/features/rating_tags.rs#L59) and [Shelf](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/interface/features/shelves.rs#L34) handlers choose a queue and supply executable work.
[Scope execution](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/scope.rs#L80) passes an owned handle, and [registration](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/dispatcher.rs#L86) remains available after startup.
[Rating writes](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/modules/engine/src/service/rating_tags.rs#L172) and [Shelf moves](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/modules/engine/src/service/shelves.rs#L332) include their own SQL.
A second caller would have to reconstruct the daemon's ordering rules to use these services safely.

## 4. Change Approach

Move the inputs and consumers of change delivery first. Move the scope, observers and write paths together at cutover, with a single dispatcher throughout.
The original Library mutation steps, including path-based thumbnail invalidation, are present at the baseline. Preserve their regression tests.

### 4.1 Assumed Decisions

| Decision | Source |
| --- | --- |
| `daemon-architecture` is done | [Interface isolation](./daemon-architecture.md#21-completion-criteria) |
| The engine owns Library resolution and feature state | [design.md §4.1](../design.md#engine-services-and-persistence) |
| Repositories are private to each feature | [design.md §11.1](../design.md#keep-persistence-private-to-each-feature) |
| The engine reports outcomes while the daemon tracks Operations | [design.md §8.3](../design.md#83-conflict-policy) |
| Only a borrowed walk and its private commits can hold a scope open | [Library Mutation Design §2](../design/library-mutation.md#2-responsibilities-and-boundaries) |
| Freeze observers before opening scopes and serialize metadata writes | [Delivery](../design/library-mutation.md#41-queues-and-completion) and [commands](../design/library-mutation.md#5-metadata-commands-and-read-visibility) |

### 4.2 Scope of Impact

Move feature code, tests and configuration values shared with the engine. Keep parsing files, process locking, release checks, Operation records and server shutdown in the daemon.
Preserve paths, migration names and order, SQLite rows, IDs, expiry rules and public HTTP and socket contracts. No data conversion is required.
Run one writer and one set of observers throughout the transition. If a step fails, revert its dependents first and restore the previous wiring before restarting.

## 5. Steps

Each step is an independently buildable PR. Run `cargo make lint` and `cargo make test` from `daemon/` for each. Update current-state references and tests with the code they describe.

| No. | Content | Depends on | State |
| --- | --- | --- | --- |
| [1](#s-1) | Separate feature repositories | | not started |
| [2](#s-2) | Move Library identity and path checks | | not started |
| [3](#s-3) | Move browsing and snapshots | 1, 2 | not started |
| [4](#s-4) | Move timeline aggregation and indexes | 3 | not started |
| [5](#s-5) | Move video sessions | 2 | not started |
| [6](#s-6) | Restrict scope and observer lifetimes | | not started |
| [7](#s-7) | Encapsulate ordered writes and tree execution | 4, 6 | not started |
| [8](#s-8) | Move upload sessions and finish daemon integration | 5, 7 | not started |

<a id="s-1"></a>
### Step 1. Separate feature repositories

**Locations to change**
[Auth example](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/modules/engine/src/service/auth/repo.rs#L50), [ratings and tags](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/modules/engine/src/service/rating_tags.rs#L58), [Shelves](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/modules/engine/src/service/shelves.rs#L56), [preferences](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/modules/engine/src/service/preferences.rs#L15) and a new private `repo.rs` under each of the latter three features.

**What to do**
Move migrations, SQL, row conversion and transactions behind feature operations. Keep input rules, lock lifetimes and retry decisions in the service.
Preserve Auth initialization before Shelf migrations, default Shelf creation, tag normalization and atomic replacement. Test against a populated baseline database.

**Completion criterion**
Reopening the fixture preserves users, preferences, locations, folder settings and marks. Injected failures midway through a tag replacement and a Shelf move leave the old rows intact.

<a id="s-2"></a>
### Step 2. Move Library identity and path checks

**Locations to change**
[Library configuration](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/config.rs#L328), [path resolver](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/library/path.rs#L77), [overlapping roots](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/change.rs#L96), [write checks](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/scope.rs#L114) and new engine `service/library/` and model modules.

**What to do**
Pass configured roots and policy values from startup to the engine. Move normalization, path resolution, membership, root protection, read-only and archive checks into shared engine operations.
Have existing daemon reads and writes delegate to them, preserving the same views for equal and nested roots.

**Completion criterion**
Engine tests cover an ordinary file, a nested archive, overlapping roots, root protection and a read-only destination. The same cases through HTTP retain their original results.

<a id="s-3"></a>
### Step 3. Move browsing and snapshots

**Locations to change**
[Library browser](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/library.rs#L42), [Scope](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/listing/scope.rs#L98), [snapshots](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/listing/snapshot.rs#L230), [name index](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/listing/name_index.rs#L408), [summary persistence](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/listing/summary/persistence.rs#L83) and new engine `service/listing/`.

**What to do**
Move browsing, Entry conversion to domain values, shared Shelf and listing validation, filters, merge, sorting, search, summary cache and name index. Keep persistence behind private feature modules.
Extract shared timeline reading values and a narrow read interface before moving callers. Adapt the existing daemon timeline to it until step 4. Keep the existing observer wired to the moved snapshots.

**Completion criterion**
An engine fixture lists and searches equal and nested roots, with the same cursor, offset, exclusions and ordering as the baseline. Invalidating a changed folder preserves unrelated snapshots.

<a id="s-4"></a>
### Step 4. Move timeline aggregation and indexes

**Locations to change**
[Timeline](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/timeline.rs#L93), [index](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/timeline/index.rs#L628), [scan follower](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L296) and new engine `service/timeline/`.

**What to do**
Move scan coordination, aggregation, range repair, name index updates and timeline reads into the engine. Separate stored rows and transactions in a private repository.
Replace the temporary reader from step 3. Return scan progress and completion to the daemon tracker, retaining its manual-scan Operation ID.

**Completion criterion**
A scan and a rename update both indexes in the engine. Repeated requests following one running scan share the same Operation, and periodic scans create no client Operation.

<a id="s-5"></a>
### Step 5. Move video sessions

**Locations to change**
[Session state](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/video.rs#L81), [video service](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/video.rs#L194) and new engine `service/video/`.

**What to do**
Move session identity, process ownership, segment reads, expiry and cleanup. Retain route construction, response headers and byte streaming in the interface.
Preserve the [session contract](../design/video.md#51-transcode-sessions) and shared resource budgets.

**Completion criterion**
Engine-only tests close and expire sessions, release their resources and reject later reads. The existing playback routes return equivalent playlists and segments.

<a id="s-6"></a>
### Step 6. Restrict scope and observer lifetimes

**Locations to change**
[Scope execution](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/scope.rs#L80), [commit ownership](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/scope/commit.rs#L30), [registration](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/dispatcher.rs#L86) and [assembly](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/state.rs#L113).

**What to do**
Lend a non-owning scope to the walk, keeping the owned commit handle private. Freeze registrations at construction and reject duplicate names. Preserve queue reservations, task supervision, failure wakeups and shutdown.
Add compile-fail cases for returning or detaching a scope and registering after startup. Keep a positive case for a commit outliving its caller.

**Completion criterion**
The negative cases fail for lifetime or visibility reasons. Dropping a caller still delivers the committed change and one completion to every observer.

<a id="s-7"></a>
### Step 7. Encapsulate ordered writes and tree execution

**Locations to change**
[Tree walk](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L474), [commands](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/dispatcher.rs#L167), [rating observer](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/observer/rating_tag.rs#L24), [Shelf observer](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/observer/shelf.rs#L25), [order tests](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/interface/tests/metadata_order.rs#L119), [shutdown](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/executor.rs#L98) and new engine `service/library/mutation/`.

**What to do**
Move the walk, scope, dispatcher and all five observers into the engine. Feed progress into the daemon tracker. Provide a checked publication operation for the existing upload adapter.
Expose typed feature methods for writes, including lazy default Shelf creation. Queue internally, apply observer changes without requeueing and hide raw service and storage writers. Remove queue selection from handlers and shut down through the engine.
Keep ordinary reads independent of queues. Move tests that pause workers into the engine and retain HTTP assertions at the interface.

**Completion criterion**
Direct and tracked transfers have identical conflict and partial-failure outcomes. External callers cannot submit arbitrary commands or bypass recording. A blocked delete orders later writes while reads still answer.

<a id="s-8"></a>
### Step 8. Move upload sessions and finish daemon integration

**Locations to change**
[Uploads](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/upload.rs#L18), [composition](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/state.rs#L33), [module list](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service.rs#L1) and new engine `service/upload/`.

**What to do**
Move offset checks, staging, resume, commit, expiry and abort into the engine. Remove transitional adapters and pass only checked service handles to handlers.
Audit remaining daemon workflows, including update checks and scan tracking. Remove pure forwarding methods and update the design's implementation status and term identifiers.

**Completion criterion**
A resumed upload publishes once through the same mutation path as a one-shot write. Abort and expiry remove staging. The daemon retains no Library execution, feature session or queue implementation.

## 6. Acceptance Verification

Run from `daemon/`. Every filter must select tests and all selected tests must pass.
The `architecture_` groups below are new tests to add with the corresponding steps. Keep the existing mutation and selection regression filters.

| Criterion | Command | Expected result |
| --- | --- | --- |
| 1 | `cargo nextest run --all-features architecture_library` | Steps 2–4 cover protected destinations, nested archives, aliases, listing order, snapshots and matching name and timeline rows. |
| 2 | `cargo nextest run --all-features architecture_repo` | Step 1 reopens the populated fixture and checks rollback after an injected write failure. |
| 3 | `cargo nextest run --all-features architecture_session` | Steps 5 and 8 release video resources and cover upload offset rejection, resume, expiry, abort and exactly one publication. |
| 4 | `cargo nextest run --all-features architecture_walk && cargo nextest run --all-features mutation_scope` | Step 7 compares direct and tracked walks on conflicts, cancellation and partial failure. Committed effects are recorded once. |
| 5 | `cargo nextest run --all-features architecture_visibility` | The compile-fail harness from steps 6–7 checks the expected diagnostics for escaping scopes, late registration, queue selection and raw writes. A valid feature client compiles. |
| 6 | `for group in mutation_observers mutation_order mutation_lifecycle selection_invalidation; do cargo nextest run --all-features "$group" || exit 1; done` | Overlapping Libraries, paused deletion, command panic, worker failure, draining and selection invalidation retain their baseline outcomes. |
| 7 | `cargo make lint && cargo make test` | Dependency checks, existing transport tests, loading baseline configuration and reopening existing state all pass. |
