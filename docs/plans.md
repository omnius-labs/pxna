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
| [operator-script](./plans/operator-script.md) | An operator runs Pxna with one script whose subcommands name the action, and each release is published only after its smoke test has run the compose bundle it attaches | Done | - |
| [remove-testcontainers-audit-ignores](./plans/remove-testcontainers-audit-ignores.md) | The dependency audit runs with no ignores after testcontainers leaves the dependency graph the daemon workspace resolves | not started | - |
