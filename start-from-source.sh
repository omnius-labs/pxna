#!/bin/sh
# Initialize the submodules, create config/pxna.toml if missing, then build the image from source and start the containers.
# Extra arguments are passed to `docker compose up`. stop.sh stops them, as for start.sh.
set -eu

cd "$(dirname "$0")"

if [ ! -e config/pxna.toml ]; then
    cp config/pxna.toml.example config/pxna.toml
    echo "Created config/pxna.toml from config/pxna.toml.example."
fi

git submodule update --init --recursive

# Passing -f turns off the automatic merge of compose.override.yaml, so name it here when it exists.
if [ -e compose.override.yaml ]; then
    exec docker compose -f compose.yaml -f compose.source.yaml -f compose.override.yaml up --build -d "$@"
fi
exec docker compose -f compose.yaml -f compose.source.yaml up --build -d "$@"
