# GitHub's latest release is the newest Release that is neither a prerelease nor a draft

**Source: Literature only** (GitHub REST API documentation / 2026-12-09)

One item of [knowledge.md](../knowledge.md).

## Fact

`GET /repos/{owner}/{repo}/releases/latest` returns the most recent Release that is neither a prerelease nor a draft, sorted by `created_at`, which is the date of the commit the Release points to, not the date the Release was drafted or published.
Drafts and prereleases cannot be set as the latest release.

This holds for the REST API of github.com; the order follows the commit date, so a Release made later for an older commit does not become the latest.

## Evidence

The section "Get the latest release" of https://docs.github.com/en/rest/releases/releases, read on 2026-12-09: "The latest release is the most recent non-prerelease, non-draft release, sorted by the created_at attribute."
The parameter `make_latest` on the same page: "Drafts and prereleases cannot be set as latest."

## Implications

The daemon asks this endpoint for the newest release, so a verification tag such as `v0.0.0-verify.1`, which the `release` workflow publishes as a prerelease, never reaches an owner as an update ([design.md §9.5](../design.md#95-updates)).
GitHub orders by the commit date while the notice compares versions, so a patch release of an older line, tagged on an older commit than the newest release, is never returned as the latest.
