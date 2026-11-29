# Name the Default Shelf in the List of Shelves

## 1. About This Plan

This work has the daemon record the id of the default Shelf it creates and return it with the list of Shelves, so that the web client can replace `/timeline` with the default Shelf in the next plan.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [design.md §6.5](../design.md#65-shelves-and-folder-settings) | How the default Shelf is created and recorded, and `defaultShelfId` |
| [design.md §11.1](../design.md#name-the-default-shelf-in-the-list-of-shelves) | The decision to name the default Shelf by its id, and clearing an old record |
| [openapi.yaml#L284](../../daemon/openapi.yaml#L284) | The contract of `GET /shelves` and `ShelfList` |
| [terms.md](../terms.md#2-term-list) | Shelf |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-11-29 / Target commit `1bd6001`

## 2. Purpose and Completion Conditions

A client can tell which Shelf is the default one after the owner renamed, moved, or edited it.

### 2.1 Completion Conditions

1. `ShelfList` in `daemon/openapi.yaml` has an optional `defaultShelfId`, described as the id of the default Shelf while it exists, and the generated daemon interface and web client types carry it
2. When a read creates the default Shelf, the same transaction records its id on the user's row, and `GET /shelves` and `PUT /shelves/order` return it as `defaultShelfId` while a Shelf with that id exists, and omit it after that Shelf is deleted
3. Starting on a state directory whose users record the default Shelf as created without an id, the daemon clears that record once, and the next `GET /shelves` creates the default Shelf again and returns its id
4. The lint and the tests of the daemon pass

### 2.2 Non-Goals

- Using `defaultShelfId` in the web client and redirecting `/timeline`, which the plan `timeline-shelf-layout` does.
- Keeping the default Shelf of an existing installation, which [design.md §11.1](../design.md#name-the-default-shelf-in-the-list-of-shelves) rejects.

## 3. Current State

The migration of the Shelves adds only `default_shelf_created_at` to `users` ([shelves.rs#L85](../../daemon/modules/engine/src/service/shelves.rs#L85)), and [create_default at shelves.rs#L319](../../daemon/modules/engine/src/service/shelves.rs#L319) sets that time and inserts the Shelf without keeping its id ([shelves.rs#L351](../../daemon/modules/engine/src/service/shelves.rs#L351)).
[list at shelves.rs#L97](../../daemon/modules/engine/src/service/shelves.rs#L97) and [reorder at shelves.rs#L168](../../daemon/modules/engine/src/service/shelves.rs#L168) return the Shelves only, and the handler turns them into `ShelfList` ([shelves.rs#L311](../../daemon/entrypoints/daemon/src/interface/features/shelves.rs#L311)), whose schema has `shelves` only ([openapi.yaml#L2381](../../daemon/openapi.yaml#L2381)).
No client can therefore tell the default Shelf from the others once the owner renames it.

## 4. Change Policy

Keep the id beside the time that already records the default Shelf, in the same transaction, and let the reads of the list return it when a Shelf with it is among the user's Shelves, so a deleted default Shelf is named by nothing without a second write.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| Create the default Shelf once, and record it on the user's row | [design.md §11.1](../design.md#create-the-default-shelf-once-from-timelinelibraries) |
| Name it by its id in the list, and clear a record made before the id | [design.md §11.1](../design.md#name-the-default-shelf-in-the-list-of-shelves) |

### 4.2 Scope of Impact

`daemon/openapi.yaml`, the generated crate under `daemon/entrypoints/interface`, `ui-web/src/api/schema.d.ts`, the Shelf service of the engine, and the Shelf handler of the daemon change.
`GET /shelves` and `PUT /shelves/order` gain an optional field, so compatibility does not break for clients. The state database gains a column, and the migration clears the earlier record, which `git revert` does not undo (§7). No term is added.

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Add `defaultShelfId` to the contract | - | Not started |
| [2](#s-2) | Record the id and return it from the list | 1 | Not started |
| [3](#s-3) | Run the verification and update the current state | 2 | Not started |

<a id="s-1"></a>
### Step 1. Add `defaultShelfId` to the Contract

**Locations to change**
[openapi.yaml#L284](../../daemon/openapi.yaml#L284), [openapi.yaml#L2381](../../daemon/openapi.yaml#L2381), the generated crate by [gen-interface.sh](../../daemon/entrypoints/gen-interface.sh#L1), and [schema.d.ts](../../ui-web/src/api/schema.d.ts#L1) by `npm run gen:api`.

**What to do**
Add the optional `defaultShelfId` to `ShelfList` with its meaning, describe it in `listShelves`, and regenerate both sides. The handler fills it in step 2; until then it is absent.

**Completion condition**
The regenerated files have the field, and the daemon and the web client build.

<a id="s-2"></a>
### Step 2. Record the Id and Return It from the List

**Locations to change**
[shelves.rs#L53](../../daemon/modules/engine/src/service/shelves.rs#L53), [shelves.rs#L97](../../daemon/modules/engine/src/service/shelves.rs#L97), [shelves.rs#L168](../../daemon/modules/engine/src/service/shelves.rs#L168), [shelves.rs#L319](../../daemon/modules/engine/src/service/shelves.rs#L319), their tests, and [features/shelves.rs#L25](../../daemon/entrypoints/daemon/src/interface/features/shelves.rs#L25), [features/shelves.rs#L311](../../daemon/entrypoints/daemon/src/interface/features/shelves.rs#L311) and its tests.

**What to do**
Add a migration that adds `default_shelf_id` to `users` and clears `default_shelf_created_at` where the id is absent. Record the id in the transaction that creates the default Shelf. Return the Shelves with the default id when a Shelf with it is among them, from the list and from reordering, and put it in `ShelfList`.

**Completion condition**
Tests show the id returned after the first read, after a rename and a reorder, its absence after the default Shelf is deleted and no second default Shelf, and a database with a record but no id getting a new default Shelf with its id on the next read.

<a id="s-3"></a>
### Step 3. Run the Verification and Update the Current State

**Locations to change**
[plans.md](../plans.md#2-plan-list).

**What to do**
Run §6 and mark this plan done. [design.md §12.1](../design.md#121-implementation-status) says only that the daemon creates the default Shelf, which stays true.

**Completion condition**
Every row of §6 matches and the state of this plan in `docs/plans.md` is Done.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `daemon/entrypoints/gen-interface.sh && (cd ui-web && npm run gen:api) && git status --porcelain -- daemon/entrypoints/interface ui-web/src/api` and `rg -n "defaultShelfId\|default_shelf_id" daemon/openapi.yaml daemon/entrypoints/interface/src/models.rs ui-web/src/api/schema.d.ts` | No change after the commit of step 1, and each of the three files names the field |
| 2, 3 | `cd daemon && RUSTC_WRAPPER= cargo test -p omnius-pxna-engine --lib service::shelves && RUSTC_WRAPPER= cargo test -p omnius-pxna-daemon interface::features::shelves` | The tests of step 2 pass |
| 4 | `cd daemon && RUSTC_WRAPPER= cargo make lint && RUSTC_WRAPPER= cargo make test` | Both pass |

The new tests protect that the default Shelf keeps its name in the list after the owner edits it, and that a deleted one is not named or created again.

## 7. Risks and Rollback

The migration clears the record of a default Shelf created before this work, so the next read of such a user creates a second Shelf named Timeline beside the first, and reverting the code does not remove it or restore the record.
The owner deletes the extra Shelf like any other; a reverted daemon ignores the added column, and its record of the creation time stays set, so it creates nothing more.
