# Publish the Container Image with the Windows Package

## 1. About This Plan

This work builds, verifies, and publishes the container image from a version tag in the `release` workflow, together with the Windows zip, and switches `compose.yaml` to the published image.
It is M38 of [design.md §12.2](../design.md#122-roadmap).

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The steps, completion conditions, and scope of this work |
| [design.md §9.3](../design.md#93-distribution) | What is published, from which tag, and how compose runs it |
| [design.md §11.1](../design.md#111-decided) | The decisions and reasons listed in §4.1 |
| [design.md §11.2](../design.md#a-native-macos-package) | The deferred native macOS package |
| [CI Design §2](../design/ci.md#2-responsibilities-and-boundaries) | The boundary between `ci` and the `release` workflow |
| [README.md](../../README.md) | How an operator runs the image and the Windows zip |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Creation Date and Target Commit

Created 2026-12-04 / Target commit `caac0b1`

## 2. Purpose and Completion Conditions

A Linux, NAS, or macOS operator runs a verified release of Pxna by pulling an image, without building Rust, and each release ships the same version as an image and a Windows zip.

### 2.1 Completion Conditions

1. For the tag `vX.Y.Z`, the tag computation gives `X.Y.Z`, `X.Y`, and `latest`; for `vX.Y.Z-<suffix>`, it gives only `X.Y.Z-<suffix>`
2. A prerelease tag `v0.0.0-verify.<n>` publishes `ghcr.io/omnius-labs/pxna:0.0.0-verify.<n>` as one manifest list for `linux/amd64` and `linux/arm64`, leaves `latest` pointing where it pointed before the run, or absent if it was, and creates a prerelease GitHub Release with the Windows zip
3. The job that publishes needs the image verification of both architectures and the Windows verification, it is the only job that can write releases, and the only other job that can write packages is the image job
4. The image of each architecture and the Windows zip pass every check of the smoke test of [design.md §11.1](../design.md#publish-the-container-only-after-verifying-both-architectures) in the run of condition 2, and the smoke test exits non-zero when HLS conversion fails
5. The image digest and the Windows zip published in condition 2 pass `gh attestation verify`
6. A manual run of the `release` workflow, on a branch or with a tag as its ref, verifies the image of both architectures and the Windows zip, and adds no version to the `pxna` container package and no asset to any Release
7. The image published in condition 2 is pulled without logging in to `ghcr.io`
8. In a clone without initialized submodules, `./start.sh` with `PXNA_VERSION` set pulls the published image and the daemon answers its health endpoint, and the build script builds the image from source and starts it the same way
9. README describes running the published image, choosing a version, building from source, and checking attestations; design.md §12 marks M38 Done; and no Release, Git tag, or package version made for verification remains

### 2.2 Non-Goals

- A native macOS package, deferred in [design.md §11.2](../design.md#a-native-macos-package).
- Running Docker Desktop on a real Mac. GitHub's macOS runners cannot start containers, so the arm64 Linux run stands in for it.
- Checking thumbnails through the image socket in the smoke test; the test stays on the REST contract ([design.md §11.1](../design.md#publish-the-container-only-after-verifying-both-architectures)).
- An SBOM, an `edge` tag, or a major version tag ([design.md §11.1](../design.md#111-decided)).
- Deleting untagged versions automatically; §7 gives the manual procedure.
- Pinning actions to commit SHAs, which the [security audit](../reviews/2026-10-24-security-audit.md) left out of its scope.

## 3. Current State

The `release` workflow runs on a `v*` tag and on a manual dispatch ([release.yml#L3](https://github.com/omnius-labs/pxna/blob/470bf8d5197f7ba65eb28a27cce9f608f90bfcb6/.github/workflows/release.yml#L3)).
It builds only the Windows zip, and its smoke test is inline PowerShell that checks the health endpoint and the SPA root ([release.yml#L131](https://github.com/omnius-labs/pxna/blob/470bf8d5197f7ba65eb28a27cce9f608f90bfcb6/.github/workflows/release.yml#L131)).
The `publish` job needs only the Windows job, runs when `github.ref_type` is `tag`, which a manual run with a tag as its ref also satisfies, holds `contents: write`, and creates the Release with `gh` ([release.yml#L181](https://github.com/omnius-labs/pxna/blob/470bf8d5197f7ba65eb28a27cce9f608f90bfcb6/.github/workflows/release.yml#L181)).
No workflow builds or pushes the image, and no workflow, script, or compose file in the history names `ghcr.io` ([design.md §12.1](https://github.com/omnius-labs/pxna/blob/470bf8d5197f7ba65eb28a27cce9f608f90bfcb6/docs/design.md#121-implementation-status)).
`compose.yaml` builds the image as `pxna:local` ([compose.yaml#L9](https://github.com/omnius-labs/pxna/blob/470bf8d5197f7ba65eb28a27cce9f608f90bfcb6/compose.yaml#L9)), and `start.sh` initializes the submodules and runs `docker compose up --build` ([start.sh#L13](https://github.com/omnius-labs/pxna/blob/470bf8d5197f7ba65eb28a27cce9f608f90bfcb6/start.sh#L13)).
The final image runs as `10001:10001` and has a health check on `/api/v1/health` ([Dockerfile#L51](https://github.com/omnius-labs/pxna/blob/470bf8d5197f7ba65eb28a27cce9f608f90bfcb6/Dockerfile#L51)).
At startup the daemon checks the versions of ffmpeg and ffprobe and, outside Windows, the options of `heif-dec`, and refuses to start otherwise ([media_check.rs#L17](https://github.com/omnius-labs/pxna/blob/470bf8d5197f7ba65eb28a27cce9f608f90bfcb6/daemon/entrypoints/daemon/src/media_check.rs#L17)).
`POST /auth/login` and `POST /setup` return a bearer token when `sessionTransport` is `bearer` ([openapi.yaml#L121](https://github.com/omnius-labs/pxna/blob/470bf8d5197f7ba65eb28a27cce9f608f90bfcb6/daemon/openapi.yaml#L121)), so a script can authenticate without the cookie.
GitHub documents that a public package cannot be made private again ([GitHub Docs](https://docs.github.com/en/packages/learn-github-packages/configuring-a-packages-access-control-and-visibility)); the visibility a new package of the organization `omnius-labs` gets is not confirmed and is confirmed in Step 1.
The arm64 standard runner of a public repository is `ubuntu-24.04-arm` with 14 GB of SSD ([GitHub Docs](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)).
The image of `windows-latest` lists Bash 5.3, Git, and jq 1.8.2 but not curl ([Windows2025-Readme.md](https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md)), and the image of `ubuntu-24.04-arm` lists Docker 28.0.4, Buildx 0.39.1, jq, and curl ([Ubuntu2404-Arm64-Readme.md](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2404-Arm64-Readme.md)).
The organization settings that `gh api /orgs/omnius-labs` returns do not include the visibility of a new package.
In the manual run [47306783969](https://github.com/omnius-labs/pxna/actions/runs/47306783969), the curl of Git Bash on `windows-latest` reached the daemon, and after the image build the root file system had 78 GB free on `ubuntu-latest` and 98 GB free on `ubuntu-24.04-arm`, both of 145 GB.
The same run showed that Git Bash rewrites an argument starting with `/` into a Windows path when it calls a Windows program such as jq, so the smoke test builds such a value inside jq.
The organization allows public and private packages and has "Inherit access from source repository" on for new packages; which visibility that gives a new package could not be read in advance, and the owner approved the first push with these settings.
The first attempt of the tag run [47320999956](https://github.com/omnius-labs/pxna/actions/runs/47320999956) failed to push with `denied: permission_denied: read_package`, because an older `pxna` package of the organization did not grant this repository access; after the owner deleted that package, the second attempt created a new one, which was public from its first push, as an anonymous `docker buildx imagetools inspect` showed.

So an operator outside Windows still builds the daemon with Rust to run Pxna, and nothing checks the image before an operator runs it.

## 4. Change Policy

Add an image job to the `release` workflow, run as a matrix on `ubuntu-latest` and `ubuntu-24.04-arm`.
On a tag it pushes the image by digest and tests the pulled digest; on a manual run it loads the image into the runner and tests that.
Move the smoke test into one Bash script that the image jobs and the Windows job run, with the start, the restart, and the ffmpeg command given by the caller.
Rewrite the publication job to wait for every verification, tag the verified digests by a small tag script, create the Release, and attest both outputs.
Then switch `compose.yaml` to the published image and move building from source into an override.

### 4.1 Decisions Assumed

| Decision | Source |
| --- | --- |
| The image and the zip are published from one version tag by one job after every verification; a manual run does not push | [design.md §11.1](../design.md#release-the-image-and-the-windows-package-from-one-version-tag) |
| Each architecture is built on a native runner, pushed by digest, and smoke-tested; the zip runs the same test without `heif-dec` | [design.md §11.1](../design.md#publish-the-container-only-after-verifying-both-architectures) |
| The tags are `X.Y.Z`, `X.Y`, and `latest`, and a prerelease gets only its full version | [design.md §11.1](../design.md#tag-the-image-by-semantic-version) |
| The image digest and the zip are attested with GitHub artifact attestations, without an SBOM | [design.md §11.1](../design.md#attest-the-published-image-and-the-windows-package) |
| `compose.yaml` runs the published image, the package is public, and building from source is an override | [design.md §11.1](../design.md#run-the-published-image-from-composeyaml) |

### 4.2 Scope of Impact

The `release` workflow, `compose.yaml`, `start.sh`, `.env.example`, and README change, and a smoke test script, a tag script, a compose override, and a build script are added.
The daemon, the web client, the `Dockerfile`, and the `ci` workflow do not change.
Externally, `ghcr.io/omnius-labs/pxna` becomes a public package, and `compose.yaml` stops building from source by default; an operator who built locally runs the build script instead, and the configuration and state stay compatible.
No term is added.

## 5. Steps

| No. | Content | Dependencies | State |
| --- | --- | --- | --- |
| [1](#s-1) | Confirm the tools and space on the runners | - | Done |
| [2](#s-2) | Write the smoke test script | - | Done |
| [3](#s-3) | Run the script in the Windows job | 1, 2 | Done |
| [4](#s-4) | Build and verify the image on both architectures | 1, 2 | Done |
| [5](#s-5) | Publish the verified outputs together | 3, 4 | Done |
| [6](#s-6) | Make the package public | 5 | Done |
| [7](#s-7) | Run the published image from compose | 6 | Done |
| [8](#s-8) | Update the documents and remove the verification releases | 7 | In progress |

<a id="s-1"></a>
### Step 1. Confirm the Tools and Space on the Runners

**Locations to change**
None. The findings are written into §3 of this document.

**What to do**
Confirm that `windows-latest` has Bash, curl, and jq for the script of Step 2, and that `ubuntu-24.04-arm` has Docker with buildx and enough free space for the daemon's build in the `Dockerfile`.
Confirm in the settings of `omnius-labs` which visibility a new container package gets, and that no `pxna` package exists yet; if a new package would be public, set it to private before Step 4 pushes, so that nothing is public before Step 6.
If a premise does not hold, rewrite Steps 2 to 6 before starting them.

**Completion criterion**
§3 states, for each runner, whether each tool is present and the free space after the build, and the visibility a new package of `omnius-labs` gets, each with the run, setting, or document it came from.

<a id="s-2"></a>
### Step 2. Write the Smoke Test Script

**Locations to change**
New `packaging/smoke-test.sh`: the smoke test for both the image and the zip.
New `packaging/image-tags.sh`: prints the image tags for a Git tag (condition 1).

**What to do**
The smoke test takes the daemon's base URL, the Library id and the host directory behind it, the command that runs ffmpeg, the command that restarts the daemon, and an optional command that runs `heif-dec`.
It makes a short video with ffmpeg in the Library, then runs the checks of [design.md §11.1](../design.md#publish-the-container-only-after-verifying-both-architectures) in order with a bearer token, prints one line starting with `smoke:` per passed check, and exits non-zero at the first failure with the response it got.
The tag script follows [design.md §11.1](../design.md#tag-the-image-by-semantic-version) and rejects a tag that is not `v` and a semantic version.
The local Docker daemon runs in another container, which neither shares the paths for bind mounts nor publishes ports to the shell that runs the script, so the mounts and user of `compose.yaml` and `docker restart` are checked by the run of Step 4.

**Completion criterion**
Inside an image built locally from the `Dockerfile`, with the daemon started and restarted in the same container by the caller's commands, the smoke test exits 0 and prints every check; with `[video] encoder` set to a nonexistent encoder, it exits non-zero at the HLS check; the tag script prints the tags of condition 1 for `v1.2.3` and `v1.2.3-rc.1` and fails for `1.2.3`.

<a id="s-3"></a>
### Step 3. Run the Script in the Windows Job

**Locations to change**
[release.yml#L241](../../.github/workflows/release.yml#L241): the smoke test of the Windows job.

**What to do**
Replace the inline PowerShell check with the script, run in Bash.
Start the daemon from the unpacked package as now, place the video in the package's `library`, pass the package's `ffmpeg/ffmpeg.exe`, and restart by stopping the process and starting it again; pass no `heif-dec` command.
Build the web client in the Windows job, its only user, instead of a separate `web` job, so that the jobs form `[image, windows] → publish` and the graph of a run shows no edge that only seems to run from the image job to the Windows job.

**Completion criterion**
A manual run of the `release` workflow on the work branch passes the Windows job, and its log has the line of every check except `heif-dec`.

<a id="s-4"></a>
### Step 4. Build and Verify the Image on Both Architectures

**Locations to change**
[release.yml#L20](../../.github/workflows/release.yml#L20): a new image job before the Windows job.

**What to do**
Run the job as a matrix on `ubuntu-latest` and `ubuntu-24.04-arm` with buildx, passing the version to `PXNA_BUILD_VERSION`.
On a push of a tag, push to `ghcr.io/omnius-labs/pxna` by digest without a tag, pull that digest, run the smoke test against it, and upload the digest as an artifact; this job holds `packages: write`.
On a manual run, whatever its ref, load the image into the runner without pushing and run the smoke test against it.
Start the container with the mounts and user of `compose.yaml`, restart it with `docker restart`, and run `ffmpeg` and `heif-dec` inside it.

**Completion criterion**
A manual run on the work branch passes the image job on both runners, each log has the line of every check, and the log shows no push.

<a id="s-5"></a>
### Step 5. Publish the Verified Outputs Together

**Locations to change**
[release.yml#L271](../../.github/workflows/release.yml#L271): the `publish` job.

**What to do**
Make the job need the image job and the Windows job, run it only when `github.event_name` is `push` and `github.ref_type` is `tag`, and give it `contents: write`, `packages: write`, `id-token: write`, and `attestations: write`, keeping `contents: read` at the top.
Tag the two digests as one manifest list with the tags of `image-tags.sh`, create or update the Release as now, and attest the manifest digest and the zip with `actions/attest-build-provenance`.
Record the digest of `latest` if it exists, then push the tag `v0.0.0-verify.2` from the work branch to run it.

**Completion criterion**
The run for `v0.0.0-verify.2` succeeds, `docker buildx imagetools inspect ghcr.io/omnius-labs/pxna:0.0.0-verify.2` lists `linux/amd64` and `linux/arm64`, the prerelease Release has the zip, and `latest` points where it did before the run, or is still absent.

<a id="s-6"></a>
### Step 6. Make the Package Public

**Locations to change**
The package settings of `ghcr.io/omnius-labs/pxna` on GitHub. No file changes.

**What to do**
Connect the package to the repository if it is not, and change its visibility to public, as [design.md §11.1](../design.md#run-the-published-image-from-composeyaml) decides; this cannot be undone (§7).

**Completion criterion**
After `docker logout ghcr.io`, `docker pull ghcr.io/omnius-labs/pxna:0.0.0-verify.2` succeeds.

<a id="s-7"></a>
### Step 7. Run the Published Image from Compose

**Locations to change**
[compose.yaml#L6](../../compose.yaml#L6): the image of both services.
[start.sh#L14](../../start.sh#L14): the submodules and the build.
[.env.example](../../.env.example#L1): a new `PXNA_VERSION` setting.
New `compose.source.yaml`: the override that builds from the `Dockerfile`.
New `start-from-source.sh`: initializes the submodules and starts with the override.

**What to do**
Set both services to `ghcr.io/omnius-labs/pxna:${PXNA_VERSION:-latest}` without `build`, make `start.sh` pull and start without touching the submodules, and move the build and `pxna:local` into the override.
Document `PXNA_VERSION` in `.env.example`.

**Completion criterion**
In a fresh clone whose `git submodule status` lines all start with `-`, `PXNA_VERSION=0.0.0-verify.2 ./start.sh` starts the daemon and `curl -fsS http://127.0.0.1:6050/api/v1/health` succeeds; after `./stop.sh`, `./start-from-source.sh` builds and starts the image, and the same request succeeds.

<a id="s-8"></a>
### Step 8. Update the Documents and Remove the Verification Releases

**Locations to change**
[README.md](../../README.md#running-in-docker): running in Docker.
[README.md](../../README.md#running-on-windows-portable): running on Windows.
[design.md](../design.md#121-implementation-status) §12.1 and §12.2, and [CI Design §9](../design/ci.md#9-current-state-and-remaining-work).

**What to do**
Describe running the published image, choosing a version with `PXNA_VERSION`, building from source with `start-from-source.sh`, and checking the image and the zip with `gh attestation verify`.
Replace the sentences of §12.1 and CI Design §9 that say the image is not built, and mark M38 Done.
Delete the Releases and tags `v0.0.0-verify.*`, and the package versions they published, including untagged ones (§7).
The owner deletes the package versions, because that needs the `delete:packages` scope; the Releases and tags are deleted, and the step waits only for the owner.

**Completion criterion**
README has the four topics above, M38 is Done, no Release of the repository has a tag `v0.0.0-verify.*`, `git ls-remote --tags origin 'v0.0.0-verify.*'` prints nothing, and the package has no version tagged `0.0.0-verify.*`.

## 6. Acceptance Verification

| Condition | Command | Expected result |
| --- | --- | --- |
| 1 | `sh packaging/image-tags.sh v1.2.3; sh packaging/image-tags.sh v1.2.3-rc.1; sh packaging/image-tags.sh 1.2.3` | The first prints `1.2.3`, `1.2`, and `latest`; the second prints only `1.2.3-rc.1`; the third exits non-zero |
| 2 | `docker buildx imagetools inspect ghcr.io/omnius-labs/pxna:0.0.0-verify.2`, and `docker buildx imagetools inspect --format '{{json .Manifest.Digest}}' ghcr.io/omnius-labs/pxna:latest` before and after the run | The first lists `linux/amd64` and `linux/arm64`; the second gives the same digest before and after, or fails with not found both times |
| 2 | `gh release view v0.0.0-verify.2 --json isPrerelease,assets` | `isPrerelease` is `true`, and the assets include `pxna-v0.0.0-verify.2-windows-x86_64.zip` |
| 3 | `yq '.jobs.publish.needs, .jobs.publish.if, .jobs.publish.permissions, .permissions' .github/workflows/release.yml` and `yq '.jobs[] \| select(.permissions.packages == "write" or .permissions.contents == "write") \| key' .github/workflows/release.yml` | `needs` names the image job and `windows`; `if` requires the `push` event and a tag; the workflow-level permission is `contents: read`; the second command prints only the image job and `publish`, and of the two only `publish` has `contents: write` |
| 4 | `gh run view <run of condition 2> --log \| grep -E 'smoke:'` | Every check line for amd64 and arm64, and every line except `heif-dec` for Windows |
| 4 | The nonexistent encoder run of Step 2 | Exits non-zero at the HLS check |
| 5 | `gh attestation verify oci://ghcr.io/omnius-labs/pxna:0.0.0-verify.2 -R omnius-labs/pxna` and `gh attestation verify pxna-v0.0.0-verify.2-windows-x86_64.zip -R omnius-labs/pxna` | Both succeed |
| 6 | `gh api /orgs/omnius-labs/packages/container/pxna/versions --jq length` (needs `read:packages`) and `gh release view v0.0.0-verify.2 --json assets --jq '.assets \| length'`; then `gh workflow run release.yml --ref <branch>` and `gh workflow run release.yml --ref v0.0.0-verify.2`, and for each run `gh run watch <run id> --exit-status` and `gh run view <run id> --json jobs --jq '.jobs[] \| select(.name == "publish") \| .conclusion'`; then the two counts again | Both watches exit 0, both runs print `skipped` for `publish`, and neither count changes |
| 7 | `docker logout ghcr.io && docker pull ghcr.io/omnius-labs/pxna:0.0.0-verify.2` | The pull succeeds |
| 8 | The commands of the completion criterion of Step 7 | Both health requests succeed |
| 9 | `rg -n 'PXNA_VERSION\|start-from-source.sh\|attestation verify' README.md`, `rg -n '^\| M38 ' docs/design.md`, `gh api --paginate repos/omnius-labs/pxna/releases --jq '.[].tag_name' \| grep -c '^v0.0.0-verify'`, `git ls-remote --tags origin 'v0.0.0-verify.*'`, and the version list of condition 6 | README has each topic, M38 is Done, the count of Releases is `0`, `git ls-remote` prints nothing, and no `0.0.0-verify.*` version remains |

The run of condition 2 is the one that checks the outputs, so conditions 2, 4, 5, 6, and 7 are checked before Step 8 deletes it.

## 7. Risks and Rollback

**Making the package public** cannot be undone: GitHub does not let a public package become private again.
If the package must stop being available, delete its versions or the package; operators who pulled an image keep their copy.

**Published versions and Releases** are outside git, so `git revert` does not remove them.
Delete a Release and its tag with `gh release delete <tag> --cleanup-tag`, and a package version with `gh api -X DELETE /orgs/omnius-labs/packages/container/pxna/versions/<id>`, which needs the `delete:packages` scope.
A version that an operator already pulled stays on that operator's host.

**Untagged versions** remain when a verification fails after the push by digest.
List them with `gh api /orgs/omnius-labs/packages/container/pxna/versions --jq '.[] | select(.metadata.container.tags == []) | .id'`, and delete those not referenced by a tagged manifest list with the command above.

**Switching `compose.yaml`** is a file change and is undone by `git revert`; the configuration and `.pxna/state` are not touched.
