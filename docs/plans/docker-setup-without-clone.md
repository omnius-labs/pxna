# Run the Image Without a Clone

## 1. About This Plan

This work moves the configuration template and the `init` steps into the image, has the daemon create `pxna.toml` on first start, and attaches the compose bundle to each Release, so that an operator runs and updates the image without a clone of the repository.
It is M40 of [design.md §12.2](../design.md#122-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [design.md §9.1](../design.md#91-configuration-file) | Creating `pxna.toml` from `PXNA_DAEMON_CONFIG_TEMPLATE` |
| [design.md §9.3](../design.md#93-distribution) | What the image holds, what `compose.yaml` mounts, and what the Release attaches |
| [design.md §11.1](../design.md#111-decided) | The decisions and reasons listed in §4.1 |
| [terms.md](../terms.md) | The compose bundle |
| [README.md](../../README.md) | How an operator runs the image |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-12-09 / Target commit `1258c9c`

## 2. Purpose and Completion Conditions

An operator on Linux, a NAS, or macOS starts Pxna from the files of a Release and updates it by pulling the image, without a clone of the repository and without `git pull`.

### 2.1 Completion Conditions

1. With `PXNA_DAEMON_CONFIG_TEMPLATE` naming a template and no `pxna.toml` in the configuration directory, `pxna-daemon start` creates `pxna.toml` with the template's bytes and answers the health endpoint; an existing `pxna.toml` is left unchanged; without the variable and the file, it fails at startup as before
2. `compose.yaml` mounts no file of the repository, no file of the compose bundle or `start-from-source.sh` copies the template or names `config/pxna.toml`
3. In a directory that holds only the files of the compose bundle of a verification Release and an `.env` that sets `PXNA_VERSION` to it and `PXNA_CONTENTS_DIR`, `./start.sh` starts Pxna, the daemon answers the health endpoint, and `.pxna/config/pxna.toml` exists, owned by `PXNA_UID`
4. The smoke test of the image job starts the container with an empty configuration directory and passes every check
5. The verification Release has `pxna-<tag>-compose.tar.gz` holding `compose.yaml`, `.env.example`, `compose.override.yaml.example`, `start.sh`, and `stop.sh`, and the file passes `gh attestation verify`
6. README describes running the image from the compose bundle and editing `.pxna/config/pxna.toml`, design.md §12.2 marks M40 Done, and no Release, Git tag, or tagged package version made for verification remains

### 2.2 Non-Goals

- Moving an existing `config/pxna.toml` into `.pxna/config`; no operation runs yet, so nothing has to stay compatible.
- The update check and the distribution of each build (M41), and the Windows package (M42).
- Automating updates on a server, which [design.md §11.1](../design.md#notify-updates-everywhere-and-apply-them-only-by-the-owner) leaves to the operator.

## 3. Current State

`compose.yaml` runs the `init` service with an inline command that creates `/pxna/state` and gives it and `/pxna` to `PXNA_UID:PXNA_GID`, leaving `/pxna/config` alone ([compose.yaml#L16](../../compose.yaml#L16)).
`.env.example` and `stop.sh` name `config/pxna.toml` in their comments ([.env.example#L8](../../.env.example#L8), [stop.sh#L2](../../stop.sh#L2)).
The daemon gets a tmpfs at `/config` for its process lock and `./config/pxna.toml` mounted read-only over it ([compose.yaml#L31](../../compose.yaml#L31), [compose.yaml#L35](../../compose.yaml#L35)).
`start.sh` and `start-from-source.sh` copy `config/pxna.toml.example` to `config/pxna.toml` when it is missing ([start.sh#L9](../../start.sh#L9), [start-from-source.sh#L8](../../start-from-source.sh#L8)).
The image bakes the template in as `/config/pxna.toml` and sets `PXNA_DAEMON_CONFIG_DIR=/config` ([Dockerfile#L49](../../Dockerfile#L49)); a bind mount at `/config` hides that copy.
The daemon reads `pxna.toml` from the configuration directory and fails when it is missing ([config.rs#L420](../../daemon/entrypoints/daemon/src/config.rs#L420)).
The image job's smoke test mounts the template read-only over a tmpfs, as `compose.yaml` does ([release.yml#L94](../../.github/workflows/release.yml#L94)).
The publication job uploads only the Windows zip to the Release and attests only the zip besides the image ([release.yml#L344](../../.github/workflows/release.yml#L344), [release.yml#L357](../../.github/workflows/release.yml#L357)).
README tells the operator to run `start.sh` in the repository and to edit `config/pxna.toml` ([README.md](../../README.md#running-in-docker)).

So the template and the setup steps live in the operator's clone, and a change to either needs `git pull`.

## 4. Change Policy

Teach the daemon to create `pxna.toml` from a template, bake the template and an init script into the image, and shrink `compose.yaml` to the image tag, the user, the address, and the mounts.
Then build the compose bundle in the publication job, attest and upload it, and switch the smoke test to the first-start path.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| The daemon creates `pxna.toml` from the template that `PXNA_DAEMON_CONFIG_TEMPLATE` names when it is missing | [design.md §9.1](../design.md#91-configuration-file) |
| `compose.yaml` holds only what the host decides; the template and the `init` steps are in the image; each Release attaches the compose bundle built from the repository's files | [design.md §11.1](../design.md#keep-composeyaml-to-what-the-host-decides) |
| The configuration directory is `.pxna/config` mounted at `/config`, and `state_dir` is `.pxna/state` mounted at `/state` | [design.md §9.3](../design.md#93-distribution) |
| The publication attests the compose bundle with the image and the Windows package | [design.md §11.1](../design.md#attest-the-published-image-and-the-windows-package) |

### 4.2 Scope of Impact

The daemon's startup, the `Dockerfile`, the template's comments, `compose.yaml`, `.env.example`, `compose.override.yaml.example`, `start.sh`, `stop.sh`, `start-from-source.sh`, the `release` workflow, and README change, and an init script is added to the image.
Externally, the configuration moves from `config/pxna.toml` to `.pxna/config/pxna.toml`, the environment variable `PXNA_DAEMON_CONFIG_TEMPLATE` and the Release asset `pxna-<tag>-compose.tar.gz` are added, and compatibility with an existing `config/pxna.toml` breaks, which no operation depends on.
The compose bundle is already in [terms.md](../terms.md).

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Create `pxna.toml` from a template | - | Done |
| [2](#s-2) | Bake the template and the init script into the image | 1 | Done |
| [3](#s-3) | Shrink `compose.yaml` and the scripts | 2 | Done |
| [4](#s-4) | Attach the compose bundle and test the first start | 3 | In progress |
| [5](#s-5) | Update README and verify with a prerelease | 4 | In progress |

<a id="s-1"></a>
### Step 1. Create `pxna.toml` from a Template

**Locations to change**
[config.rs#L420](../../daemon/entrypoints/daemon/src/config.rs#L420): `DaemonConfig`, which owns the name of `pxna.toml`, gains the creation from a template.
[executor.rs#L72](../../daemon/entrypoints/daemon/src/executor.rs#L72): The start command reads `PXNA_DAEMON_CONFIG_TEMPLATE`, and `handle_start` creates the file after the process lock and before loading the configuration.

**What to do**
When `pxna.toml` is missing and `PXNA_DAEMON_CONFIG_TEMPLATE` is set, copy the template into the configuration directory without replacing a file that appears meanwhile, then load as now.
Log the creation, and fail with the template's path when it cannot be read.
Add tests for the created file, an existing file left unchanged, and the missing variable.

**Completion criterion**
The new tests pass, and `cargo make lint` passes.

<a id="s-2"></a>
### Step 2. Bake the Template and the Init Script into the Image

**Locations to change**
[Dockerfile#L45](../../Dockerfile#L45): the directories, the template, and the environment of the final stage.
[config/pxna.toml.example#L1](../../config/pxna.toml.example#L1): the header comment.
New `packaging/docker/pxna-init`: the script that the `init` service runs as root.

**What to do**
Copy the template to `/opt/pxna/pxna.toml.example`, set `PXNA_DAEMON_CONFIG_TEMPLATE` to it, and stop copying it to `/config/pxna.toml`.
Install the init script as `/usr/local/bin/pxna-init`; it creates `/pxna/config` and `/pxna/state` and gives them to `PXNA_UID:PXNA_GID`, defaulting to `1000:1000`.
Rewrite the template's header for the new location of the configuration.

**Completion criterion**
In an image built locally, `docker run --rm -e PXNA_UID=1234 -e PXNA_GID=1234 -v <empty dir>:/pxna --user 0:0 --entrypoint pxna-init <image>` leaves `config` and `state` owned by `1234:1234`, and starting the daemon with an empty `/config` creates `/config/pxna.toml`.

<a id="s-3"></a>
### Step 3. Shrink `compose.yaml` and the Scripts

**Locations to change**
[compose.yaml#L10](../../compose.yaml#L10): the `init` service and the mounts of the daemon.
[start.sh#L9](../../start.sh#L9), [start-from-source.sh#L8](../../start-from-source.sh#L8): the copy of the template.
[compose.override.yaml.example#L3](../../compose.override.yaml.example#L3), [.env.example#L8](../../.env.example#L8), [stop.sh#L2](../../stop.sh#L2): the comments that name the configuration file.

**What to do**
Run `pxna-init` in the `init` service with `PXNA_UID` and `PXNA_GID` passed as its environment, mount `./.pxna/config` at `/config` and `./.pxna/state` at `/state` in the daemon, and remove the tmpfs and the read-only mount of `config/pxna.toml`.
Remove the copy from `start.sh` and `start-from-source.sh`, and point every comment that names `config/pxna.toml` at `.pxna/config/pxna.toml`.

**Completion criterion**
`rg -nP '(?<!\.pxna/)config/pxna\.toml|tmpfs|cp .*pxna\.toml' compose.yaml .env.example compose.override.yaml.example start.sh stop.sh start-from-source.sh` prints nothing, and `./start-from-source.sh` in a clone without `.pxna` and `config/pxna.toml` starts Pxna, whose health endpoint answers.

<a id="s-4"></a>
### Step 4. Attach the Compose Bundle and Test the First Start

**Locations to change**
[release.yml#L94](../../.github/workflows/release.yml#L94): the smoke test of the image job.
[release.yml#L271](../../.github/workflows/release.yml#L271): the publication job.

**What to do**
Start the smoke-test container with an empty configuration directory mounted at `/config`, so the daemon creates `pxna.toml` from the image's template.
In the publication job, pack the five files of the compose bundle into `pxna-<tag>-compose.tar.gz`, attest it with the Windows package, and upload it to the Release.

**Completion criterion**
A manual run of the `release` workflow on the work branch passes the image job on both architectures with every check line.

<a id="s-5"></a>
### Step 5. Update README and Verify with a Prerelease

**Locations to change**
[README.md](../../README.md#running-in-docker): running in Docker, adding Libraries, and building from source.
[design.md §12](../design.md#12-current-state-and-remaining-work): the current state and the row of M40.

**What to do**
Describe downloading the compose bundle, creating `.env`, running `start.sh`, editing `.pxna/config/pxna.toml`, and updating with `start.sh`.
Push the next `v0.0.0-verify.<n>` tag, run the checks of §6, then delete the Release, the tag, and the package version.

**Completion criterion**
Every row of §6 has its expected result.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `cargo nextest run -p omnius-pxna-daemon config:: executor::` in `daemon` | The tests for the created file, the existing file, and the missing variable pass |
| 2 | `rg -nP '(?<!\.pxna/)config/pxna\.toml\|tmpfs\|cp .*pxna\.toml' compose.yaml .env.example compose.override.yaml.example start.sh stop.sh start-from-source.sh` | Nothing is printed |
| 3 | In an empty directory: `gh release download v0.0.0-verify.<n> -R omnius-labs/pxna -p '*-compose.tar.gz'`, `tar xzf pxna-*-compose.tar.gz`, write `.env` from `.env.example` with `PXNA_VERSION=0.0.0-verify.<n>` and `PXNA_CONTENTS_DIR`, `./start.sh`, then `curl -fsS http://127.0.0.1:6050/api/v1/health` and `stat -c '%u %n' .pxna/config/pxna.toml` | The health request succeeds, and the owner is `PXNA_UID` |
| 4 | `gh run view <run of the tag> --log \| grep -E 'smoke:'` | Every check line for amd64 and arm64 |
| 5 | `tar tzf pxna-v0.0.0-verify.<n>-compose.tar.gz` and `gh attestation verify pxna-v0.0.0-verify.<n>-compose.tar.gz -R omnius-labs/pxna` | The five files are listed, and the verification succeeds |
| 6 | `rg -n 'compose.tar.gz\|.pxna/config/pxna.toml' README.md`, `rg -n '^\| M40 ' docs/design.md`, `gh release list -R omnius-labs/pxna \| grep -c verify`, `git ls-remote --tags origin 'v0.0.0-verify.*'`, and `gh api --paginate /orgs/omnius-labs/packages/container/pxna/versions --jq '[.[] \| select(any(.metadata.container.tags[]; startswith("0.0.0-verify")))] \| length'` (needs `read:packages`) | README has both, M40 is Done, both counts are `0`, and `git ls-remote` prints nothing |

Conditions 3 to 5 are checked before Step 5 deletes the verification Release.

## 7. Risks and Rollback

**The verification Release and package version** are outside git, so `git revert` does not remove them.
Delete the Release and its tag with `gh release delete <tag> --cleanup-tag`, and the package version with `gh api -X DELETE /orgs/omnius-labs/packages/container/pxna/versions/<id>`, which needs the `delete:packages` scope.
