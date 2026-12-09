#!/bin/sh
# Pull the published image and start the containers. On first start the daemon creates .pxna/config/pxna.toml.
# PXNA_VERSION in .env chooses the version; the default is latest. Extra arguments are passed to `docker compose up`.
# To build the image from source instead, run start-from-source.sh.
set -eu

cd "$(dirname "$0")"

docker compose pull
exec docker compose up -d "$@"
