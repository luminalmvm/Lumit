#!/usr/bin/env bash
# Cargo.toml optimises the engine even in a dev build, for whoever plays a frame
# in the debug app. A runner compiles far more than it runs, so CI optimises only
# the crates whose tests are slow without it and that are quick to build. Cargo's
# own config file wins over Cargo.toml.
set -eu
home="${CARGO_HOME:-$HOME/.cargo}"
mkdir -p "$home"
level() {
  for crate in "${@:2}"; do
    printf '[profile.dev.package.%s]\nopt-level = %s\n' "$crate" "$1"
  done
}
{
  printf '[profile.dev]\nopt-level = 0\n'
  level 3 lumit-flow
  level 1 lumit-audio lumit-cache lumit-colour lumit-core lumit-eval lumit-gpu lumit-media \
    lumit-ofx lumit-ofx-testplug lumit-render lumit-roto lumit-scene lumit-surface lumit-text \
    lumit-track
} >> "$home/config.toml"
