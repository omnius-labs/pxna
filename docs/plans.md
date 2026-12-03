# Implementation Plans in Progress

This document covers work in progress and the dependencies between pieces of work.
Child documents cover the content of each piece of work, and for completed work, the code and git history are authoritative.

## 1. About This Document

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | Plans in progress and dependencies |
| [design.md](./design.md#11-division-of-responsibility-between-documents) | Design decisions, invariants, deferred items |
| [terms.md](./terms.md#11-division-of-responsibility-between-documents) | Vocabulary |
| [issues.md](./issues.md) | Confirmed defects |

Create a child and add a row to the list before starting.
During implementation, advance the state of the child and of this document, and when a plan is wrapped up, delete the child and the row.

## 2. Plan List

| Plan | Purpose | State | Predecessor |
| --- | --- | --- | --- |
| [left-area-tabs](./plans/left-area-tabs.md) | The owner moves between folders and Shelves with the tabs of the left area, each returning to the place last opened, and edits a Shelf's conditions in a panel below the list of Shelves, in the narrow drawer too | Done | - |
| [shelf-types](./plans/shelf-types.md) | The owner gives each Shelf a type and an ignore list that the daemon keeps and every listing honors, walks a normal Shelf's folders as a tree under its row, and creates a Shelf by naming it and choosing its type | Done | left-area-tabs |
| [search-narrowing](./plans/search-narrowing.md) | The owner searches where they are: a search bar narrows what folder view or the open Shelf lists, keeps the search in that place's URL, and never saves it, and the Unsaved Shelf, `/search`, and the redirects of old URLs are gone | Done | shelf-types |
| [shelf-node-operations](./plans/shelf-node-operations.md) | The owner organizes a normal Shelf while walking it: new folder, paste, upload, and drops on its tree and folder tiles put Entries into the open node, and a node has the context menu of a Library tree's folder | Not started | search-narrowing |
