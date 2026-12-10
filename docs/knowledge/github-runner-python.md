# GitHub's hosted runners for the release workflow come with Python 3.12 or later

**Source: Literature only** (actions/runner-images, images 20261129 / 2026-12-10)

One item of [knowledge.md](../knowledge.md).

## Fact

The images behind the labels that run the scripts of the `release` workflow and their tests in `ci` list Python among their installed languages: Ubuntu 26.04 for `ubuntu-latest` has Python 3.14.4, Ubuntu 24.04 Arm64 for `ubuntu-24.04-arm` has 3.12.3, and Windows Server 2025 with Visual Studio 2026 for `windows-latest` has 3.12.10.

This holds for the image versions 20261129.15.1, 20261129.199.1, and 20261129.326.1; a `-latest` label moves to a newer operating system over time, and each image is rebuilt with newer tools.

## Evidence

The table of the README of actions/runner-images, read on 2026-12-10, maps `ubuntu-latest` to Ubuntu 26.04, `ubuntu-24.04-arm` to Ubuntu 24.04 Arm64, and `windows-latest` to Windows Server 2025 with Visual Studio 2026: https://github.com/actions/runner-images/blob/main/README.md
The section "Language and Runtime" of each image's list of installed software, read the same day:

- https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2604-Readme.md : "Python 3.14.4"
- https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2404-Arm64-Readme.md : "Python 3.12.3"
- https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-VS2026-Readme.md : "Python 3.12.10"

## Implications

The scripts of the `release` workflow run on the runner's Python without a setup step, as long as they use only the standard library and nothing newer than Python 3.12 ([design.md §11.1](../design.md#write-the-release-scripts-in-python-without-dependencies)).
A label that moves to an image without Python, or with an older one, fails the scripts at their first run, which a manual run of the workflow shows before a tag.
