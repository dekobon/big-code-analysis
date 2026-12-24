#!/bin/bash

# This script updates the mozjs grammar automatically.
#
# Usage: ./generate-grammars/generate-mozjs.sh

# Fail loud rather than limp on with a half-regenerated, garbage
# parser: a failed download / fetch — or generate-grammar.sh aborting
# on `npm ci` lockfile drift — must abort the run, not fall through
# to the final cleanup and report success (issue #1012).
set -euo pipefail

# Name of the tree-sitter-javascript crate
TS_JS_CRATE="tree-sitter-javascript"

# Filename of the JSON file containing the sha1 of the commit associated to
# the current tree-sitter-javascript crate version
JSON_CRATE_FILENAME=".cargo_vcs_info.json"

# Get the current tree-sitter-javascript crate version
TS_JS_VERSION=$(./generate-grammars/pinned-version.sh "$TS_JS_CRATE" tree-sitter-mozjs/Cargo.toml)

# Name assigned to the compressed binary crate downloaded from crates.io
CRATE_OUTPUT="$TS_JS_CRATE-download.gz"

# Link of the current tree-sitter-javascript crate on crates.io
CRATES_IO_LINK="https://crates.io/api/v1/crates/$TS_JS_CRATE/$TS_JS_VERSION/download"

# Download the crate from crates.io and uncompress it.
# crates.io rejects requests without a User-Agent (HTTP 403), so one
# must be supplied explicitly — a bare `wget` no longer works.
wget --header="User-Agent: big-code-analysis grammar regen" \
	-O "$CRATE_OUTPUT" "$CRATES_IO_LINK" && tar -xf "$CRATE_OUTPUT"

# Uncompressed directory name
CRATE_DIR="$TS_JS_CRATE-$TS_JS_VERSION"

# Get the sha1 of the commit associated to the current tree-sitter-javascript crate version
TS_JS_SHA1=$(grep "sha1" "$CRATE_DIR/$JSON_CRATE_FILENAME" | cut -f2 -d ":" | tr -d ' ' | tr -d \")
if [[ ! $TS_JS_SHA1 =~ ^[0-9a-f]{40}$ ]]; then
	echo "${0##*/}: no commit sha1 in $CRATE_DIR/$JSON_CRATE_FILENAME" >&2
	exit 1
fi

# Remove compressed binary file and the relative uncompressed directory
rm -rf "$CRATE_OUTPUT" "$CRATE_DIR"

# Enter the mozjs directory
pushd tree-sitter-mozjs || exit

# Create a fresh tree-sitter-javascript directory. Remove any leftover
# from an interrupted prior run first: under `set -e` a stale clone
# would wedge the next run at `git remote add origin` ("remote origin
# already exists", exit 3). Starting clean keeps the script idempotent
# and avoids stale partial-clone state.
rm -rf "$TS_JS_CRATE"
mkdir -p "$TS_JS_CRATE"

# Enter tree-sitter-javascript directory
pushd "$TS_JS_CRATE" || exit

# Shallow clone tree-sitter-javascript to a specific revision
git init
git remote add origin https://github.com/tree-sitter/tree-sitter-javascript.git
git fetch --depth 1 origin "$TS_JS_SHA1"
git checkout FETCH_HEAD

# Exit tree-sitter-javascript directory
popd || exit

# Copy tree-sitter-cpp `scanner.c` functions into the `src` directory
cp --verbose "$TS_JS_CRATE/src/scanner.c" ./src/scanner.c

# Since the tree-sitter-mozjs `scanner.c` file contains the very same functions
# present in the tree-sitter-javascript `scanner.c` file, to avoid having a
# multiple symbol definition error during the linking phase,
# those functions will be assigned a new prefix.
sed -i 's/tree_sitter_javascript/tree_sitter_mozjs/g' ./src/scanner.c

# Exit tree-sitter-mozjs directory
popd || exit

# Generate tree-sitter-mozjs grammar
./generate-grammars/generate-grammar.sh tree-sitter-mozjs

# Delete tree-sitter-mozjs/tree-sitter-javascript directory
rm -rf "./tree-sitter-mozjs/$TS_JS_CRATE"
