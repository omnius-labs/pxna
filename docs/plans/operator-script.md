# Operate the Container with One Script

## 1. About This Plan

This work replaces `start.sh`, `stop.sh`, and `start-from-source.sh` with `pxna.sh`, writes the smoke test and the image tags of the `release` workflow in Python under `scripts/`, renames `packaging/` to `packs/`, and packs the compose bundle in every run of the `release` workflow so that the smoke test runs the file that ships.
It is M43 of [design.md §12.2](../design.md#122-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [design.md §9.3](../design.md#93-distribution) | What the compose bundle holds and how the `release` workflow verifies it |
| [design.md §9.5](../design.md#95-updates) | The step that applies an update of the image |
| [design.md §11.1](../design.md#111-decided) | The decisions and reasons listed in §4.1 |
| [CI Design](../design/ci.md#32-change-scope) | The scope and the job that test the scripts |
| [knowledge.md](../knowledge.md) | The Python that the runners provide |
| [terms.md](../terms.md) | The compose bundle |
| [README.md](../../README.md) | How an operator runs the image |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-12-10 / Target commit `4cee93c`

## 2. Purpose and Completion Conditions

An operator starts, updates, reconfigures, and stops Pxna and follows its log with one script whose subcommands name the action, and a release is published only after its smoke test has run, on both architectures, the compose bundle that the release attaches.

### 2.1 Completion Conditions

1. `pxna.sh` without a subcommand or with an unknown one prints a usage that names `start`, `update`, `restart`, `stop`, `logs`, and `build`, runs no `docker` command, and exits with status 2; `start.sh`, `stop.sh`, `start-from-source.sh`, `compose.source.yaml`, and `packaging/` do not exist
2. In a directory that holds only the unpacked compose bundle and an `.env`, `./pxna.sh start` starts Pxna, `./pxna.sh restart` after an edit of `listen_addr` in `.pxna/config/pxna.toml` makes the daemon answer on the new port, `./pxna.sh logs` prints the daemon's log, `./pxna.sh stop` leaves no container and keeps `.pxna`, and `./pxna.sh build` prints that it needs a clone and exits non-zero
3. `./pxna.sh update` pulls the image that `PXNA_VERSION` names and recreates the daemon's container on it
4. In a clone with a `compose.override.yaml`, `./pxna.sh build` builds `pxna:local` from source, starts it with the override's mounts, and the daemon answers the health endpoint
5. The `ci` workflow runs the unit tests of `scripts/` for a change under `scripts/` or to `pxna.sh`, the tests of `pxna.sh` cover each subcommand with fake `docker` and `git` commands, and the tests of `scripts/image_tags.py` cover the tags that `image-tags.sh` accepted and rejected
6. A manual run of the `release` workflow on the work branch packs a compose bundle of `pxna.sh`, `compose.yaml`, `.env.example`, and `compose.override.yaml.example` with `pxna.sh` executable, its smoke test runs that bundle and prints every check line on amd64 and arm64 and every check line except `heif-dec` on Windows, and each smoke-test step of the workflow is one call of `scripts/smoke_test.py`
7. README describes `pxna.sh`, design.md §12.2 marks M43 Done, the plans `container-release` and `docker-setup-without-clone` are folded, and no file outside `docs/plans/` names `start.sh`, `stop.sh`, `start-from-source.sh`, `compose.source.yaml`, `packaging/`, `smoke-test.sh`, or `image-tags.sh`, except design.md §11.1, which records the decisions that replaced them, and the row of M43

### 2.2 Non-Goals

- Linting the Python scripts with ruff or `pxna.sh` with shellcheck; the scripts are few, and a linter would add a setup step to the `ci` workflow.
- A verification Release; the publication job only downloads the bundle instead of packing it, and the next version tag runs it first.
- The Windows installer and its smoke test (M42), and packages of other platforms under `packs/`.
- Changing what `compose.yaml` runs or mounts.

## 3. Current State

`start.sh` pulls the image and runs `docker compose up -d` ([start.sh#L9](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/start.sh#L9), [start.sh#L10](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/start.sh#L10)), and `stop.sh` runs `docker compose down` ([stop.sh#L8](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/stop.sh#L8)).
`start-from-source.sh` initializes the submodules and passes `compose.source.yaml`, and `compose.override.yaml` when it exists, to `docker compose up --build -d` ([start-from-source.sh#L8](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/start-from-source.sh#L8), [start-from-source.sh#L11](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/start-from-source.sh#L11)).
No script restarts a running container, and `docker compose up -d` leaves one as it is while its image and the compose files are unchanged, so README has the operator type `docker compose restart pxna` after an edit of `pxna.toml` ([README.md](../../README.md#running-in-docker)).
The `Dockerfile` copies the `init` service's script from `packaging/docker/pxna-init` ([Dockerfile#L48](../../Dockerfile#L48)).
`packaging/smoke-test.sh` is bash that needs curl and jq and takes the commands that run ffmpeg and restart the daemon as strings ([smoke-test.sh#L16](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/packaging/smoke-test.sh#L16)).
The image job starts the container, compares `pxna.toml` with the template, prints the log on a failure, and removes the container in the workflow itself ([release.yml#L94](../../.github/workflows/release.yml#L94)), and the Windows job starts the daemon and restarts it with `taskkill` there ([release.yml#L249](../../.github/workflows/release.yml#L249)).
`packaging/image-tags.sh` checks the tag in POSIX sh, and no test runs it ([image-tags.sh#L20](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/packaging/image-tags.sh#L20)).
The publication job packs the compose bundle from the checkout after the smoke tests ([release.yml#L350](../../.github/workflows/release.yml#L350)), so no run before a tag checks the archive.
The Windows job copies the package's files from `packaging/windows` ([release.yml#L223](../../.github/workflows/release.yml#L223)).
The `ci` workflow has the scopes `daemon`, `ui`, and `interface`, and none covers scripts ([ci.yml#L69](../../.github/workflows/ci.yml#L69)).

So an operator has to remember compose commands beyond the scripts, and what the `release` workflow tests is spread over inline steps and a bundle that no run checks before a tag.

## 4. Change Policy

Add `pxna.sh` beside `compose.yaml` and remove the three scripts, then write the image tags and the smoke test in Python.
A new `bundle` job packs the archive that the image job's smoke test unpacks and runs and that the publication attests and uploads.
`packaging/` becomes `packs/` with only the files of the Windows package, and the init script moves into the `Dockerfile`.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| The operator runs the containers through `pxna.sh` and its subcommands `start`, `update`, `restart`, `stop`, `logs`, and `build`, and the compose bundle holds it instead of `start.sh` and `stop.sh` | [design.md §11.1](../design.md#operate-the-container-with-pxnash) |
| The scripts of the `release` workflow are Python on the standard library in `scripts/`, tested by the `ci` workflow; the files of a package are in `packs/<distribution>/` | [design.md §11.1](../design.md#write-the-release-scripts-in-python-without-dependencies) |
| Every run packs the compose bundle once, the image's smoke test runs it with `pxna.sh`, and the publication attests and uploads that file | [design.md §11.1](../design.md#publish-the-container-only-after-verifying-both-architectures) |
| The step that applies an update of the image is `./pxna.sh update` | [design.md §9.5](../design.md#95-updates) |

### 4.2 Scope of Impact

`pxna.sh`, `compose.build.yaml`, and `scripts/` are added, and `start.sh`, `stop.sh`, `start-from-source.sh`, `compose.source.yaml`, and `packaging/` are removed.
The `Dockerfile`, `.dockerignore`, `.gitignore`, the comments of `compose.yaml`, `.env.example`, and `compose.override.yaml.example`, both workflows, [CI Design](../design/ci.md#32-change-scope), README, and the plan `windows-tray-installer` change.
The image changes only in where `pxna-init` comes from.
Externally, the compose bundle holds `pxna.sh` instead of `start.sh` and `stop.sh`, and the operator's commands change; no operation depends on the old ones, so compatibility is not kept.
The compose bundle is already in [terms.md](../terms.md).

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Write the image tags in Python and test `scripts/` in `ci` | - | In progress |
| [2](#s-2) | Replace the three scripts with `pxna.sh` | - | Done |
| [3](#s-3) | Write the smoke test in Python | 2 | Done |
| [4](#s-4) | Pack the bundle in every run and call the scripts from `release` | 1, 3 | Done |
| [5](#s-5) | Verify, record the state, and fold the finished plans | 4 | In progress |

<a id="s-1"></a>
### Step 1. Write the Image Tags in Python and Test `scripts/` in `ci`

**Locations to change**
New `scripts/image_tags.py`: prints the image tags of a Git tag, as [image-tags.sh#L1](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/packaging/image-tags.sh#L1) does.
New `scripts/test_image_tags.py`: its unit tests.
[ci.yml#L69](../../.github/workflows/ci.yml#L69): the scopes; [ci.yml#L322](../../.github/workflows/ci.yml#L322): `gate`.
[ci.md §3.2](../design/ci.md#32-change-scope), [ci.md §4](../design/ci.md#4-jobs), [ci.md §7](../design/ci.md#7-runtime-conventions), [ci.md §9](../design/ci.md#9-current-state-and-remaining-work): the scope, the job, its time limit, and the current state.
[.gitignore#L1](../../.gitignore#L1): the bytecode that the tests leave.

**What to do**
Accept and reject the same tags as `image-tags.sh`, print the same lines, and exit with the same statuses; `image-tags.sh` stays until Step 4 switches the workflow.
Test the release and prerelease tags it accepts and the forms it rejects: no `v`, leading zeros, empty or zero-led numeric prerelease identifiers, and build metadata.
Add the scope `scripts` for files under `scripts/`, a Linux job that runs `python3 -m unittest discover -s scripts`, and that job to `gate`, and describe them in CI Design.
Ignore `__pycache__/`.

**Completion criterion**
`python3 -m unittest discover -s scripts` passes locally and leaves `git status` clean, the `ci` run of the pull request passes the new job, and CI Design lists the scope and the job as implemented.

<a id="s-2"></a>
### Step 2. Replace the Three Scripts with `pxna.sh`

**Locations to change**
[start.sh#L1](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/start.sh#L1), [stop.sh#L1](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/stop.sh#L1), [start-from-source.sh#L1](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/start-from-source.sh#L1): deleted.
[compose.source.yaml#L1](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/compose.source.yaml#L1): renamed to `compose.build.yaml`.
New `pxna.sh`: the script of the compose bundle.
[Dockerfile#L48](../../Dockerfile#L48), [pxna-init#L1](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/packaging/docker/pxna-init#L1): the init script, written into the `Dockerfile`.
[.dockerignore#L20](../../.dockerignore#L20), [compose.yaml#L1](../../compose.yaml#L1), [.env.example#L3](../../.env.example#L3), [compose.override.yaml.example#L2](../../compose.override.yaml.example#L2), [Dockerfile#L16](../../Dockerfile#L16): the names of the scripts and the override.
[release.yml#L355](../../.github/workflows/release.yml#L355): the files of the compose bundle.
[README.md](../../README.md#running-in-docker): running in Docker, adding Libraries, and building from source.

**What to do**
`pxna.sh` runs `docker compose` in its own directory: `start` runs `up -d`, `update` runs `pull` and then `up -d`, `restart` restarts the `pxna` service, `stop` runs `down`, and `logs` follows the `pxna` service; extra arguments go to that command.
`build` initializes the submodules and runs `up --build -d` with `compose.yaml`, `compose.build.yaml`, and `compose.override.yaml` when it exists; without the `Dockerfile` or `compose.build.yaml` beside it, it prints that it needs a clone and exits non-zero.
Without a subcommand or with an unknown one, it prints the usage and exits with status 2.
Write `pxna-init` into the `Dockerfile` with `COPY --chmod=0755 <<EOF`, pack `pxna.sh` instead of `start.sh` and `stop.sh` in the publication, so that no state between the steps publishes a bundle of removed files, and point every comment and README at `pxna.sh` and `compose.build.yaml`.

**Completion criterion**
With an image built locally from the branch, the checks of conditions 1 to 4 in §6 have their expected results.

<a id="s-3"></a>
### Step 3. Write the Smoke Test in Python

**Locations to change**
New `scripts/smoke_test.py`: replaces [smoke-test.sh#L1](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/packaging/smoke-test.sh#L1), which stays until Step 4 switches the workflow.

**What to do**
Run the checks of `smoke-test.sh` with `urllib` and print one `smoke:` line per passed check.
The subcommand `docker` takes the bundle, the image, the template, and a work directory: it unpacks the bundle into an empty directory, tags the image under `ghcr.io/omnius-labs/pxna`, writes `.env` with that tag, a contents directory, and the caller's user and group, and runs `./pxna.sh start`.
It runs ffmpeg and `heif-dec` with `docker compose exec`, compares `.pxna/config/pxna.toml` with the template, and restarts with `./pxna.sh restart`.
The subcommand `windows` takes the unpacked package, starts `pxna-daemon.exe start --config-dir .` in it, and restarts by stopping that process and starting it again.
On a failure both print the daemon's log, and both always stop the daemon; `docker` also removes the containers, the image tag, and the directory it created, and `windows` leaves its logs and the test video in the unpacked copy.

**Completion criterion**
Against an image built locally and a bundle packed as the workflow packs it, `python3 scripts/smoke_test.py docker` prints every check line, exits 0, and leaves no container; with another file as the template, it exits non-zero after printing the daemon's log.

<a id="s-4"></a>
### Step 4. Pack the Bundle in Every Run and Call the Scripts from `release`

**Locations to change**
[release.yml#L16](../../.github/workflows/release.yml#L16): a new `bundle` job.
[release.yml#L94](../../.github/workflows/release.yml#L94), [release.yml#L249](../../.github/workflows/release.yml#L249): the smoke tests.
[release.yml#L223](../../.github/workflows/release.yml#L223): the files of the Windows package.
[release.yml#L318](../../.github/workflows/release.yml#L318), [release.yml#L350](../../.github/workflows/release.yml#L350): tagging the image and the compose bundle in the publication.
[image-tags.sh#L1](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/packaging/image-tags.sh#L1), [smoke-test.sh#L1](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/packaging/smoke-test.sh#L1): deleted; [packaging/windows](https://github.com/omnius-labs/pxna/blob/4cee93c3e64efee9a2d22b85b7a778f114767e7a/packaging/windows/README.txt#L1): moved to `packs/windows`.
[README.md](../../README.md#running-on-windows-portable), [windows-tray-installer.md](./windows-tray-installer.md#42-scope-of-impact): the paths under `packaging/windows`.

**What to do**
The `bundle` job packs `pxna-<version>-compose.tar.gz` with the options of the current step, where `<version>` is the tag or `dev-run-<run number>`, and uploads it as the artifact `compose-bundle`.
The image job waits for it and runs `scripts/smoke_test.py docker` with it, and the Windows job runs `scripts/smoke_test.py windows` on the unpacked zip.
The publication downloads the bundle into `dist` instead of packing it, and tags the image with `scripts/image_tags.py`.
Point README and the plan of M42 at `packs/windows`.

**Completion criterion**
A manual run of the `release` workflow on the work branch has the results of condition 6 in §6.

<a id="s-5"></a>
### Step 5. Verify, Record the State, and Fold the Finished Plans

**Locations to change**
[design.md §12](../design.md#12-current-state-and-remaining-work): the current state and the row of M43.
`docs/plans/container-release.md` and `docs/plans/docker-setup-without-clone.md`, which this step deletes and so are named without links, and their rows in [plans.md](../plans.md#2-plan-list): folded.

**What to do**
Run the checks of §6 that the earlier steps have not run, and record the state of M43 in design.md §12.
Fold the two finished plans after moving into the design documents what they hold that outlives them, and remove this plan's dependency on `docker-setup-without-clone` from §4.1 and `docs/plans.md`.

**Completion criterion**
Every row of §6 has its expected result.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `ls -d start.sh stop.sh start-from-source.sh compose.source.yaml packaging`, then `d=$(mktemp -d) && printf '#!/bin/sh\necho "$@" >> %s/calls\n' "$d" > "$d/docker" && chmod +x "$d/docker"`, `PATH="$d:$PATH" ./pxna.sh; echo $?`, `PATH="$d:$PATH" ./pxna.sh frobnicate; echo $?`, and `cat "$d/calls"; rm -r "$d"` | `ls` finds none of them; both runs print the usage with the six subcommands and `2`; `cat` finds no `calls` file |
| 2 | In a directory on the Docker host's file system that holds the bundle packed as the `bundle` job packs it, unpacked, and an `.env` with `PXNA_CONTENTS_DIR` and with `PXNA_VERSION` naming an image built from the branch and tagged under `ghcr.io/omnius-labs/pxna`: `./pxna.sh start && sleep 15 && docker compose exec -T pxna curl -fsS http://127.0.0.1:6050/api/v1/health`; `sed -i 's/0.0.0.0:6050/0.0.0.0:6051/' .pxna/config/pxna.toml && ./pxna.sh restart && sleep 15 && docker compose exec -T pxna curl -fsS http://127.0.0.1:6051/api/v1/health`; `timeout 10 ./pxna.sh logs`; `./pxna.sh stop && docker compose ps -aq && ls .pxna`; `./pxna.sh build; echo $?` | Both health requests print `{"result":true}`, `logs` prints the daemon's lines, `docker compose ps -aq` prints nothing and `ls` prints `config` and `state`, and `build` prints that it needs a clone and a non-zero status |
| 3 | In the same directory, `docker tag <image built from the branch> ghcr.io/omnius-labs/pxna:0.1.0` and `PXNA_VERSION=0.1.0` in `.env`: `./pxna.sh update`, then `docker inspect -f '{{.Image}}' "$(docker compose ps -aq pxna)"`, `docker image inspect -f '{{.Id}}' ghcr.io/omnius-labs/pxna:0.1.0`, and `docker image inspect -f '{{.Id}}' <image built from the branch>` | The first two print the same ID, and the third prints another, so the container runs the image pulled from the registry |
| 4 | In a clone of the work branch with an `.env` that sets `PXNA_CONTENTS_DIR` and a `compose.override.yaml` that mounts another directory at `/libraries/extra`: `./pxna.sh build; echo $?`, `sleep 15 && docker compose exec -T pxna curl -fsS http://127.0.0.1:6050/api/v1/health`, and `docker inspect -f '{{.Config.Image}} {{range .Mounts}}{{.Destination}} {{end}}' "$(docker compose ps -q pxna)"` | `build` prints `0`, the health request prints `{"result":true}`, and `docker inspect` prints `pxna:local` with `/libraries/extra` among the mounts |
| 5 | `python3 -m unittest discover -s scripts -v` and `gh pr checks <pull request>` | The tests of accepted and rejected tags and of each subcommand of `pxna.sh` pass, and the `scripts` job passes |
| 6 | `gh run view <manual run> -R omnius-labs/pxna --log \| grep -E 'smoke:'`, `gh run download <manual run> -R omnius-labs/pxna -n compose-bundle -D <empty directory>` with `tar tvzf` of the file there, and `grep -n -A8 'name: Smoke test' .github/workflows/release.yml` | Every check line on amd64 and arm64 and every one except `heif-dec` on Windows; the four files, with `pxna.sh` executable; the `run` of each smoke-test step is one call of `scripts/smoke_test.py` |
| 7 | `rg -n 'pxna.sh' README.md`, `rg -n '^\| M43 ' docs/design.md`, `test ! -e docs/plans/container-release.md && test ! -e docs/plans/docker-setup-without-clone.md`, `git grep -n -e container-release -e docker-setup-without-clone -- . ':!docs/plans'`, and `git grep -nP '(?<![\w./-])(start\.sh\|stop\.sh\|start-from-source\.sh\|compose\.source\.yaml\|packaging/\|smoke-test\.sh\|image-tags\.sh)' -- . ':!docs/plans'` | README has `pxna.sh`, M43 is Done, the `test` succeeds, the search for the folded plans prints nothing, and the search for removed names prints only lines of `docs/design.md` in §11.1 and the row of M43 |

`scripts/test_image_tags.py` protects the accepted and rejected Git tags, so that a mistyped tag still publishes nothing.
