#!/usr/bin/env bash
# Cargo.toml optimises the engine's maths even in a dev build, for whoever plays
# a frame in the debug app. A runner compiles far more than it runs, so CI turns
# that down. Cargo's own config file wins over Cargo.toml.
set -eu
home="${CARGO_HOME:-$HOME/.cargo}"
mkdir -p "$home"
{
  echo '[profile.dev]'
  echo 'opt-level = 0'
  for crate in lumit-core lumit-eval lumit-gpu lumit-render lumit-flow lumit-media; do
    echo "[profile.dev.package.$crate]"
    echo 'opt-level = 1'
  done
} >> "$home/config.toml"
