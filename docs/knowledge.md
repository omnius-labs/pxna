# Pxna External Knowledge

This document lists verified facts about how the libraries and external components Pxna depends on actually behave.
The design documents cover the structure of our own code and design decisions, and [issues.md](./issues.md) covers defects in our own code.

## 1. About This Document

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | List of verified facts about the outside, the subject verified, the source, the last confirmation date |
| [design.md](./design.md#11-division-of-responsibility-between-documents) | Design decisions, invariants, deferred items |
| [terms.md](./terms.md#11-division-of-responsibility-between-documents) | Vocabulary |
| [issues.md](./issues.md) | Confirmed defects |

[design.md](./design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

When the outside changes, rewrite the child, and do not keep descriptions of old versions.
For items whose source is `Literature only`, reread the primary sources every 3 months from the reference date.

## 2. List of External Knowledge

| Item | Target | Source | Last checked |
| --- | --- | --- | --- |
| [The image crate's WebP encoder has only lossless compression](./knowledge/image-webp-encoder.md) | image 0.25.9 | Literature only | 2026-10-03 |
| [libwebp-sys builds the bundled libwebp with cc](./knowledge/libwebp-sys-build.md) | libwebp-sys 0.14.4 | Literature only | 2026-10-03 |
| [webp crate 0.3.1 depends on the 0.9 series of libwebp-sys](./knowledge/webp-crate-libwebp-sys-version.md) | webp 0.3.1 | Literature only | 2026-10-05 |
| [kamadak-exif reads Exif from TIFF, JPEG, HEIF, PNG, and WebP](./knowledge/kamadak-exif-containers.md) | kamadak-exif 0.6.1 | Literature only | 2026-10-03 |
| [Google states that lossy WebP is 25% to 34% smaller than JPEG at the same SSIM](./knowledge/webp-lossy-size.md) | Google's WebP explanation page (as of 2026-10-03) | Literature only | 2026-10-03 |
| [A directory's modification time is updated by creating, deleting, or renaming its direct children](./knowledge/posix-directory-mtime.md) | POSIX.1-2024 | Literature only | 2026-10-03 |
| [The Linux NFS client caches directory attributes for 30 to 60 seconds by default](./knowledge/nfs-attribute-cache.md) | Linux man-pages nfs(5) (as of 2026-10-03) | Literature only | 2026-10-03 |
| [HFS Plus stores filenames in decomposed form, and APFS preserves the normalization used at creation](./knowledge/macos-filename-normalization.md) | TN1150, Apple File System Guide | Literature only | 2026-10-03 |
| [Chromium's directory reading returns 100 entries at a time](./knowledge/chromium-directory-reader.md) | Chromium 155.0.8059.39 | Verified | 2026-10-07 |
| [Chromium shows a leave confirmation when a beforeunload is canceled after an operation](./knowledge/chromium-beforeunload.md) | Chromium 155.0.8059.39 | Verified | 2026-10-07 |
| [Chromium's modal dialog cannot be made full screen, and elements drawn outside the dialog cannot be operated](./knowledge/chromium-modal-dialog-fullscreen.md) | Chromium 154.0.8037.98 | Verified | 2026-10-10 |
| [Radix's confirmation dialog and menu propagate the Esc keydown, and a Tab in a Portal child reaches React ancestors](./knowledge/radix-nested-layer-events.md) | radix-ui 1.6.7 | Verified | 2026-10-10 |
| [ffmpeg 8.1.1 reports the AVIF irot as the Display Matrix rotation and applies it when decoding, and ffmpeg 5.1 to 7.1 ignore irot](./knowledge/ffprobe-heif-rotation.md) | ffmpeg 5.1.9, 6.1.1, 7.1.5, 8.1.1, 9.0.2 | Verified | 2026-10-25 |
| [ffmpeg 8.1 and 9.0 assemble a HEIC tile grid only under the default stream selection, and only ffprobe 9.0 reports its rotation](./knowledge/ffmpeg-heif-tile-grid.md) | ffmpeg 5.1.9, 6.1.1, 7.1.5, 8.1.3, 9.0.2 | Verified | 2026-10-25 |
| [libheif's heif-dec and heif-convert assemble a HEIC tile grid, apply irot, and write TIFF from 1.19 when built with libtiff](./knowledge/libheif-heif-dec.md) | libheif 1.15.1, 1.17.6, 1.19.7, 1.21.2, 1.23.6 | Verified | 2026-10-26 |
| [ffprobe 9.0 shows the alpha and the other auxiliary images of a HEIC as gray video streams, told apart only by grouping and size](./knowledge/ffprobe-heic-auxiliary-images.md) | ffmpeg 9.0.2, libheif 1.23.6 | Verified | 2026-10-26 |
| [ffprobe 9.1 pairs a HEIF image, or each of its tiles, with its alpha in an Alpha stream group and reports the rotation of a tile grid on the group](./knowledge/ffprobe-heif-stream-groups-9-1.md) | ffmpeg n9.1-10-g918444b930 | Verified | 2026-12-06 |
| [SQLite's FTS5 trigram tokenizer matches only substrings of 3 or more characters through the index](./knowledge/sqlite-fts5-trigram.md) | SQLite FTS5 documentation, libsqlite3-sys 0.30.1 (SQLite 3.46.0) | Literature only | 2026-10-23 |
| [ffprobe 9.0.2 reports -99 as the level of VP8 and VP9 streams](./knowledge/ffprobe-stream-level.md) | ffmpeg 9.0.2 | Verified | 2026-11-04 |
| [Chromium limits an element's width to 33,554,428 CSS pixels](./knowledge/chromium-scrollable-width.md) | Chromium 156.0.0.0 | Verified | 2026-11-04 |
| [An upsert that fires a trigger turns `INSERT OR IGNORE` in the trigger body into a failure](./knowledge/sqlite-upsert-trigger-conflict.md) | sqlite3 3.51.0, libsqlite3-sys 0.30.1 (SQLite 3.46.0) | Verified | 2026-11-24 |
| [axum's `Json` extractor rejects a body that is not JSON with 400 and one that does not fit the type with 422](./knowledge/axum-json-rejection.md) | axum 0.8.9 | Verified | 2026-11-26 |
| [validator 0.20 cannot derive `Validate` for a nested optional field named `entry`](./knowledge/validator-option-named-entry.md) | validator 0.20.0, validator_derive 0.20.1, openapi-generator 7.23.0 | Verified | 2026-11-28 |
| [openapi-typescript makes a property with a `default` required in the generated types](./knowledge/openapi-typescript-default-required.md) | openapi-typescript 7.13.0 | Verified | 2026-11-28 |
| [Chromium 158 plays HLS in a `<video>` element without Media Source Extensions](./knowledge/chromium-native-hls.md) | Chromium 158.0.0.0 | Verified | 2026-11-28 |
| [A touch that starts on an element with `touch-action: none` gets no browser panning, and `overscroll-behavior` stops pull-to-refresh only on the viewport](./knowledge/touch-action-pull-to-refresh.md) | MDN (2026-04-20, 2026-10-13), Chrome for Developers (Chrome 63 and later) | Literature only | 2026-11-28 |
| [TanStack Router registers a blocker again when its functions change, and only the browser history asks before unloading](./knowledge/tanstack-router-blocker.md) | @tanstack/react-router 1.170.46, @tanstack/history 1.162.5 | Verified | 2026-11-29 |
| [TanStack Query tells its subscribers of a cache change only after the promises that follow it](./knowledge/tanstack-query-notifies-later.md) | @tanstack/query-core 5.105.0 | Verified | 2026-12-03 |
| [TanStack Query keeps the success status of a query whose reread fails until its retries end](./knowledge/tanstack-query-failed-reread.md) | @tanstack/query-core 5.105.0 | Verified | 2026-12-03 |
| [A Radix context menu returns the focus to what had it when the menu opened](./knowledge/radix-menu-returns-focus.md) | @radix-ui/react-focus-scope 1.3.1, @radix-ui/react-menu 2.2.1, @radix-ui/react-context-menu 2.4.1 | Literature only | 2026-12-03 |
| [vpk 1.2.161 names the installer after the channel, defaults to the x86 runtime, and rejects a version below 0.0.1](./knowledge/velopack-vpk-cli.md) | vpk 1.2.161 | Verified | 2026-12-10 |
| [Velopack installs per user, replaces only `current` on an update, and removes the whole install directory on an uninstall](./knowledge/velopack-install-directory.md) | Velopack documentation (as of 2026-12-09) | Literature only | 2026-12-09 |
| [Velopack's Rust GithubSource reads `releases.{channel}.json` from the ten newest Releases by asset name and checks each package's checksum](./knowledge/velopack-github-source.md) | velopack 1.2.161 | Literature only | 2026-12-09 |
| [VelopackApp applies a downloaded newer package on startup unless that is turned off](./knowledge/velopack-apply-on-startup.md) | velopack 1.2.161 | Literature only | 2026-12-09 |
| [GitHub's latest release is the newest Release that is neither a prerelease nor a draft](./knowledge/github-latest-release.md) | GitHub REST API documentation (as of 2026-12-09) | Literature only | 2026-12-09 |
| [Smart App Control blocks unsigned executables without reputation, and no signature gives instant SmartScreen reputation](./knowledge/windows-unsigned-executables.md) | Microsoft Learn (2026-08-17, 2026-09-28, 2026-10-06, 2026-11-10), Microsoft Support (as of 2026-12-09) | Literature only | 2026-12-09 |
| [GitHub's hosted runners for the release workflow come with Python 3.12 or later](./knowledge/github-runner-python.md) | actions/runner-images, images 20261129 | Literature only | 2026-12-10 |
| [A workflow pushes to an organization's container package only when the package grants its repository access](./knowledge/ghcr-package-repository-access.md) | GitHub Container Registry (as of 2026-12-04) | Verified | 2026-12-04 |

The first 2 items, the WebP size item, and the webp crate item are the premises of the decision to output thumbnails as lossy WebP.
The first 2 items hold as a pair, and if image gains a lossy WebP encoder, there is no longer a reason to depend on libwebp-sys.
The kamadak-exif item is independent and is the premise for reading shooting info in an image's media info.
The POSIX modification-time item and the NFS item are the premises of the freshness of listing snapshots, and the NFS item describes the delay before the modification time, for which the POSIX item holds, reaches the client.
The macOS normalization item is the reason names are normalized before matching in name search.
The SQLite trigram item is the premise of how the name index matches terms, and it does not depend on the other items.
The SQLite upsert and trigger item is the premise of how the triggers of the timeline index keep the per-month counts, and it is about the same bundled SQLite as the trigram item but does not depend on it.

The Chromium directory-reading and beforeunload items are the premises of bringing in folders and of the leave confirmation during uploads. They do not depend on the other external component items.
The ffprobe rotation item and the ffmpeg tile grid item are about the same ffmpeg, and are the premises of the decision to return the rotation of images read with ffmpeg as an attribute without swapping the dimensions. The former covers images without tiles and the latter tile grids. The tile grid item is also the premise of bundling ffmpeg 9.0 in the image.
The libheif item is the premise of decoding HEIC with heif-dec and of using TIFF when the build has it. It shares the test images with the ffmpeg tile grid item, and if heif-dec stops assembling grids, HEIC falls back to the behavior that item describes.
The ffprobe auxiliary image item decides which HEIC and AVIF go to heif-dec, and so how often the libheif item's intermediate-file cost is paid. It is about the same ffprobe 9.0 as the tile grid item.
The ffprobe 9.1 stream group item is the premise of reading both the alpha and the tile grid rotation from ffprobe 9.1, which names the alpha with a group and moves the rotation of a tile grid to the group. The daemon reads the 9.0 shapes of the auxiliary image and tile grid items as well, so those items still hold as premises.
The Chromium modal item and the Radix item are the premises of the viewer's full-screen display and of the confirmation dialogs and menus shown inside it, and they hold as a pair. The former describes the reason for drawing into the outer frame element, and the latter describes the processing the key operations inside the outer frame need.
The ffprobe stream level item is the premise of treating a negative `level` as absent in media info. It is about the same ffprobe 9.0 as the rotation and tile grid items, but it does not depend on them.
The Chromium scrollable-width item is the premise of laying out only a window of positions in the viewer's gallery. It is about the same Chromium as the directory-reading, beforeunload, and modal items, but it does not depend on them.
The axum `Json` item is the premise of the statuses with which the generated router rejects a body. It does not depend on the other items.
The validator item and the openapi-typescript item are the premises of how `daemon/openapi.yaml` names optional object properties and writes the defaults of request schemas, the former for the daemon's generated crate and the latter for the web client's types. They do not depend on each other.
The Chromium HLS item is the premise of the defect in which the player cannot report an ended video session. It is about a later Chromium than the other Chromium items, and does not depend on them.
The touch-action item is the premise of keeping pull-to-refresh from starting on the viewer's image area. It does not depend on the other items.
The TanStack Router item is the premise of how the Shelf screen asks before leaving with unsaved changes. It does not depend on the other items.
The two TanStack Query items are the premises of two known defects, one each. They are about the same library, and do not depend on each other.
The Radix context-menu item is the premise of how the items of a context menu move the focus. It is about the same library as the item of the confirmation dialog and menu, at a later version, and does not depend on it.
The three Velopack items are the premises of the Windows package: where it keeps the configuration and state, how the `release` workflow publishes what the tray reads, and why the tray turns off applying updates on startup. They are about the same Velopack, and do not depend on each other.
The GitHub latest release item is the premise of the daemon's update check skipping prereleases. The Velopack GitHub source item reaches the same result for the tray by its own filter, and neither depends on the other.
The unsigned executables item is the premise of deferring the signing of the Windows package. It does not depend on the other items.
The GitHub runner Python item is the premise of running the scripts of the `release` workflow on the runner's Python without a setup step. It does not depend on the other items.
The GitHub Container Registry item is the premise of the image job's push to the package and of the package being public. It does not depend on the other items.
