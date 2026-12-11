# Replace the Windows Zip with the Tray and the Velopack Installer

## 1. About This Plan

This work replaces the portable Windows zip with a per-user Velopack installer whose tray supervises the daemon without a console window, keeps the configuration and state in `%LOCALAPPDATA%\Pxna`, and applies updates on the owner's request.
It is M42 of [design.md §12.2](../design.md#122-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [design.md §9.4](../design.md#94-windows-package) | What the package holds, what the tray does, and where the configuration and state live |
| [design.md §9.5](../design.md#95-updates) | How the tray finds and applies updates |
| [design.md §11.1](../design.md#111-decided) | The decisions and reasons listed in §4.1 |
| [design.md §11.2](../design.md#signing-the-windows-executables) | The deferred signing |
| [knowledge.md](../knowledge.md) | How Velopack installs, uninstalls, and reads GitHub Releases, and how Windows treats unsigned executables |
| [terms.md](../terms.md) | The tray |
| [README.md](../../README.md) | How an owner installs, updates, and uninstalls the package |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-12-09 / Target commit `35959bd`

## 2. Purpose and Completion Conditions

A Windows owner installs Pxna without elevation, runs it without a console window, keeps it running from login, and updates it with one action from the tray, while ratings, tags, and settings survive updates and uninstalls.

### 2.1 Completion Conditions

1. A run of the `release` workflow for a verification tag publishes to its Release the Velopack installer, the full package, and `releases.win.json`, and no zip, and each of them passes `gh attestation verify`
2. On a Windows 11 machine, the installer of condition 1 installs into `%LOCALAPPDATA%\OmniusLabs.Pxna` without a UAC prompt, starts the tray with no console window, and `http://127.0.0.1:6050/api/v1/health` answers; `%LOCALAPPDATA%\Pxna\pxna.toml` registers the Pictures folder as a `readonly` Library
3. After the owner chooses quit in the tray, no `pxna-daemon.exe` process remains, and the daemon's log in `%LOCALAPPDATA%\Pxna\logs` ends with its shutdown message
4. When the daemon process is killed from outside, the tray shows a notification, and no `pxna-daemon.exe` process appears within 10 seconds
5. With `PXNA_TRAY_UPDATE_FEED` naming a local feed that holds a newer version, the tray offers the update, and choosing it leaves the newer version installed and running, with the owner account of the older version still able to log in; before that, a newer full package placed in the install directory's `packages` folder is not applied when the tray starts
6. The tray's login entry exists after installation, disappears when the owner turns it off in the tray, and after uninstalling, `%LOCALAPPDATA%\OmniusLabs.Pxna` and the login entry are gone while `%LOCALAPPDATA%\Pxna` remains
7. The Windows job's smoke test passes every check except `heif-dec` against the daemon of the package, and `cargo make lint` passes on Linux
8. README describes installing, updating, and uninstalling the package, where the configuration and state live, and the SmartScreen and Smart App Control warnings; `packs/windows/start.bat` and `packs/windows/pxna.toml` are gone; design.md §12.2 marks M42 Done; and no Release, Git tag, or tagged package version made for verification remains

### 2.2 Non-Goals

- Signing the executables, deferred in [design.md §11.2](../design.md#signing-the-windows-executables).
- A native macOS package, deferred in [design.md §11.2](../design.md#a-native-macos-package).
- Moving the configuration and state of an existing zip installation; no operation runs yet.
- Delta packages for the first Release that has a feed; there is no earlier package to compute them from.

## 3. Current State

The Windows job builds the daemon, copies it with `start.bat`, `pxna.toml`, and the bundled ffmpeg into a folder, and compresses it into a zip ([release.yml#L139](../../.github/workflows/release.yml#L139), [release.yml#L202](../../.github/workflows/release.yml#L202)).
`start.bat` runs the daemon in its console window with the package folder as the configuration directory, and pauses when it exits ([start.bat#L27](../../packs/windows/start.bat#L27)).
The package's `pxna.toml` keeps `state_dir`, the web directory, and the ffmpeg paths relative to the package folder ([pxna.toml#L13](../../packs/windows/pxna.toml#L13), [pxna.toml#L23](../../packs/windows/pxna.toml#L23)).
On Windows the daemon stops only on Ctrl+C ([executor.rs#L142](../../daemon/entrypoints/daemon/src/executor.rs#L142)), and its startup check does not require `heif-dec` ([media_check.rs#L20](../../daemon/entrypoints/daemon/src/media_check.rs#L20)).
The Windows job's smoke test runs the daemon from the unpacked zip ([release.yml#L241](../../.github/workflows/release.yml#L241)), and the publication job uploads and attests the zip ([release.yml#L344](../../.github/workflows/release.yml#L344), [release.yml#L357](../../.github/workflows/release.yml#L357)).
The daemon's workspace has no executable for Windows other than the daemon ([Cargo.toml#L5](../../daemon/Cargo.toml#L5)).
Velopack's documentation does not give the exact asset names of `vpk pack`, whether `Setup.exe` installs silently, or which `vpk` version matches the `velopack` crate 1.2.161; Step 1 confirmed them on `windows-latest` (https://github.com/omnius-labs/pxna/actions/runs/48668624156).

- The CLI is `vpk` 1.2.161, installed with `dotnet tool install --global vpk --version 1.2.161`, and it reports `Velopack CLI 1.2.161`, so it matches the crate.
- With `--packId OmniusLabs.Pxna --runtime win-x64 --noPortable`, the default channel `win` writes `OmniusLabs.Pxna-<version>-full.nupkg`, `OmniusLabs.Pxna-win-Setup.exe`, `releases.win.json`, `assets.win.json`, and `RELEASES`, and no portable zip. The installer's name carries the channel.
- Without `--runtime`, `vpk` warns that it defaults to x86, so every pack names `win-x64`.
- `Setup.exe --silent --installto <dir>` exits 0 in about 3 seconds without a window, writes the application under `<dir>\current`, and leaves `%LOCALAPPDATA%\OmniusLabs.Pxna` absent.

So the owner keeps a console window open to run Pxna, has no way to update it, and loses the state when replacing the folder.

## 4. Change Policy

Confirm Velopack on a Windows runner first, then give the daemon a stop request that the tray can send, build the tray as a Windows-only executable of the daemon's workspace, and add Velopack's hooks and updates to it.
Then replace the zip in the `release` workflow with `vpk pack`, and the README with the installer.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| The Windows package is a per-user Velopack installer, and no zip is published | [design.md §11.1](../design.md#install-the-windows-package-with-velopack) |
| The tray is a separate executable that starts the daemon without a console window, supervises it, and stops it by closing its standard input | [design.md §11.1](../design.md#run-the-windows-daemon-under-a-tray), [design.md §9.4](../design.md#94-windows-package) |
| The configuration and state live in `%LOCALAPPDATA%\Pxna`, and the package id is `OmniusLabs.Pxna` | [design.md §11.1](../design.md#keep-the-windows-configuration-and-state-outside-the-install-directory), [design.md §9.4](../design.md#94-windows-package) |
| Libraries stay in `pxna.toml`, and the first start registers the Pictures folder as `readonly` | [design.md §11.1](../design.md#keep-pxnatoml-the-only-place-to-define-libraries-on-windows) |
| Only the owner applies updates, from the tray, which honors `[update] check`, reads `PXNA_TRAY_UPDATE_FEED`, and turns off Velopack's applying on startup | [design.md §11.1](../design.md#notify-updates-everywhere-and-apply-them-only-by-the-owner), [design.md §9.5](../design.md#95-updates) |
| The executables stay unsigned | [design.md §11.2](../design.md#signing-the-windows-executables) |

### 4.2 Scope of Impact

The daemon's startup gains a stop through its standard input, the daemon's workspace gains the tray, the Windows and publication jobs of the `release` workflow change, `packs/windows` loses `start.bat` and `pxna.toml`, and README changes.
The image, the compose bundle, and the `ci` workflow do not change; as a member of the workspace, the new crate falls under the lint of `ci`, which runs on Linux, and its tests, which also run on Windows and macOS for a push to main.
Externally, the Release assets for Windows change from a zip to the installer, the packages, and the feed, the configuration and state move to `%LOCALAPPDATA%\Pxna`, and the environment variable `PXNA_TRAY_UPDATE_FEED` is added; an existing zip installation is not migrated.
The tray is already in [terms.md](../terms.md).

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Confirm Velopack on a Windows runner | - | Done |
| [2](#s-2) | Stop the daemon when its standard input closes | - | Done |
| [3](#s-3) | Build the tray that supervises the daemon | 1, 2 | Done |
| [4](#s-4) | Add Velopack's hooks and updates to the tray | 3 | Done |
| [5](#s-5) | Package with `vpk` in the `release` workflow | 4 | Done |
| [6](#s-6) | Verify on Windows and update README | 5 | Not started |

<a id="s-1"></a>
### Step 1. Confirm Velopack on a Windows Runner

**Locations to change**
None in the repository. A throwaway workflow on a work branch, and the findings written into §3 of this document.

**What to do**
On `windows-latest`, pack a minimal Rust executable that calls `VelopackApp` with the `vpk` version that matches the `velopack` crate, and record the `vpk` version, the files that `vpk pack` writes for `--packId OmniusLabs.Pxna`, whether `--noPortable` or an equivalent leaves out the portable zip, and whether the installer installs without a window into a directory given by `--installto`.
If a premise of Steps 3 to 5 does not hold, rewrite them before starting.

**Completion criterion**
§3 states each of the four findings with the run it came from.

<a id="s-2"></a>
### Step 2. Stop the Daemon When Its Standard Input Closes

**Locations to change**
[executor.rs#L28](../../daemon/entrypoints/daemon/src/executor.rs#L28): an option of `start`.
[executor.rs#L142](../../daemon/entrypoints/daemon/src/executor.rs#L142): the stop requests outside Unix.

**What to do**
Add a `start` option that makes the end of the standard input a stop request, on every operating system, so that the existing shutdown with its deadline runs.
Leave the option off by default, since a container's standard input is empty and would stop the daemon at once.

**Completion criterion**
A test starts the daemon with the option, closes its standard input, and sees it exit 0 within the shutdown deadline.

<a id="s-3"></a>
### Step 3. Build the Tray That Supervises the Daemon

**Locations to change**
[Cargo.toml#L5](../../daemon/Cargo.toml#L5): the workspace members.
New `daemon/entrypoints/tray`: the crate `omnius-pxna-tray`, whose executable is `pxna.exe` and which builds to an executable that only reports it is unsupported outside Windows.

**What to do**
Implement §9.4 of design.md apart from updates: one tray per user, the configuration directory and the first `pxna.toml`, starting the daemon from beside the tray with the option of Step 2 and no console window, the log files with the previous run kept, the menu, the notification when the daemon exits on its own, and the login entry.
Find the Pictures folder through the Windows known-folder API, not from the user profile path.

**Completion criterion**
`cargo make lint` passes on Linux, `cargo build -p omnius-pxna-tray --release` passes on the Windows runner of Step 1, and running the built tray beside a built daemon on that runner, without the notification area, answers the health endpoint.

https://github.com/omnius-labs/pxna/actions/runs/48698544618 passed all three: the staged `pxna.exe` started `pxna-daemon.exe`, the health endpoint answered `200`, `%LOCALAPPDATA%\Pxna\pxna.toml` named the Pictures folder with `readonly = true`, and killing the daemon left it stopped.

<a id="s-4"></a>
### Step 4. Add Velopack's Hooks and Updates to the Tray

**Locations to change**
`daemon/entrypoints/tray`, from Step 3: the start of `main`, the menu, and the timer.

**What to do**
Call `VelopackApp` first in `main` with applying on startup turned off, add the login entry in the hook after installation and remove it in the hook before uninstalling, and exit from each hook within its time limit.
Check with `GithubSource` for `https://github.com/omnius-labs/pxna` without prereleases, or with the local feed of `PXNA_TRAY_UPDATE_FEED`, a minute after start and every 24 hours unless `[update] check = false`, and also when the owner asks.
When the owner chooses the update, download it, stop the daemon as in Step 2, and apply it with a restart.

**Completion criterion**
On the Windows runner, a package of the tray packed with `vpk` as version 0.0.1 and installed with its installer logs that it found version 0.0.2 when `PXNA_TRAY_UPDATE_FEED` names a local feed that holds it; applying it is checked in Step 6.

https://github.com/omnius-labs/pxna/actions/runs/48700086280 passed: the installed 0.0.1 tray started with `PXNA_TRAY_UPDATE_FEED` naming a feed that holds 0.0.2 and wrote `found release 0.0.2` to `%LOCALAPPDATA%\Pxna\logs\tray.log`.

<a id="s-5"></a>
### Step 5. Package with `vpk` in the `release` Workflow

**Locations to change**
[release.yml#L191](../../.github/workflows/release.yml#L191): building the daemon and the tray with `PXNA_BUILD_DISTRIBUTION=windows`.
[release.yml#L202](../../.github/workflows/release.yml#L202): replacing the zip with `vpk download github` and `vpk pack`.
[release.yml#L241](../../.github/workflows/release.yml#L241): running the smoke test against the packed daemon.
[release.yml#L344](../../.github/workflows/release.yml#L344), [release.yml#L357](../../.github/workflows/release.yml#L357): attesting and uploading the installer, the packages, and the feed.
[packs/windows/start.bat](../../packs/windows/start.bat#L1), [packs/windows/pxna.toml](../../packs/windows/pxna.toml#L1): deleted.

**What to do**
Stage the tray, the daemon, the web build output, ffmpeg, and the notices, pack them with the package id `OmniusLabs.Pxna`, the tray as the main executable, and the version from the tag without its `v`, and leave out the portable zip.
Turn a manual run's version into a semantic version such as `0.0.1-dev.<run number>`, since `vpk` rejects `0.0.0`.
Upload the installer, the packages, and `releases.win.json` as the artifact, and have the publication job attest and upload them.

**Completion criterion**
A manual run on the work branch passes the Windows job, its log has every check line except `heif-dec`, and its artifact holds the installer, the full package, and `releases.win.json` and no zip.

https://github.com/omnius-labs/pxna/actions/runs/48684840799 passed: the smoke test printed every check except `heif-dec`, and the `windows` artifact (302 MB) holds `OmniusLabs.Pxna-win-Setup.exe`, `OmniusLabs.Pxna-0.0.1-dev.15-full.nupkg`, and `releases.win.json`.

<a id="s-6"></a>
### Step 6. Verify on Windows and Update README

**Locations to change**
[README.md](../../README.md#running-on-windows-portable): running on Windows.
[README.md](../../README.md#checking-a-release): checking a release.
[packs/windows/README.txt](../../packs/windows/README.txt#L1): deleted, with what remains true moved into README.
[design.md §12](../design.md#12-current-state-and-remaining-work): the current state and the row of M42.

**What to do**
Push the next `v0.0.0-verify.<n>` tag and check conditions 1 to 6 on a Windows 11 machine, which the owner runs.
Describe the installer, the tray, the data folder, uninstalling, and the warnings in README, then delete the verification Release, its tag, and its package version.

**Completion criterion**
Every row of §6 has its expected result.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `gh release view v0.0.0-verify.<n> -R omnius-labs/pxna --json assets --jq '.assets[].name'`, and `gh attestation verify <file> -R omnius-labs/pxna` for each Windows asset | The installer, the full package, and `releases.win.json` are listed with no zip, and each verification succeeds |
| 2 | On Windows 11, run the installer, then in PowerShell `Test-Path $env:LOCALAPPDATA\OmniusLabs.Pxna\current\pxna.exe`, `Get-Process pxna, pxna-daemon`, `Invoke-WebRequest http://127.0.0.1:6050/api/v1/health`, and `Get-Content $env:LOCALAPPDATA\Pxna\pxna.toml` | No UAC prompt or console window appears, the path exists, both processes run, the request returns 200, and the file has the Pictures folder with `readonly = true` |
| 3 | Choose quit in the tray, then `Get-Process pxna-daemon -ErrorAction SilentlyContinue` and `Get-Content $env:LOCALAPPDATA\Pxna\logs\* -Tail 3` | No process is listed, and the log ends with the shutdown message |
| 4 | `Stop-Process -Name pxna-daemon -Force`, wait 10 seconds, then `Get-Process pxna-daemon -ErrorAction SilentlyContinue` | A notification appears, and no process is listed |
| 5 | Pack versions `0.0.0-verify.<n>` and a later one into a local directory; copy the later full package into `$env:LOCALAPPDATA\OmniusLabs.Pxna\packages`, start the tray, log in to the web client, and read the version in `GET /version`; then set `PXNA_TRAY_UPDATE_FEED` to the directory, start the tray, choose the update, and log in to the web client | The first start still runs `0.0.0-verify.<n>`; the tray then offers the later version, it runs after the update, and the owner account logs in |
| 6 | `Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Run` after installation and after turning starting at login off; then uninstall from Settings and run `Test-Path` on both directories and the same `Get-ItemProperty` | The entry exists, then is gone; after uninstalling, only `%LOCALAPPDATA%\Pxna` exists and the entry is gone |
| 7 | `gh run view <run of condition 1> --log \| grep -E 'smoke:'` and `(cd daemon && cargo make lint)` | Every Windows check line except `heif-dec`, and lint exits 0 |
| 8 | `rg -n 'OmniusLabs.Pxna\|LOCALAPPDATA\|Smart App Control' README.md`, `test ! -e packs/windows/start.bat && test ! -e packs/windows/pxna.toml`, `rg -n '^\| M42 ' docs/design.md`, `gh release list -R omnius-labs/pxna \| grep -c verify`, `git ls-remote --tags origin 'v0.0.0-verify.*'`, and `gh api --paginate /orgs/omnius-labs/packages/container/pxna/versions --jq '[.[] \| select(any(.metadata.container.tags[]; startswith("0.0.0-verify")))] \| length'` (needs `read:packages`) | README has each topic, both files are gone, M42 is Done, both counts are `0`, and `git ls-remote` prints nothing |

Conditions 1 to 6 are checked before Step 6 deletes the verification Release.

## 7. Risks and Rollback

**The verification Release and package version** are outside git, so `git revert` does not remove them.
Delete the Release and its tag with `gh release delete <tag> --cleanup-tag`, and the package version with `gh api -X DELETE /orgs/omnius-labs/packages/container/pxna/versions/<id>`, which needs the `delete:packages` scope.

**An installation on the owner's machine** is outside git.
Uninstall it from Settings, then delete `%LOCALAPPDATA%\Pxna` by hand if its state is not wanted.
