# A workflow pushes to an organization's container package only when the package grants its repository access

**Source: Verified** (GitHub Container Registry / 2026-12-04)

One item of [knowledge.md](../knowledge.md).

## Fact

A job of `omnius-labs/pxna` with `packages: write` that pushes `ghcr.io/omnius-labs/pxna` with the workflow's `GITHUB_TOKEN` fails with `denied: permission_denied: read_package` when a package of that name already exists in the organization and does not grant this repository access.
When no package of that name exists, the first push creates it, and the new package was public from that push; this repository is public as well.
This was observed with the organization's settings that allow public and private packages and give new packages "Inherit access from source repository".

## Evidence

The first attempt of the tag run https://github.com/omnius-labs/pxna/actions/runs/47320999956 on 2026-12-04 failed both image jobs at the push with `failed to push ghcr.io/omnius-labs/pxna: denied: permission_denied: read_package`, while an older `pxna` package of the organization existed without access for this repository.
After the owner deleted that package, the second attempt of the same run pushed, created a new package, and succeeded, and `docker buildx imagetools inspect` without logging in to `ghcr.io` read the pushed version right after the run.

## Implications

The image job of the `release` workflow pushes by digest with `GITHUB_TOKEN` ([design.md §9.3](../design.md#93-distribution)), and `compose.yaml` relies on the package being public ([design.md §11.1](../design.md#run-the-published-image-from-composeyaml)).
If the package is deleted or created by hand, it has to grant this repository access before the next version tag, or the image jobs fail at the push.
