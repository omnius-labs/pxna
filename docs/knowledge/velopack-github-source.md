# Velopack's Rust GithubSource reads `releases.{channel}.json` from the ten newest Releases by asset name and checks each package's checksum

**Source: Literature only** (velopack 1.2.161 source code / 2026-12-09)

One item of [knowledge.md](../knowledge.md).

## Fact

`GithubSource::new(repo_url, access_token, prerelease)` of the `velopack` crate takes the first page of ten Releases that the GitHub API lists for the repository, sorts them by publication time, and drops prereleases unless `prerelease` is true.
For each of them it looks for an asset whose name is `releases.{channel}.json`, compared without case, and merges the assets of every feed it can read; a Release without that asset is skipped.
It downloads a package by finding the asset with the package's file name in any of those Releases, using the asset's browser download URL when no token is given.
Only the asset names matter, so a Release that another tool created and uploaded to serves as well as one created by `vpk upload github`.
Without a token, the GitHub API allows 60 requests per hour per IP address.
`UpdateManager` checks the size of every downloaded full or delta package, and its SHA256 when the feed has one, otherwise its SHA1.

This holds for the GitHub source of the Rust crate; the documentation says that `vpk download github` has to fetch the latest Release before `vpk pack` can build a delta package, and that a Release should carry one full package and one delta package.

## Evidence

The source of the crate, downloaded from https://crates.io/api/v1/crates/velopack/1.2.161/download and read on 2026-12-09.

- `src/sources/github.rs`: `GithubSource::new`, `get_releases` with `per_page=10`, the sort by `published_at`, the prerelease filter, and `get_asset_url_from_name`
- `src/sources/mod.rs`: `get_git_release_feed`, which builds `releases.{channel}.json` and skips a Release whose feed it cannot find or parse
- `src/manager.rs`: `verify_package_checksum`, which checks the size, then SHA256 when the feed has it and SHA1 otherwise

The documentation pages, read the same day: https://docs.velopack.io/integrating/update-sources for the rate limit and the `prerelease` flag, https://docs.velopack.io/distributing/github-actions for `vpk download github` before `vpk pack`, and https://docs.velopack.io/packaging/deltas for one full and one delta package per Release.

## Implications

The tray reads updates from the same GitHub Releases that the `release` workflow publishes, and the workflow uploads the feed and the packages with its own publication job instead of `vpk upload github`, so the image, the Windows package, and the compose bundle stay in one Release and one attestation step ([design.md §9.3](../design.md#93-distribution), [design.md §11.1](../design.md#install-the-windows-package-with-velopack)).
Prereleases are invisible to the tray as long as it passes `prerelease = false`, which keeps a verification tag such as `v0.0.0-verify.1` from reaching owners ([design.md §9.5](../design.md#95-updates)).
The checksums come from the same Release as the packages, so they protect against a broken download, not against a replaced Release; that is why the owner can check the attestation by hand ([design.md §9.5](../design.md#95-updates)).
