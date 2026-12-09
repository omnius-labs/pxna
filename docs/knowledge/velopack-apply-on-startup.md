# VelopackApp applies a downloaded newer package on startup unless that is turned off

**Source: Literature only** (velopack 1.2.161 source code / 2026-12-09)

One item of [knowledge.md](../knowledge.md).

## Fact

`VelopackApp::build()` of the `velopack` crate turns on applying updates on startup by default.
When `run()` finds a full package in the local packages folder whose version is newer than the running one, and the process was not just restarted by Velopack's own apply, it applies that package and restarts the application.
A package that `UpdateManager::download_updates` downloaded but that was never applied, for example because the application exited or the apply failed, is therefore applied the next time the application starts.
`VelopackApp::set_auto_apply_on_startup(false)` turns this off, and the package then waits until the application applies it itself.

This holds for applications that call `VelopackApp::run()` at startup, which every Velopack application has to do.

## Evidence

The source of the crate, downloaded from https://crates.io/api/v1/crates/velopack/1.2.161/download and read on 2026-12-09.

- `src/app.rs`: `VelopackApp::build` with `auto_apply: true`, `set_auto_apply_on_startup`, and the part of `run` that applies the newest local full package when `auto_apply` is on and the process was not restarted

The documentation, read the same day: https://docs.velopack.io/integrating/overview says that a downloaded update is installed on the next start by default when the application does not apply it, and that this can be turned off.

## Implications

The tray turns applying on startup off, so that a downloaded update is applied only when the owner chooses it, as [design.md §9.5](../design.md#95-updates) and [design.md §11.1](../design.md#notify-updates-everywhere-and-apply-them-only-by-the-owner) require.
If it stayed on, an update downloaded before a crash would run the engine's migrations on the next login without the owner's choice.
