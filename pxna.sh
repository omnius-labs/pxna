#!/bin/sh
# Runs Pxna with docker compose, from the directory that holds this script and compose.yaml.
# Run it without arguments for the list of subcommands. Settings are in .env (see .env.example), and the daemon's
# configuration is config.toml (see config.toml.example).
set -eu

usage() {
    cat >&2 <<'EOF'
usage: ./pxna.sh <command> [arguments for docker compose]

  start    Start Pxna, pulling the image that PXNA_VERSION in .env names when it is missing.
           With --build, in a clone of the repository: build the image from source and start Pxna on it.
           start without --build and update run the published image again.
  update   Pull the image that PXNA_VERSION names and recreate Pxna on it when it changed.
  restart  Restart Pxna so that it reads config.toml again.
  stop     Stop Pxna and remove its containers. Keep config.toml and .pxna/state.
  logs     Follow the log of Pxna.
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
    start|update|restart)
        if [ ! -f config.toml ]; then
            cat >&2 <<'EOF'
Error: config.toml not found.

Create your configuration before starting Pxna:

  cp config.toml.example config.toml

Edit config.toml, then run ./pxna.sh start again.
EOF
            exit 1
        fi
        ;;
esac

case "$command" in
    start)
        # Take --build out of the arguments wherever it is: compose.yaml alone has nothing to build, so passing it on
        # would start the published image.
        build=false
        for arg do
            shift
            if [ "$arg" = --build ]; then
                build=true
            else
                set -- "$@" "$arg"
            fi
        done
        if [ "$build" = false ]; then
            exec docker compose up -d "$@"
        fi
        if [ ! -f Dockerfile ] || [ ! -f compose.build.yaml ]; then
            echo "start --build needs a clone of the repository: https://github.com/omnius-labs/pxna" >&2
            exit 1
        fi
        git submodule update --init --recursive
        # Passing -f turns off the automatic merge of compose.override.yaml, so name it here when it exists.
        if [ -e compose.override.yaml ]; then
            exec docker compose -f compose.yaml -f compose.build.yaml -f compose.override.yaml up --build -d "$@"
        fi
        exec docker compose -f compose.yaml -f compose.build.yaml up --build -d "$@"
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
    *)
        echo "unknown command: $command" >&2
        usage
        exit 2
        ;;
esac
