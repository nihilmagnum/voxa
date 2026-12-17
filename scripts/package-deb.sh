#!/usr/bin/env bash
set -euo pipefail

# With SOURCE_DATE_EPOCH set, whisper.cpp disables tuning for the build host's CPU.
# Use a separate Cargo cache because its native build caches the CMake flags.
SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)
export SOURCE_DATE_EPOCH CARGO_TARGET_DIR=target/packaging
export TRANSCRIBE_CMAKE_ARGS=-DGGML_NATIVE=OFF
package_dir="$PWD/target/debian"
mkdir -p "$package_dir"

cargo metadata --locked --format-version 1 --filter-platform "$(rustc --print host-tuple)" |
    jq -r '.packages[] | select(.source != null) | [.name, .version, .manifest_path, .license] | @tsv' |
    while IFS=$'\t' read -r name version manifest license; do
        printf '\n## %s %s (%s)\n' "$name" "$version" "$license"
        crate_dir=${manifest%/*}
        find "$crate_dir" -type f \
            \( -iname 'license*' -o -iname 'copying*' -o -iname 'unlicense*' -o -iname 'copyright*' -o -iname 'notice*' -o -iname 'third-party-licenses*' \) \
            -printf '%P\0' | LC_ALL=C sort -z |
            while IFS= read -r -d '' file; do
                printf '\n### %s\n\n' "$file"
                cat "$crate_dir/$file"
            done
    done > target/dependency-licenses.txt

cargo deb --locked --output "$package_dir/"
