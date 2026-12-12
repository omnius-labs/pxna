# The Dependency Audit Ignores Two Advisories That Only testcontainers Reaches

**Severity: Low** (not yet manifest: both crates are test-only, and no build activates `chrono`)

Investigated 2026-12-11 / Target commit `7b114f8`

One item of [issues.md](../issues.md).

## Symptom

The `cargo` job of `dependency-audit` passes `--ignore` for [RUSTSEC-2026-0440](https://rustsec.org/advisories/RUSTSEC-2026-0440) and [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543).
The first is `astral-tokio-tar`, which `testcontainers` 0.28.0 uses in its test-only path.
The second is `chrono`, which no build activates: `cargo tree --manifest-path daemon/Cargo.toml -i chrono` prints no package, while `cargo audit --file daemon/Cargo.lock` reports it through `serde_with`.

## Location

- [dependency-audit.yml#L61](../../.github/workflows/dependency-audit.yml#L61): the audit passes `--ignore RUSTSEC-2026-0440 --ignore RUSTSEC-2026-0543`.
- [Cargo.toml#L49](../../daemon/Cargo.toml#L49): the daemon workspace declares `testcontainers`.
- [Cargo.toml#L69](../../daemon/modules/engine/Cargo.toml#L69) and [Cargo.toml#L66](../../daemon/entrypoints/daemon/Cargo.toml#L66): the engine and the daemon list it as a dev-dependency but no test uses it directly.
- [Cargo.toml#L11](../../daemon/refs/core-rs/modules/testkit/Cargo.toml#L11): `omnius-core-testkit` depends on `testcontainers`.
- [postgres.rs#L4](../../daemon/refs/core-rs/modules/migration/tests/postgres.rs#L4): the Postgres migration test uses `omnius-core-testkit`'s container.
- [Cargo.lock#L197](../../daemon/Cargo.lock#L197), [Cargo.lock#L733](../../daemon/Cargo.lock#L733), and [Cargo.lock#L4575](../../daemon/Cargo.lock#L4575): the lockfile holds `astral-tokio-tar`, `chrono`, and `serde_with`.

## Cause

`testcontainers` 0.28.0 depends on `astral-tokio-tar` and on `serde_with`.
`serde_with` declares `chrono` as an optional dependency, and Cargo records optional dependencies in `Cargo.lock` whether or not a feature activates them.
`cargo audit` scans every package of the lockfile, so it reports `chrono` even though the feature graph contains no `chrono`.
`astral-tokio-tar` is a real dependency of `testcontainers`, compiled only for tests.

The container harness is reached through `omnius-core-testkit`, which only the Postgres migration test uses.
The daemon and the engine use SQLite through the migration crate's `sqlite` feature; they never enable `postgres` or start a container.

## Impact

Neither crate is in the daemon binary or in a release.
The container test runs only on Linux CI and on developer machines with a container runtime.
The ignores hide a regression: if `chrono` returns to a build, or `astral-tokio-tar` gains a vulnerability, the audit stays green.
The `Check that no build activates chrono` step added to the audit workflow catches the first case while the ignore remains.

## Remedy

Remove the unused `testcontainers` dev-dependencies from the engine and the daemon, and stop resolving `omnius-core-testkit` from the daemon workspace.
Keep the Postgres migration test running in the workspace and CI that own the core-rs modules, or replace the harness with one that has no advisories.
Then remove both `--ignore` flags and the `chrono` guard.
