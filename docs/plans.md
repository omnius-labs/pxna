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
| [container-release](./plans/container-release.md) | An operator outside Windows runs a verified release by pulling an image, and each release ships the same version as an image and a Windows zip | Done | - |
| [docker-setup-without-clone](./plans/docker-setup-without-clone.md) | An operator starts and updates the image from the files of a Release, without a clone of the repository | Done | - |
| [operator-script](./plans/operator-script.md) | An operator runs Pxna with one script whose subcommands name the action, and each release is published only after its smoke test has run the compose bundle it attaches | Not started | docker-setup-without-clone |
| [update-notice](./plans/update-notice.md) | The owner of every distribution learns of a newer release and the step that applies it, and can turn the check off | Not started | operator-script |
| [windows-tray-installer](./plans/windows-tray-installer.md) | A Windows owner installs without elevation, runs without a console window, and updates with one action from the tray | Not started | update-notice |
