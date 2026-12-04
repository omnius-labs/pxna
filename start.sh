#!/bin/sh
# Create config/pxna.toml if missing, then pull the published image and start the containers.
# PXNA_VERSION in .env chooses the version; the default is latest. Extra arguments are passed to `docker compose up`.
# To build the image from source instead, run start-from-source.sh.
set -eu

cd "$(dirname "$0")"

if [ ! -e config/pxna.toml ]; then
    cp config/pxna.toml.example config/pxna.toml
    echo "Created config/pxna.toml from config/pxna.toml.example."
fi

docker compose pull
exec docker compose up -d "$@"
