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
| [daemon-architecture](./plans/daemon-architecture.md) | Keep generated models inside the interface and track Operations without HTTP | not started | - |
| [engine-library-services](./plans/engine-library-services.md) | Run Library features and maintain derived state without a daemon | not started | [daemon-architecture](./plans/daemon-architecture.md) |
| [library-mutation](./plans/library-mutation.md) | Listings, thumbnails, indexes and user metadata follow what the daemon's writes actually changed, even after a partial failure | in progress | - |
| [remove-testcontainers-audit-ignores](./plans/remove-testcontainers-audit-ignores.md) | The dependency audit runs with no ignores after testcontainers leaves the dependency graph the daemon workspace resolves | not started | - |
