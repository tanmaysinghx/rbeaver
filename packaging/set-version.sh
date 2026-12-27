#!/usr/bin/env bash
# Writes a version into Cargo.toml and Cargo.lock. The pipeline numbers releases with it, without a commit.
# Usage: set-version.sh <version>
set -euo pipefail
cd "$(dirname "$0")/.."
export NEW=$1
perl -0pi -e 's/(\[workspace\.package\]\r?\nversion = ")[^"]*/$1$ENV{NEW}/ or die "no version in Cargo.toml\n"' Cargo.toml
perl -0pi -e 's/(name = "rbeaver-[a-z]+"\r?\nversion = ")[^"]*/$1$ENV{NEW}/g or die "no versions in Cargo.lock\n"' Cargo.lock
