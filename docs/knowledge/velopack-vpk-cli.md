# vpk 1.2.161 names the installer after the channel, defaults to the x86 runtime, and rejects a version below 0.0.1

**Source: Verified** (windows-latest, 2026-12-10)

One item of [knowledge.md](../knowledge.md).

## Fact

`vpk` 1.2.161, installed with `dotnet tool install --global vpk --version 1.2.161`, matches the `velopack` crate 1.2.161.
`vpk pack --packId <Id> --runtime win-x64 --noPortable` writes `<Id>-<version>-full.nupkg`, `<Id>-win-Setup.exe`, `releases.win.json`, `assets.win.json`, and `RELEASES`, and no portable zip; the installer's name carries the default channel `win`.
Without `--runtime`, the CLI warns that it packs for x86.
A package version below `0.0.1` is rejected, so `0.0.0-dev.<n>` fails and a manual run needs `0.0.1-dev.<n>`.
`<Id>-win-Setup.exe --silent --installto <dir>` exits 0 without a window in about three seconds, writes the application under `<dir>\current`, and leaves `%LOCALAPPDATA%\<Id>` absent.

## Evidence

The workflow of the repository, run on a Windows runner: https://github.com/omnius-labs/pxna/actions/runs/48668624156 for the pack and the silent install, and https://github.com/omnius-labs/pxna/actions/runs/48684840799 for the version.

## Implications

The `release` workflow names the runtime, keeps the installer's channel-suffixed name in its artifact, and carries `0.0.1-dev.<run>` for a manual run.
A verification tag below `0.0.1` cannot be packed for Windows ([design.md §9.3](../design.md#93-distribution)).
