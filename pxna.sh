#!/bin/sh
# Runs Pxna with docker compose, from the directory that holds this script and compose.yaml.
# Run it without arguments for the list of subcommands. Settings are in .env (see .env.example), and the daemon's
# configuration is .pxna/config/pxna.toml, which the daemon creates on first start.
set -eu

usage() {
    cat >&2 <<'EOF'
usage: ./pxna.sh <command> [arguments for docker compose]

  start    Start Pxna, pulling the image that PXNA_VERSION in .env names when it is missing.
  update   Pull the image that PXNA_VERSION names and recreate Pxna on it when it changed.
  restart  Restart Pxna so that it reads .pxna/config/pxna.toml again.
  stop     Stop Pxna and remove its containers. .pxna, which holds the configuration and the state, is kept.
  logs     Follow the log of Pxna.
  build    In a clone of the repository: build the image from source and start Pxna on it.
           start and update run the published image again.
EOF
}

if [ $# -eq 0 ]; then
    usage
    exit 2
fi

cd "$(dirname "$0")"

command="$1"
shift

case "$command" in
    start)
        exec docker compose up -d "$@"
        ;;
    update)
        docker compose pull
        exec docker compose up -d "$@"
        ;;
    restart)
        exec docker compose restart "$@" pxna
        ;;
    stop)
        exec docker compose down "$@"
        ;;
    logs)
        exec docker compose logs -f "$@" pxna
        ;;
    build)
        if [ ! -f Dockerfile ] || [ ! -f compose.build.yaml ]; then
            echo "build needs a clone of the repository: https://github.com/omnius-labs/pxna" >&2
            exit 1
        fi
        git submodule update --init --recursive
        # Passing -f turns off the automatic merge of compose.override.yaml, so name it here when it exists.
        if [ -e compose.override.yaml ]; then
            exec docker compose -f compose.yaml -f compose.build.yaml -f compose.override.yaml up --build -d "$@"
        fi
        exec docker compose -f compose.yaml -f compose.build.yaml up --build -d "$@"
        ;;
    *)
        echo "unknown command: $command" >&2
        usage
        exit 2
        ;;
esac
