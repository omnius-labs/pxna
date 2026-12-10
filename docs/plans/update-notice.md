# Check for Updates and Show the Notice

## 1. About This Plan

This work records the distribution in each build of the daemon, locates the bundled components by it, has the daemon check for a newer release, returns the result from `GET /version`, and shows the notice in the web client.
It is M41 of [design.md §12.2](../design.md#122-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [design.md §9.3](../design.md#93-distribution) | The distributions and the bundled components of each |
| [design.md §9.5](../design.md#95-updates) | The update check, `GET /version`, and the step each distribution names |
| [design.md §11.1](../design.md#111-decided) | The decisions and reasons listed in §4.1 |
| [API Design §4](../design/api.md#4-url-hierarchy) | Where `GET /version` sits in the contract |
| [Web UI Design](../design/web-ui.md) | The rules the notice follows on screen |
| [terms.md](../terms.md) | The distribution |
| [daemon/openapi.yaml](../../daemon/openapi.yaml#L881) | The schema of `GET /version` |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-12-09 / Target commit `1258c9c`

## 2. Purpose and Completion Conditions

The owner of every distribution learns from the web client that a newer release exists and which step applies it, and an owner who does not want the daemon to ask GitHub can turn the check off.

### 2.1 Completion Conditions

1. A daemon built with `PXNA_BUILD_DISTRIBUTION=docker` and no `[web] dir` serves the web build output from `/opt/pxna/web`; one built with `windows` serves it from `web` beside its executable and runs ffmpeg and ffprobe from `ffmpeg` beside it; one built without the variable provides only the API and runs the names from `PATH`
2. Against a fake release API whose latest tag is `v0.2.0`, `GET /version` returns that version and its URL after the first check, with the daemon's version, its distribution, and `checkEnabled: true`, for a daemon whose version is `v0.1.0` or `v0.1.0-3-gabc1234`; for a daemon whose version is `v0.2.0`, `v0.3.0`, or `dev-run-5`, it returns no newer release
3. With `[update] check = false`, the daemon sends no request to the release API, and `GET /version` returns `checkEnabled: false`
4. When the release API fails after a successful check, `GET /version` keeps returning the result of that check
5. The request to the release API carries the user agent `pxna` and no cookie, token, or version of the daemon
6. `GET /version` without a session returns `401`
7. The web client shows the notice, with the step of the daemon's distribution and a link to the release, when `GET /version` returns a newer release, and shows nothing otherwise
8. The interface check, `cargo make lint`, the daemon tests, and the web client's lint, typecheck, tests, and build pass
9. README describes the update check and `[update] check`, design.md §12.2 marks M41 Done, and API Design §15.1 no longer lists `GET /version` as missing

### 2.2 Non-Goals

- The iOS app's notice, which its own repository follows.
- The tray's check and applying updates on Windows (M42).
- Applying an update from the web client, which [design.md §11.1](../design.md#notify-updates-everywhere-and-apply-them-only-by-the-owner) rejects.

## 3. Current State

`build.rs` records only the version, from `PXNA_BUILD_VERSION` or `git describe` ([build.rs#L5](../../daemon/entrypoints/daemon/build.rs#L5)), and the command line reports it as its version ([executor.rs#L20](../../daemon/entrypoints/daemon/src/executor.rs#L20)).
`[web] dir` is joined to the configuration directory, and the daemon serves no web build output when it is omitted ([config.rs#L414](../../daemon/entrypoints/daemon/src/config.rs#L414)).
An omitted path of `[media]` falls back to the names `ffmpeg`, `ffprobe`, and `heif-dec` ([config.rs#L185](../../daemon/entrypoints/daemon/src/config.rs#L185), [media.rs#L26](../../daemon/modules/engine/src/core/media.rs#L26)).
The configuration has no `[update]` section, and the top-level table does not reject unknown sections ([config.rs#L17](../../daemon/entrypoints/daemon/src/config.rs#L17)).
The Meta tag serves `GET /capabilities` from the configuration ([meta.rs#L20](../../daemon/entrypoints/daemon/src/interface/features/meta.rs#L20), [openapi.yaml#L881](../../daemon/openapi.yaml#L881)).
The daemon already depends on `reqwest` ([Cargo.toml#L44](../../daemon/entrypoints/daemon/Cargo.toml#L44)).
The web client's settings menu is [SettingsMenu.tsx#L96](../../ui-web/src/components/SettingsMenu.tsx#L96).

So nothing tells the owner of a newer release, and the bundled components are found only through paths in the configuration.

## 4. Change Policy

Add the distribution beside the version at build time and let the configuration fall back to the distribution's bundled locations.
Add a small update service in the daemon that a timer drives and the Meta handler reads, then `GET /version` in the contract and the notice in the web client.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| `operator-script` is done | [operator-script](./operator-script.md) |
| Each build records `docker`, `windows`, or `source`, and omitted bundled paths fall back to the distribution's locations | [design.md §11.1](../design.md#locate-bundled-components-by-the-distribution) |
| The daemon checks the latest release after startup and every 24 hours unless `[update] check = false`, and holds the result in memory | [design.md §11.1](../design.md#check-for-updates-from-the-daemon-by-default) |
| Only the owner applies updates, and the web client only shows the notice | [design.md §11.1](../design.md#notify-updates-everywhere-and-apply-them-only-by-the-owner) |
| `GET /version` is in the Meta tag and needs a session | [API Design §12](../design/api.md#12-grouping-and-tags), [design.md §9.5](../design.md#95-updates) |

### 4.2 Scope of Impact

The daemon's build script, configuration, startup, and Meta handlers, `daemon/openapi.yaml` and the generated interface, the web client's API types and settings menu, the `Dockerfile`, the image's template `config/pxna.toml.example`, and README change.
Externally, the build environment variable `PXNA_BUILD_DISTRIBUTION`, the configuration key `[update] check`, and the endpoint `GET /version` are added, and the daemon makes an outgoing request to `api.github.com` unless the check is off; nothing existing changes shape.
The distribution is already in [terms.md](../terms.md).

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Record the distribution and locate the bundled components | - | Not started |
| [2](#s-2) | Check for a newer release in the daemon | 1 | Not started |
| [3](#s-3) | Return the result from `GET /version` | 2 | Not started |
| [4](#s-4) | Show the notice in the web client | 3 | Not started |
| [5](#s-5) | Update README and the design status | 4 | Not started |

<a id="s-1"></a>
### Step 1. Record the Distribution and Locate the Bundled Components

**Locations to change**
[build.rs#L5](../../daemon/entrypoints/daemon/build.rs#L5): the build-time values.
[config.rs#L414](../../daemon/entrypoints/daemon/src/config.rs#L414), [config.rs#L185](../../daemon/entrypoints/daemon/src/config.rs#L185): the defaults of `[web] dir` and `[media]`.
[Dockerfile#L12](../../Dockerfile#L12): the build arguments of the daemon stage.
[config/pxna.toml.example#L16](../../config/pxna.toml.example#L16): the image's `[web] dir`.

**What to do**
Read `PXNA_BUILD_DISTRIBUTION` in `build.rs`, accept `docker` and `windows`, treat an absent value as `source`, and fail the build on any other value.
Make the omitted `[web] dir` and `[media]` paths follow the table of [design.md §9.3](../design.md#93-distribution), resolving the Windows locations from the daemon's executable.
Pass `PXNA_BUILD_DISTRIBUTION=docker` in the `Dockerfile`, and remove `[web] dir` from the image's template.

**Completion criterion**
Tests of the configuration cover the three distributions of condition 1, and an image built locally serves the web client at `/` with a template that omits `[web] dir`.

<a id="s-2"></a>
### Step 2. Check for a Newer Release in the Daemon

**Locations to change**
[config.rs#L17](../../daemon/entrypoints/daemon/src/config.rs#L17): the `[update]` section.
[executor.rs#L72](../../daemon/entrypoints/daemon/src/executor.rs#L72): starting the check with the daemon and stopping it on shutdown.
New `daemon/entrypoints/daemon/src/service/update.rs`: the update service.

**What to do**
Add `[update] check`, `true` by default.
The service waits a minute after startup, asks `GET /repos/omnius-labs/pxna/releases/latest` with the user agent `pxna`, compares the tag with the daemon's version as [design.md §9.5](../design.md#95-updates) describes, and repeats every 24 hours.
The comparison drops a leading `v` from both, drops the suffix `-<n>-g<hash>` that `git describe` adds to the daemon's version, and parses the rest as semantic versions.
It holds the last successful result in memory, keeps it when a check fails, and logs the failure at `warn`.
A daemon version that does not start with a semantic version is never reported as older.
Take the API base URL and the daemon's version as constructor arguments so tests can serve a fake API and try each version of condition 2.

**Completion criterion**
Tests against a fake API cover conditions 2 to 5 at the level of the service.

<a id="s-3"></a>
### Step 3. Return the Result from `GET /version`

**Locations to change**
[openapi.yaml#L881](../../daemon/openapi.yaml#L881): the new path in the Meta tag and its schema.
[meta.rs#L20](../../daemon/entrypoints/daemon/src/interface/features/meta.rs#L20): the handler.
[api.md §15.1](../design/api.md#151-current-code): the line about the missing path.

**What to do**
Add `GET /version` with `version`, `distribution`, `checkEnabled`, and an optional `latest` of `version`, `url`, and `publishedAt`, regenerate the interface with `daemon/entrypoints/gen-interface.sh` and the web client's types with `npm run gen:api`, and implement the handler from the update service.
Remove the line of API Design §15.1 that lists the path as missing.

**Completion criterion**
Router tests cover conditions 2, 3, and 6 through HTTP, and the interface check of condition 8 passes.

<a id="s-4"></a>
### Step 4. Show the Notice in the Web Client

**Locations to change**
[SettingsMenu.tsx#L96](../../ui-web/src/components/SettingsMenu.tsx#L96): the notice and its entry.
New `ui-web/src/api/version.ts`: the query of `GET /version`.

**What to do**
Read `GET /version` once per session, and when it has a newer release, show the version, the step of the distribution from [design.md §9.5](../design.md#95-updates), and a link to the release in the settings menu, with a mark on the menu's button.
Follow the rules of [Web UI Design](../design/web-ui.md) for how the notice and its link are shown, and add the English and Japanese texts.

**Completion criterion**
Component tests cover condition 7 for each distribution and for no newer release.

<a id="s-5"></a>
### Step 5. Update README and the Design Status

**Locations to change**
[README.md](../../README.md#running-in-docker): the update check and `[update] check`.
[design.md §12](../design.md#12-current-state-and-remaining-work): the current state and the row of M41.

**What to do**
Describe what the daemon sends, how often, how to turn it off, and how each distribution applies an update.

**Completion criterion**
The commands of condition 9 give their expected results.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `cargo nextest run -p omnius-pxna-daemon config::` in `daemon` | The tests of the three distributions pass |
| 2 | `cargo nextest run -p omnius-pxna-daemon update` in `daemon` | The tests for the daemon versions `v0.1.0`, `v0.1.0-3-gabc1234`, `v0.2.0`, `v0.3.0`, and `dev-run-5` against `v0.2.0` pass |
| 3 | The same command | The test with the check off passes and records no request at the fake API |
| 4 | The same command | The test of a failure after a success passes |
| 5 | The same command | The test that inspects the headers of the request at the fake API passes |
| 6 | `cargo nextest run -p omnius-pxna-daemon meta::` in `daemon` | The test without a session gets `401` |
| 7 | `npm test -- SettingsMenu` in `ui-web` | The tests for each distribution and for no newer release pass |
| 8 | `(cd daemon && cargo make lint && cargo nextest run --all-features)`, `(cd ui-web && npm run lint && npm run typecheck && npm test && npm run build)`, and `bash daemon/entrypoints/gen-interface.sh && test -z "$(git status --porcelain -- daemon/entrypoints/interface)"` | All exit 0 |
| 9 | `rg -n '\[update\]' README.md`, `rg -n '^\| M41 ' docs/design.md`, and `rg -n 'GET /version. is not in the contract' docs/design/api.md` | README has the key, M41 is Done, and the last prints nothing |
