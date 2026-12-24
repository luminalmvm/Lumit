#!/usr/bin/env bash
# Runs one part of the GPU and render tests in the crates' `all` programs, which
# are the slowest to run and share one device, so they can't run side by side.
#   scripts/ci/render-tests.sh 1 2    every second test, from the first
# Every test is in exactly one part. The whole workspace is named, though only
# these programs build, so that the cached dependencies fit.
set -euo pipefail
part=$1 parts=$2
export RUST_BACKTRACE=1
names=$(cargo test --workspace --test all -- --list --format terse |
  sed -n 's/: test\r\{0,1\}$//p' | awk -v part="$part" -v parts="$parts" 'NR % parts == part % parts')
test -n "$names"
# shellcheck disable=SC2086 # one argument each
cargo test --workspace --test all --no-fail-fast -- --exact $names
