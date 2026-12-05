#!/bin/sh
# Prints the container image tags for a Git tag, one per line.
#   vX.Y.Z           -> X.Y.Z, X.Y, latest
#   vX.Y.Z-<suffix>  -> X.Y.Z-<suffix>
# The version must be a semantic version without build metadata. Any other value is rejected,
# so a mistyped tag publishes nothing.
set -eu

if [ $# -ne 1 ]; then
    echo "usage: image-tags.sh <git tag>" >&2
    exit 2
fi

reject() {
    echo "not a version tag: $1" >&2
    exit 1
}

version=$(printf '%s\n' "$1" | sed -nE 's/^v((0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?)$/\1/p')
[ -n "$version" ] || reject "$1"

case "$version" in
    *-*)
        # Each dot-separated identifier of a prerelease is not empty, and a numeric one has no leading zero.
        prerelease=${version#*-}
        rest="$prerelease."
        while [ -n "$rest" ]; do
            identifier=${rest%%.*}
            rest=${rest#*.}
            [ -n "$identifier" ] || reject "$1"
            case "$identifier" in
                *[!0-9]*) ;;
                0) ;;
                0*) reject "$1" ;;
            esac
        done
        echo "$version"
        ;;
    *)
        echo "$version"
        echo "${version%.*}"
        echo latest
        ;;
esac
