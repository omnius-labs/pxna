<p align="center">
<img width="128" src="https://github.com/omnius-labs/pxna/blob/main/docs/logo.png?raw=true" alt="Pxna logo">
</p>

<h1 align="center">Pxna - Omnius Remote File Manager (Work in Progress)</h1>

[![ci](https://github.com/omnius-labs/pxna/actions/workflows/ci.yml/badge.svg)](https://github.com/omnius-labs/pxna/actions/workflows/ci.yml)

Pxna is a self-hosted remote file manager. A Rust daemon serves files from directories on your server (Libraries), and a web client lets you browse, view, search, and manage them from a browser.

Pxna is not a photo app that imports your files. It reads the folders you already have, including inside ZIP and 7z archives, and adds browsing and ratings and tags without moving anything, plus the file operations to manage them. It is built for a single owner on a home server who does not want to upload the library to a cloud.

## Features

- Browse a Library as a tree, grid, or list, with thumbnails for images and videos, including inside ZIP and 7z archives
- Receive thumbnails, sprite sheets, and display images over one WebSocket per tab, cached in the browser and revalidated by `ETag`
- View images and play videos, including on-the-fly HLS transcoding of formats a browser cannot play
- Timeline view that groups media by date
- Ratings and tags stored outside the files, usable in readonly Libraries and inside archives, with filtering in search
- Upload, rename, move, copy, and delete files
- Single-owner authentication with server-side sessions
- English and Japanese UI, chosen from the browser's language or the settings menu
- Docker image with ffmpeg 9 and libheif included

The design documents are in [docs/design.md](docs/design.md).

## Development

### Repository Setup

Please initialize the submodules right after cloning.

```sh
git submodule update --init
```

To keep the submodules in sync on `git pull` and `git checkout`, also run `git config submodule.recurse true` (add `--global` to apply it to every repository).

### Installing Required Dependencies

#### Debian and Ubuntu

```sh
sudo apt-get install -y libclang-dev
```
This package is required for RocksDB.

#### Node.js

Node.js is managed with [mise](https://mise.jdx.dev/). Run `mise install` in the repository root to install the version pinned in `mise.toml` and `mise.lock`. This also provides the `openapi-typescript` command used by `npm run gen:api`.

### Running the Web Client

The web client (`ui-web/`) is a Vite and React single-page application. The daemon serves its build output on the same port as the API.

```sh
# Build the web client. daemon/config/config.toml.example points [web] dir at ui-web/dist.
cd ui-web
npm ci
npm run build

# Create your own configuration from the example. daemon/config/config.toml is not tracked by git.
cd ../daemon
# To keep an existing setup, copy config/pxna.toml instead of the example.
cp config/config.toml.example config/config.toml

# Start the daemon. It listens on 0.0.0.0:6050 and serves the web client at http://localhost:6050/.
cargo run -p omnius-pxna-daemon -- start --config-dir ./config
```

While changing the web client, run `npm run dev` in `ui-web/` instead of rebuilding. The dev server proxies `/api` to `http://localhost:6050`.
After editing `daemon/openapi.yaml`, run `npm run gen:api` in `ui-web/` to regenerate the API types.

The application uses TypeScript 7. Lint and formatting are enforced by Biome; run `npm run lint` in `ui-web/` (Biome itself is independent of the TypeScript version).
API type generation runs the mise-managed `openapi-typescript`, so run `mise install` once before `npm run gen:api`.

### Adding UI Components

UI components are checked into `ui-web/src/components/ui/`; the shadcn CLI is not a project dependency.
When adding a component, run the pinned CLI from `ui-web/`:

```sh
npx --yes shadcn@4.21.4 add <component>
```

Use trusted registry configuration and local paths.
The CLI still depends on [braces with an unpatched denial-of-service vulnerability](https://github.com/advisories/GHSA-vfj7-8cjw-p6xm); removing it from the project does not patch the CLI itself.

### Linting

```sh
(cd daemon && cargo make lint)
(cd ui-web && npm run lint)
```

### CI

The `ci` workflow runs on a pull request, on a push to `main` or `release/*`, and on a manual dispatch.
A change selects the jobs by the files it touches, and the `gate` job always reports, so it is the one check meant for branch protection.

| Change | Jobs |
| --- | --- |
| `daemon/**` | `daemon-lint`, `daemon-test` |
| `daemon/openapi.yaml` | `daemon-lint`, `daemon-test`, `ui`, `interface` |
| `daemon/sockets/image.schema.json` | `daemon-lint`, `daemon-test`, `ui` |
| `ui-web/**`, `mise.toml`, `mise.lock` | `ui` |
| `.github/**` | Every job |
| Anything else, such as `docs/` | Only `changes` and `gate` |

A pull request runs the daemon tests on Linux, and a push to `main` or `release/*` runs them on Linux, macOS, and Windows.
A separate `dependency-audit` workflow runs weekly and on dependency changes; it is not part of the merge gate.
The design is in [ci.md](./docs/design/ci.md).

Run the same checks by hand:

```sh
(cd daemon && cargo make lint)
(cd daemon && cargo nextest run --all-features)
(cd ui-web && npm ci && npm run lint && npm run typecheck && npm test && npm run build)
(cd ui-web && npm run gen:api && npm run gen:image-socket && test -z "$(git status --porcelain -- src/api)")
bash daemon/entrypoints/gen-interface.sh && test -z "$(git status --porcelain -- daemon/entrypoints/interface)"
```

The daemon tests need ffmpeg 9 and, on Linux, `heif-dec` from libheif. The CI installs ffmpeg 9 on every runner and libheif on Linux and macOS; the Docker image includes both for container use.
The `postgres` test binary starts a container, so it needs a container runtime and runs on Linux only.

## Running in Docker

Each release publishes the image `ghcr.io/omnius-labs/pxna` for amd64 and arm64, for Linux, NAS, and macOS with Docker Desktop.
It also attaches the compose bundle `pxna-v<version>-compose.tar.gz`, which holds `compose.yaml`, `.env.example`, `config.toml.example`, `compose.override.yaml.example`, and `pxna.sh`, so a clone of the repository is not needed.
Unpack the bundle into an empty directory, prepare `.env` and `config.toml`, then run `./pxna.sh start`. It pulls the image when it is missing and starts the container:

```sh
mkdir pxna && cd pxna
# Download the bundle of the latest release, or take it from the Releases page.
gh release download -R omnius-labs/pxna -p '*-compose.tar.gz'
tar xzf pxna-*-compose.tar.gz
cp .env.example .env
cp config.toml.example config.toml
# Edit .env and set PXNA_CONTENTS_DIR to the absolute path of your library.
# Edit config.toml. For example, set readonly = true to prevent writes to the library.
./pxna.sh start
```

`pxna.sh` runs `docker compose` in its own directory, and each subcommand names an action: `start`, `update`, `restart`, `stop`, `logs` to follow the daemon's log, and `build`.
Run it without arguments for the list. Arguments after a subcommand are passed to its `docker compose` command.

In a clone, use the same two copy commands before running `./pxna.sh start` or `./pxna.sh build`.
Compose reads host settings from `.env` and mounts `config.toml` read-only at `/config/config.toml`.
The [configuration example](config.toml.example) lists the available settings.
Library paths in `config.toml` refer to paths inside the container.
The daemon reads the file only at startup, so run `./pxna.sh restart` after editing it.
Without `config.toml`, `start`, `update`, `restart`, and `build` print the copy command and stop.
You can still use `stop` and `logs`.

**Upgrading from a bundle that used `.pxna/config/pxna.toml`**

Stop the old container before switching versions, since the process lock has moved.
Replace the bundle files in the same directory, keeping `.env`, any `compose.override.yaml`, and `.pxna/state`.
For this upgrade, copy your existing settings with `cp .pxna/config/pxna.toml config.toml` instead of copying the example.
Review the file and run `./pxna.sh update` with a matching image version.
There is no automatic migration.

`PXNA_VERSION` in `.env` chooses the version: a release such as `1.2.3`, `1.2` to follow its patch releases, or `latest`, the last release and the default.
Run `./pxna.sh update` to pull the image it names and recreate the container on it when the image changed.

The daemon asks GitHub for the latest release of `omnius-labs/pxna` a minute after it starts and every 24 hours, and the web client then shows the new version with the step that applies it, which for the image is `./pxna.sh update`.
The request carries the user agent `pxna` and nothing about the operator or the files, the result is held in memory only, and a failed check changes nothing else.
Set `[update] check = false` in `config.toml` and run `./pxna.sh restart` to stop the check.

Open `http://localhost:6050` and create the owner account. The image includes the SPA, ffmpeg 9, ffprobe, and libheif's heif-dec for images with alpha.
The container listens on `127.0.0.1` only. Change the address with `PXNA_BIND` and the port with `PXNA_PORT`.
Setting `PXNA_BIND=0.0.0.0` exposes pxna to your network. Authentication is a single owner password, so use it only on a trusted network or behind an HTTPS reverse proxy.
The container runs as `PXNA_UID:PXNA_GID` (default `1000:1000`), so match them to the owner of the library (`id -u`, `id -g`) when you want to modify files.
The SQLite database, uploads, and caches live in `.pxna/state`, which survives restarts. The `init` service prepares `.pxna/state` for that user on startup.
`PXNA_CONTENTS_DIR` is mounted at `/libraries/contents`, which backs the `contents` library.
`TZ` (default `Asia/Tokyo`) sets the time zone used by the timeline.
Without `compose.yaml`, mount your own configuration at `/config/config.toml` and give UID/GID `10001:10001` read access to it and write access to the state directory.
The daemon locks `pxna.lock` in that directory, which defaults to `/state` in the example.
The image finds its web output and ffmpeg without `[web] dir` or `[media]`.

Run the following command to remove the containers and keep `config.toml` and `.pxna/state`:

```sh
./pxna.sh stop
```

### Adding Libraries

`.env` sets only one directory. To add more, copy the override template; `docker compose` merges `compose.override.yaml` automatically, and it is not tracked by git:

```sh
cp compose.override.yaml.example compose.override.yaml
# Edit compose.override.yaml and mount each directory at /libraries/<id>.
# Add a matching [[libraries]] entry with path = "/libraries/<id>" to config.toml.
./pxna.sh start
```

### Building from Source

In a clone of the repository, `./pxna.sh build` initializes the submodules, builds the image from the `Dockerfile` as `pxna:local`, and starts it with the same settings, ignoring `PXNA_VERSION`.
`./pxna.sh stop` stops it as well, and `./pxna.sh start` or `./pxna.sh update` returns to the published image:

```sh
./pxna.sh build
```

The image build fails with a message if the submodules are empty, for example when you build with `compose.build.yaml` directly without `./pxna.sh build`.

## Running on Windows

Each release also provides a Windows installer built with Velopack, `OmniusLabs.Pxna-win-Setup.exe`.
It installs the tray, the daemon, the web client, and ffmpeg 9 for the current user, without elevation, so Rust, Node.js, and Docker are not required.
The installer is built by the `release` workflow; until a tagged release exists, run that workflow manually and download the `windows` artifact.

1. Run `OmniusLabs.Pxna-win-Setup.exe`. It installs into `%LOCALAPPDATA%\OmniusLabs.Pxna` and adds Start menu and desktop shortcuts to the tray.
2. The tray starts the daemon and keeps an icon in the notification area. Open <http://127.0.0.1:6050/> and create the owner account.
3. The first start writes `%LOCALAPPDATA%\Pxna\config.toml` with the Pictures folder as a `readonly` library. Edit it, then choose "Restart the daemon" in the tray.

To keep an existing Windows configuration, quit the tray and copy `%LOCALAPPDATA%\Pxna\pxna.toml` to `%LOCALAPPDATA%\Pxna\config.toml` before starting the new version.
Otherwise the tray creates the default configuration and leaves the old file untouched.

The tray menu opens Pxna in the browser, opens `config.toml` in Notepad, opens the data folder, restarts the daemon, checks for and applies an update, turns starting at login on and off, and quits.
An update downloads from the GitHub Releases and restarts the tray; ratings, tags, and settings live in `%LOCALAPPDATA%\Pxna`, which survives an update and an uninstall.
Uninstalling removes `%LOCALAPPDATA%\OmniusLabs.Pxna` and the login entry, and leaves `%LOCALAPPDATA%\Pxna`; delete that folder by hand to remove the data.

The executables are not signed, so Windows SmartScreen may ask for confirmation, and Smart App Control may block them.
Choose "More info" and "Run anyway" only if you downloaded the installer from the official release page.
The daemon is built with the Microsoft C++ toolchain; if Windows reports that `VCRUNTIME140.dll` or `MSVCP140.dll` is missing, install the [Microsoft Visual C++ Redistributable (x64)](https://aka.ms/vs/17/release/vc_redist.x64.exe).
HEIC and AVIF images that need an alpha channel are not supported, because `heif-dec` is not bundled.
The daemon listens on `127.0.0.1` only. To use it from another device, change `listen_addr` in `config.toml` to `0.0.0.0:6050` and allow the port in Windows Firewall, or use a VPN such as Tailscale.
Pxna is licensed under the GNU Affero General Public License v3.0; see [LICENSE](LICENSE), [THIRD_PARTY_NOTICES.txt](packs/windows/THIRD_PARTY_NOTICES.txt), and the ffmpeg license in the install directory's `ffmpeg` folder.

## Checking a Release

Each release attests the image, the Windows installer and its packages, and the compose bundle with GitHub artifact attestations, so you can check that they were built by this repository's `release` workflow:

```sh
gh attestation verify oci://ghcr.io/omnius-labs/pxna:<version> -R omnius-labs/pxna
gh attestation verify OmniusLabs.Pxna-win-Setup.exe -R omnius-labs/pxna
gh attestation verify OmniusLabs.Pxna-<version>-full.nupkg -R omnius-labs/pxna
gh attestation verify releases.win.json -R omnius-labs/pxna
gh attestation verify pxna-v<version>-compose.tar.gz -R omnius-labs/pxna
```

## Contributing

This project is not accepting external contributions for now.

## License

Pxna is licensed under the [GNU Affero General Public License v3.0](LICENSE).

## Links

- Official Documentation: https://docs.omnius-labs.com/
