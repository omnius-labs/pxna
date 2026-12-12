# Remove the testcontainers Audit Ignores

## 1. About This Plan

This work takes `testcontainers` out of the dependency graph that the daemon workspace resolves, so that `dependency-audit` can stop ignoring the advisories of `astral-tokio-tar` and `chrono` while the Postgres migration test keeps running where it belongs.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [CI Design §4.4](../design/ci.md#44-dependency-audit) | The dependency audit, what it ignores, and how a finding is handled |
| [CI Design §5.2](../design/ci.md#52-main-and-release-branches) | Which platform runs the Postgres migration test |
| [issues.md](../issues.md) | The ignored advisories and why they are test-only |
| [design.md §1.1](../design.md#11-division-of-responsibility-between-documents) | The map of the document family |

### 1.2 Creation Date and Target Commit

Created 2026-12-11 / Target commit `7b114f8`

## 2. Purpose and Completion Criteria

`dependency-audit` reports unmaintained and unsound advisories with no `--ignore`, and the daemon workspace no longer resolves `testcontainers`, `astral-tokio-tar`, or `chrono`.

### 2.1 Completion Criteria

1. `dependency-audit.yml` passes no `--ignore` to `cargo audit`, and the chrono guard step is gone.
2. `cargo tree --manifest-path daemon/Cargo.toml --target all -i testcontainers`, `-i astral-tokio-tar`, and `-i chrono` print no package.
3. `daemon/Cargo.lock` contains no `testcontainers`, `astral-tokio-tar`, or `chrono`.
4. The Postgres migration test runs and passes with a container runtime in CI, and `cargo nextest run --all-features` passes in the daemon workspace.

### 2.2 Non-Goals

- Replacing SQLite with Postgres in the daemon; the daemon reads only the migration crate's `sqlite` feature.
- Changing the migration code or the Postgres test's assertions.
- Removing the Postgres test without a replacement; the coverage moves rather than disappears.
- Removing the container runtime from the release image or the daemon's runtime dependencies.

## 3. Current State

`dependency-audit` ignores `RUSTSEC-2026-0440` and `RUSTSEC-2026-0543` ([dependency-audit.yml#L61](../../.github/workflows/dependency-audit.yml#L61)).
The daemon workspace declares `testcontainers` ([Cargo.toml#L49](../../daemon/Cargo.toml#L49)) and lists it as a dev-dependency of the engine ([Cargo.toml#L69](../../daemon/modules/engine/Cargo.toml#L69)) and of the daemon ([Cargo.toml#L66](../../daemon/entrypoints/daemon/Cargo.toml#L66)), but no test in either crate uses it directly.
The crate that uses it is `omnius-core-testkit` ([Cargo.toml#L11](../../daemon/refs/core-rs/modules/testkit/Cargo.toml#L11)), which the workspace resolves as a member ([Cargo.toml#L9](../../daemon/Cargo.toml#L9)) and as a workspace dependency ([Cargo.toml#L35](../../daemon/Cargo.toml#L35)).
The only consumer is the Postgres migration test ([postgres.rs#L4](../../daemon/refs/core-rs/modules/migration/tests/postgres.rs#L4)), which is a dev-dependency of the migration crate ([Cargo.toml#L24](../../daemon/refs/core-rs/modules/migration/Cargo.toml#L24)).

`cargo tree --manifest-path daemon/Cargo.toml -i chrono` prints no package, but `cargo audit --file daemon/Cargo.lock` reports `chrono` through `serde_with`; the lockfile lists it because `serde_with` declares it as an optional dependency that no feature activates ([Cargo.lock#L733](../../daemon/Cargo.lock#L733), [Cargo.lock#L4575](../../daemon/Cargo.lock#L4575)).
Removing the testkit member, the two unused `testcontainers` dev-dependencies, and the migration crate's `testkit` dev-dependency from a copy of the workspace removes all three packages from a regenerated lockfile (confirmed 2026-12-11), but the Postgres test then has no testkit dependency and does not build.

So the audit's ignores stay necessary until the Postgres test and its harness move out of the graph that the daemon workspace resolves.

## 4. Change Approach

Keep the migration crate as a daemon workspace dependency with the `sqlite` feature, and remove the container harness from the workspace's resolved dev graph.
The Postgres test keeps running with the harness and CI chosen in step 1, which own its container requirement.
After the lockfile no longer contains the three packages, the audit drops both ignores and the chrono guard.

### 4.1 Assumed Decisions

| Decision | Source |
| --- | --- |
| The audit fixes a finding in the dependency or files it in `issues.md`, and it does not block an unrelated merge | [CI Design §4.4](../design/ci.md#44-dependency-audit) |
| The daemon audit scans `daemon/Cargo.lock`, and the workspace resolves the core-rs modules it uses | [CI Design §4.4](../design/ci.md#44-dependency-audit) |

### 4.2 Scope of Impact

The daemon workspace's member list and dependencies, the engine's and daemon's dev-dependencies, the migration test's location, and the audit workflow change.
The daemon binary, the API, the SQLite schema, and the release artifacts keep the same dependency graph minus the test-only crates.
No compatibility break is expected.

## 5. Steps

| No. | Content | Depends on | Status |
| --- | --- | --- | --- |
| [1](#s-1) | Record where the Postgres migration test runs | - | not started |
| [2](#s-2) | Keep the Postgres test running in its chosen home | 1 | not started |
| [3](#s-3) | Remove testkit and testcontainers from the daemon workspace | 1, 2 | not started |
| [4](#s-4) | Remove the audit ignores and the chrono guard | 2, 3 | not started |

<a id="s-1"></a>
### Step 1. Record where the Postgres migration test runs

**Locations to change**
[CI Design §4.4](../design/ci.md#44-dependency-audit), [CI Design §5.2](../design/ci.md#52-main-and-release-branches), and the corresponding CI workflow of the core-rs repository.

**What to do**
Compare two placements: keep the test in the core-rs workspace and run it in core-rs CI, or replace the harness with one that has no advisories and keep it in the daemon workspace.
Record the chosen placement and its reason in the design decisions of the CI Design, including which CI job runs the test on which platform.

**Completion criterion**
The CI Design names the workspace and CI job that run the Postgres migration test, and no placement question remains.

<a id="s-2"></a>
### Step 2. Keep the Postgres test running in its chosen home

**Locations to change**
[postgres.rs#L4](../../daemon/refs/core-rs/modules/migration/tests/postgres.rs#L4), [Cargo.toml#L24](../../daemon/refs/core-rs/modules/migration/Cargo.toml#L24), and the CI workflow chosen in step 1.

**What to do**
Move the test and its `omnius-core-testkit` dependency to the workspace chosen in step 1, or replace the harness there.
Run the test with a container runtime in that workspace's CI.

**Completion criterion**
The test runs and passes in its chosen home, and `cargo nextest run --all-features` passes in the daemon workspace with the chosen harness in place.

<a id="s-3"></a>
### Step 3. Remove testkit and testcontainers from the daemon workspace

**Locations to change**
[Cargo.toml#L9](../../daemon/Cargo.toml#L9), [Cargo.toml#L35](../../daemon/Cargo.toml#L35), [Cargo.toml#L49](../../daemon/Cargo.toml#L49), [Cargo.toml#L69](../../daemon/modules/engine/Cargo.toml#L69), and [Cargo.toml#L66](../../daemon/entrypoints/daemon/Cargo.toml#L66).

**What to do**
Remove the unused `testcontainers` dev-dependencies from the engine and the daemon.
Remove `omnius-core-testkit` from the workspace members and the workspace dependencies, and remove its dev-dependency from the migration crate now that the test no longer uses it.
Regenerate `daemon/Cargo.lock` and check the resolved graph.

**Completion criterion**
`cargo check --workspace --all-features` and `cargo nextest run --all-features` pass, and `cargo tree --manifest-path daemon/Cargo.toml --target all -i testcontainers`, `-i astral-tokio-tar`, and `-i chrono` print no package.

<a id="s-4"></a>
### Step 4. Remove the audit ignores and the chrono guard

**Locations to change**
[dependency-audit.yml#L57-L69](../../.github/workflows/dependency-audit.yml#L57-L69).

**What to do**
Drop `--ignore RUSTSEC-2026-0440` and `--ignore RUSTSEC-2026-0543`, remove the comment that explains them, and remove the `Check that no build activates chrono` step.
Delete the issue when the audit passes.

**Completion criterion**
`cargo audit --file daemon/Cargo.lock --deny unmaintained --deny unsound` passes with no ignore, and the audit workflow has no ignore flag or chrono guard.

## 6. Acceptance Verification

| Criterion | Command | Expected result |
| --- | --- | --- |
| 1 | `rg -n -- '--ignore\|RUSTSEC\|Check that no build activates chrono' .github/workflows/dependency-audit.yml` | no matches |
| 2 | `cargo tree --manifest-path daemon/Cargo.toml --target all -i testcontainers` and the same for `astral-tokio-tar` and `chrono` | each prints no package |
| 3 | `rg -n 'name = "(testcontainers\|astral-tokio-tar\|chrono)"' daemon/Cargo.lock` | no matches |
| 4 | `cd daemon && cargo nextest run --all-features`; then the CI job chosen in step 1 | the daemon suite passes, and the Postgres migration test passes in that CI |

## 7. Risks and Rollback

The lockfile change can move versions of the core-rs crates that inherit the daemon workspace, so the diff must be read before merging; `git revert` restores the previous lockfile and manifests.
If the test leaves the daemon workspace, its coverage there is lost, so step 2 must keep the test running in the chosen home before step 3 removes the dev-dependency.
No data is migrated, and no published artifact changes.
