# Isolate the Daemon Interface

## 1. About This Plan

Keep the daemon's HTTP contract stable while removing generated models from execution state and moving application workflows into `usecase/`.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | Migration order, affected code and checks for the interface boundary |
| [design.md](../design.md#11-division-of-responsibility-between-documents) | Family map and [dependency rules](../design.md#41-responsibilities-and-dependencies) |
| [API Design](../design/api.md#2-responsibility-and-boundary) | API design, distinct from the deployed [contract](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/openapi.yaml#L1) preserved here |
| [terms.md](../terms.md#2-term-list) | Vocabulary |

### 1.2 Creation Date and Target Commit

Created 2026-12-16 against `b3d7eab`. Source links identify the baseline even after files move.

## 2. Purpose and Completion Criteria

A caller can track an Operation without constructing an HTTP request. Existing clients keep their response shapes and error handling.

### 2.1 Completion Criteria

1. The dependency lint rejects generated dependencies outside the interface, reverse dependencies from use cases and entrypoint dependencies from the engine. No baseline exemptions remain.
2. Existing requests produce the same optional fields, error codes, paths, cursor results and per-entry failures, including for partial operations.
3. Operation tracking runs without a router. Image socket limits and connection state belong to the interface, and the daemon has no remaining `service` module.

### 2.2 Non-Goals

Keep the deployed OpenAPI and socket contracts, the generated crate, configuration and saved data unchanged.
Leave feature relocation to separate work. Do not change [metadata ordering](../design/library-mutation.md#5-metadata-commands-and-read-visibility).

## 3. Current State

The daemon stores generated values in [Operation records](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L30) and [Upload sessions](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/upload.rs#L10).
[Entry conversion](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/library/entry.rs#L21) and [listing request parsing](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/listing.rs#L75) also depend on the generated crate.
[Problem responses](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/error.rs#L314) and [distribution conversion](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/distribution.rs#L75) live outside the interface.
Consequently, even a caller that never serves HTTP needs wire types to exercise the workflows.

## 4. Change Approach

Separate conversion from execution one group of requests at a time. Keep internal types where the corresponding rules live, then move modules without changing their behavior.

### 4.1 Assumed Decisions

| Decision | Source |
| --- | --- |
| Only the interface uses generated models. Use cases live in the daemon crate. | [design.md §4.1](../design.md#interface-and-use-cases) |
| A handler may call one feature directly | [design.md §11.1](../design.md#keep-daemon-coordination-separate-from-transport) |
| Map internal errors at the HTTP boundary | [design.md §4.4](../design.md#44-error-model-and-http-mapping) |

### 4.2 Scope of Impact

Change daemon modules, their tests and workspace lint. Keep the web client, tray, generated sources and transport schemas unchanged.
The main risk is losing distinctions during conversion. Each step keeps the previous external contract and can be reverted in reverse dependency order without restoring data.

## 5. Steps

Each step is an independently buildable PR. Run `cargo make lint` and `cargo make test` from `daemon/` at every step. Update source links in current-state sections as code moves.

| No. | Content | Depends on | State |
| --- | --- | --- | --- |
| [1](#s-1) | Guard the boundary and capture responses | | not started |
| [2](#s-2) | Move transport state and presentation | 1 | not started |
| [3](#s-3) | Separate Entry and listing models | 1 | not started |
| [4](#s-4) | Separate execution and Operation records | 2, 3 | not started |
| [5](#s-5) | Rename the daemon module and close exemptions | 4 | not started |

<a id="s-1"></a>
### Step 1. Guard the boundary and capture responses

**Locations to change**
[Lint tasks](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/Makefile.toml#L18), [daemon modules](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/main.rs#L10), [interface tests](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/interface/tests/metadata_order.rs#L119), new `daemon/tools/lint-boundaries/` for workspace checks and fixtures.

**What to do**
Add a local dependency check to lint. Inspect Rust paths and imports, including aliases, re-exports, qualified references and test modules, and check crate dependencies.
Limit temporary exceptions to existing violations by path and dependency, rejecting new and stale entries. Remove each exception with its last use. Check both daemon module names during the transition.
Capture current responses with fixed fixtures for the cases in §6, including failures and omitted fields.

**Completion criterion**
Negative fixtures for each forbidden edge fail the checker, permitted direct calls pass, and the unmodified handlers pass the response tests.

<a id="s-2"></a>
### Step 2. Move transport state and presentation

**Locations to change**
[Error mapping](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/error.rs#L314), [distribution](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/distribution.rs#L75), [socket state](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/sockets/image.rs#L44), [daemon assembly](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/state.rs#L33) and new `interface/` modules for errors and connections.

**What to do**
Move Problem construction, HTTP status mapping and distribution conversion into the interface. Move socket limits, connection counts and shutdown signaling there.
Retain internal errors and the daemon stop signal outside it. Separate [per-entry failures](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L712) from the wire record. Retain the internal failure and convert it when presenting the Operation. Keep the remaining record fields in a temporary internal record until step 4.

**Completion criterion**
Success, session expiry, socket closure and failure responses match the fixtures. Internal errors carry no generated Problem values.

<a id="s-3"></a>
### Step 3. Separate Entry and listing models

**Locations to change**
[Entry conversion](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/library/entry.rs#L21), [listing options](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/listing.rs#L75), [Scope parsing](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/listing/scope.rs#L98), [summary persistence tests](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/listing/summary/persistence.rs#L436) and [timeline scopes](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/timeline/scope.rs#L144).

**What to do**
Introduce transport-independent Entry, summary, Scope, filter and page values. Adapt Library browsing, search, child probes, sorting, merge, snapshots and timeline order together.
Put query defaults, nullable fields and response assembly in interface adapters. Convert remaining callers at their boundaries so the change builds before the write path moves.

**Completion criterion**
Identical fixtures yield the same paths, kinds, ordering, offsets and page boundaries. Listing and timeline code, including tests, imports no generated types.

<a id="s-4"></a>
### Step 4. Separate execution and Operation records

**Locations to change**
[Transfers](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L126), [scope results](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/scope.rs#L240), [upload state](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/upload.rs#L10), [scan tracking](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/operation.rs#L296) and [mutation fixtures](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/mutation/observed.rs#L8).

**What to do**
Separate request conversion, the tree walk and the Operation tracker. Pass internal inputs, cancellation and progress to the walk. Return internal outcomes for synchronous calls and background Operations.
Replace stored wire models in uploads and Operations. Keep only HTTP fixtures under the interface and convert the remaining tests to internal inputs.

**Completion criterion**
The tracker accepts progress and partial failures without a router. Polling, cancellation, upload offsets and the returned destination names match the baseline through HTTP.

<a id="s-5"></a>
### Step 5. Rename the daemon module and close exemptions

**Locations to change**
[Module root](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/main.rs#L15), [service modules](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service.rs#L1), [update schedule](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/service/update.rs#L78), [state](https://github.com/omnius-labs/pxna/blob/b3d7eab7a43d7125e28592e034a6e42d9beb4730/daemon/entrypoints/daemon/src/state.rs#L33) and new `src/usecase.rs` and `src/usecase/` in the daemon.

**What to do**
Move daemon workflows and remaining feature modules under `usecase` in a mechanical rename. Keep release checks in the daemon.
Adjust imports and tests, remove the migration exception mechanism and check that no generated path leaks through the prelude. Record the temporary location of features in the design's implementation status.

**Completion criterion**
The daemon builds with no old module or dependency exceptions. The checker catches a restored daemon service root and a generated import in a use case even through an alias.

## 6. Acceptance Verification

Run from `daemon/`. Each filter must select tests and every selected test must pass. The new test groups below are deliverables of the indicated steps.

| Criterion | Command | Expected result |
| --- | --- | --- |
| 1 | `cargo make lint` | The dependency check runs its positive and negative fixtures from step 1 and accepts the workspace without exceptions. |
| 2 | `cargo nextest run --all-features boundary_http` | Step 1 fixtures preserve missing and null fields, errors, Entry paths, page cursors, renamed destinations and partial failures. |
| 3 | `cargo nextest run --all-features boundary_workflow && cargo make lint && cargo make test` | Steps 2 and 4 cover socket shutdown and a router-free Operation with cancellation. The full suite passes and the module check from step 5 rejects a restored daemon service root. |
