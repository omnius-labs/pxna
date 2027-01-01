# Pxna Design

## 1. About This Document

This document describes the design of Pxna as a whole.
It covers the daemon, the engine, and the web client.

The intended readers are developers returning after some time away, and AI agents that touch this repository's code.
Build instructions for outside contributors are in `README.md`, and the specification for API users is in `daemon/openapi.yaml`.
This document assumes the vocabulary of [terms.md](./terms.md).
Definitions of words are not in this document.

### 1.1 Division of Responsibility Between Documents

| Document                                      | What it covers                                                                                                                                         |
| --------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| This document                                 | Design rationale, invariants, rejected alternatives, open issues                                                                                       |
| [Storage Layer Design](./design/storage.md)   | Driver contract, conventions for paths and entries, how archives are extracted, limits and caches, the procedure for publishing one entry              |
| [Library Mutation Design](./design/library-mutation.md) | Recording the daemon's own changes, delivering them to observers in order, metadata commands, completion and failure handling |
| [Listing and Search Design](./design/listing.md) | Sorting and filtering of listings, snapshots, name search, the name index, recursion limits                                                         |
| [Thumbnail Design](./design/thumbnail.md)     | Generating thumbnails, sprite sheets, and display images, how representative thumbnails are chosen, generation concurrency, caches                      |
| [Video Playback Design](./design/video.md)    | Media info for images and videos, direct playback, HLS transcoded delivery and transcode sessions                                                       |
| [Image Socket Design](./design/image-socket.md) | The WebSocket that carries thumbnails, sprite sheets, and display images, wanted sets, request classes, delivery, revalidation                     |
| [API Design](./design/api.md)                 | The structure that replaces the API contract in place: resource model, URL hierarchy, method conventions, listings, batch commands, errors, tags, and the mapping from the current paths |
| [Client Design](./design/client.md)           | Screen structure of the web client, behavior of tiles and the viewer, how thumbnails and listings are requested, Entry operations, display preferences |
| [Web UI Design](./design/web-ui.md)           | The rules every screen of the web client follows: how state is shown, keyboard and text input, errors and notifications, narrow screens, text and motion |
| [Timeline Design](./design/timeline.md)       | What is listed in the timeline, timeline dates, the timeline index, aggregation and reading                                                              |
| [Rating and Tag Design](./design/rating-tags.md) | What can be rated and tagged, value rules, storage, following changes, filtering listings, API conventions                                          |
| [CI Design](./design/ci.md)                   | Triggers, change scope, jobs, the platform split, the merge gate, the dependency audit, and the runtime conventions of the workflows                    |
| [terms.md](./terms.md)                        | Definitions of terms, spelling, aliases, boundaries with neighboring terms                                                                              |
| [issues.md](./issues.md)                      | Clear defects confirmed in code and handling policies                                                                                                    |
| [knowledge.md](./knowledge.md)                | Facts verified about the libraries and external components depended on                                                                                   |
| [plans.md](./plans.md)                        | Work in progress and dependencies                                                                                                                        |
| [measurements.md](./measurements.md)          | Measurement records specifying commits and environments, comparison procedures, aggregate values, measurement conditions and limits                      |
| [reviews.md](./reviews.md)                    | History of reviews and transcription status of findings                                                                                                  |
| [core-rs docs/coding/rust](https://github.com/omnius-labs/core-rs/tree/main/docs/coding/rust) | Rust structure and testing conventions. `daemon/refs/core-rs` pins the version that applies |
| [daemon/openapi.yaml](../daemon/openapi.yaml) | API paths, parameters, schemas, status codes                                                                                                             |
| [daemon/sockets/image.schema.json](../daemon/sockets/image.schema.json) | The messages of the image socket and their value ranges                                                                          |
| [README.md](../README.md)                     | Setup procedure and dependent packages                                                                                                                   |

This document does not hold an exhaustive list of API paths or status codes.
Writing it in both places would leave it unclear which is authoritative when the specification moves.
The exception is limited to conventions whose whole can be grasped only in table form, such as "Determining sync and async".
Confirmed defects go in [issues.md](./issues.md) and are not copied into this document.

### 1.2 Tense of This Document

§1 through §11 describe the completed architecture in the present tense.
The gap between the implementation status and the completed form is gathered in §12.
If you want to know what works now, read §12 first.

## 2. What Pxna Is

Pxna is a remote file manager for browsing and operating on files placed on a server from a browser.

The demand this software addresses is wanting to browse and manage files on a home server quickly from a smartphone app.
It started from the fact that looking at an existing NAS directly from a phone over SMB is heavy and slow.

The way it solves this is to generate reduced thumbnails on the server and show those lined up to the client.
The client can draw a listing without reading the original files.
It targets both images and videos, and for videos it extracts multiple frames so they can be flipped through on a tile.
An opened image is shown as a display image that the server shrinks for the screen, and a video in a format the client cannot play is delivered while the server converts it.

Why this is needed now can be explained by contrast with a NAS, Google Photos, and Immich.
A NAS is heavy and slow with direct access over SMB, and vendor-provided dedicated clients offer a limited viewing experience on phones.
Google Photos does not target assets on a home server and presupposes that the files are uploaded to Google's cloud.
Immich is self-hosted, but it works on assets of its own.
Files enter it by upload, or by a scan of an external library that creates an asset for each photo and video it loads ([Immich: Libraries](https://docs.immich.app/features/libraries)).
Each uploaded asset locations background jobs that include metadata extraction, thumbnail generation, and machine learning ([Immich: Jobs and Workers](https://docs.immich.app/administration/jobs-workers)).
Its page of supported formats outlines the most common image and video formats and names no archive format ([Immich: Supported Formats](https://docs.immich.app/features/supported-formats)).
By using the assets on the home server as they are, Pxna lets the owner keep sovereignty over them, avoid capacity limits and cost, and see them without waiting for an import or a batch.

The assumed operation is as follows.

- One server, one owner
- Exposed in plaintext HTTP on a LAN, and reached from outside the LAN only through a VPN such as Tailscale
- Mainly a large number of files including images, emphasizing thumbnail display and browsing inside archives

The owner this software assumes is not starting a new photo collection.
They already have a large number of photos, videos, and archives in folders on the home server, and they have not organized them.
They do not want to import the files into a library or rename them to fit a scheme, and they do not want to upload them to a cloud.
The files stay where they are, with the names and folders the owner already gave them.

Pxna is therefore not a photo app that takes over the storage.
Its foundation is that the owner keeps sovereignty over the files, which includes keeping them unchanged on the owner's disks and letting the owner leave Pxna with them ([§11.1](#judge-scope-by-whether-the-owner-keeps-sovereignty)).
On that foundation, its main strength is seeing: the owner views the existing folders and archives as they are, without importing them and without waiting for anything to finish first ([§11.1](#keep-background-work-quiet-and-under-the-owners-control)).
Classifying and acting extend it.
What it offers is not a list of features but one workflow: the owner can see everything, including inside archives, classify it without changing a file, and then act on the files in the same screen.
A photo app that imports files does the seeing and classifying well; a file manager does the acting; Pxna does the three on the same existing tree.

The workflow has three parts.

- See, the main strength: the existing folder tree and archives. ZIP and 7z are read as folders, and nested archives are read up to the configured depth.
- Classify: ratings and tags stored outside the files, so they can be given in a `readonly` Library and inside an archive. They do not change the file's contents, name, or modification time.
- Act: upload, move, copy, delete, and rename, with asynchronous Operations and a conflict policy. The screen that shows the thumbnail can change the files.

The owner browses in two ways ([§11.1](#browse-through-the-tree-and-shelves)).
The tree of Libraries and folders is authoritative and shows the files where they are.
A Shelf cuts across it with a saved Scope of folders, a Filter, and a Shelf type, normal or timeline, so that books spread over several folders, or the unrated outputs of an image generator, open as one unit.
Search narrows, for the moment, what the folder or the Shelf being viewed lists, and is never saved.
The Layout, the sort, the tile size, and the thumbnail shape are resolved from the display preferences, the folder settings, and the open Shelf ([§11.1](#resolve-display-settings-over-the-display-preferences-folder-settings-and-the-shelf)), and an archive always opens as a folder.
The web client and the iOS app offer the same operations, each reaching them in the way its screen is used ([§11.1](#give-the-web-client-and-the-ios-app-the-same-operations)).

What supports the workflow is the implementation behind it.
One WebSocket per tab carries thumbnails, sprite sheets, and display images, and one decode produces the variants that the listing, the shape switch, and the filmstrip need.
Listings are paginated by `offset` over a snapshot, the timeline Layout by cursor, and the tree is virtualized, so a large folder does not have to be read in full before it is shown.
The server reads formats a browser may not display, such as HEIC, JXL, and TIFF, and returns a display image instead of the original.
The daemon is one process and one Docker image with ffmpeg, ffprobe, and heif-dec bundled, built for amd64 and arm64.
The API is written first in `openapi.yaml`, and the tests, the measurements, and the design documents are kept with the code.

Pxna does not claim to replace a photo app.
It has no automatic upload from a phone, no sharing, no face recognition, no albums, no image or video editing, and no multi-user permission model.
Those are out of scope in §2.1, not gaps to be closed in the next release.
The next bet is organization assistance, not photo-app parity: opt-in inference on hosts the owner controls, starting with similar and duplicate detection, so that the owner can find what to keep without sending files to an outside service.

### 2.1 Out of Scope

The following have been decided not to be built.

- Shared use by multiple users, share links, invitations
- Automatic upload from a phone, albums, and face recognition
- File versioning and recovering an Entry after the Trash is emptied
- Synchronization or replication with other hosts
- Full-text search
- Integration with general cloud storage (such as Google Drive)
- SMB compatibility
- Video editing
- Image processing
- Sending files to an inference service on a host the owner does not control
- TLS termination and certificate management

By excluding these, we avoid having a permission model, a multi-version history, maintaining search-index consistency, resolving cloud sync conflicts, an SMB compatibility layer, an operation system for editing and processing, and issuing and renewing certificates.
For the timeline (§6.3), aggregation builds a timeline index that holds only the timeline dates of images and videos.
The same walk also updates a name index that holds the names of Entries, the Entries inside archives included, for recursive listings over a Scope (§8.9).
Neither index is used for full-text search, metadata search is deferred ([§11.2](#searching-by-embedded-metadata)), and external changes are reflected in the next aggregation, so the indexes do not always keep consistency with the actual files.
Ratings and tags use a full hash of the content (§11.1) so that they survive an external move or rename; that hash is not a search index either.
When deciding to widen the scope, first read the deferred items in §11.2.
Some of them even state the conditions for "when to decide".

## 3. Overall Structure

### 3.1 Components and Directory Map

| Directory                                                         | Crate / package         | Role                                                                                       |
| ----------------------------------------------------------------- | ----------------------- | ------------------------------------------------------------------------------------------ |
| [daemon/entrypoints/daemon](../daemon/entrypoints/daemon)         | `omnius-pxna-daemon`    | Process startup, HTTP and WebSocket adapters, and coordination of Operations |
| [daemon/entrypoints/interface](../daemon/entrypoints/interface)   | `omnius-pxna-interface` | The axum router and models generated from `openapi.yaml`, not edited by hand               |
| [daemon/modules/engine](../daemon/modules/engine)                 | `omnius-pxna-engine`    | Library operations, derived state, feature sessions, authentication and persistence                  |
| [daemon/refs/core-rs](../daemon/refs/core-rs)                     | `omnius-core-*`         | Foundation shared with other projects (git submodule)                                      |
| [ui-web](../ui-web)                                               | `pxna` (Vite, React)    | The web client the daemon serves statically                                                |
| [daemon/openapi.yaml](../daemon/openapi.yaml)                     | none                    | The authoritative HTTP API contract that the daemon and all clients refer to               |

`daemon/config/` is the place for development configuration and state.
The production default is `~/.config/pxna` (overridable with `PXNA_DAEMON_CONFIG_DIR`).

### 3.2 Request Flow

This is the target flow. §12.1 records which boundaries are still inside the daemon crate.

```mermaid
flowchart TB
    subgraph clients["Clients"]
        web["web<br/>Vite / React SPA"]
    end

    subgraph daemonproc["omnius-pxna-daemon"]
        static["Static serving<br/>web build output"]
        iface["omnius-pxna-interface<br/>generated router"]
        stream["Hand-written routes<br/>file content, HLS"]
        socket["Image socket<br/>WebSocket"]
        handler["ApiServer<br/>implementation of generated traits"]
        jobs["usecase<br/>Operation tracking"]
    end

    subgraph engine["omnius-pxna-engine"]
        library["Library services<br/>checked reads, writes and change delivery"]
        video["Video transcode sessions"]
        timeline["Timeline aggregation"]
        fs["StorageService"]
        thumb["ThumbnailGenerator"]
        auth["AuthService"]
        prefs["Display preferences"]
        ratings["Ratings and tags"]
    end

    ffmpeg["ffmpeg / ffprobe / heif-dec<br/>external processes"]

    subgraph persist["Persistence"]
        localfs[("Local FS<br/>Library")]
        sqlite[("SQLite<br/>users, sessions, display preferences, ratings and tags")]
        thumbcache[("SQLite + files<br/>thumbnail cache")]
        archivecache[("SQLite + files<br/>archive extraction cache")]
        segments[("files<br/>HLS segments")]
        timelineidx[("Timeline index")]
    end

    web -->|"HTTP + Cookie"| iface
    web --> stream
    web -->|"WebSocket + Cookie"| socket
    static -.->|"initial load"| web
    iface --> handler
    stream --> library
    socket --> thumb
    stream --> video
    handler --> jobs
    jobs --> library
    jobs --> timeline
    handler --> library
    library --> fs
    library -->|changes| ratings
    library -->|changes| timeline
    library -->|changes| thumb
    handler --> video
    handler --> auth
    handler --> prefs
    handler --> ratings
    handler --> timeline
    timeline --> fs
    timeline --> timelineidx
    thumb --> fs
    video --> fs
    thumb --> ffmpeg
    video --> ffmpeg
    fs --> localfs
    fs --> archivecache
    thumb --> thumbcache
    video --> segments
    auth --> sqlite
    prefs --> sqlite
    ratings --> sqlite
```

The web client is served from the same process and the same port as the daemon.
In other words, the API and the origin match.
This premise is what makes the CSRF protection in §8.5 hold.

Only the responses for file content and HLS are returned by hand-written routes that do not go through the generated router (§11.1).
This is because the generated router cannot return the response body as a stream.
Thumbnails, sprite sheets, and display images go through the image socket, a WebSocket route also outside the generated router, whose messages are defined by `daemon/sockets/image.schema.json` ([Image Socket Design](./design/image-socket.md)).
All three routes use the same session checks in the interface and Library checks in the engine as generated routes.
ffmpeg, ffprobe, and libheif's heif-dec are not linked into the daemon and are started as external processes.
ffmpeg decodes HEIC/HEIF and the other ffmpeg-read images; heif-dec is used for images with alpha and as a fallback.

## 4. Internal Structure of the Daemon

### 4.1 Responsibilities and Dependencies

A client can rename a folder in one call. Every caller needs the same checks and the same updates to paths in Shelves, ratings and indexes.
Only a caller offering background Operations needs an ID, polling and a record that outlives the request.
This distinction determines where code belongs.

```text
omnius-pxna-daemon/src/
    interface/       HTTP and WebSocket adapters, generated types at the edge
    usecase/         coordination across services and Operation tracking
omnius-pxna-engine/src/
    service/         feature rules, execution and state
    model/           shared domain values and their constraints
    core/            internal drivers, codecs and resource management
```

**Keep the interface and use cases thin. Each engine service owns the rules and state required to use its feature correctly from any caller.**
The arrows in §3.2 show request flow. The dependency rules below also apply to calls that bypass the generated router.

#### Interface and use cases

- Within handwritten Rust, only the daemon's `interface` module uses the generated `omnius-pxna-interface` crate. Each module in `interface/features/` implements the generated traits for one API tag. Its hand-written streaming routes sit beside those handlers (§4.2). The interface owns credential extraction, Origin checks, status and error mapping (§4.4), connection limits and WebSocket delivery.
- Convert request models into domain values or use case inputs here. Preserve omitted, null and explicit values where the API distinguishes them. Convert results and failures back here, including individual failures within an Operation.
- After authentication and authorization, call a public engine service directly for a self-contained read or write, such as setting a rating. The handler supplies the authenticated identity. The service checks the target and orders the write.
- Use `usecase/` for an application workflow that coordinates services or tracks an Operation (§8). It starts background work, allocates the Operation ID, retains progress and results, and forwards cancellation. The engine can run the same work to completion without an Operation record.
- Use engine types directly when their meaning fits. Introduce a use case type only for additional application state. Name types for their roles without a mandatory `ApplicationService` suffix.

The daemon's startup code loads configuration, opens the database, constructs the engine and use cases, starts the server and coordinates shutdown.
Release checks and their schedule belong to the daemon. The engine owns the rules for the Library configuration it receives.

Handwritten Rust keeps these boundaries: generated imports or re-exports stay inside `interface`, use cases do not depend on that module, and the engine depends on neither entrypoint.

#### Engine services and persistence

| Service concern | State and behavior owned by the engine |
| --- | --- |
| Library | Roots, relative paths, archive boundaries, read-only checks, overlapping views, single-entry and recursive operations, progress events, cancellation points and partial results |
| Change delivery | Mutation scopes, commit order, observers, metadata commands and completion ([Library Mutation Design §2](./design/library-mutation.md#2-responsibilities-and-boundaries)) |
| Listing and Timeline | Scope validation shared with Shelves, filters, snapshots, summaries, name and timeline indexes, scan coordination and aggregation |
| Upload and video | Session IDs, offsets, staging, transcode processes, segments, expiry, abort and cleanup. The interface streams bytes and formats transport-specific responses. |
| Authentication and user data | Credentials and session validity, preferences, rating and tag rules, Shelves and folder settings |
| Media and thumbnails | Probing, conversion, selection, caching, invalidation and resource limits |

Keep each feature's public operations in `service/<feature>.rs` and its private implementation in `service/<feature>/`.
The service decides what must change together, validates input and chooses when retrying is safe.
Its private `repo.rs` owns SQL, migrations, stored representations and the transaction that applies one such change.
For example, replacing a tag set validates the names in `rating_tags.rs` and replaces the rows in one transaction in `rating_tags/repo.rs`.
Only the owning feature can call its repository. A storage driver or cache whose job is already persistence can keep that implementation local (§5).

The engine exposes feature operations, including ordered metadata writes, to both direct callers and use cases.
Raw writes, dispatcher queues and mutable repository handles stay internal. A service never depends on HTTP, WebSocket messages or a running daemon.

### 4.2 OpenAPI-Driven Code Generation

`openapi.yaml` is the single source of truth for the contract, and the Rust server stubs are generated from it.

```
daemon/openapi.yaml
        │  entrypoints/gen-interface.sh
        │  openapi-generator 7.23.0 / generator: rust-axum
        ↓
daemon/entrypoints/interface/   ← wiped and regenerated
        │
        ↓  implements the traits
daemon/entrypoints/daemon/src/interface/features/
```

The generated code has no dependency on the daemon, and the direction is limited to the daemon implementing the generated traits.
`gen-interface.sh` runs `rm -rf ./interface` and then generates.
Anything edited by hand in `entrypoints/interface` is lost at the next generation.

The procedure for changing the API is as follows.

1. Edit `daemon/openapi.yaml`
2. Run `daemon/entrypoints/gen-interface.sh`
3. Fix the compile errors in `src/interface/features/`

Two behaviors of the generators shape how `openapi.yaml` is written.
An optional property whose type is an object is not named `entry`, because the validation the generated crate derives for it does not compile ([knowledge](./knowledge/validator-option-named-entry.md)).
The schemas of a listing request (`EntryScope`, `EntryListRequest`, `EntryListOptions`, and `EntryPageRequest`) state their defaults in the description instead of `default:`, because openapi-typescript makes a property with a `default` required in the web client's types ([knowledge](./knowledge/openapi-typescript-default-required.md)); a request schema that keeps `default:`, such as `createParents` of `CreateFolderRequest`, is required there, and the web client always sends it.

`daemon/watch-openapi.sh` is an auxiliary script that previews the specification in a browser with Scalar, and is not involved in generation.

The exception is the paths that return file content and HLS playlists and segments, and the image socket.
The daemon holds these as hand-written axum routes (§11.1).
The contract of the first two remains written in `openapi.yaml`, and the correspondence with the implementation is kept by tests.
The image socket's messages are defined by `daemon/sockets/image.schema.json`, which `openapi.yaml` points to from the upgrade path; the web client's types are generated from it, and the daemon's types are tested against it ([Image Socket Design §8](./design/image-socket.md#8-contract)).

The generated router has routes with the same path and method, so hand-written routes cannot be added with `merge`.
We build an outer router that holds the hand-written routes and pass the generated router to it as the fallback.
The outer router passes only the requests that match no hand-written route to the generated router.
The generated trait needs an implementation of the handler for that path, so we place it as an uncalled implementation.

### 4.3 Resolving Library and Archive Boundaries

The engine's Library service resolves a Library ID and relative path into a checked `NestedPath` before passing it to storage.
It uses the configured roots and enforces the write and archive restrictions of §8.6 for every caller.
Storage drivers receive resolved paths and need no Library configuration.

The procedure is as follows.

1. Normalize the `RelativePath` and remove `.` and `..`, and treat a remaining `..` and absolute paths as `InvalidRequest`
2. `stat` the full path joined with the Library root, and if it succeeds, settle it as rank 0 with no boundary
3. Only on `ENOENT` or `ENOTDIR`, `stat` one segment at a time from the start, and take the first thing that is not a directory as the boundary
4. Recurse the same procedure on the remaining segments inside the boundary against that archive's index
5. If the number of boundaries exceeds `max_nested_depth`, return `LimitExceeded`

A file and a directory with the same name cannot exist in the same directory, so this search has no ambiguity.
An ordinary local path is settled with one `stat` in step 2, and only paths that include an archive pay the cost of the search.

The search result is not cached.
This is because the position of a boundary does not show in the size and modification time, and a change that replaces an archive of the same name with a directory cannot be detected by invalidation checks.

The target of the Library boundary check is limited to the `..` and absolute paths the client sent.
We do not check for departures from the Library via symlinks on the file system.

### 4.4 Error Model and HTTP Mapping

The daemon uses the engine's [Error and ErrorKind](../daemon/modules/engine/src/error.rs).
The error retains the source chain and backtrace for diagnostics.
The [HTTP adapter](../daemon/entrypoints/daemon/src/interface/error.rs) uses `public_message()` for a Problem's `detail` and an Operation failure's `message`.
A message stays in the logs unless the code sets it with `with_public_message()`, so a forgotten choice hides a detail and does not leak one.
The adapter also omits all details for `InternalServerError`.
For example, a folder conflict can explain that the destination exists, while a file publication conflict omits the storage diagnostic.
The timeline scanner logs the full error and sends only the error kind to callers following the scan.

The `ErrorKind` exposed in the API is defined separately from the internal one.
If internal classifications (such as `DatabaseError` and `ImageError`) were exposed as they are, implementation circumstances would leak into the contract.

The mapping between the API's `ErrorKind` and HTTP status is as follows.
The individual definitions and the authoritative responses are in `daemon/openapi.yaml`.

| API `ErrorKind`       | Status | Main sources                                                                                                                           |
| --------------------- | ------ | -------------------------------------------------------------------------------------------------------------------------------------- |
| `InvalidRequest`      | 400    | Invalid path, commit of an incomplete upload                                                                                           |
| `UnsupportedType`     | 400    | Cannot be opened as an archive, corrupt, an unsupported entry kind                                                                     |
| `LimitExceeded`       | 400    | Exceeding limits such as entry count, block size, and nesting depth                                                                    |
| `Unauthorized`        | 401    | Unauthenticated, session expired                                                                                                       |
| `Forbidden`           | 403    | A change to a `readonly` Library, a change inside an archive                                                                           |
| `PasswordRequired`    | 403    | Password-protected archive                                                                                                             |
| `NotFound`            | 404    | No target, no parent folder, an expired operation                                                                                      |
| `SessionEvicted`      | 410    | A request for a video session the daemon ended to make way for a newer one                                                             |
| `Conflict`            | 409    | An existing conflict with `conflict=fail`, chunk offset mismatch, non-recursive deletion of a non-empty folder, an archive changing during processing |
| `AlreadyInitialized`  | 409    | `POST /setup` when the owner is already registered                                                                                     |
| `PayloadTooLarge`     | 413    | A one-shot PUT over 32 MiB                                                                                                             |
| `RangeNotSatisfiable` | 416    | `Range` is out of range                                                                                                                |
| `InsufficientStorage` | 507    | Insufficient capacity at the write destination                                                                                         |
| `Timeout`             | 504    | Exceeding the deadline for extracting an archive or generating a thumbnail with ffmpeg                                                 |
| `InternalServerError` | 500    | Anything else, including an ffprobe output the daemon cannot parse                                                                     |
| `MethodNotAllowed`    | 405    | A path that exists but does not accept the method                                                                                      |

The reasons for making `UnsupportedType`, `LimitExceeded`, and `PasswordRequired` independent kinds, and for returning `Timeout` as 504, are recorded in §11.1.
The engine's `Cancelled` is not in the table and falls to `InternalServerError`.
A successful ffprobe whose output the daemon cannot deserialize is also `InternalServerError`, because the failure is in the daemon rather than a fact about the file.

Every error response is a `Problem` served as `application/problem+json`, whose `code` is the API `ErrorKind` of the table and whose `requestId` names the log line of an internal error ([API Design §11.1](./design/api.md#111-errors)).
The generated router reads and checks a JSON body before the handler and answers a rejected one in plain text, and it and axum answer a missing session, a missing route, and a disallowed method with an empty body; a daemon middleware outside the router turns each of these into a `Problem` with the code of its status, moving a plain-text reason of a 4xx into `detail`.
A body that is not JSON is 400, one that does not fit the types of the contract, such as one with an unknown value of an enum or without a required property, is 422 ([knowledge](./knowledge/axum-json-rejection.md)), and one with a value outside a range or a length of the contract is 400.
An enum written inline in a property, such as `rating` and `kinds` of `EntryFilter`, is a string in the generated types, so a value outside it reaches the handler and is `InvalidInput`.

## 5. Storage Layer

This is the layer that actually reads and writes the contents of a Library.
The entry point is `StorageService`, which receives a `NestedPath` and dispatches the host file system and read-only archives to the same driver contract.
Making the inside of an archive feel the same as a folder is this layer's job.

The boundaries with other concerns are decided by the following three points.

- The engine resolves Library and archive boundaries before calling storage (§4.3)
- What the storage layer has is only the operation of reading one entry and the operation of safely placing one entry
- The engine walks trees and reports per-entry outcomes to callers such as the Operation tracker (§8.3)

**What supports the higher-level contracts is the guarantee that only the publication of one file is atomic.**
Neither a one-shot PUT, an upload session, nor a copy leaves a half-finished file at the target path when a request is cut off midway.
Conversely, atomicity and rollback of a whole directory tree are not guaranteed.
A tree copy that fails midway leaves the folders already created and the files already copied.

The mechanism that makes this guarantee hold, and the conditions under which it breaks, are covered by [Storage Layer Design §5.3](./design/storage.md#53-write-operations-and-stagingfile).

The driver contract, limits, caches, how archives are extracted, handling of symbolic links, how staging is placed, and the reasons for adopting these and the limits of the guarantees are authoritative in [Storage Layer Design](./design/storage.md).

## 6. Thumbnails and Video

### 6.1 Thumbnails

`ThumbnailGenerator` generates and caches a thumbnail from the requested Entry.
It shrinks images, extracts multiple frames from videos with ffmpeg to make a sprite sheet, and returns the first image or video among the direct children of a folder or archive as the representative thumbnail.
The display image the viewer shows first is also generated by the same path.

Generation is done only when a client wants an image through the image socket, and there is no bulk background generation.
The client tells the server which images it wants and how urgently, the server orders generation by that, and every want for one source, from any connection, is merged into one generation ([Image Socket Design](./design/image-socket.md), [Thumbnail Design §7](./design/thumbnail.md#7-order-and-concurrency-of-generation)).
The cache is held as a SQLite index plus real files, and managed by an LRU with separate capacity budgets for thumbnails and display images.

The rules of generation, the cache keys, the configuration, and the reasons for adoption are authoritative in [Thumbnail Design](./design/thumbnail.md).
Which tiles the client requests and when is covered by [Client Design §4](./design/client.md#4-thumbnail-requests).

### 6.2 Video Playback

For a video opened in the viewer, the server returns the media info it examined with ffprobe, and the client chooses between direct playback and transcoded playback.
In direct playback, the content API returns the original file as a stream.
In transcoded playback, the server delivers while converting to HLS with H.264 and AAC using ffmpeg, and when a seek goes to a position away from the one being converted, it restarts ffmpeg.

The transcode sessions, output, concurrency, configuration, and reasons for adoption are authoritative in [Video Playback Design](./design/video.md).

### 6.3 Timeline

The timeline is the Layout that shows the images and videos of a Scope, through a Filter, in descending order of timeline date, decided from the shooting date and time (or else the modification time), without folder hierarchy (§11.1 "Browse Through the Tree and Shelves").
The daemon aggregates each Library periodically, writes the timeline dates to the timeline index, and answers `listEntries` in timeline-date order and the per-month counts from the index.
Images and videos inside archives are also extracted and their timeline dates read, and the extraction for aggregation is done in a concurrency budget separate from browsing.
The daemon's own mutating operations immediately reflect only the range they changed in the index.

What is listed, the timeline date, the index, aggregation, the configuration, and the reasons for adoption are authoritative in [Timeline Design](./design/timeline.md).
The request and paging are covered by [Listing and Search Design §4.6](./design/listing.md#46-pages-in-timeline-date-order), and the screen and how it loads by [Client Design §3.10](./design/client.md#310-timeline-layout).

### 6.4 Ratings and Tags

A user can give the images and videos they have seen a good or bad rating and tags of free words.
Ratings and tags do not change Entries and are saved per user in `sqlite.db`, so they can be given even in a `readonly` Library.

What can be rated or tagged, the value rules, storage, following changes made through Pxna, filtering listings, and the reasons for adoption are authoritative in [Rating and Tag Design](./design/rating-tags.md).
The operations of rate mode and the info panel are covered by [Client Design §3.4](./design/client.md#34-viewer) and [§3.8](./design/client.md#38-info-panel).

### 6.5 Shelves and Folder Settings

Shelves and folder settings are saved per user in `sqlite.db`, so every client reads and edits the same ones (§11.1 "Browse Through the Tree and Shelves").
They are held in four tables.

| Table | One row per | Holds |
| --- | --- | --- |
| `shelves` | Shelf | The user, the name, the position among the Shelves, the Shelf type, the Shelf filter, and the display values |
| `shelf_locations` | Location of a Shelf | The Shelf, the position among its locations, the Library id, and the Library-relative path |
| `shelf_exclude_patterns` | Exclusion pattern of a Shelf | The Shelf, the position among its patterns, and the pattern string |
| `folder_settings` | Folder that has settings | The user, the Library id, the Library-relative path, and the display values |

The display values are the Layout, the sort, the tile size, and the thumbnail shape, in the shape of the display preferences: the Layout, the tile size, and the thumbnail shape per set of the wide and narrow screens, and the sort once ([Client Design §3.9](./design/client.md#39-display-preferences)).
Display values saved with how an archive opens, which earlier versions held, are read without it, and the next write of the Shelf or the folder stores them without it.
Any value can be left unset, which means it is taken from the layer below.
The Layout of a Shelf and of folder settings is the grid or the list, and a request that saves the timeline Layout in either is `InvalidInput`: a timeline Shelf lists in the timeline Layout by its Shelf type and keeps its Layout for the time its type is changed back to normal.
A Shelf saved before the Shelf type existed takes `timeline` when the Layout of either set is the timeline, which is then left unset, and `normal` otherwise.
A Shelf saved before exclusion patterns existed keeps its name, locations, display values, and the rating, tag, and kind conditions of its Filter; its earlier excluded places and the name condition of its Filter are dropped, and it gets no default patterns.
A folder inside an archive has settings by its joined path, as any other folder ([§11.1](#represent-paths-inside-archives-by-joining-paths)).
A location and a folder are stored by their Library-relative path in normal form, with `.` and `..` resolved, and are returned in that form (§11.1 "Store Locations and Folders by the Normal Form of Their Paths").
An exclusion pattern is stored as the string the owner entered after surrounding whitespace is trimmed, and is returned as it was stored.
It is a glob matched without regard to case against Library-relative paths without their leading `/`: `*` matches within one path segment, `**` matches across segments, `?` matches one character, and `[...]` and `{a,b}` select alternatives.
A pattern ending in `/**` excludes the folder named before it and everything under it, while a pattern that matches only some Entries under a folder leaves the folder itself; `**/cache/*.tmp`, for example, leaves the `cache` folder and excludes only the matching files. A folder whose own path matches a pattern is excluded with its contents, whether or not the pattern ends in `/**`.
A pattern without a Library-name prefix applies to every Library, and a pattern whose first segment is exactly a Library name applies only to that Library; starting a pattern with `**/` forces the first form when a folder has the same name as a Library.

The Shelves are read in full with `GET /shelves`, created with `POST /shelves`, replaced whole with `PUT /shelves/{shelfId}`, and deleted with `DELETE /shelves/{shelfId}`, and their order is replaced with `PUT /shelves/order`, which names every Shelf of the user exactly once; a new Shelf goes last (§11.1 "Replace the Order of the Shelves by Naming Every Shelf Once").
A Shelf has an id that the daemon gives it as a TSID string, a name of 1 to 100 characters after surrounding whitespace is trimmed, a Shelf type of `normal` or `timeline` that a request names every time, a Shelf scope of its locations and exclusion patterns, a Shelf filter of the rating, tag, and kind conditions, and the display values, and a user has at most 200 Shelves.
The daemon stores no descendants, archive choice, or name condition with a Shelf: a normal Shelf lists the direct children of its locations or node, a timeline Shelf reads descendants and the insides of archives by its type, and a name is a search that is never saved ([Client Design §3.6](./design/client.md#36-shelves-and-search)).
`POST /shelves` answers 201 with the created Shelf, and replacing or deleting a Shelf the user does not have is `NotFound`, as is removing the settings of a folder that has none.
A Shelf is listed by building a Scope from its locations and exclusion patterns, the descendants and archive choice its type decides, and the search, and a Filter from its Shelf filter and the search, and sending them to `listEntries`, as a folder and a search are ([Listing and Search Design §8.1](./design/listing.md#carry-a-scope-and-a-filter-in-the-json-body-of-one-post-request)); saving a Shelf applies the checks of that body to its locations and patterns, so a Scope built from them is valid.
Its locations are checked for form only; a location that names nothing is a missing location when the Shelf is listed. Its exclusion patterns are checked as globs, at most 64, and a pattern that matches nothing leaves nothing out. A location or a pattern given twice is kept; a move can make two locations the same, and a pattern given twice leaves nothing more out.
Whether a timeline Shelf's filter names only images and videos is the client's rule ([Client Design §3.6](./design/client.md#36-shelves-and-search)), and the daemon does not check it (§11.1 "Check a Shelf's Scope and Filter, and Its Locations for Form Only").
The default exclusion patterns are `**/@eaDir/**`, `**/._*`, `**/#recycle/**`, `**/#snapshot/**`, `**/.stversions/**`, and `**/.stfolder/**`.
The default Shelf the daemon creates for a user starts with these patterns. A create or replace request (`POST /shelves` or `PUT /shelves/{shelfId}`) that omits `excludePatterns` stores these six defaults, an explicit empty array stores none, and a Shelf saved before this change keeps no patterns; the web client always sends the list, including an empty one.
The folder settings are read in full with `GET /folder-settings` when a client starts, and written one folder at a time with `PUT` and removed with `DELETE` on `/libraries/{id}/entries/folder-settings?path=`, which name the folder as a rating names its Entry ([API Design §14.1](./design/api.md#address-one-entry-under-its-library-with-the-path-in-the-query)).
A later write replaces an earlier one without a version, as for the display preferences (§11.2 "Optimistic Locking with ETag / If-Match").
A client resolves a folder's values itself: each unset value is taken from the nearest folder at or above it that sets it, and then from the display preferences; an open Shelf's set values win over both, and inside a Shelf no value is taken from folder settings ([§11.1](#resolve-display-settings-over-the-display-preferences-folder-settings-and-the-shelf)).
These requests change no Library, so they respond synchronously and follow, of the conventions of §8, only the `Origin` check of §8.5.

The daemon's own changes keep both in step with the tree.
The Shelf observer applies each of the daemon's changes in the order it was committed ([Library Mutation Design §4.2](./design/library-mutation.md#42-observer-responsibilities)): a rename or move reassigns the folder settings and the Shelf locations at or under the old path to the new one, and a delete removes the folder settings at or under the path and keeps the Shelf locations.
A move that replaces its destination first removes the folder settings at or under it, as it removes the ratings and tags there, while a Shelf location that named the destination keeps naming it.
An exclusion pattern is not a path, so a move or a delete does not change it; a pattern prefixed with a Library name keeps naming that Library.
A move across Libraries, of several Entries, or of a folder onto an existing folder to merge them goes entry by entry instead of renaming a folder, and each file it moves is reassigned as it moves.
A folder's own settings and the Shelf locations naming it are reassigned once the folder has left its source, so a folder that stays, because an Entry in it was skipped or failed, keeps them there.
Moving into an existing folder merges into it and replaces nothing of it, so a destination folder that has settings keeps them and the moved folder's are dropped.
Where such a move creates a folder, including one that takes the place of a file or an archive, it first removes the folder settings at or under it.
It does not carry a setting or a location under a moved folder that already names nothing (§11.1 "Carry a Folder Moved Entry by Entry When It Leaves Its Source").
Changes made outside Pxna are not followed, so a folder renamed outside loses its settings, and a Shelf location that no longer names a folder is a missing location.
`listEntries` lists a Shelf without its missing locations and names them ([Listing and Search Design §5.3](./design/listing.md#53-listing-several-locations)), and the client shows the Shelf with a notice that leads to editing it.

The default Shelf is created once, by the first read of the Shelves of a user whose row in the `users` table does not yet record it; the same transaction creates the Shelf and sets that record, so two clients reading first at the same time create it once, and a deleted default Shelf is not created again.
The record holds the default Shelf's id, and the list of Shelves names it as `defaultShelfId` while a Shelf with that id exists, so a client finds the default Shelf after it is renamed, moved, or edited; a record made before the id was recorded is cleared once, so the next read creates the default Shelf again (§11.1 "Name the Default Shelf in the List of Shelves").
It is named Timeline, its Shelf type is timeline, it reads descendants and the insides of archives, its Filter keeps images and videos, and its exclusion patterns are the six defaults (§6.5) ([Client Design §5.1](./design/client.md#enter-through-the-libraries-and-the-shelves)).
Its locations are the roots of the Libraries in `timelineLibraries` of the display preferences that still exist, or of every Library at that moment when none is saved or none of the saved ones exists, and `timelineLibraries` is not read afterwards.
Display preferences that cannot be read count as none saved, as they do for a client, which then runs with the defaults ([Client Design §3.9](./design/client.md#39-display-preferences)).
Of more than 64 such Libraries, the first 64 in the order of the configuration are its locations, and a read while no Library is configured creates and records nothing, so the default Shelf is created by the first read after a Library is configured.
A read by a user who already has 200 Shelves creates and records nothing either, so the default Shelf is created by the first read after there is room.
A Library added later is therefore not in the default Shelf until the owner adds it (§11.1 "Create the Default Shelf Once from timelineLibraries").

## 7. Authentication and Sessions

### 7.1 Initial Setup

The daemon starts out with no users existing.

- `GET /setup/status` returns `initialized: false`
- `POST /setup` registers the first owner
- After that, `POST /setup` returns 409

Checking existence and creating the user must be done atomically.
Otherwise, concurrent requests could create two owners.
Within a single SQLite `INSERT` statement, we insert on the condition that no user exists, and decide which request won by the number of rows inserted.

Until the owner is registered, `POST /setup` accepts the first request regardless of its source (the reason is in §11.1).

`UserRole` defines only `owner`.
It is a single-element enumeration so that no schema change is needed if roles are added in the future.

### 7.2 Sessions

Authentication is by username and password, and on success a session is created on the server side.
Neither JWTs nor refresh tokens are used.

The client chooses between two ways of receiving it (`SessionTransport`).

| transport | Carried by                                                                        | Stored in                 |
| --------- | --------------------------------------------------------------------------------- | ------------------------- |
| `cookie`  | `__Host-pxna_session` cookie (`Path=/`, `HttpOnly`, `Secure`, `SameSite=Strict`) | The browser               |
| `bearer`  | `Authorization: Bearer <opaque>`                                                  | Native clients            |

Both are opaque identifiers pointing to the same server-side session, and the substance is the same.
The difference is only the means of carrying it, and the behavior of the file API does not change.

`DELETE /auth/session` expires the session.
For a cookie client, it also returns an expired cookie.
A bearer client is responsible for deleting the token from its store after confirming success.

The session token is 32 bytes of random data and appears in plaintext only when handed to the client.
SQLite stores only the token's SHA3-256, and the lookup uses the value obtained by passing the request's token through the same function.
Passwords are stored hashed with argon2id.
Both are so that no value remains from which one could log in directly if `sqlite.db` leaks (§11.1).

A session expires 30 days after creation, and the token of an expired session gives 401.
It is not extended.
The last-used time (`lastSeenAt`) is written not on every request but only when 5 minutes or more have passed since the previous record.
This is because writing to SQLite on every request would make writes increase in step with the number of requests when requests concentrate, such as when listing thumbnails.

When a login fails, the same 401 is returned both when the username does not exist and when the password is wrong.
Even when the username does not exist, a dummy hash is verified, to make it hard to infer whether a username exists from the response time.

## 8. Conventions for Mutating APIs

This section gathers the mutating conventions scattered across `openapi.yaml` from the viewpoint of judgment.
For individual paths and schemas, see `openapi.yaml`.
[API Design](./design/api.md#15-current-state-and-remaining-work) lists the statements of this document it still replaces.
Writing the daemon's own state, such as the display preferences, the Shelves, and the folder settings, changes no Library and follows only §8.5 (§6.5).
API paths in this document are written relative to the server base `/api/v1`, such as `/libraries/{id}/entries/...`.

### 8.1 Namespaces

Files and folders share one Entry namespace.

```
/entries/...
/libraries/{id}/entries/...
```

A read or a command whose body names its Libraries, such as a listing, a copy, a move, or a delete, is global under `/entries`.
An operation on one Entry is under its Library, with the path in the query ([API Design §4](./design/api.md#4-url-hierarchy)).
A mixed multiple selection of files and folders is one request.

An archive's path has two faces, and a request names the face with `view` ([API Design §3.1](./design/api.md#31-entry-and-entryref)).
`view=folder` points to the root inside the archive, and any other view points to the archive's file itself.
This is so that, at the same path, one can both list its contents and copy or delete it as a file.
The kind of each target, not the endpoint, decides the non-empty check and recursion (§8.4).

### 8.2 Determining Sync and Async

A write to one Entry responds when it is done: creating a folder and a one-shot write return `201`.
Copy, move, delete, and a timeline scan always return `202` with an Operation, whose identifier is `operation.id`.
The checks made before the work locations, such as an unknown Library, a missing source, or a `readonly` destination, keep their own statuses.

The shape of the request decides only whether the Operation is already terminal in the response.
There is one criterion: **whether the time taken is proportional to the content size**.

| Command | Terminal in the response                                    | Otherwise              |
| ------- | ----------------------------------------------------------- | ---------------------- |
| move    | One source within its Library                               | Runs in the background |
| copy    | Never                                                       | Runs in the background |
| delete  | At most one file, and no folder with `recursive=true`       | Runs in the background |

A move within the same Library is normally a single `rename(2)`, and its duration is not proportional to the content bytes.
With `overwrite` onto an existing folder, children are renamed one at a time to merge. The processing time is proportional to the number of entries, but no byte sequences are copied.
A move across Libraries involves copying the actual content, so it runs in the background.
The reason for one status is recorded in [API Design §14.1](./design/api.md#answer-every-batch-command-with-202-and-an-operation).

### 8.3 Conflict Policy

Copy, move, and upload take a common `conflict`.

| Value            | Behavior                                                         |
| ---------------- | ---------------------------------------------------------------- |
| `fail` (default) | Reject with 409, or fail that entry of an Operation with `Conflict` |
| `skip`           | Do not touch the existing one, and report that source as skipped |
| `overwrite`      | Replace the existing one                                         |
| `rename`         | Write under another name and return the chosen name in the result |

The reason for making the default `fail` is recorded in §11.1.

In an Operation, entry-level conflicts are handled according to `conflict`, and the results are aggregated into the `Operation`'s `skippedCount` and `failedEntries`.
The published top-level destinations are carried in `resultEntries`, and the destination Library in `destinationLibraryId`.
The name chosen by `rename` can also be obtained from this result.

The engine's Library service walks the tree, applies the conflict policy and reports progress, skips and individual failures.
The use case records these outcomes under the Operation ID and forwards cancellation to the walk.
The storage driver has only operations that target one entry.
A driver that handled an entire tree without reporting individual effects would hide the points where the walk records failures and checks cancellation.
How to safely place one entry is covered by [Storage Layer Design §8](./design/storage.md#8-copy-and-move).

The meaning of tree operations targeting folders is as follows.

- `overwrite` replaces files of the same name and recursively merges into folders of the same name
- Destination entries that do not exist on the source side are not deleted
- When kinds conflict between a file and a folder, only that conflicting entry is deleted and replaced with the same kind as the source
- Even if it fails midway, the folders already created and files already copied remain. The whole tree is not rolled back
- Symbolic links and special entries found during the walk are not followed and not silently excluded, and the operation fails on that entry

For a copy where the source and destination point to the same entity, only the `rename` alias duplication is allowed. For folders, it is rejected if the parent where the alias would be created is the source itself or under it. A move to the same entity, and a copy or move to under the source folder itself, are rejected.

Only a symbolic link directly named as the copy source reads the link target.
This is because if the walk descended through links, loops and duplicates would occur, and this line is the same as the walk rule in [Storage Layer Design §4.4](./design/storage.md#44-symlinks-and-special-entries).
The handling when multiple source names correspond to the same destination on a case-insensitive file system is also covered, as a publication rule for one file, by [Storage Layer Design §8.3](./design/storage.md#83-publishing-a-file-and-resolving-conflicts).

### 8.4 Deletion

Deletion moves the target into the Trash of its Library instead of removing it from the file system.
The owner can restore an Entry from the trash or empty the trash to remove it permanently.
The trash is excluded from listings, search, the timeline, and the tree, so it does not appear as ordinary content.

The HTTP `DELETE` verb is not used, and it is unified into `POST /entries/delete`, which names each target with its `view` (the reason is in §11.1).

Deleting a non-empty folder requires `recursive=true` to be explicit.
It does not recurse when omitted, so there is no path by which a mistaken operation deletes a whole tree.

The trash is per Library, so a deletion stays a rename when the Library is on one file system.
If a Library spans file systems, the move into the trash can copy bytes.
A `readonly` Library, and a path inside an archive, still reject deletion with 403.

### 8.5 CSRF

For cookie sessions, we apply `SameSite=Strict` and `Origin` validation on mutating requests.
We do not issue or verify CSRF tokens.
As long as it is confined to the same origin, these two are enough.

The `Origin` validation is applied to all paths by a daemon layer placed outside the generated router.
When a request other than `GET` and `HEAD` has a session cookie, it returns 403 unless the host and port of the `Origin` match the `Host`.
It also gives 403 when there is no `Origin`.
If a request without an `Origin` were let through, the whole validation would be bypassed once a way to have one sent without an `Origin` was found.
Requests without a cookie (bearer requests and requests before setup and login) are not validated.
The WebSocket upgrade of the image socket is a `GET` that carries the session cookie, so the socket applies the same check itself: an upgrade with a session cookie needs an `Origin` that matches the `Host` ([Image Socket Design §3](./design/image-socket.md#3-connection)).

**This decision depends on the serving method in §10.1.**
If the configuration were changed to serve the web client from a different origin, this would need to be redesigned.

### 8.6 Archives and readonly

- A mutating operation on a path inside an archive is 403
- A mutating operation on a `readonly` Library is 403

A Library's `readonly` prohibits changes to the whole Library. An Entry's `metadata.readonly` is separate from the Library's setting, and a normal Entry returns `false` even inside a `readonly` Library. Entries inside an archive, and the folder read with `view=folder` at an archive's root and inside it, return `metadata.readonly=true`. The archive's own file Entry is handled like an ordinary file.
The client decides whether something can be changed from the logical OR of the Library's `readonly` and the Entry's `metadata.readonly` (for creating a folder, the destination's metadata read with `view=folder`). The `kind` of the 403 for a change request is `Forbidden`.

Copy and move also check the destination side.
A copy from a readable Library to a `readonly` Library gives 403.

### 8.7 Uploads

Files of 32 MiB or less are handled by a one-shot `PUT /entries/content?path=`, or by `POST /entries/files?path=` when the daemon may publish them under another name (`conflict=rename`).
Anything larger returns 413 and has the client use an upload session.

The flow of an upload session is as follows.

```mermaid
sequenceDiagram
    participant C as Client
    participant D as daemon
    participant S as Staging area
    participant L as Library

    C->>D: POST /uploads {path, size, conflict}
    D->>L: Conflict check (409 if one exists with conflict=fail)
    D-->>C: 201 {uploadId, committedSize: 0}

    loop For each chunk
        C->>D: PUT /uploads/{id}/content?offset=N
        D->>D: Check offset == committedSize (409 on mismatch)
        D->>S: Append
        D-->>C: 204
    end

    C->>D: POST /uploads/{id}/commit
    D->>D: Check actual bytes == size (400 on mismatch)
    D->>L: Conflict check again (409 if one exists with conflict=fail)
    D->>L: Publish atomically with rename
    D-->>C: 201 {file}
```

There are three design points.

- By having the final size declared at creation and checked at commit, we prevent committing an upload session that was cut off midway
- A chunk's `offset` must match the current `committedSize`, and a mismatch returns 409
  The client reads the correct resume position with `GET /uploads/{id}`
- The target path may become occupied between creation and commit, so the conflict check is done twice, at creation and at commit

The staging area is taken in the same directory as the target path.
The upload session appends to the same staging across chunks.
A chunk is 32 MiB or less, and a request over the limit gives 400 `LimitExceeded`.
A session that failed to append or publish becomes `aborted`, and further appends to the uncertain staging are refused.
How staging is placed, and the reason the engine's primitives were split into three stages, are covered by [Storage Layer Design §5.3](./design/storage.md#53-write-operations-and-stagingfile).

An upload session expires 24 hours after creation.
Like Operations, it is held only in memory and disappears when the daemon restarts.

### 8.8 Operations

```mermaid
stateDiagram-v2
    [*] --> pending
    pending --> running
    pending --> cancelled: cancel
    running --> succeeded
    running --> failed
    running --> cancelled: cancel
    succeeded --> [*]
    failed --> [*]
    cancelled --> [*]
```

`cancel` is a cooperative cancellation request.
Entries already processed are not rolled back.
A `cancel` on an already finished operation only returns the current state and does nothing.

Operations are held only in memory.
Restarting the daemon deletes them all, and `GET /operations/{id}` gives 404.
Completed ones are pruned after about an hour.

### 8.9 Search

A search narrows what the folder or the Shelf being viewed lists: in folder view it is a Scope of the current folder with the search's Filter, and in a Shelf the Shelf's Scope with its Filter and the search's joined, read through `listEntries` like any Shelf and never saved ([Listing and Search Design §8.1](./design/listing.md#list-the-entries-of-a-scope-through-one-api)).
A recursive listing over a Scope with a name, rating, or tag condition, or one that reads the insides of archives, is answered from the name index that aggregation updates, and walks the file system only while that index is not usable; other recursive listings walk ([Listing and Search Design §5.2](./design/listing.md#52-answering-recursive-listings-with-conditions)).
The sorting of listings, snapshots, name matching, recursion limits, and the reasons for adopting these are authoritative in [Listing and Search Design](./design/listing.md).
How the client reads listings and search is covered by [Client Design §3.5](./design/client.md#35-loading-listings) and [§3.6](./design/client.md#36-shelves-and-search).

### 8.10 Reflecting Library Changes

Synchronous writes, Upload commits and Operations change the tree through the same mutation scope, which records what each step actually did.
Before acknowledging a synchronous write or publishing the terminal state of an Operation, the engine waits for observer completion, including for steps committed before failure or cancellation.
Aggregation can finish later, and a failed metadata update can leave stale rows even after completion. A stopped worker fails the wait ([Library Mutation Design §6](./design/library-mutation.md#6-failure-and-shutdown)).
A read during a running operation can see part of it.
Rating, tag, Shelf and folder setting writes are ordered with these changes.
[Library Mutation Design](./design/library-mutation.md#4-delivery-and-completion) is authoritative for the scope, the delivery order and failure handling.

## 9. Configuration and Persistence

### 9.1 Configuration File

The configuration is TOML, and the default location is `~/.config/pxna/config.toml`.
It can be changed with the `PXNA_DAEMON_CONFIG_DIR` environment variable or the `--config-dir` argument.
The daemon requires an existing file. The operator prepares it for a source build or container (§9.3), and the Windows tray prepares it for the desktop package (§9.4).

```toml
[core]
listen_addr = "0.0.0.0:6050"
state_dir = "./state"

[logging]
level = "info"
json = false
# file = "./pxna.log"
# performance = false

[web]
dir = "/usr/share/pxna/web"

[[libraries]]
id = "photos"
name = "Photos"
path = "/srv/photos"
readonly = false
```

`[logging] file` appends the log to that file in addition to standard output, and a relative path is based on the configuration directory.
`[logging] performance = true` turns on the `pxna::performance` measurement logs at debug level even when `level` is `info`, and `RUST_LOG` overrides both.
While it is on, `/capabilities` reports `performanceLogging`, and the web client sends the load times of display images, original images, and thumbnails, and the time until the viewer shows an entry, to `/performance/client-timings`, which writes them to the same log as `client_timing`.
`[web] dir` is the directory of the web build output the daemon serves, and relative paths are based on the configuration directory.
If omitted, the daemon serves the web build output its distribution bundles (§9.3), and a build from source provides only the API (§10.1).
`[web] insecure_cookie = true` removes `Secure` and the `__Host-` prefix from the session cookie and makes the name `pxna_session`.
Browsers reject a `Secure` cookie over `http://` from anywhere other than `localhost`, so the plaintext operation of §2 needs it.
The daemon's default is `false`, and the compose bundle's `config.toml.example` sets it to `true` (§11.1).
`[update] check = false` turns off the check for a newer release (§9.5); the default is `true`.

Libraries can be defined only here.
There is no means of adding or removing a Library through the API.
Deciding the exposed scope is the authority of the server operator, not of whoever obtained an API session.

The archive's resource limits and cache capacity go in the top-level `[storage.archive]`.
The authoritative keys and defaults are recorded in [Storage Layer Design §7](./design/storage.md#7-configuration-and-cache).

The configuration of listing snapshots and recursion limits goes in `[listing]`.
The authoritative keys and defaults are recorded in [Listing and Search Design §7](./design/listing.md#7-configuration).

The thumbnail configuration (including output format and quality) goes in `[thumbnail]`, the video transcoding configuration in `[video]`, and the locations of the ffmpeg and ffprobe executables in `[media]`.
The authoritative keys and defaults are recorded in [Thumbnail Design §9](./design/thumbnail.md#9-configuration) and [Video Playback Design §6](./design/video.md#6-configuration).
A path omitted from `[media]` points to the executable the distribution bundles, and in a build from source to the name searched from `PATH` (§9.3).

The timeline's time zone and the aggregation interval and concurrency go in `[timeline]`.
The authoritative keys and defaults are recorded in [Timeline Design §8](./design/timeline.md#8-configuration).

The web client's display preferences are not put in the configuration file, and are saved in SQLite as values the owner changes from the web client ([Client Design §3.9](./design/client.md#39-display-preferences)).

After validating the configuration, the daemon creates `state_dir` if needed and locks `state_dir/pxna.lock` before opening the database or starting any service.
Two configurations can point at the same state, so the lock protects that state even when the configuration directories differ.

### 9.2 Where State Lives

| Location                          | Contents                                                           | Impact when lost                                                   |
| --------------------------------- | ------------------------------------------------------------------ | ------------------------------------------------------------------ |
| SQLite (`state_dir/sqlite.db`)    | Users, sessions, display preferences, Shelves, folder settings, ratings and tags, content hashes | Setup is needed again. Display preferences return to defaults, Shelves, folder settings, ratings and tags are lost, the default Shelf is created again, and content hashes are computed again |
| `state_dir/thumbnail`             | Thumbnail cache                                                    | Regenerated                                                        |
| `state_dir/storage/archive`       | archive extraction cache                                           | Re-inspect and re-extract are needed                               |
| `state_dir/video`                 | HLS segments of transcode sessions                                 | Transcoded playback in progress is interrupted                     |
| `state_dir/timeline`              | Timeline index                                                     | Rebuilt by the next aggregation, and until it finishes, Entries to list in the timeline are missing |
| `state_dir/listing`               | Browse index and name index                                        | Summary listings are enumerated again. Recursive search walks the file system until the next full aggregation finishes |
| Trash (one per Library)          | Entries deleted through Pxna, until the owner empties the Trash   | The deleted entries are gone permanently. The rest of the Library is unaffected |
| Staging area                      | Bytes of uploads in progress                                       | Uploads in progress are lost                                       |
| Memory                            | Operations, transcode sessions, media info, listing snapshots      | Tracking of operations and transcodes in progress is lost. Listings are rescanned on the next request |

SQLite is opened in WAL mode, and migrations are applied by name by `omnius-core-migration`.
The tables are migrated by the engine component that uses them, at construction time, not by the daemon.
This is so that engine tests can create the same tables without going through the daemon.

### 9.3 Distribution

The daemon is distributed as a Docker image for servers and as an installed package for Windows desktops (§11.1 "Split Distribution by Server and Desktop").
A server keeps Pxna running headless, while a desktop runs it while its user is logged in and browses that machine's own drives.
Linux and NAS run the image, macOS runs it through Docker Desktop until a native package is decided (§11.2), and Windows runs the package (§9.4).
Both bundle the web build output and the same pinned ffmpeg 9 and ffprobe, and the daemon checks at startup that ffmpeg and ffprobe are version 9 or newer.

Each build of the daemon records its distribution: `docker`, `windows`, or `source` for a build from source.
The distribution decides where the bundled components are when the configuration omits them (§11.1 "Locate Bundled Components by the Distribution"), and which step the update notice of §9.5 names.

| Distribution | Web build output when `[web] dir` is omitted | ffmpeg, ffprobe, and heif-dec when `[media]` omits them |
| --- | --- | --- |
| `docker` | `/opt/pxna/web` | The names searched from `PATH`, where the image installs them |
| `windows` | `web` beside the daemon's executable | `ffmpeg\ffmpeg.exe` and `ffmpeg\ffprobe.exe` beside the daemon's executable; heif-dec is not bundled |
| `source` | None; the daemon provides only the API | The names searched from `PATH` |

The image is built for two architectures, amd64 and arm64, on Debian trixie, and contains the daemon's executable, the web build output, ffmpeg and ffprobe, libheif's heif-dec for images with alpha, and the script that the `init` service runs.
An operator can prepare both the host settings and the daemon configuration before starting the container, without cloning the repository (§11.1 "Keep compose.yaml to What the Host Decides").
Each Release attaches the compose bundle, which holds `compose.yaml`, `.env.example`, `config.toml.example`, `compose.override.yaml.example`, and `pxna.sh` from the repository.
The operator starts, updates, restarts, and stops the containers and follows the daemon's log with the subcommands of `pxna.sh` (§11.1 "Operate the Container with pxna.sh").

| What is passed in from outside the container | How it is passed |
| --- | --- |
| Configuration | The operator copies `config.toml.example` to `config.toml` beside `compose.yaml`. Compose mounts the file read-only at `/config/config.toml`, with `PXNA_DAEMON_CONFIG_DIR` set to `/config` |
| `state_dir` | A bind mount of `.pxna/state` at `/state`. It holds the locations in §9.2 together |
| Library | A bind mount. The configuration's `path` is written as a path inside the container |
| The listening port | Publish the port of `listen_addr`. `compose.yaml` publishes it on the address of `PXNA_BIND`, `127.0.0.1` by default (§11.1) |

The image's user has UID and GID 10001, and `compose.yaml` runs the daemon as `PXNA_UID:PXNA_GID` so that it can write the owner's files.
Before the daemon starts, the `init` service runs the image's script as root and prepares `.pxna/state` for that user.
The daemon needs read access to the configuration and write access to the state and any writable Libraries.

The `release` workflow builds and verifies the image and the Windows package, and publishes them together with the compose bundle.
Every run of the workflow packs the compose bundle before the image's smoke tests.
A version tag `vX.Y.Z` builds the image on a native runner for each architecture, pushes it to `ghcr.io/omnius-labs/pxna` by digest without a tag, and runs the smoke test against the pulled digest from that bundle with `pxna.sh`; the daemon of the Windows package runs the same smoke test (§11.1 "Publish the Container Only After Verifying Both Architectures").
After every verification passes, one job tags the verified digests `X.Y.Z`, `X.Y`, and `latest`, creates the GitHub Release with the files of the Windows package (§9.4) and the compose bundle, and attests the image digest and those files.
A prerelease tag, one with a hyphen, gets only its full version and leaves `X.Y` and `latest` where they are; the update check of §9.5 and the Windows update feed skip it as well.
A push to main publishes nothing, and a manual run, even on a tag, builds and verifies the image without pushing it.
A verification tag such as `v0.0.1-verify.1` is removed after its checks, since `vpk` rejects a package version below `0.0.1`: `gh release delete <tag> --cleanup-tag` deletes its Release and tag, and `gh api -X DELETE /orgs/omnius-labs/packages/container/pxna/versions/<id>`, which needs the `delete:packages` scope, deletes each package version it published.
A verification that fails after the push by digest leaves an untagged version; `gh api /orgs/omnius-labs/packages/container/pxna/versions --jq '.[] | select(.metadata.container.tags == []) | .id'` lists them, and those that no tagged manifest list references are deleted the same way.

The package is public, and `compose.yaml` runs the published image, `latest` unless `PXNA_VERSION` names a version, so an operator neither builds Rust nor logs in to run Pxna.
Building from source is a separate compose override, which `pxna.sh start --build` uses in a clone.

The image includes ffmpeg, so operators do not need to install ffmpeg separately.
When using a hardware encoder, the operator passes the device to the container and changes the encoder setting in `[video]` ([Video Playback Design §5.3](./design/video.md#53-output)).

### 9.4 Windows Package

The Windows package is a per-user installer built with Velopack, and it installs and updates without elevation (§11.1 "Install the Windows Package with Velopack").
Velopack installs it in `%LOCALAPPDATA%` under the package id `OmniusLabs.Pxna`, replaces the installed files on an update, and removes the whole install directory on an uninstall ([Velopack's install directory](./knowledge/velopack-install-directory.md)).
The installer adds Start menu and desktop shortcuts to the tray, and no portable zip is published.

The package holds the tray `pxna.exe`, the daemon `pxna-daemon.exe`, the web build output, and ffmpeg and ffprobe; heif-dec is not bundled, so HEIC and AVIF with alpha are not supported.
The daemon is the same program as in the image, and only the tray knows Windows (§11.1 "Run the Windows Daemon Under a Tray").
The tray is the executable the installer starts and the shortcuts open.
It starts the daemon as a child process without a console window and keeps an icon in the notification area while the user is logged in.
Its menu opens Pxna in the browser, opens `config.toml` in Notepad, opens the data folder, restarts the daemon, checks for and applies an update (§9.5), turns starting at login on and off, and quits.
Starting at login is a per-user registry entry that the tray adds after installation and removes on uninstall.
A second start of the tray opens the browser and exits, so one tray holds the daemon.

The tray stops the daemon by closing the daemon's standard input, which only the tray holds, and kills it only when it has not exited within a deadline.
The daemon treats the end of its standard input as a stop request only when started with an option of `start` that the tray passes; it is off by default because a container's standard input is empty and would stop the daemon at once.
Stopping by a request lets the daemon finish its shutdown, while a kill can lose an upload or an Operation in progress (§9.2).
If the daemon exits on its own, the tray shows it in its icon and a notification and does not restart it, so a daemon that fails at startup does not restart in a loop.

The configuration directory is `%LOCALAPPDATA%\Pxna`, and `state_dir` is `state` inside it; both are outside the install directory, which updates replace and an uninstall removes (§11.1 "Keep the Windows Configuration and State Outside the Install Directory").
The tray writes the daemon's standard output and error to `logs` in the same directory, keeping the file of the previous run.
When `config.toml` is missing, the tray writes one that listens on `127.0.0.1:6050` and registers the user's Pictures folder as a `readonly` Library, so the first look shows the owner's own images without editing anything.
Libraries are defined only in `config.toml`, as on every distribution (§9.1); the tray opens the file and restarts the daemon, and does not change Libraries itself (§11.1 "Keep config.toml the Only Place to Define Libraries on Windows").
Uninstalling leaves `%LOCALAPPDATA%\Pxna`, so ratings, tags, and settings survive a reinstall, and the owner deletes it by hand to remove them.
The executables are not signed (§11.2 "Signing the Windows Executables").

### 9.5 Updates

Every distribution tells the owner when a newer release exists, and the owner applies it in the way the distribution allows; nothing applies an update by itself (§11.1 "Notify Updates Everywhere and Apply Them Only by the Owner").
The engine migrates its tables when it constructs its components (§9.2), so an older version cannot simply be started again after an update.

The daemon checks for a newer release shortly after startup and every 24 hours, by asking GitHub's API for the latest release of `omnius-labs/pxna`, which leaves out prereleases and drafts ([GitHub's latest release](./knowledge/github-latest-release.md), §11.1 "Check for Updates from the Daemon by Default").
The request carries nothing about the owner, the Libraries, or the daemon beyond what an HTTP request needs, and its user agent is `pxna` without a version.
`[update] check = false` turns the check off.
A failed check keeps the last result and is logged, and the result is held only in memory, so a restart checks again.
The daemon's version and the release's tag are compared as semantic versions after dropping a leading `v`, since a release build carries its tag, such as `v0.1.0`.
A build from source carries what `git describe` gives, such as `v0.1.0-3-gabc1234`, and the suffix `-<n>-g<hash>` is dropped, so it counts as the release it follows and is told of any later one.
A version that does not start with a semantic version, such as `dev-run-<n>` of a manual run of the `release` workflow, is never reported as older than a release.

`GET /version` returns to an authenticated client the daemon's version, its distribution, whether the check is on, and the latest release with its URL when one is known.
The web client and the iOS app show the notice from it, with the step that applies the update for the distribution.
The version is not returned before authentication, so it does not tell anyone on the network which known vulnerabilities apply.

| Distribution | How an update is applied |
| --- | --- |
| `docker` | The operator runs `./pxna.sh update`, which pulls the image that `PXNA_VERSION` names and recreates the containers on it. Automating it, for example with Watchtower, is left to the operator |
| `windows` | The owner chooses to update in the tray. The tray downloads the update with Velopack, stops the daemon, and Velopack replaces the installed files and starts the tray again |
| `source` | The operator pulls the source and builds again |

The tray finds updates through Velopack, which reads the release feed attached to the same GitHub Releases and skips prereleases ([Velopack's GitHub source](./knowledge/velopack-github-source.md)).
It checks with the same timing and honors `[update] check` of the same `config.toml`, and when the check is off it looks only when the owner asks from its menu.
When the `PXNA_TRAY_UPDATE_FEED` environment variable names a local directory, the tray reads its feed from there instead, so an update can be tried without publishing two releases.
Velopack checks a downloaded package against the checksum in the feed, and the feed and the packages come from the same Release over HTTPS; the attestation of §9.3 is for the owner to check by hand, and the tray does not check it.
Velopack applies a downloaded newer package when the application next starts unless told not to, so the tray turns that off, and a download that was not applied waits for the owner's choice ([Velopack's update on startup](./knowledge/velopack-apply-on-startup.md)).
The web client does not apply updates.

## 10. Clients

The screen structure, the behavior of tiles and the viewer, and how thumbnails are requested are authoritative in [Client Design](./design/client.md).
The rules every screen of the web client follows, such as how selection and focus are shown and where errors appear, are authoritative in [Web UI Design](./design/web-ui.md).
This chapter holds only the serving method, the handling of sessions, and constraints common to clients.
The web client and the iOS app, designed in its own repository, offer the same operations, as decided in [§11.1](#give-the-web-client-and-the-ios-app-the-same-operations).

### 10.1 Web

The web client is a React SPA built with Vite, and the daemon serves it from the same port (the reason is in §11.1).
It has no server-side rendering, and the web client is a client-side application that only calls the API.

For paths not starting with `/api/`, the daemon returns static files from `[web] dir` (§9.1), and if there is no matching file it returns `index.html`.
The web client represents the current position with the URL path ([Client Design §3.1](./design/client.md#31-web)), so reloading such a URL returns to the same screen.
For paths starting with `/api/`, even when no route matches, it does not return `index.html` but returns the API's 404.
This is so that a mistaken API call does not look like a success as an HTML 200.

During development, Vite's dev server forwards `/api` to the daemon, including the WebSocket upgrade of the image socket, keeping the origin as seen from the browser to one.
The forwarding destination defaults to `http://localhost:6050` and can be changed with the environment variable `PXNA_DAEMON_ORIGIN`.
The forwarding does not rewrite `Host`.
The `Origin` validation in §8.5 compares `Origin` with `Host`, so if `Host` were rewritten to the daemon's listening address, mutating requests with a cookie would give 403.

### 10.2 Constraints Common to Clients

- A location is always pointed at with `libraryId` and a Library-relative path, and the host's absolute path is never assembled
- The roots to display are limited to the range `GET /libraries` returns, and no UI is built to walk above it
- Fetching a large file uses `Range`, and does not put the whole in memory
- Uploads over 32 MiB go through an upload session

## 11. Design Decisions

### 11.1 Decided

#### Keep Library operations and change delivery in the engine

**Decision**
The engine owns Library resolution, execution and ordered change delivery. Callers receive progress and results through the same feature APIs (§4.1).

**Reason**
Only the component that sees both the configured roots and actual filesystem effects can account for overlapping Libraries and partial changes. A caller can abandon a request while a commit is running.

**Rejected alternatives**
Requiring the daemon to coordinate observers lets a second caller skip cleanup. A storage-wide browse generation discards unrelated selections and cannot tell an index which paths moved.

#### Keep daemon coordination separate from transport

**Decision**
Keep use cases in the daemon crate and enforce the dependency rules of §4.1 with lint. Allow a direct call from an adapter to one engine service.

**Reason**
An Operation record has a different lifetime from both an HTTP request and the engine work it tracks. Confining generated models to the interface also lets the engine run without a router.

**Rejected alternatives**
A separate use case crate adds a boundary around daemon-specific state. Requiring a wrapper for every call duplicates feature signatures without adding coordination. Storing generated models in jobs makes an API schema change a change to execution state.

#### Keep persistence private to each feature

**Decision**
Follow the layout of [AuthService](../daemon/modules/engine/src/service/auth.rs) and its [repository](../daemon/modules/engine/src/service/auth/repo.rs) for service-owned data (§4.1).

**Reason**
A feature can change its schema and transaction together while keeping validation and ordering visible at its entry point.

**Rejected alternatives**
A shared repository layer lets another feature update rows without applying the owner's rules. Inline SQL mixes transaction details with those rules.

#### Hide Host Paths Behind the Library Abstraction

**Decision**
The API points to a location with the pair of `libraryId` and a Library-relative path.
Absolute paths on the host are not included in responses.
The exposed scope is decided only by the configuration file.

**Reason**
If arbitrary paths are not accepted from the client, the traversal check is done in one place, at the Library boundary.
The unit of `readonly` also rides on this.

**Rejected alternative**
A method in which the client specifies the root path.
The previous implementation took this form, and the server did not constrain the root to permitted directories.
It would scatter the checks across all handlers, and a miss in one place would become a hole in the whole, so we rejected it.

#### Represent Archive Nesting with NestedPath

**Decision**
The engine's internal path is represented as a single string `NestedPath` delimited by `\0`.
`StorageService` switches the filesystem at each delimiter and passes the driver a `&str` within one filesystem.
The limit on archive boundaries is given by the configuration value `max_nested_depth` (the default is in [Storage Layer Design §7.2](./design/storage.md#72-defaults)).

**Reason**
`\0` does not appear in a path component on any major OS.
Used as the delimiter, original path strings can be concatenated as they are without escaping.
Limiting the depth makes the recursive materialization of an archive bomb finite.
We made it a configuration value, not a fixed one, because this limit has no design basis and means nothing beyond stopping runaway behavior.

#### Represent Paths Inside Archives by Joining Paths

**Decision**
Paths inside archives in the API are joined like `/photos/a.zip/dir/x.png`, and the grammar of `RelativePath` is not changed.
The engine's Library service finds the boundary by searching the file system (§4.3).

**Reason**
Alternatives other than joining can express the request but break the response.
The path of an entry returned by a listing inside an archive becomes a "pair of local path and inner path", and everything from the listing response to the paths of failed entries and link targets becomes a composite key.
With joining, the path stays a single string, and the shape of the API does not change however deep the nesting goes.

The concern that "it cannot be distinguished from a folder named `a.zip`" does not hold.
A file and a directory with the same name cannot coexist in the same directory in POSIX or NTFS, and likewise on case-insensitive file systems.

**Rejected alternative 1**
An `innerPath` query parameter, or a dedicated archive endpoint.
In addition to the response-side breakage above, an array parameter would be needed once the depth became variable, so we rejected it.

**Rejected alternative 2**
Introducing a delimiter such as `!` into `RelativePath`.
It would bring an escape grammar into the grammar of paths, so we rejected it.

#### Limit the Library Boundary Check to Client Input

**Decision**
The targets of the Library boundary check are limited to the `..` and absolute paths contained in the `RelativePath` the client sent (§4.3).
We do not check for departures from the Library via symbolic links on the file system.

A link target is put in a response only when it can be resolved to a Library-relative path, and is not put in when it points outside the Library or is broken.
This keeps host paths out of responses, as required by [Hide Host Paths Behind the Library Abstraction](#hide-host-paths-behind-the-library-abstraction).

**Reason**
Only the owner can place symbolic links on the file system, and the API has no path to create them.
What corresponds to an attacker is the client side, so it is enough to doubt only strings coming from there.
This line also avoids breaking the real-world configuration of a Library that bundles external disks with symbolic links.

The rules on the side that follows them are covered by [Storage Layer Design](./design/storage.md#follow-local-symlinks-and-do-not-follow-symlinks-inside-archives).

**Rejected alternative**
Always requiring that the `canonicalize`d result is under the Library root.
A link pointing to an external disk points exactly outside the Library, so this would block the main use.

#### Represent "Is an Archive" in File Detail, Not in the Kind

**Decision**
`FileSystemEntryKind` classifies an [Entry in terms.md](./terms.md#t-entry) into `file` / `folder` / `link`, and whether one can go inside is expressed by the `archive` flag placed in the `file` detail.
The basis for the determination is the extension alone.

**Reason**
If archive were a kind, every determination on a "treat as a file" path, such as download, copy, move, delete, and filtering by `kind`, would miss zips.
An archive is a subtype of file, not a kind alongside file.

We fixed the basis to the extension so that the same rule can be used in listings inside an archive too.
If we tried to settle it by signature, each entry would have to be extracted every time the inside of an archive is listed, and the basis of the determination would differ between outside and inside.
The set of supported extensions is a property of the server, so the client is not made to hold the same list.

**Rejected alternative**
Adding `archive` to `FileSystemEntryKind`.
Every determination written as `kind == file` would miss zips, so we rejected it.

#### Expose Archive-Specific Error Kinds in the API

**Decision**
We add `UnsupportedType`, `LimitExceeded`, and `PasswordRequired` to the API's `ErrorKind` (§4.4).

**Reason**
These three are not implementation circumstances but user-visible facts about the target file.
The client needs to show separate messages for "this format cannot be opened", "too large", and "password protected".

**Rejected alternative**
Pushing them into existing kinds and carrying the details in `message`.
The client would branch by parsing the wording, and it would break whenever the wording is fixed, so we rejected it.

#### Run OpenAPI Spec-First

**Decision**
We write `openapi.yaml` by hand and wipe and regenerate `entrypoints/interface` from it.
The generated output is not edited by hand.
Only the paths for file content and HLS have the contract written in `openapi.yaml` and are implemented by hand-written routes ("Return file content responses as streams"). The image socket, which OpenAPI cannot describe, keeps the contract first in a JSON Schema ([Image Socket Design §9.1](./design/image-socket.md#make-a-json-schema-the-contract-of-the-socket)).

**Reason**
The API is the contract between the server and the two kinds of clients, and we want it placed above Rust types.
If the specification is derived from code, the contract cannot be discussed without changing the Rust implementation.

**Rejected alternative**
Code-first generation with `utoipa`.
We introduced it once, but rejected it because the contract's home becomes subordinate to the server implementation.

#### Authenticate with Server-Side Sessions, Not JWT

**Decision**
We authenticate with username and password and refer to a server-side session with an opaque identifier.
We provide two paths, cookie and bearer, but the substance is the same session.

**Reason**
We prioritized being able to expire immediately.
In a configuration with a single owner and a single server, there is no benefit in handing out tokens that cannot be expired.

**Rejected alternative 1**
JWT and refresh tokens.
Server-side state ends up being needed anyway to expire them, and the benefit of being stateless disappears.

**Rejected alternative 2**
A challenge-response handshake with a QR code and one-time token.
It was adopted in the earlier TCP-based design.
Once we moved toward HTTP and OpenAPI, there was no longer a reason to maintain a proprietary protocol.

#### The First Registrant Becomes the Only Owner

**Decision**
We accept `POST /setup` only while no user exists, and return 409 afterward.
Checking existence and creating are done atomically.

Until the owner is registered, the first `POST /setup` is accepted regardless of its source.

**Reason**
With the smallest implementation, we can close the path by which someone else becomes the owner after the owner is registered.

The window before registration is open to all devices on the LAN.
The operating premise of §2 treats devices on the same network as trustworthy, and the window is open only from the first start of the daemon until the owner is registered.
We judged that it does not justify the cost of a mechanism to close the window.

**Rejected alternative 1**
A method that prints a one-time setup token to the log at startup and requires it in `POST /setup`.
Only an operator who can read the log can register, but it adds entering a token to the requirements of `openapi.yaml` and the web client's first screen, and rules for reissuing the token are also needed, so we rejected it.

**Rejected alternative 2**
A method that limits `POST /setup` to connections from loopback.
With Docker (§9.3), the basis of distribution, even connections from a browser on the host do not look like loopback from inside the container, so we rejected it.

#### Store Passwords and Session Tokens Only as Hashes

**Decision**
Only the value mapped with argon2id for passwords and with SHA3-256 for session tokens is stored in SQLite (§7.2).

**Reason**
`sqlite.db` can leave the daemon through backups and copies.
If plaintext tokens remained, whoever read them could log in as the owner as is.
The reason a slow hash is used for passwords is to slow down brute force from leaked hashes.
A token is 32 bytes of random data and is not a target of brute force, so the fast SHA3-256 suffices.

**Rejected alternative**
Hashing passwords with `ring`'s PBKDF2-HMAC-SHA256.
It avoids adding dependencies, but it lacks the property of making parallel brute force on GPUs slower by forcing heavy memory use, so we chose argon2id.

#### Make the Default conflict `fail`

**Decision**
We make the default value of `conflict` `fail`, and reject with 409 if one already exists.

**Reason**
Overwriting is done only when explicitly requested.
If the default is destructive, an implementation that forgot to attach the parameter deletes data.

**Rejected alternative**
The engine's `TransferOptions` originally had three options, `Skip` / `Overwrite` / `Rename`, with no option to reject.
It was a design that "always does something on conflict", and could not express a safe default, so we rejected it.

#### Delete Moves the Entry to a Library-Local Trash, Unified on POST

**Decision**
Deletion moves the target into the Trash of its Library, and the owner can restore it or empty the Trash.
We unify on `POST /entries/delete` and do not use the `DELETE` verb.
We require `recursive=true` for non-empty folders.
The trash is excluded from listings, search, the timeline, and the tree.

**Reason**
The assumed user organizes a large pile of files, and deleting duplicates and junk is part of that work.
An irreversible delete makes a mistake in that work permanent, and the owner has no second chance.
A per-Library trash keeps the move on the same file system when the Library is on one file system, so deletion stays a rename and does not copy bytes.
If a Library spans file systems, the move can copy bytes.
The explicit `recursive=true` still prevents a single mistaken request from deleting a whole tree.
Batch deletion needs a body with an array of targets.
Attaching a body to `DELETE` is handled inconsistently by intermediary software.

**Rejected alternative**
Hard delete with a confirmation dialog only.
It is simpler, but it makes the main organizing operation unsafe, so we rejected it.
A trash under `state_dir` shared by all Libraries.
It would keep the Library tree clean, but a move across file systems becomes a copy, and the capacity and retention policy would have to be decided separately.
The `DELETE /files?path=` form.
It can express only single deletion and would create a double path alongside batch.

#### Identify Ratings and Tags by Content, Not by Path

**Decision**
Ratings and tags are attached to the content of an Entry, not to its path.
The identity is a full hash of the content, computed lazily when an Entry is first rated or tagged, and on a read when no hash is cached for its current path.
The hash is cached with the size, modification time, and inode of the file, or with the archive identity and inner path for an entry inside an archive.
An Entry that is moved or renamed outside Pxna keeps its ratings and tags while its content is unchanged.
Entries with identical content share ratings and tags, including across Libraries.
A change that preserves the size and modification time is not detected.

**Reason**
The assumed user already has files that Pxna did not create, and may move or rename them with another tool.
A path key would silently detach the user's own classification at the first external move.
Content is the identity that survives a move across folders and file systems without writing to the file.
Sharing tags among identical content is a consequence of that choice; it treats the same bytes as the same work.

**Rejected alternative**
A path key.
It is cheap, but it breaks on the external moves that the assumed user actually performs.
A sidecar file next to each Entry.
It is portable, but it cannot be written in a `readonly` Library or inside an archive, which are the places Pxna is meant to classify.
An inode key.
It survives a rename within one file system, but not a move across file systems or a restore from a backup.

#### Archives Are Read-Only

**Decision**
Mutating requests to paths inside archives are rejected with 403.

**Reason**
Like a `readonly` Library, it means "that is a resource that cannot be written", so it is expressed with the same kind and the same status.
Appending to an archive involves rebuilding the whole thing, depending on the format.
If it fails midway, the whole archive is broken, so inside archives we cannot satisfy the guarantee of §5 of "not leaving a half-finished state at the target path".
A copy from an archive to local is allowed because it is a composition of reading and a new publication on the local side.

The storage layer's driver also performs the same rejection a second time.
The reason and the rejected alternative are covered by [Storage Layer Design](./design/storage.md#explicitly-reject-archive-mutation).

#### Serve the Web Client Statically from the Same Origin

**Decision**
We make the web client a React SPA built with Vite, and the daemon serves it from a configured directory on the same port as the API (§10.1).

**Reason**
CORS becomes unnecessary and `SameSite=Strict` cookies can be used as is.
The distribution does not need to include a Node runtime, and the daemon can be shipped as one process and one image (§9.3).

The web client is a client-side application that only calls the API, and it represents locations decided at runtime in the URL path.
With an SPA, that form can be supported by just the daemon's fallback to `index.html`.

We read the build output from a configured directory instead of embedding it in the executable so that building and checking the daemon do not depend on Node.

**Rejected alternative 1**
A configuration that runs `next start` as a separate process.
It becomes cross-origin and CORS and CSRF would have to be redesigned.
Operation would also be two processes.

**Rejected alternative 2**
A configuration that statically exports Next.js.
We once placed it as the scaffold from create-next-app.
With static export, locations decided at runtime cannot be dynamic routes, and the location would be held in the query string.
SSR, Server Actions, and Route Handlers are also unusable, so no benefit of choosing Next.js remains, and we rejected it.

**Rejected alternative 3**
A configuration that puts nginx in front of the daemon, with nginx handling static serving and forwarding `/api`.
The daemon would no longer have static-serving code, but there would be two images and two processes.
nginx's defaults such as the body size limit, response wait time limit, response buffering, and rewriting `Host` each collide with uploads, waiting for archive extraction, streamed responses, and the `Origin` validation in §8.5.
Mistakes in those settings cannot be detected by the daemon's tests, so we rejected it.
A configuration that optionally puts a reverse proxy in front to terminate TLS is rejected in "Leave Encryption to the Network and Serve Plain HTTP".

**Rejected alternative 4**
A configuration that embeds the web build output in the daemon's executable.
The distribution would be a single file, but the web build is needed before the daemon build, and the Rust build and CI would depend on Node, so we rejected it.

#### Validate Library ids at Startup

**Decision**
We restrict a Library's `id` to `^[A-Za-z0-9._-]{1,64}$`, validate it at startup, and abort startup if it is invalid.

**Reason**
The `id` is used as a URL path segment.
For a configuration mistake, failing before startup makes the cause easier to trace than running with broken routing.

#### Compare Name Order in Natural Order

**Decision**
For name-order sorting, a name is split into runs of digits and everything else; runs of digits are compared as numbers, and the rest is compared without distinguishing case.
Names that are still equal are decided by byte order.
The name order of listings and the selection of the representative thumbnail ([Thumbnail Design §5](./design/thumbnail.md#5-representative-thumbnails)) use the same comparison.

**Reason**
Sequentially numbered file names are sometimes given without aligning the digits, and in byte order `10.jpg` comes before `2.jpg`.
For sequentially numbered images in an archive, the order of the cover and the spreads breaks.
Deciding last by byte order is to make the order of the same folder identical every time, and to keep the representative thumbnail selection and the order of a rebuilt listing snapshot from changing.

**Rejected alternative**
Comparing in byte order.
The current code's name order takes this form, but we rejected it because the order of sequential numbers breaks.

#### Return Extraction and Generation Deadline Expiry as 504

**Decision**
The engine's `Timeout` is returned as the API's `ErrorKind` `Timeout` with 504.
`Retry-After` is not attached.
The engine's `Cancelled` stays as `InternalServerError` with 500.

**Reason**
The web client displays that archive extraction and thumbnail generation exceeded their deadline separately from other failures.
The deadline is `extract_timeout_secs` for extraction ([Storage Layer Design §7.2](./design/storage.md#72-defaults)), and the per-run deadline of ffmpeg for generation ([Thumbnail Design §6.3](./design/thumbnail.md#63-failure-and-timeout)).
We chose 504 to express that the daemon could not wait for external processing (archive extraction and ffmpeg) up to the deadline.

The result of an extraction that passed the deadline is not registered in the cache, so repeating the same request can hit the same deadline expiry.
This is why we do not attach `Retry-After`, which would encourage retrying.

`Cancelled` occurs only from a requester's disconnection or the daemon's stopping, and there is no client to receive the response, so we do not add a kind.

**Rejected alternative 1**
Leaving `Timeout` as `InternalServerError` with 500.
The API would not change, but the client could not distinguish a deadline expiry from a defect, so we rejected it.

**Rejected alternative 2**
Returning `Timeout` as 503.
It would mean temporarily unavailable, which does not fit the fact that retrying can hit the same deadline expiry, so we rejected it.

#### Return File Content Responses as Streams

**Decision**
The file content response and HLS playlists and segments are returned by hand-written axum routes that the daemon places outside the generated router, and the body is streamed (§4.2).
The contract remains written in `openapi.yaml`, and the correspondence with the implementation is kept by tests.

**Reason**
The generated interface receives the response body as a `Vec<u8>`, so it would read the whole requested range into memory before returning.
For direct video playback and fetching large files, the amount returned in one response can exceed several hundred MB.
With a hand-written route, it can stream without accumulating in memory, and an ordinary browser download without `Range` also works as is.

**Rejected alternative 1**
A method that replaces the generator's templates so that streams can be returned within the generated path.
No hand-written route arises, but the templates would have to be kept up with each time the openapi-generator version is raised, so we rejected it.

**Rejected alternative 2**
A method that lowers the per-response limit and has the client fetch in pieces with `Range`.
Video players can handle it, but a browser download without `Range` could fetch only the beginning, so we rejected it.

#### Make the Docker Image the Basis of Distribution

**Decision**
The daemon is distributed to servers as a Docker image containing ffmpeg 9, ffprobe, heif-dec for images with alpha, and the web build output, for amd64 and arm64 (§9.3).

**Reason**
Thumbnails and video transcoding call ffmpeg as an external process ([Thumbnail Design](./design/thumbnail.md#call-ffmpeg-as-an-external-process)), so the execution environment needs ffmpeg.
If it is bundled in the image, behavior is not affected by the presence or version of ffmpeg in the operator's environment.
Keeping it running also only needs the container's restart setting, not per-OS service registration.
We also build for arm64 so that it can run on ARM NAS devices and small servers.

**Rejected alternative**
Distributing only native executables per OS.
The operator would have to install ffmpeg separately, and differences in version can change the behavior of frame extraction and conversion, so we rejected it.

#### Add a Windows Package Without Replacing the Image

**Decision**
Windows is also distributed as a package containing the daemon, the web build output, and the pinned ffmpeg 9 and ffprobe (§9.4).
The `release` workflow builds it.

**Reason**
Docker Desktop on Windows uses WSL 2 by default and reaches a bind-mounted library through a VM, which is slow for large local archives and undermines the promise that browsing is fast.
A non-technical operator cannot be asked to install and maintain Docker only to browse a local folder.
The package bundles ffmpeg, so the reason for rejecting native-only distribution, the operator installing a different ffmpeg, does not apply.
The Docker image remains the basis for Linux, NAS, and macOS.

**Rejected alternative**
Making the Windows package the only distribution and dropping the image.
Linux and NAS operators would lose the container's pinned environment and restart behavior, and macOS would need another native package, so we rejected it.

#### Split Distribution by Server and Desktop

**Decision**
Distribution is split by how Pxna runs, not by operating system: servers run the image, and Windows desktops run the installed package (§9.3).
Each distribution fills its own gaps instead of the two converging: the image needs no clone of the repository, and the Windows package runs without a console window and updates itself on the owner's request.

**Reason**
The gaps that set the distributions apart were a clone and `git pull` for the image, and a console window that had to stay open and no way to update for the zip.
They came from what each distribution lacked, not from having two, and the reasons for each, a pinned environment and restart behavior on servers and direct access to local drives on Windows, still hold.

**Rejected alternative 1**
Native packages on every operating system, each updating itself and registering a per-OS service.
The experience would be the same everywhere, but an ARM NAS would lose the container, macOS would need signing and notarization, and it is the most work, so we rejected it.

**Rejected alternative 2**
The image on every operating system.
It drops the reason the Windows package exists, the slow bind mounts of WSL 2, so we rejected it.

**Rejected alternative 3**
One launcher on every operating system that drives compose on a server and replaces the package on Windows.
It would give every platform the same commands, but adds an executable that every platform has to keep working, so we rejected it.

#### Keep compose.yaml to What the Host Decides

**Decision**
`compose.yaml` holds only what the operator's host decides: the image tag, the user, the published address, and the mounts of the configuration file, `state_dir`, and the Libraries.
The image provides the setup script for `init`. The compose bundle provides the configuration example alongside the example for `.env` (§9.3).
Each Release attaches the compose bundle, built from the repository's own files.

**Reason**
Operators need to be able to choose Library access and other settings before the daemon first opens their files.
The example is a starting point. Operators retain their own configuration when pulling a newer image.
The bundle is built from the same `compose.yaml` as the repository, so there is still one compose file to keep.

**Rejected alternative 1**
Having the daemon create the configuration from a template in the image at first start.
That made operators start the daemon with defaults before they could inspect the file and change settings such as `readonly`.

**Rejected alternative 2**
Having `pxna.sh` download the compose files of the chosen release before it starts the containers.
It would follow every change, but the script would rewrite itself and would have to tell the files it may replace from the operator's own, so we rejected it.

**Rejected alternative 3**
An install script run with `curl | sh`.
It is common, but what it runs is hard to check before running it, so we rejected it.

**Rejected alternative 4**
Requiring a clone of the repository for setup.
That would make operators download the source just to get the compose files and examples.

#### Locate Bundled Components by the Distribution

**Decision**
When `[web] dir` or a path of `[media]` is omitted, the daemon uses the location that its distribution bundles, relative to the daemon's executable in the Windows package; a build from source bundles nothing, so it provides only the API and searches `PATH` for the executables (§9.3).

**Reason**
On Windows the configuration lives outside the install directory, and the owner can install the package elsewhere, so a path written into `config.toml` on first start would break when the install moves.
Leaving the bundled paths out of the configuration also lets a release move its own files without editing the configuration of every operator.

**Rejected alternative 1**
Writing absolute paths into `config.toml` on first start.
They would break when the package is installed elsewhere, so we rejected it.

**Rejected alternative 2**
Resolving the bundled paths from the configuration directory, as the zip did when the package directory was the configuration directory.
The configuration directory is no longer the install directory, so we rejected it.

#### Install the Windows Package with Velopack

**Decision**
The Windows package is a per-user installer built with Velopack, and the tray updates it in place through Velopack (§9.4, §9.5).
No portable zip is published.

**Reason**
The hard parts of updating are replacing files in use, recovering from a failed replacement, and updating the updater, and they are the core of Velopack, not something worth writing here.
A tray that starts at login fits an installer, which gives shortcuts and an uninstall entry.
Velopack installs per user without elevation, builds delta packages so that an update does not download the rarely changing ffmpeg again, and reads its feed from GitHub Releases, which the `release` workflow already publishes ([Velopack's GitHub source](./knowledge/velopack-github-source.md)).
Its cost is the .NET SDK that its packaging tool needs in the `release` workflow.

**Rejected alternative 1**
Keeping the portable zip and writing the update in the tray.
Nothing would be added, but the hard parts above would be ours to write and maintain, so we rejected it.

**Rejected alternative 2**
Publishing to winget or Scoop and leaving updates to the package manager.
Our own code would be smallest, but an update would be a command rather than one action from the tray, and a winget manifest goes through review, so we rejected it.

**Rejected alternative 3**
MSIX or MSI.
MSIX effectively needs a signature and virtualizes parts of the file system, which does not suit a file manager reading any drive, and an MSI has no way to update without an updater such as Velopack, so we rejected it.

**Rejected alternative 4**
Publishing the portable zip beside the installer.
The zip would keep the problems this decision removes, no updates and the state inside the package folder, so we rejected it.

#### Run the Windows Daemon Under a Tray

**Decision**
On Windows, the tray `pxna.exe` starts the daemon `pxna-daemon.exe` as a child process without a console window, supervises it, and offers the owner's actions from its icon (§9.4).
The tray and the daemon are separate executables.

**Reason**
The Windows package is for an owner browsing the drives of the machine in front of them, so running while that user is logged in is enough, and running as that user sees the drives and mapped network drives the user sees.
A separate tray keeps Windows-specific code, the message loop of the icon, Velopack, and process control, out of the daemon, which stays the same program as in the image.
It also survives a crash of the daemon, so the owner learns that the daemon stopped.

**Rejected alternative 1**
A Windows service.
It would run before login, but installing it needs elevation, a service account does not see the user's mapped network drives, and UAC comes into play, so we rejected it.

**Rejected alternative 2**
Starting the daemon with its console window hidden.
It changes the least, but the owner could stop it only from the Task Manager, and nothing would be there to apply an update, so we rejected it.

**Rejected alternative 3**
Building the tray into the daemon.
One process is simpler to ship, but the daemon would host a GUI message loop beside tokio, and a crash would take the icon with it, so we rejected it.

**Rejected alternative 4**
A desktop application with its own window, for example on WebView2.
It would not need a browser, but it widens the scope beyond the web client served by the daemon, so we rejected it.

**Rejected alternative 5**
Starting the daemon from `start.bat` in a console window, as the zip did.
The window had to stay open while Pxna ran, and closing it stopped Pxna, so we rejected it.

#### Keep the Windows Configuration and State Outside the Install Directory

**Decision**
The Windows package uses `%LOCALAPPDATA%\Pxna` as the configuration directory, with `state_dir`, the logs, and `config.toml` inside it (§9.4).

**Reason**
Velopack replaces the installed files on an update and removes the whole install directory on an uninstall ([Velopack's install directory](./knowledge/velopack-install-directory.md)), so the state has to live elsewhere to survive both.
The state holds SQLite and caches that are large and break when synchronized, so it belongs to the local, not the roaming, profile.
The tray opens the folder from its menu, which makes up for the folder being hard to find.

**Rejected alternative 1**
Putting `config.toml` in the roaming `%APPDATA%\Pxna` and only the state in `%LOCALAPPDATA%`.
It follows the Windows convention, but the configuration holds paths of this machine's drives, which mean nothing on another machine, so we rejected it.

**Rejected alternative 2**
A folder the owner chooses, `Documents\Pxna` by default.
It is easy to find, but Documents is often synchronized by OneDrive, which would copy and could corrupt SQLite and the caches, so we rejected it.

**Rejected alternative 3**
The package folder as the configuration directory, as the zip did.
An update replaces that folder, so we rejected it.

#### Keep config.toml the Only Place to Define Libraries on Windows

**Decision**
The Windows package defines Libraries only in `config.toml`, as every distribution does (§9.1).
The tray opens the file in Notepad and restarts the daemon, and on first start writes one that registers the Pictures folder as a `readonly` Library (§9.4).

**Reason**
Deciding the exposed scope is the authority of whoever runs the daemon, not of whoever holds a web session.
On Windows the daemon runs as the user, so a web session that could add a Library could expose every file of that user.

**Rejected alternative 1**
Adding and editing Libraries from the web client.
It is the easiest for the owner, but it gives a stolen session that reach, and on Docker it would still need a mount first, so we rejected it.

**Rejected alternative 2**
A folder picker in the tray that adds a Library to `config.toml`.
It is easy to use, but it adds GUI code that only Windows has, which editing one file in Notepad does not need, so we rejected it.

#### Notify Updates Everywhere and Apply Them Only by the Owner

**Decision**
Every distribution tells the owner when a newer release exists, and only the owner applies it: from the tray on Windows, and with `pxna.sh update` on a server (§9.5).
The web client shows the notice and does not apply updates.

**Reason**
The owner of the Windows package is expected not to be technical, so an update has to be one action, while on a server `pxna.sh update` is already one command.
The engine's migrations cannot be undone by starting an older version, so the owner chooses when to update.
An update replaces or stops the program on the host, which a web session should not be able to do, for the same reason that Libraries are not defined from it.

**Rejected alternative 1**
A notice only, with the Windows owner replacing the package by hand.
It is too much to ask of the owner the Windows package is for, so we rejected it.

**Rejected alternative 2**
Updating automatically, on start on Windows and with Watchtower in `compose.yaml`.
It would need nothing from the owner, but it would run migrations that cannot be undone without the owner's consent, so we rejected it as the default.

**Rejected alternative 3**
Applying the update from the web client through the daemon and a channel to the tray.
The owner could update from the phone, but it gives a stolen session the power to replace and stop the program, and the channel would need its own authorization, so we rejected it.

**Rejected alternative 4**
The daemon updating its own image through the Docker socket.
Mounting the socket gives the container root on the host, so we rejected it.

#### Check for Updates from the Daemon by Default

**Decision**
The daemon asks GitHub for the latest release once after startup and every 24 hours, unless `[update] check = false`, and returns the result through `GET /version` to authenticated clients (§9.5).

**Reason**
A notice that is off by default reaches almost no one, and a Windows owner who never learns of an update never applies it.
The request carries no file, name, or usage, so it leaves the owner's sovereignty over the files intact (§11.1 "Judge Scope by Whether the Owner Keeps Sovereignty"), and a failed check changes nothing else, so Pxna keeps working without the outside service.
One check in the daemon serves the web client and the iOS app alike.

**Rejected alternative 1**
Checking only when the owner turns it on.
No request would leave the host by default, but the notice would reach almost no one, so we rejected it.

**Rejected alternative 2**
Checking only when the owner presses a button.
Every request would follow an action, but an owner who never presses it never learns of an update, so we rejected it.

**Rejected alternative 3**
Having the browser ask GitHub.
The host's address would not be sent, but the content security policy would have to allow GitHub, and the iOS app would need its own check, so we rejected it.

#### Bundle a Pinned Static Build of ffmpeg

**Decision**
The image bundles the GPL static build of ffmpeg 9.0 published by BtbN/FFmpeg-Builds, instead of Debian's package.
The build is pinned by the month-end autobuild release, the file name, and the SHA-256 for each of amd64 and arm64 in `Dockerfile`.

**Reason**
Debian's ffmpeg is 5.1 on bookworm, which cannot open HEIC, and 7.1 on trixie, which reads only one tile of a tile grid; ffprobe of 8.1 does not report the rotation of a tile grid ([ffmpeg and HEIF tile grids](./knowledge/ffmpeg-heif-tile-grid.md)).
The GPL build is needed because transcoding uses libx264 ([Video Playback Design §5.3](./design/video.md#53-output)).
BtbN deletes daily autobuilds after about a month and keeps month-end ones for longer, so pinning a month-end one keeps the image buildable.

**Rejected alternative 1**
Copying ffmpeg from a third-party Docker image such as `mwader/static-ffmpeg`.
It takes one line, but it depends on a further third party's image, so we rejected it.

**Rejected alternative 2**
Installing jellyfin-ffmpeg from Jellyfin's apt repository.
It would add the management of a repository and its signing key, and installs under a non-standard path, so we rejected it.

#### Publish the Container Only After Verifying Both Architectures

**Decision**
For amd64 and arm64, we build the image on a native runner each, push it by digest without a tag, and pass the smoke test against the pulled digest.
The daemon of the Windows package passes the same smoke test, except `heif-dec`, which the package does not bundle.
The smoke test checks the health endpoint and the SPA, creates the owner and logs in, reads the media info of a short video made with the bundled ffmpeg, fetches one HLS segment of it, runs `heif-dec --version` in the image, and logs in again after a restart.
Tags are added only to the digests that passed.
Every run packs the compose bundle once. The image smoke test edits a copy of the bundled example in a fresh directory and checks the Library name through the API on first start and after replacing `config.toml` and restarting.
Publication attests and uploads the same archive.
The daemon runs as a non-root user: the image's user is UID/GID 10001, `compose.yaml` runs it as `PXNA_UID:PXNA_GID`, and the `init` service gives that user the state, while the operator decides its permissions on the Libraries (§9.3).

**Reason**
A successful build alone cannot confirm that the executable and ffmpeg work on each architecture.
We make verification including execution and restart a condition for publication.
The test covers what can differ between architectures and packages, which are ffprobe, the libx264 of the GPL build, `heif-dec`, and the state that survives a restart, through the REST contract alone, so it does not have to follow the messages of the image socket.
Pushing by digest before the test lets the publication tag the tested manifests instead of building again, so the published bytes are the verified ones.
Running the image from the bundle checks on each architecture what an operator runs, `compose.yaml`, the `init` service, and `pxna.sh`, and packing the bundle in every run lets a manual run check the archive itself without a Release.
GitHub's macOS runners cannot start containers, so no run tries Docker Desktop on a Mac, and the Linux runs of the same image stand in for it.
By starting as non-root, permissions on the Library can be specified on the host side.

**Rejected alternative 1**
A method that verifies execution on only one architecture and only passes the build for the other.
Runtime problems of the other could not be confirmed before publication, so we rejected it.

**Rejected alternative 2**
Building both architectures on one runner with QEMU.
The arm64 Rust build would be emulated and slow, and the test would not run on the real architecture, so we rejected it.

**Rejected alternative 3**
Passing each image as an OCI archive between jobs and pushing it only after the verification.
Nothing would reach the registry before verification, but the push would have to keep the digest of the tested archive, which is easy to break, so we rejected it.
The cost of the adopted method is that a failed verification leaves an untagged version in the registry.

**Rejected alternative 4**
Checking only the health endpoint and the SPA.
The daemon answers the health endpoint only after its startup check of the media tools passes, but that check reads only their versions and options, and the tools at work and the state across a restart would stay unchecked, so we rejected it.

**Rejected alternative 5**
Packing the compose bundle in the publication job and running the smoke test from the files of the checkout.
A file left out of the archive or a lost executable bit would show only after a version tag, so we rejected it.

#### Release the Image and the Windows Package from One Version Tag

**Decision**
A push of a version tag `v*` publishes the image, the Windows package, and the compose bundle from the `release` workflow.
One job publishes them, and only after every verification of the image and the Windows package has passed.
A push to main publishes nothing, and a manual run, even with a tag as its ref, builds and verifies without pushing to the registry.

**Reason**
`latest` then means the last release, and the image and the Windows package of one tag are always the same version.
Publishing only after every verification keeps a tag from having one without the other.
A manual run is for trying the workflow, so it leaves the public registry alone; a prerelease tag such as `v0.0.1-verify.1` tries the publication itself.

**Rejected alternative 1**
Publishing `latest` and the commit SHA on every push to main.
The newest image would arrive sooner, but `latest` would not be a release, and it would differ from the Windows package of the last tag, so we rejected it.

**Rejected alternative 2**
Publishing `edge` on every push to main and `latest` on a tag.
Main could be tried without building from source, but it adds a trigger and a second set of tagging rules, and building from source already serves that purpose, so we rejected it.

**Rejected alternative 3**
Publishing the image and the Windows package independently, each after its own verification.
A failure of one would leave a tag with only the other, so we rejected it.

#### Tag the Image by Semantic Version

**Decision**
The tag `vX.Y.Z` publishes the image as `X.Y.Z`, `X.Y`, and `latest`.
A prerelease tag `vX.Y.Z-<suffix>` publishes only `X.Y.Z-<suffix>`.

**Reason**
Container tags conventionally drop the `v`, and update tools such as Renovate read them as semantic versions.
`X.Y` lets an operator follow patch releases alone.
A prerelease must not move a tag that operators follow.

**Rejected alternative 1**
Publishing `vX.Y.Z` and `latest`, the same strings as the Git tag.
The names would match the Release and the files of the Windows package, but there would be no way to follow patch releases alone, so we rejected it.

**Rejected alternative 2**
Publishing the major version `X` as well.
While the version is 0.x, `0` would mean the same as `latest`, so we rejected it.

#### Attest the Published Image and the Windows Package

**Decision**
The publication attests the image digest, the files of the Windows package, and the compose bundle with GitHub artifact attestations.
It attaches no SBOM.

**Reason**
An operator can check where each of them came from with `gh attestation verify`, without a key that the project manages.
The Windows executables are not signed, so an attestation is what lets an operator check their origin.
An SBOM would list the Debian packages but not the contents of the static ffmpeg build, which is the dependency that matters most, so it is not worth its cost now.

**Rejected alternative 1**
Relying on the provenance that buildx attaches by default.
It costs nothing, but an operator has no simple way to check it, and the Windows package gets nothing, so we rejected it.

**Rejected alternative 2**
Attaching an SBOM as well.
It would miss the contents of the static ffmpeg build, as the reason above says, so we rejected it.

#### Run the Published Image from compose.yaml

**Decision**
`compose.yaml` runs `ghcr.io/omnius-labs/pxna`, at `latest` unless `PXNA_VERSION` names a version.
The package is public, so the image is pulled without logging in.
`pxna.sh start` pulls it when it is missing and starts it without the submodules, and building from source is a separate compose override that `pxna.sh start --build` uses.

**Reason**
An operator on a NAS should not have to build Rust to run Pxna.
One compose file for both keeps the `init` service, the mounts, and the published address in one place.
The image holds only what the public repository builds, so making it public discloses nothing new, and an operator needs no GitHub account or token to pull it.
GitHub does not let a public package become private again, so this cannot be undone short of deleting the package, and even that leaves the copies that hosts already pulled.

**Rejected alternative 1**
Keeping a second compose file for Releases beside the repository's own, so that no clone is needed.
There would then be two compose files to keep in step, so we rejected it; the compose bundle is built from the repository's file instead (§11.1 "Keep compose.yaml to What the Host Decides").

**Rejected alternative 2**
Leaving `compose.yaml` building from source and documenting how to run the image.
The operator would have to write the compose setup, including the `init` service that gives the state directory its owner, so we rejected it.

**Rejected alternative 3**
Keeping the package private and having operators log in to `ghcr.io`.
Every operator would need a GitHub account and a token with read access to the package, for an image built from a public repository, so we rejected it.

#### Operate the Container with pxna.sh

**Decision**
The compose bundle holds `pxna.sh`, a POSIX shell script with one subcommand per action of the operator (§9.3).
`start` starts the containers, `update` pulls the image that `PXNA_VERSION` names and recreates them on it, `restart` restarts the daemon so that it reads `config.toml` again, `stop` removes the containers and keeps `.pxna`, and `logs` follows the daemon's log.
In a clone, `start --build` builds the image from source with `compose.build.yaml` and starts it; `restart` keeps that image, and `start` without `--build` or `update` returns to the published image.
The script recognizes `--build` at any position among the arguments of `start` and passes the others to Compose.
Before invoking Git or Compose, `start`, `update`, and `restart` require a regular `config.toml` file and print the copy command if it is missing.
Without a subcommand, or with one it does not know, it prints its usage and runs nothing.

**Reason**
The operator should not have to remember which compose subcommands, flags, and service name do what they want, so each action is one word.
`docker compose up -d` leaves a running container as it is while its image and the compose files are unchanged, and the daemon reads `config.toml` only when it starts, so applying an edit needs its own action.
`update` is then the one command that the notice of §9.5 names.
The script stores no state between invocations.
Building from source is another way to start, so it is an option of `start`, given each time.
Passing `--build` on to Compose with `compose.yaml` alone would start the published image without building, so the script handles it itself.
The script checks for the configuration and initializes submodules for `start --build`, leaving container management to Compose.
A NAS may have no Python, so the script is POSIX shell.

**Rejected alternative 1**
Plain `docker compose` commands, documented in README.
They are standard and match the GUIs of NAS devices, but the operator has to type the right combination of subcommands, flags, and the service name, so we rejected it.

**Rejected alternative 2**
A script per action, as `start.sh`, `stop.sh`, and `start-from-source.sh` were.
Each name had to be remembered on its own, and none of them restarted the daemon, so we rejected it.

**Rejected alternative 3**
A setting in `.env` that makes `start` and `update` build from source.
It would remember the choice, but which image runs would depend on a setting the operator may have forgotten, so we rejected it.

**Rejected alternative 4**
A separate `build` subcommand that builds from source and starts the image, as `pxna.sh` had.
Its name did not say that it also starts Pxna, and keeping it beside `start --build` would leave two commands for one action, so we rejected it.

#### Write the Release Scripts in Python Without Dependencies

**Decision**
The scripts that the `release` workflow runs, the smoke test and the image tags, are Python on the standard library in `scripts/`, run with the Python 3.12 or later that the runners provide, and the `ci` workflow runs their unit tests and those of `pxna.sh` when they change, while the checks of the smoke test against a daemon run in every run of the `release` workflow.
The smoke-test steps of the workflow only call the script with arguments; the smoke test itself starts, restarts, and stops the daemon of each distribution and prints its log on a failure.
The files that go into a package are in `packs/<distribution>/`, and the image's init script is written in the `Dockerfile`.

**Reason**
Starting the daemon, comparing the configuration, printing the log, and cleaning up had grown inline in the workflow, where they could be neither run locally nor tested.
The standard library has HTTP, JSON, and processes, and the runners provide Python 3.12 or later ([GitHub's hosted runners](./knowledge/github-runner-python.md)), so the scripts need no setup step and run alike on the Linux and Windows runners and locally.
The image's init script, the workflow's scripts, and the files of the Windows package shared `packaging/`, though they change for different reasons.

**Rejected alternative 1**
Keeping the smoke test in bash with curl and jq.
On Windows it needs Git Bash, which rewrites arguments that look like paths, and the inline steps would remain, so we rejected it.

**Rejected alternative 2**
Pinning Python with mise.
The version would match everywhere, but every job that sets up mise would install Python as well, which scripts on the standard library do not need, so we rejected it.

**Rejected alternative 3**
Python with third-party packages run through uv.
HTTP would be easier to write, but it adds a tool and outside packages to the release path, so we rejected it.

**Rejected alternative 4**
Keeping the scripts in `.github/scripts/`.
It is a common place for the scripts of workflows, but the scripts are also run locally, for example against an image built from source, and a hidden directory is easy to miss there, so we rejected it.

#### Leave Encryption to the Network and Serve Plain HTTP

**Decision**
The daemon serves plain HTTP and does not terminate TLS.
Devices on the LAN connect directly, and access from outside the LAN goes through a VPN such as Tailscale.
`compose.yaml` publishes the listening port on the address given by the environment variable `PXNA_BIND`, which defaults to `127.0.0.1`.
The operator who wants other devices to connect sets `PXNA_BIND`, for example to `0.0.0.0`.
The bundled template `config.toml.example` sets `[web] insecure_cookie = true` (§9.1, §9.3), and the daemon's own default of `insecure_cookie` stays `false`.

**Reason**
The daemon does not need to issue or renew certificates, and the operator does not need a proxy in front of it.
The VPN encrypts the path outside the LAN, and the operation of §2 already trusts the LAN.
Nothing is exposed until the operator chooses to, which matters because `POST /setup` accepts the first request regardless of its source (§7.1).
Once the operator sets `PXNA_BIND`, enabling `insecure_cookie` in the bundled configuration lets a phone on the LAN or the VPN log in over plain HTTP.
Keeping the daemon's default at `false` keeps a daemon started by other means, or opened through `localhost`, on the stricter cookie.
When `PXNA_BIND` is a specific address such as a VPN's, Docker fails to publish if the host does not have that address yet when the container starts, so an operator who cannot guarantee that uses `0.0.0.0`.

**Rejected alternative 1**
A configuration that puts Tailscale Serve in front to receive HTTPS and forward it to `127.0.0.1`.
The cookie would keep `Secure` and the `__Host-` prefix and `compose.yaml` would not change, but the operator would have to set up the proxy, and whether it keeps `Host` as received, which the `Origin` validation of §8.5 depends on, would have to be confirmed, so we rejected it.

**Rejected alternative 2**
A configuration in which the daemon terminates TLS itself.
It would need certificate issuance and renewal in the daemon, so we rejected it.

**Rejected alternative 3**
A configuration in which `compose.yaml` publishes the port on all interfaces of the host by default.
A phone on the LAN or the VPN could log in right after `docker compose up`, but the container would be exposed before the operator chose to, and anyone who could reach it before setup could register as the owner (§7.1), so we rejected it.

**Rejected alternative 4**
A configuration that changes the daemon's default of `insecure_cookie` to `true`.
Every way of starting the daemon would work in plaintext, but a daemon opened through `localhost` or behind HTTPS would also lose `Secure`, so we rejected it.

#### Judge Scope by Whether the Owner Keeps Sovereignty

**Decision**
A feature is in scope only if the owner keeps sovereignty over the files under it.
Sovereignty has six parts.

- The files stay on the owner's disks, with the names and folders the owner gave them
- Anything that passes through a third party can be decrypted only by the owner
- The files' contents, names, and modification times are not changed
- The owner can leave Pxna with the files as they are and with ratings and tags in a standard form
- Pxna keeps working without its author, an account, or any outside service
- Processing such as thumbnail generation and inference runs on hosts the owner controls

Cloud storage and relays are acceptable when they are end-to-end encrypted.
Inference is acceptable on any host the owner controls, including another machine at home, and not on an outside service.

**Reason**
The owner's objection is to losing control over the files, not to the cloud as such.
"Do not entrust files to the cloud" would reject an end-to-end encrypted relay, which lets the owner reach the daemon from outside without exposing anything, while it says nothing about ratings and tags that cannot be taken out or about background work the owner cannot stop.
Inference needs the plaintext, so encryption cannot protect it, and only where it runs can.

**Rejected alternative**
Not using the cloud as the test.
It is simple to apply, but it rejects encrypted relays and misses leaving and control, so we rejected it.

#### Keep Background Work Quiet and Under the Owner's Control

**Decision**
Nothing has to finish before the owner can start browsing, and browsing does not wait for background work.
Background work runs within a budget, shows its progress, can be stopped and resumed, and is opt-in.
How the owner sees and controls it is deferred (§11.2).

**Reason**
A photo app that generates thumbnails for the whole library in a first batch makes a new owner wait before the first look, and work that keeps using the CPU without the owner's knowledge takes control of the owner's own hardware away.
Thumbnails are already generated only on request ([Thumbnail Design §10.1](./design/thumbnail.md#generate-when-a-request-is-received)), so this governs aggregation and the local AI of §11.2.

**Rejected alternative 1**
Having no background work.
Every heavy job would run only when the owner looks or asks, but the timeline, recursive listings with conditions, and duplicate detection need an index built in advance, so we rejected it.

**Rejected alternative 2**
Only giving browsing priority over background work.
It is what the scheduler already does, but it leaves the CPU use itself out of the owner's control, so we rejected it.

#### Browse Through the Tree and Shelves

**Decision**
The tree of Libraries and folders is authoritative, and Shelves are the other way to browse it.
A Shelf is a saved Shelf type, Scope, Filter, and display values, and the timeline is a type of Shelf.
Search narrows what a folder or a Shelf lists for the moment, and is not a Shelf.
The daemon stores Shelves, and every client reads and edits the same ones.
A Shelf names folders and rules, never member Entries.

**Reason**
The files in the tree are not organized, and the owner wants to browse them in units that cut across folders: the books of a shelf spread over several folders, the unrated images of several output folders of an image generator, the photos of several Libraries by date.
Search and the timeline were each such a unit with a range selection of its own, and neither could be kept.
One concept removes the duplication and lets a unit of work be saved, and search, which is what the owner does inside a unit, narrows it without becoming a second kind of unit.
Naming folders and rules keeps the files where they are, and keeps a Shelf apart from an album (§2.1), whose membership would have to be kept per Entry.
The daemon stores Shelves so that a unit made on the desktop can be opened on the phone, and the other way round.

**Rejected alternative 1**
Keeping search and the timeline as separate modes and adding saved searches.
The present screens would stay, but three places would choose a range in different ways, so we rejected it.

**Rejected alternative 2**
A Shelf that is a set of folders only, without a Filter.
It is the simplest, but a unit such as "the unrated images" could not be saved and would have to be searched again each time, so we rejected it.

**Rejected alternative 3**
Keeping Shelves in each client.
No daemon change would be needed, but a Shelf made on one device would not exist on the other, so we rejected it.

**Rejected alternative 4**
Search as an Unsaved Shelf, which saving made a Shelf.
It was the earlier form and kept one concept for both, but searching left the folder being viewed and composing a Shelf and searching were one state, so it gave way when search became a narrowing of what is viewed ([Client Design §5.1](./design/client.md#search-narrows-what-is-being-viewed-for-the-moment)).

#### Resolve Display Settings over the Display Preferences, Folder Settings, and the Shelf

**Decision**
The Layout, the sort, the tile size, and the thumbnail shape are resolved from the display preferences, then the folder settings of the nearest folder at or above that has them, then the open Shelf, the later winning.
Inside a Shelf, folder settings do not apply, because a Shelf's listing spans folders ([Client Design §5.1](./design/client.md#do-not-apply-folder-settings-inside-a-shelf)).
Folder settings are stored in the daemon's database keyed by the Library and the Library-relative path, follow the daemon's own moves and renames, and are lost when the folder is moved or renamed outside Pxna.
Every client shares them, as it shares the display preferences.

**Reason**
A shelf of books or an output folder is a whole subtree, so without inheritance every folder under it would need the same setting.
The Shelf wins because the owner made it for one piece of work.
A file next to the folder would change the tree and cannot be written in a `readonly` Library or inside an archive.
Losing a folder's settings on an outside rename is cheaper than identifying folders by content, which a folder does not have.

**Rejected alternative 1**
Folder settings without inheritance.
They are easy to predict, but a deep shelf would need a setting on every folder, so we rejected it.

**Rejected alternative 2**
Only Shelves, without folder settings.
There would be fewer concepts, but reading books while walking the tree would need a Shelf for each folder, which goes against the tree being authoritative, so we rejected it.

**Rejected alternative 3**
A settings file inside each folder.
It would follow outside moves, but it changes the owner's tree and cannot be written where Pxna is meant to classify, so we rejected it.

#### Give the Web Client and the iOS App the Same Operations

**Decision**
The web client, on wide and narrow screens alike, and the iOS app offer the same operations: browsing through the Libraries and the Shelves, search, the viewer with its modes and rate mode, ratings and tags, creating and editing Shelves, Entry operations, uploads, and downloads ([Client Design §5.1](./design/client.md#give-narrow-screens-every-operation-of-wide-screens-reached-by-touch)).
Each reaches them in the way its screen is used: the keyboard, the pointer, and drag and drop on a wide screen, and the selection mode, the long press, and dialogs by touch.
Both clients share the navigation of a left area or drawer with the "Library" and "Shelf" tabs, the display menu, the Settings page or screen, and the activity, so the owner learns one arrangement.

**Reason**
The owner reaches the server from whichever device is at hand, and a file seen on the phone should be acted on there, without waiting for a computer.
The conflict policy, Operations, and uploads (§8) are the daemon's, so a second client builds only their entrances and the activity, not the rules.
Classifying in bulk is still fastest with a keyboard and a large screen, which the wide screen keeps.

**Rejected alternative**
Organizing on the web client and viewing on the phone: Entry operations and uploads on the wide web client only, and the iOS app viewing, rating, and editing Shelves.
It was the earlier form and built each Entry operation once, but the phone browser and the iOS app could not act on a file the owner was looking at, so it gave way.

#### Store Shelves and Folder Settings per User in Tables of the Daemon's Database

**Decision**
Shelves, their locations, their exclusion patterns, and folder settings are rows of four tables in `sqlite.db`, keyed by the user (§6.5).

**Reason**
The daemon's own moves have to find the locations and the folder settings at or under a path, which a table keyed by Library and path finds by one range, and a location in its own row is rewritten without touching the rest of its Shelf.
An exclusion pattern is not a path, so it is stored as the string it is and needs no range.
Keying by the user follows ratings and tags, so the values do not mix with others' if users are ever added ([Rating and Tag Design §8.1](./design/rating-tags.md#save-ratings-and-tags-per-user-and-allow-them-in-readonly-libraries)).

**Rejected alternative**
One JSON value for all Shelves, as the display preferences are stored.
It would need no tables, but every move would rewrite every Shelf and finding the locations under a path would read them all, so we rejected it.

#### Replace a Shelf Whole, and Resolve Folder Settings on the Client

**Decision**
A Shelf is created, replaced whole, deleted, and reordered through its own requests, and the folder settings are read in full at startup and resolved by the client, value by value from the nearest folder at or above (§6.5).

**Reason**
A Shelf is edited on one screen and saved as a whole, as the display preferences are, so replacing it whole needs no rule for merging parts.
The owner is expected to set only a few folders, so reading them all costs one small response, and resolving on the client lets a folder open with its values without a request per folder.
Resolving value by value lets a folder set only its sort and keep the Layout of the shelf above it.

**Rejected alternative 1**
Updating parts of a Shelf in place of replacing it whole.
A request would be smaller, but the merge of parts would need its own rules and tests for a screen that saves the whole, so we rejected it.

**Rejected alternative 2**
A request per folder that returns the values the server resolved.
The client would hold no settings, but every move between folders would wait for one more request, so we rejected it.

**Rejected alternative 3**
Inheriting the whole set of the nearest folder that has settings.
The rule would be simpler, but a folder that sets one value would hide every value set above it, so we rejected it.

#### Move Folder Settings and Shelf Locations with the Daemon's Own Changes

**Decision**
A rename or move by the daemon reassigns the folder settings and the Shelf locations at or under the path, and a delete removes the folder settings and keeps the locations, which then are missing (§6.5).
An exclusion pattern is not a path, so neither changes it.

**Reason**
The daemon knows its own changes, as it does when it reassigns the rows of its indexes, so a Shelf or a folder setting does not break when the owner reorganizes through Pxna.
A deleted folder's settings have nothing left to apply to, while a missing location tells the owner which part of a Shelf to fix.
An exclusion pattern follows names wherever they are, so it needs no reassignment.

**Rejected alternative**
Leaving the Shelf locations as they are on a move.
Moves would touch one table fewer, but a Shelf would lose a folder the owner only moved through Pxna, so we rejected it.

#### Carry a Folder Moved Entry by Entry When It Leaves Its Source

**Decision**
In a move that goes entry by entry, a folder's own settings and the Shelf locations naming it are reassigned once the folder has left its source.
A folder that stays keeps them, and a destination folder that has settings keeps its own (§6.5).

**Reason**
Such a move creates or merges the destination folders and moves the files one by one, so there is no rename of the folder to follow.
A folder that has not left is still where the owner sees it, so what names it stays with it.
A destination folder that existed is the same folder after the merge, so its settings do not change for an Entry the owner moved into it.

**Rejected alternative 1**
Reassigning the whole subtree at once with the top folder.
It would be one step, but a merge would remove the destination's settings, and a partly moved folder would lose the settings of what stayed.

**Rejected alternative 2**
Replacing the destination folder's settings with the moved folder's.
The moved folder would look as it did, but a folder that was not replaced would change, so we rejected it.

**Rejected alternative 3**
Following only renames within one Library.
The entry-by-entry moves would need no rule, but every move across Libraries would drop the folder's settings and leave its locations missing, so we rejected it.

#### Create the Default Shelf Once from timelineLibraries

**Decision**
The first read of the Shelves of a user whose row in the `users` table does not record the default Shelf creates the default Shelf Timeline and sets that record in the same transaction, and it is not created again (§6.5).
Its locations are the roots of the Libraries in `timelineLibraries` that still exist, or of every Library at that moment when none is saved or none remains, and a Library added later is not added to it.
A read while no Library is configured, or by a user who has the most Shelves, creates and records nothing.

**Reason**
Creating it at the first read takes over the Libraries the owner chose for the timeline, and it works for a user who is registered after the daemon starts.
A record on the user's row is one value per user that the creating transaction sets, so a deleted default Shelf stays deleted, as an owner who deleted it meant, and two first reads at once create it once.
Ids of Libraries removed from the configuration name nothing, and a Shelf names its folders, so it lists what it was made with, like any other Shelf.
A Shelf with no location cannot exist, and recording the default Shelf without creating it would leave an owner who configures the first Library later without one.
An owner who made 200 Shelves before the first read keeps that limit, and by recording nothing still gets the default Shelf once one is deleted.

**Rejected alternative 1**
Creating it in the migration that adds the tables.
It would be one step, but the owner may not be registered yet, and there would be no user to key it by, so we rejected it.

**Rejected alternative 2**
Creating it whenever the user has no Shelf.
It needs no record, but an owner who deleted every Shelf would get the default one back, so we rejected it.

**Rejected alternative 3**
A location that means every Library, so that a Library added later joins the default Shelf.
The earlier timeline behaved so while nothing was saved, but a Shelf would then hold a rule no other Shelf has, and the owner can add the new Library's root in one step, so we rejected it.

**Rejected alternative 4**
Recording the default Shelf as created by a read while no Library is configured.
It would need no case of its own, but the owner would never get the default Shelf, so we rejected it.

#### Name the Default Shelf in the List of Shelves

**Decision**
The record of the default Shelf on the user's row holds its id, and `GET /shelves` returns that id as `defaultShelfId` while a Shelf with it exists (§6.5).
A record made before the id was recorded is cleared once by the migration that adds it, and the next read creates the default Shelf again.

**Reason**
The web client's Shelf tab opens the default Shelf when no Shelf it opened last remains ([Client Design §3.1](./design/client.md#31-web)), and the owner may rename, reorder, and edit it like any Shelf, so only its id says which Shelf it is.
Clearing an old record creates the default Shelf again instead of guessing which Shelf it was; there is one owner, and a second Timeline that appears is deleted like any Shelf.

**Rejected alternative 1**
Finding the Shelf named Timeline.
It needs no change in the daemon, but a renamed default Shelf would be lost and another Shelf of that name mistaken for it, so we rejected it.

**Rejected alternative 2**
Matching an old record to the Shelf created at the time it records.
It would keep the default Shelf of an existing installation, but it guesses from timestamps, so we rejected it.

#### Hold Folder Settings and Shelves in the Shape of the Display Preferences

**Decision**
Folder settings and Shelves hold the Layout, the tile size, and the thumbnail shape per set of the wide and narrow screens, and the sort once, each of which can be unset (§6.5).

**Reason**
The layers are resolved value by value, so each value has to have the same shape in every layer.
A tile size means a width in CSS pixels on a wide screen and a number of columns on a narrow one ([Client Design §3.9](./design/client.md#39-display-preferences)), so one value could not serve both.

**Rejected alternative**
One set without the tile size, which would stay in the display preferences only.
The shape would be smaller, but a shelf of books could not ask for larger covers, or for covers shown whole rather than cropped, so we rejected it.

#### Check a Shelf's Scope and Filter, and Its Locations for Form Only

**Decision**
Saving a Shelf applies to its locations and exclusion patterns the checks that `listEntries` applies to a Scope, and checks its locations for form only, not for whether they name a folder; whether a timeline Shelf's filter names only images and videos is not checked (§6.5).

**Reason**
A Scope built from a Shelf is sent to `listEntries`, so applying the same checks means a saved Shelf never fails that request by its shape, and keeps the two rules from drifting apart.
A location that names nothing is already a missing location, which the listing names and the client leads to editing, while a check at saving would refuse to save a Shelf whose folder was removed outside Pxna until each such location was removed.
The conditions panel changes the kinds and the Shelf type one at a time, and a pair that does not suit is still answered by the rules of `listEntries`.

**Rejected alternative 1**
Checking at saving that every location names a folder or an archive.
A mistyped location would be caught, but a Shelf with a location removed outside Pxna could not be saved again, so we rejected it.

**Rejected alternative 2**
A separate validator for Shelves could accept a Scope that `listEntries` refuses. Both use the engine's Scope validator.

**Rejected alternative 3**
Refusing a timeline Shelf whose Filter names other kinds than images and videos.
No such pair would be stored, but an edit that changes the kinds before the Shelf type could not be saved in between, so we rejected it.

#### Store Locations and Folders by the Normal Form of Their Paths

**Decision**
A Shelf location and a folder of the folder settings are stored by their Library-relative path with `.` and `..` resolved, and returned in that form (§6.5).
An exclusion pattern is stored as the string it was given, without resolving it as a path.

**Reason**
A rename or move finds the rows at or under its path by the prefix of the path, as it finds the ratings and tags, which are stored in the same form, so a path stored as given, such as `/a/../b`, would not be found.
An exclusion pattern is not a path, and resolving `.` or `..` inside it would change the glob the owner wrote.

**Rejected alternative**
Storing a location as it was given.
A client would read back the string it sent, but such a location would not follow a move, so we rejected it.

#### Replace the Order of the Shelves by Naming Every Shelf Once

**Decision**
`PUT /shelves/order` accepts only a list that names every Shelf of the user exactly once, and refuses any other with `InvalidInput`; a new Shelf goes last (§6.5).

**Reason**
A client that has not read a Shelf created on another device sends a list without it, and refusing that list lets the client reread and reorder what the owner sees, instead of the daemon putting the Shelf where the owner did not choose.

**Rejected alternative**
Putting the Shelves the list does not name after the ones it names.
It would never refuse a list, but where a Shelf created elsewhere goes would depend on the timing of the two devices, so we rejected it.

### 11.2 Deferred

The following are intentionally undecided.
Until the "conditions for deciding" are met, they stay in the current form.

#### Limiting Login Attempts

**Current state**
Failed logins are not counted, and there is no mechanism to slow attempts.

**Why not decide now**
Under the operating premise of §2, those who can try to log in are limited to devices on the same network.
The unit of limiting (the source or the username) and the rules that do not lock out the legitimate owner change with the form of exposure.

**Conditions for deciding**
When the daemon is exposed beyond the LAN and a VPN, or when brute-force logins are actually observed.

#### Validating the Host Header for Setup and Login

**Current state**
`POST /setup` and `POST /auth/login` accept any `Host`.
On an uninitialized daemon, a page that passes DNS rebinding to a local address can therefore create the first owner with its own credentials.
`OriginCheck` does not help: it compares `Origin` with `Host`, and both belong to the attacker under rebinding.

**Why not decide now**
The right rule depends on how the daemon is reached.
An allowlist of the configured listen address and `localhost` is simple but breaks access through a reverse proxy or a tunnel, where the browser sends the proxy's name.
Requiring a one-time setup token shifts the problem to how the owner learns the token.
Requiring `Origin` on these two endpoints is weaker than either, because the browser omits it for some requests.

**Conditions for deciding**
When the setup window is exposed beyond the host itself, or when the first deployment guide names a proxy or tunnel as the supported way to reach the daemon.

#### Multi-User and Permission Model

**Current state**
A single owner.
`UserRole` has only `owner`.

**Why not decide now**
It is made out of scope in §2.1.
Per-Library readonly is enough for the use at present.

**Conditions for deciding**
When a demand to use the same daemon by multiple people arises.
At that point, per-Library access control and a concept of operation ownership become necessary.

#### Persisting Operations

**Current state**
Held only in memory.
Disappears on restart.

**Why not decide now**
A copy that was in progress at restart has been interrupted anyway.
Even if only the state were restored, the processing could not be resumed.

**Conditions for deciding**
When implementing the resumption of interrupted operations.
In that case, not only the operation's state but also a record of processed entries would be needed.

#### Optimistic Locking with ETag / If-Match

**Current state**
`openapi.yaml` defines `ETag` on read responses, but does not accept conditional updates.
The display preferences, the Shelves, and the folder settings are replaced without a version, and the later write wins.

**Why not decide now**
In a single-owner configuration, simultaneous updates to the same file, or to the same Shelf from two devices, happen rarely.

**Conditions for deciding**
When simultaneous editing from multiple clients actually becomes a problem.
Or when we want to detect conflicts with changes by external processes.

#### Separating the Admin Port

**Current state**
There is no admin port, and it listens only on the same `listen_addr` as the API.

**Why not decide now**
What would be exposed for administration (metrics, health checks, operational actions) has not been decided.
Splitting only the port before deciding what to expose cannot settle the position of the boundary.

**Conditions for deciding**
When operations requiring authorization separate from the API appear.

#### RAR and Password-Protected Archives

**Current state**
Pxna reads ZIP and 7z archives.
A RAR archive is not recognized as an archive, and an encrypted ZIP or 7z is reported as `PasswordRequired` rather than opened.

**Why not decide now**
The assumed user has some archives, and the common case is an unencrypted ZIP.
RAR needs a decoder that is not in the current dependencies, and its license and distribution terms would have to be checked before adding it.
Password entry adds a secret to the API and the web client.

**Conditions for deciding**
When the archives the target user actually keeps are RAR or password-protected often enough that the current support is the reason they do not use Pxna.

#### Local AI for Organization

**Current state**
Ratings and tags are manual.
No model runs in the daemon, and no embedding or duplicate index exists.

**Why not decide now**
The first bet is similar and duplicate detection with an embedding model on a host the owner controls, the daemon's own or another machine at home ([§11.1](#judge-scope-by-whether-the-owner-keeps-sovereignty)), but the model, its license, the CPU cost, where it runs, and the shape of the opt-in UI are not chosen.
It is background work, so it runs under the control that "Controlling Background Work" below defers, quiet, within a budget, visible, stoppable, and opt-in ([§11.1](#keep-background-work-quiet-and-under-the-owners-control)).
The content hash used by ratings and tags (§11.1) gives exact duplicates a key; near-duplicates still need an embedding, so the order is fixed even though the model is not.

**Conditions for deciding**
When the library has enough duplicate or near-duplicate content that manual cleanup is the bottleneck, a model can run within the budget of a host the owner controls, and the control of background work is decided.
The first job is similar and duplicate detection; automatic tagging, OCR, and face clustering are decided after that.

#### Controlling Background Work

**Current state**
At startup, aggregation starts for a Library whose timeline index has no file row or whose name index is not usable, and it also starts every `scan_interval_secs` unless that is 0 ([Timeline Design §6.3](./design/timeline.md#63-when-aggregation-starts)).
Its progress is returned by the timeline's status API and is not an Operation.
A running aggregation cannot be stopped, and aggregation is not opt-in, so it does not yet meet §11.1 "Keep Background Work Quiet and Under the Owner's Control".

**Why not decide now**
The mechanism, such as one list of background work that every client shows and how stopping and opting in are offered, depends on the work it governs, and the second kind of work, the local AI of "Local AI for Organization" above, is not designed.
Making aggregation opt-in also removes the name index that recursive listings with conditions answer from, so what happens to search before the owner opts in has to be decided with it.

**Conditions for deciding**
Before the local AI for organization is designed, or when the owner reports aggregation as a burden.

#### Searching by Embedded Metadata

**Current state**
Listings match Entries by name, rating, and tags.
Exif and the generation parameters an image generator embeds in a PNG, such as the prompt, are not searched.

**Why not decide now**
Searching them needs an index of metadata contents that follows external changes, which is the consistency §2.1 avoids for full-text search.
Owners of generated images do look for images by prompt, but showing the embedded text of one Entry needs no index and may be enough.

**Conditions for deciding**
When Shelves are in use and finding generated images by name, rating, and tags is not enough.

#### A Native macOS Package

**Current state**
macOS runs the image through Docker Desktop (§9.3).

**Why not decide now**
Docker Desktop on macOS also reaches a bind-mounted library through a VM, the reason the Windows package exists (§11.1 "Add a Windows Package Without Replacing the Image"), but no macOS operator has reported browsing as slow.
A native package would also need its own signing and notarization to start without warnings.

**Conditions for deciding**
When a macOS operator finds browsing a local library through Docker Desktop too slow.

#### Signing the Windows Executables

**Current state**
The installer, the tray, and the daemon of the Windows package are not signed (§9.4).
SmartScreen warns on the first run of the downloaded installer, and where Smart App Control is on, Windows blocks unsigned executables without reputation and offers no exception for one app ([Unsigned executables on Windows](./knowledge/windows-unsigned-executables.md)).

**Why not decide now**
Before operation, the author is the only Windows owner, and can allow the installer by hand or turn Smart App Control off.
No signature removes the SmartScreen warning at once, since reputation builds over weeks of downloads, and Azure Artifact Signing is open to individuals only in the USA and Canada.

The options, and the cost of each:

1. Azure Artifact Signing: about USD 9.99 a month, open only to an organization that passes its validation, or to an individual in the USA or Canada.
2. An OV certificate from a CA in the Microsoft Trusted Root Program: a yearly fee and the custody of its key, with the same slow reputation.
3. The Microsoft Store: the Store signs an MSIX package it distributes, but MSIX does not suit Pxna (§11.1 "Install the Windows Package with Velopack"), an installer listed in the Store still needs our own signature, and the Store is another channel beside the GitHub Release, with its own review.

**Conditions for deciding**
When the Windows package is given to a Windows owner other than the author, or when someone reports that SmartScreen or Smart App Control kept them from installing it.

## 12. Current State and Remaining Work

### 12.1 Implementation Status

The boundaries in §§3–4 are implemented. The [engine services](../daemon/modules/engine/src/service.rs) own Library resolution, browsing and listing, the Timeline, video sessions, uploads, the mutation scope with its observers, and the repositories of ratings, Shelves, preferences and authentication; [Engine](../daemon/modules/engine/src/service/engine.rs) opens them together, registers every observer before the first write and shuts them down.
The [daemon use cases](../daemon/entrypoints/daemon/src/usecase.rs) keep what only a daemon does: the [Operation tracker](../daemon/entrypoints/daemon/src/usecase/operation.rs), which allocates Operation IDs and feeds a walk's progress into records, and the update check.
They use no generated model: the [interface](../daemon/entrypoints/daemon/src/interface.rs) turns requests into plain values ([convert.rs](../daemon/entrypoints/daemon/src/interface/convert.rs)) and results into the wire representation ([wire.rs](../daemon/entrypoints/daemon/src/interface/wire.rs)), and Problem responses and the image socket limits live there.

`daemon/openapi.yaml` defines the contracts for authentication, Libraries, file operations, uploads, and Operations.
The generated `omnius-pxna-interface` includes all paths of this contract, and CI checks that there is no diff against the regenerated result.

The daemon has configuration loading, the process lock, and the startup code of the generated router.
If you copy the template `daemon/config/config.toml.example` as `config.toml` and pass its directory to `--config-dir`, it works as far as loading the configuration and listening on `listen_addr`.
`config.toml` contains actual settings, so it is not put under git management.
`get_health` returns the daemon's running state.
The read-side `listLibraries`, `getLibrary`, `getEntryMetadata`, `listEntries`, and `readFileContent` are connected to the business logic.
Paths that take a path call `StorageService` after checking the Library boundary, and can read inside archives too.
The paths for setup, login, the current user, and logout are also connected, and paths requiring authentication can be called with the session cookie or bearer obtained by setup or login.
`Origin` validation is applied to mutating requests that carry a cookie.
The 6 read-side paths are verified by tests that call handlers directly, and the authentication paths by tests that go through the HTTP router.
The content response is returned as a stream by a hand-written route and carries the requested range and `ETag`.
`listEntries` puts the MIME types of images and videos in the listing's `metadata.contentType`.
The engine's `Timeout` is returned as a 504 `Timeout`.
When `[web] dir` is set, the daemon serves the web build output outside `/api`.

Thumbnails, sprite sheets, and display images are served only over the image socket ([Image Socket Design §10](./design/image-socket.md#10-current-state-and-remaining-work)).
It returns them for images, videos, folders, and archives, and this is verified by tests that go through a real WebSocket.
CI installs ffmpeg and ffprobe and makes the video tests mandatory with `PXNA_REQUIRE_FFMPEG=1`.
Locally, if neither executable is present and the requirement is not specified, the video tests are skipped.
The thumbnail output format is the `[thumbnail] format` setting (the default is WebP).
`getMediaInfo` splits the response by `kind` for images and videos, and for images returns dimensions and shooting info.
Display preferences can be read and written with `GET /preferences` and `PUT /preferences`, and are saved in SQLite.
The mutating side has `LibraryMutationService` as its entry point, whose scope every synchronous write, Upload commit and Operation goes through.
How its changes reach listings, thumbnails, indexes and metadata today, and the move to a mutation scope, are in [Library Mutation Design §8](./design/library-mutation.md#8-current-state-and-remaining-work).
Uploads check the chunk offset and the final size, and Operations hold individual failures, skips, cancellation, and the destinations processed.
The implementation status of the storage layer, listing and search, thumbnails, video playback, the client, the timeline, and ratings and tags is authoritative in [Storage Layer Design §10](./design/storage.md#10-current-state-and-remaining-work), [Listing and Search Design §9](./design/listing.md#9-current-state-and-remaining-work), [Thumbnail Design §11](./design/thumbnail.md#11-current-state-and-remaining-work), [Video Playback Design §8](./design/video.md#8-current-state-and-remaining-work), [Client Design §6](./design/client.md#6-current-state-and-remaining-work), [Timeline Design §10](./design/timeline.md#10-current-state-and-remaining-work), and [Rating and Tag Design §9](./design/rating-tags.md#9-current-state-and-remaining-work) respectively, and is not restated in this section.

The `release` workflow packs the compose bundle, builds the image for amd64 and arm64, and packs the Windows package with `vpk`, and runs `scripts/smoke_test.py` against each, the image from that bundle with `pxna.sh`; on a pushed version tag it publishes them with the compose bundle and attests them.
`pxna.sh` starts, updates, restarts, and stops the published image with `compose.yaml`, and `pxna.sh start --build` builds it from source in a clone.
The compose bundle supplies both examples, so the operator can configure and run the image without a clone.
`v0.1.0`, the only release, predates the compose bundle and the image's `pxna-init`, which the `init` service runs, so the steps of README need the next release.
The Windows installer installs the tray, which starts the daemon without a console window, keeps the configuration, state, and logs in `%LOCALAPPDATA%\Pxna`, and applies an update from the tray; the package is packed as `OmniusLabs.Pxna` with `vpk`, and each Release carries the installer, the full package, and `releases.win.json`.
Each build records its distribution, so the image and the package find their bundled web output and ffmpeg without those paths in `config.toml`, and a build from source serves only the API and searches `PATH`.
The daemon asks GitHub for the latest release a minute after it starts and every 24 hours unless `[update] check = false`, and `GET /version` returns the result to an authenticated client, which the web client shows in its settings menu.
§9.3 to §9.5 describe the distribution these are.

The library-local trash and the content hash for ratings and tags are not implemented; they are M25 and M26 in §12.2.
The documents describe browsing through the tree and the Shelves (§2, §6.5).
The daemon stores and serves the Shelves and the folder settings, creates the default Shelf, and keeps both in step with its own renames, moves, and deletes. The web client lists, opens, saves, and arranges the Shelves, and reads, writes, and applies the folder settings.
It stores a Shelf type, its locations, and its exclusion patterns with each Shelf, leaves what the patterns match out of the listings of a Scope, and keeps the patterns unchanged when a folder moves. A normal Shelf lists the direct children of its locations or node, and a timeline Shelf reads descendants and the insides of archives. The web client edits the Shelf type, the locations, and the exclusion patterns in three groups, lists a normal Shelf's folders as a tree under its row in the list of Shelves, shows the Shelf, its start, and the path in the breadcrumb, searches folder view and a Shelf through a search bar, with the archive choice of a normal Shelf, and puts Entries into the node a normal Shelf has open with new folder, paste, upload, and drops on its tree and folder tiles.
The code reads a Scope through `listEntries` in every order and counts its months, with the Scope and the Filter in a POST body built from the Shelf's scope and filter, and the web client reads a folder, the tree, a Shelf, and the timeline through it.
The code serves the contract in the structure of [API Design](./design/api.md#15-current-state-and-remaining-work), whose §15.1 records what it covers.
The local AI assistance of §2 is a deferred item in §11.2.

### 12.2 Roadmap

The order is provisional.
Only the dependencies must be respected.
M7 and M31 are retired numbers and are not used; M34 took over the removal of M31.

| No. | Content | Dependencies assumed | State |
| --- | --- | --- | --- |
| M0 | Align the configuration schema and the generated interface with the source of truth, and establish the daemon's startup and health response | None | Done |
| M1 | Implement Library-relative path resolution and boundary checks in the daemon layer, and connect Libraries and the read-side APIs to the engine | M0 | Done |
| M2 | Add the `users` table and password verification, implement setup and auth, and remove the old challenge method | M0 | Done |
| M3 | Implement the engine's write, copy, move, create, and delete, and connect Upload and Operation | M1 | Done |
| M4 | Implement the thumbnails, sprite sheets, display images, representative thumbnails, and cache of the [Thumbnail Design](./design/thumbnail.md), and connect them to the thumbnail API | M1 | Done |
| M5 | Implement the storage service and archive driver of the [Storage Layer Design](./design/storage.md), and enable browsing inside archives | M1 | Done |
| M6 | Switch the web client to a Vite SPA served from the daemon on the same origin, add sorting and cursors of listings and the `Timeout` response to the server, and implement the tree, grid, and image viewer of the [Client Design](./design/client.md) | M0, M1, M2, M4 | Done |
| M8 | Implement the stream routes, media info, and transcoded playback of the [Video Playback Design](./design/video.md), and the web client's video viewer | M1, M6 | Done |
| M9 | Build the amd64 and arm64 Docker images that include ffmpeg and the web build output | M0, M6 | Done |
| M10 | Implement the snapshots, `offset`-based page extraction, name matching, and recursion limits of the [Listing and Search Design](./design/listing.md), and abolish cursors and `searchEntries` | M1 | Done |
| M11 | Implement thumbnail WebP output and the quality setting, the display preferences API and storage, and media info for images | M2, M4, M8 | Done |
| M12 | Implement the web client's screen skeleton, the display preferences screen, grids and lists that secure the overall height, and search | M10, M11 | Done |
| M13 | Implement the web client's Entry operations and activity panel | M3, M12 | Done |
| M14 | Implement the web client's viewer enhancements, swapping to the original image, and the info panel, and put the rotation of images read with ffmpeg in the media info | M11, M13 | Done |
| M15 | Implement the web client's viewer touch operations (flicks to move back and forth, pinch and double-tap to zoom, a downward swipe to close) | M6, M14 | Done |
| M16 | Implement the index, aggregation, reflection of the daemon's own changes, and the timeline API of the [Timeline Design](./design/timeline.md) | M5, M8, M10 | Done |
| M17 | Implement the web client's timeline screen | M13, M14, M16 | Done |
| M18 | Implement the storage and API of the [Rating and Tag Design](./design/rating-tags.md), the info panel's tags, and the viewer's rate mode | M2, M14 | Done |
| M19 | Implement the name index of the [Listing and Search Design](./design/listing.md), its update by aggregation, answering recursive listings with conditions from it, and the web client's notice for walked results | M10, M16, M18 | Done |
| M20 | Have the web client want folder and archive thumbnails again after the daemon's own changes, so that a changed representative appears | M13, M23 | Not started |
| M21 | Make the address the compose port is published on configurable with `PXNA_BIND` (default `127.0.0.1`) and enable `insecure_cookie` in the bundled configuration (§11.1) | M9 | Done |
| M22 | Implement the search API across Libraries of the [Listing and Search Design](./design/listing.md#53-listing-several-locations), and the web client's search mode with its conditions in the left area and the three-choice mode switch | M12, M17, M18 | Done |
| M23 | Merge every want for a source into one source job, carry thumbnails, sprite sheets, and display images over the [image socket](./design/image-socket.md), switch the web client to it with its own image cache, and remove the thumbnail HTTP route | M4, M12, M14 | Done |
| M24 | Implement `locate` of the [Listing and Search Design](./design/listing.md#45-locating-an-entry) in the three listing APIs, and have the web client's directly opened viewer URL and "Show in folder" use it | M22 | Done |
| M25 | Implement the library-local Trash: move deleted entries into the Trash, restore and empty them, exclude the Trash from listings, search, the timeline, and the tree, and add the delete confirmation and Trash screen of the web client | M3, M10, M13, M16, M22 | Not started |
| M26 | Identify ratings and tags by a lazily computed content hash, cache it with the file's metadata or the archive identity and inner path, and share ratings and tags among identical content | M2, M10, M18, M22 | Not started |
| M27 | Hold the insides of archives in the name index, replace an archive's rows by `ArchiveIdentity`, and keep walks out of archives while the index is not usable, as in [Listing and Search Design §5.1](./design/listing.md#51-name-index) | M19 | Done |
| M28 | Implement `listEntries` over a Scope and a Filter, with pages by `offset` and by cursor in timeline-date order, the locations cut off, walked, and missing, and the per-month counts over the same Scope and Filter ([Listing and Search Design §4.6](./design/listing.md#46-pages-in-timeline-date-order), [§5.3](./design/listing.md#53-listing-several-locations), [Timeline Design §7](./design/timeline.md#7-reading)) | M24, M27 | Done |
| M29 | Carry the Scope and the Filter of `listEntries` in the shapes a Shelf holds ([Listing and Search Design §9.2](./design/listing.md#92-roadmap), L6), and implement the storage and API of Shelves and folder settings, their reassignment by the daemon's own changes, and the default Shelf (§6.5) | M2, M3, M11 | Done |
| M30 | Rebuild the web client around the Libraries and the Shelves: the left area, the conditions bar and the Unsaved Shelf, the timeline Layout, folder settings, and how archives open ([Client Design §3](./design/client.md#3-screens)) | M28, M29, M34 | Done |
| M32 | Decide and implement the control of background work (§11.2 "Controlling Background Work"), including what the Shelves list before the owner opts in to aggregation | M27, M30 | Not started |
| M33 | Export ratings and tags in a standard form ([Rating and Tag Design §8.2](./design/rating-tags.md#exporting-ratings-and-tags-in-a-standard-form)), leaving out or marking the Entries in the Trash | M25, M26 | Not started |
| M34 | Replace the API contract in place with the structure of [API Design](./design/api.md#152-roadmap): one Entry namespace, one listing into one Entry page, which removes the listing and month APIs that `listEntries` replaces, `202` with an Operation for every batch command, and Problem Details for every error, moving the web client in the same changes | M28, M29 | Done |
| M35 | Store a Shelf type and excluded places with each Shelf, carry them in the API and in the Scope of `listEntries` and `listEntryMonths`, leave the excluded places out of listings ([Listing and Search Design §9.2](./design/listing.md#92-roadmap), L7), reassign them with the daemon's own changes, and give the existing Shelves their types by their Layouts (§6.5) | M29, M34 | Done |
| M36 | Rebuild the web client's left area and search: the tabs, the conditions panel, the Shelf types and Shelf nodes, putting Entries in a node, and search as a narrowing of folder view and of a Shelf ([Client Design §3.1](./design/client.md#31-web), [§3.6](./design/client.md#36-shelves-and-search)) | M30, M35 | Done |
| M37 | List a normal Shelf's direct children, expand any Shelf, group its conditions, replace excluded places with glob patterns, show the Shelf breadcrumb, and remove the saved name condition ([Client Design §3.6](./design/client.md#36-shelves-and-search), [Listing and Search Design §5.3](./design/listing.md#53-listing-several-locations)) | M35, M36 | Done |
| M38 | Build, verify, and publish the image from a version tag together with the Windows zip, check both with one smoke test, attest them, and switch `compose.yaml` to the published image (§9.3) | M9, M21 | Done |
| M39 | Bring the web client to the rules of [Web UI Design](./design/web-ui.md): targets on narrow screens, full text of truncated names, icons, reduced motion, and reordering Shelves from their context menu | None | Done |
| M40 | Run the image without a clone using the image's `init` script and the compose bundle attached to each Release (§9.3) | M38 | Done |
| M41 | Record the distribution in each build, locate the bundled components by it, check for a newer release in the daemon, return it from `GET /version`, and show the notice in the web client (§9.3, §9.5) | M38, M43 | Done |
| M42 | Replace the Windows zip with the Velopack installer: the tray that supervises the daemon, the configuration and state in `%LOCALAPPDATA%\Pxna`, updates from the tray, and the packaging, smoke test, and publication in the `release` workflow (§9.4, §9.5) | M41 | Done |
| M43 | Replace `start.sh`, `stop.sh`, and `start-from-source.sh` with `pxna.sh`, write the smoke test and the image tags of the `release` workflow in Python with tests in `ci`, rename `packaging/` to `packs/`, and pack the compose bundle in every run so that the smoke test runs it (§9.3, §9.5) | M40 | Done |
| M44 | Remove how an archive opens from the display preferences, the folder settings, and the Shelves in `openapi.yaml`, read the values stored with it without it, and remove it from the web client (C25 of [Client Design §6.2](./design/client.md#62-roadmap)) | None | Not started |
| M45 | Give the web client the Settings page, the display menu, the activity button and sheet, and every operation on narrow screens (C24 and C26 to C28 of [Client Design §6.2](./design/client.md#62-roadmap)) | None | Not started |

The first milestone is the state in which M1, M2, M4, and M6 are in place and you can browse a Library in a browser with the tree and the thumbnail grid.
M3 is not included in this milestone, but may proceed in parallel.

The item that still blocks the positioning in §2 is M32 (control of background work), then M25 (library-local trash), M26 (content hash for ratings and tags), and M33 (exporting ratings and tags), in that order of priority, which the dependencies of the table do not enforce; M15 (viewer touch operations), M19 (name index), M27 (the insides of archives in the name index), M28 (`listEntries` in every order and its months), M30 (the web client around the Shelves), M34 (the API structure), M35 (the Shelf types and the excluded places), M36 (the web client's left area and search), and M37 (the direct children, the expansion, the grouped conditions, the exclusion patterns, the breadcrumb, and the search archive choice), which came first, are done.
The iOS app follows the Shelf type and the Shelf scope in its own repository, and follows M44 and the arrangement of M45 there too.
M34 also needs the iOS app to follow the replaced contract, which it does in its own repository.

The breakdown of M4 is in [Thumbnail Design §11.2](./design/thumbnail.md#112-roadmap), of M5 in [Storage Layer Design §10.2](./design/storage.md#102-roadmap), of M8 in [Video Playback Design §8.2](./design/video.md#82-roadmap), of M10 in [Listing and Search Design §9.2](./design/listing.md#92-roadmap), and of M11 only V4 of [Video Playback Design §8.2](./design/video.md#82-roadmap); the thumbnail output and the display preferences API are done and have no remaining work.
The server side of M14 is V5 of the same §8.2.
The current state of the completed M13, M14, and M15 is in [Client Design §6](./design/client.md#6-current-state-and-remaining-work).
The current state of the completed M19 is in [Listing and Search Design §9.1](./design/listing.md#91-current-code), [Timeline Design §10.1](./design/timeline.md#101-current-code), and [Client Design §6.1](./design/client.md#61-current-code).
The current state of the completed M39 is in [Web UI Design §9.1](./design/web-ui.md#91-current-code) and [Client Design §6.1](./design/client.md#61-current-code).
The breakdown of M20 is T1 of [Thumbnail Design §11.2](./design/thumbnail.md#112-roadmap) and C11 of [Client Design §6.2](./design/client.md#62-roadmap).
The breakdown of M23 is IC1 to IC3 of [Image Socket Design §10.2](./design/image-socket.md#102-roadmap); M20 follows M23, because its revalidation comes with the image socket.
M16, M17, and M18 have no remaining work. The current state of M16 is in [Timeline Design §10](./design/timeline.md#10-current-state-and-remaining-work), of M17 in [Client Design §6.1](./design/client.md#61-current-code), and of M18 in [Rating and Tag Design §9](./design/rating-tags.md#9-current-state-and-remaining-work).

For confirmed defects, see [issues.md](./issues.md).
