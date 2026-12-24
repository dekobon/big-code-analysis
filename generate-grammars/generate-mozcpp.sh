#!/bin/bash

# This script updates the mozcpp grammar automatically.
#
# Usage: ./generate-grammars/generate-mozcpp.sh
#
# Toolchain requirement: the tree-sitter CLI is pinned to 0.26.9 in
# tree-sitter-mozcpp/package.json (to match the workspace
# `tree-sitter = "=0.26.9"` runtime). The npm-distributed 0.26.9
# binary is built against GLIBC 2.39, so on older hosts (e.g.
# Ubuntu 22.04 / glibc 2.35) `tree-sitter generate` aborts with
# `version 'GLIBC_2.39' not found`. If you hit that, build the CLI
# from source and put it on PATH ahead of the npm one:
#     cargo install tree-sitter-cli --version 0.26.9 --locked
# (cargo compiles against the local glibc, sidestepping the issue).

# Fail loud rather than limp on with a half-regenerated, garbage
# parser: a failed download / npm ci / fetch / hash check must abort
# the run, not silently fall through to `tree-sitter generate`.
set -euo pipefail

# Name of the tree-sitter-cpp crate
TS_CPP_CRATE="tree-sitter-cpp"

# Filename of the JSON file containing the sha1 of the commit associated to
# the current tree-sitter-cpp crate version
JSON_CRATE_FILENAME=".cargo_vcs_info.json"

# Local fixes to the upstream scanner.c, in the renamed form produced
# by the `sed` below. Absolute, because it is applied from a subdirectory.
SCANNER_PATCH="$PWD/generate-grammars/patches/mozcpp-scanner-deserialize-bounds.patch"

# Get the current tree-sitter-cpp crate version from the tree-sitter-mozcpp grammar
TS_CPP_VERSION=$(./generate-grammars/pinned-version.sh "$TS_CPP_CRATE" tree-sitter-mozcpp/Cargo.toml)

# Name assigned to the compressed binary crate downloaded from crates.io
CRATE_OUTPUT="$TS_CPP_CRATE-download.gz"

# Link of the current tree-sitter-cpp crate on crates.io
CRATES_IO_LINK="https://crates.io/api/v1/crates/$TS_CPP_CRATE/$TS_CPP_VERSION/download"

# Download the crate from crates.io and uncompress it.
# crates.io rejects requests without a User-Agent (HTTP 403), so one
# must be supplied explicitly — a bare `wget` no longer works.
wget --header="User-Agent: big-code-analysis grammar regen" \
	-O "$CRATE_OUTPUT" "$CRATES_IO_LINK" && tar -xf "$CRATE_OUTPUT"

# Uncompressed directory name
CRATE_DIR="$TS_CPP_CRATE-$TS_CPP_VERSION"

