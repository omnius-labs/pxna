#!/usr/bin/env python3
"""Prints the container image tags for a Git tag, one per line.

    vX.Y.Z           -> X.Y.Z, X.Y, latest
    vX.Y.Z-<suffix>  -> X.Y.Z-<suffix>

The version must be a semantic version without build metadata. Any other value is rejected, so a mistyped tag
publishes nothing.
"""

from __future__ import annotations

import re
import sys

NUMBER = r"(?:0|[1-9][0-9]*)"
# A prerelease identifier is alphanumeric with hyphens, and a numeric one has no leading zero.
IDENTIFIER = rf"(?:{NUMBER}|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
VERSION_TAG = re.compile(rf"v(?P<version>(?P<minor>{NUMBER}\.{NUMBER})\.{NUMBER}(?P<prerelease>-{IDENTIFIER}(?:\.{IDENTIFIER})*)?)")


def image_tags(git_tag: str) -> list[str]:
    """Returns the image tags for `git_tag`, or raises ValueError when it is not a version tag."""
    match = VERSION_TAG.fullmatch(git_tag)
    if match is None:
        raise ValueError(f"not a version tag: {git_tag}")
    if match["prerelease"]:
        return [match["version"]]
    return [match["version"], match["minor"], "latest"]


def main(argv: list[str]) -> int:
    if len(argv) != 1:
        print("usage: image_tags.py <git tag>", file=sys.stderr)
        return 2
    try:
        tags = image_tags(argv[0])
    except ValueError as error:
        print(error, file=sys.stderr)
        return 1
    print("\n".join(tags))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
