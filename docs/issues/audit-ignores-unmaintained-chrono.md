# The Dependency Audit Ignores That chrono Is Unmaintained

**Severity: Low** (not yet manifest)

Investigated 2026-12-05 / Target commit `fd6606c`

One item of [issues.md](../issues.md).

## Symptom

The `cargo` job of `dependency-audit` does not report [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543), which lists `chrono` as unmaintained with no patched version.
The daemon still builds with `chrono`.

## Locations

- [dependency-audit.yml#L60](../../.github/workflows/dependency-audit.yml#L60) — the audit passes `--ignore RUSTSEC-2026-0543`
- [Cargo.toml#L43](../../daemon/Cargo.toml#L43) — the workspace depends on `chrono`
- [Cargo.toml#L53](../../daemon/Cargo.toml#L53) — `tokio-postgres` enables its `chrono` feature
- [Cargo.toml#L61](../../daemon/Cargo.toml#L61) — `sqlx` enables its `chrono` feature
- [Cargo.toml#L31](../../daemon/entrypoints/interface/Cargo.toml#L31) — the interface crate declares `chrono` on its own
- [core-rs Cargo.toml#L69](https://github.com/omnius-labs/core-rs/blob/13ca07ab4cd015bcf2c8f1d2dd6995c15370bccc/Cargo.toml#L69) — core-rs depends on `chrono`

## Cause

Pxna and core-rs use `chrono` types, so updating a version cannot clear the advisory.
The audit denies unmaintained crates, so the advisory is ignored to keep the job meaningful for other findings.

## Impact

A defect found in `chrono` may stay unfixed upstream.
A vulnerability published for `chrono` gets its own advisory ID, which the audit still reports.

## Handling Policy

Move Pxna and core-rs off `chrono` to a date and time crate that the database libraries in use support, then remove the `--ignore`.