# Get the sha1 of the commit associated to the current tree-sitter-cpp crate version
TS_CPP_SHA1=$(grep "sha1" "$CRATE_DIR/$JSON_CRATE_FILENAME" | cut -f2 -d ":" | tr -d ' ' | tr -d \")
if [[ ! $TS_CPP_SHA1 =~ ^[0-9a-f]{40}$ ]]; then
	echo "${0##*/}: no commit sha1 in $CRATE_DIR/$JSON_CRATE_FILENAME" >&2
	exit 1
fi

# Remove compressed binary file and the relative uncompressed directory
rm -rf "$CRATE_OUTPUT" "$CRATE_DIR"

# Enter the mozcpp directory
pushd tree-sitter-mozcpp || exit

# Create a fresh tree-sitter-cpp directory. Remove any leftover from
# an interrupted prior run first: under `set -e` a stale clone would
# wedge the next run at `git remote add origin` ("remote origin
# already exists", exit 3). Starting clean keeps the script
# idempotent and avoids stale partial-clone state.
rm -rf "$TS_CPP_CRATE"
mkdir -p "$TS_CPP_CRATE"

# Enter tree-sitter-cpp directory
pushd "$TS_CPP_CRATE" || exit

# Shallow clone tree-sitter-cpp to a specific revision
git init
git remote add origin https://github.com/tree-sitter/tree-sitter-cpp.git
git fetch --depth 1 origin "$TS_CPP_SHA1"
git checkout FETCH_HEAD

# Install tree-sitter-cpp dependencies exactly as recorded in the
# package-lock.json committed by upstream at the pinned revision
# (issue #1012, OpenSSF Scorecard Pinned-Dependencies).
npm ci

# Pin the tree-sitter-c base grammar that tree-sitter-cpp's grammar.js
# extends (`require('tree-sitter-c/grammar')`). tree-sitter-cpp declares
# it as a floating `^0.23.1`, so npm resolution would silently float to
# the latest 0.23.x and change the generated parser — the second
# non-reproducible axis behind issue #406 (the first being the
# tree-sitter-cli version, pinned in tree-sitter-mozcpp/package.json).
# 0.23.1 is the version the committed grammar.json/node-types.json
# correspond to. The tarball is fetched by exact version and verified
# against the sha512 recorded below (matching the npm registry's
# integrity value for tree-sitter-c@0.23.1) before it replaces
# whatever upstream's lockfile resolved — no npm resolution at all
# (issue #1012). Only grammar.js is consumed from the package, so its
# install scripts are never run.
TS_C_VERSION="0.23.1"
TS_C_TARBALL="tree-sitter-c-$TS_C_VERSION.tgz"
TS_C_SHA512="701344cff2c5d027483c3a848808059c7f0265367f08b81a395cc6e66e60d415c3eb0d9e08080fbdad40d92ce44cae60be73dd12281c41bce97d1c27b6b6eb71"
wget --header="User-Agent: big-code-analysis grammar regen" \
	-O "$TS_C_TARBALL" \
	"https://registry.npmjs.org/tree-sitter-c/-/tree-sitter-c-$TS_C_VERSION.tgz"
echo "$TS_C_SHA512  $TS_C_TARBALL" | sha512sum --check --quiet -
rm -rf node_modules/tree-sitter-c
mkdir -p node_modules/tree-sitter-c
tar -xzf "$TS_C_TARBALL" --strip-components=1 -C node_modules/tree-sitter-c
rm -f "$TS_C_TARBALL"

# Exit tree-sitter-cpp directory
popd || exit

# The tree-sitter-cpp `scanner.c` is prepared inside the clone and only
# copied into `src` once every step succeeded, so a failed patch never
# leaves an unpatched scanner in place.

# Since the tree-sitter-mozcpp `scanner.c` file contains the very same functions
# present in the tree-sitter-cpp `scanner.c` file, to avoid having a
# multiple symbol definition error during the linking phase,
# those functions will be assigned a new prefix.
sed -i 's/tree_sitter_cpp/tree_sitter_mozcpp/g' "$TS_CPP_CRATE/src/scanner.c"

# Apply the local scanner fixes. `git apply` changes nothing unless every
# hunk applies; `--whitespace=nowarn` keeps upstream's bytes exactly.
if ! git -C "$TS_CPP_CRATE" apply --whitespace=nowarn "$SCANNER_PATCH"; then
	if git -C "$TS_CPP_CRATE" apply --reverse --check "$SCANNER_PATCH" 2>/dev/null; then
		echo "${0##*/}: tree-sitter-cpp $TS_CPP_VERSION already contains $SCANNER_PATCH; delete the patch and the step that applies it" >&2
	else
		echo "${0##*/}: $SCANNER_PATCH does not apply to tree-sitter-cpp $TS_CPP_VERSION; update the patch for the new scanner.c" >&2
	fi
	exit 1
fi

# Copy tree-sitter-cpp `scanner.c` functions into the `src` directory
cp --verbose "$TS_CPP_CRATE/src/scanner.c" ./src/scanner.c

# Exit tree-sitter-mozcpp directory
popd || exit

# Generate tree-sitter-mozcpp grammar
./generate-grammars/generate-grammar.sh tree-sitter-mozcpp

# Delete tree-sitter-mozcpp/tree-sitter-cpp directory
rm -rf "./tree-sitter-mozcpp/$TS_CPP_CRATE"
