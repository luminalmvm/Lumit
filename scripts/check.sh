#!/usr/bin/env bash
# The engine's checks on a Mac or Linux, as check.ps1 runs them on Windows.
#
#   scripts/check.sh                 format, lint, and test the crates you changed
#   scripts/check.sh lumit-core      the same, testing these crates instead
#   scripts/check.sh --all           test every crate
#
#   --fix         rewrite the formatting instead of complaining about it
#   --skip-tests  stop after the lint
set -euo pipefail
cd "$(dirname "$0")/.."

fix='' tests=changed crates=()
for arg in "$@"; do
  case "$arg" in
    --fix) fix=1 ;;
    --all) tests=all ;;
    --skip-tests) tests=none ;;
    lumit*) crates+=(-p "$arg") ;;
    *) sed -n '2,9s/^#//p' "$0"; exit 2 ;;
  esac
done

if [ "$(uname)" = Darwin ] && [ -z "${FFMPEG_PKG_CONFIG_PATH:-}" ]; then
  FFMPEG_PKG_CONFIG_PATH="$(brew --prefix ffmpeg@8)/lib/pkgconfig"
  export FFMPEG_PKG_CONFIG_PATH
fi

run() { echo "> $*"; "$@"; }

if [ "$tests" = changed ] && [ ${#crates[@]} -eq 0 ]; then
  if base="$(git merge-base HEAD origin/main origin/nightly 2> /dev/null)"; then
    changed="$(git -c core.quotePath=false diff --no-renames --name-only "$base"
      git -c core.quotePath=false ls-files --others --exclude-standard)"
    shared="$(python3 -c '
import sys
sys.path.insert(0, "scripts/ci")
from plan import ENGINE
paths = sys.stdin.read().splitlines()
print(any(p and p in ENGINE and not p.startswith("crates/") for p in paths))
' <<< "$changed")"
    if [ "$shared" = True ]; then
      tests=all
    else
      while read -r folder; do
        for each in "$folder" "$folder-broker"; do
          if [ -f "$each/Cargo.toml" ]; then
            crates+=(-p "$(sed -n 's/^name = "\(.*\)"/\1/p' "$each/Cargo.toml" | head -1)")
          fi
        done
      done < <(sed -nE -e 's|^crates/lumit-fx-macros/.*|crates/lumit-core|p' -e 's|^(crates/[^/]+)/.*|\1|p' <<< "$changed" | sort -u)
    fi
  else
    echo "No origin/main and origin/nightly to compare with, so this tests everything."
    tests=all
  fi
fi

run python3 scripts/comments.py check
if [ -n "$fix" ]; then run cargo fmt --all; else run cargo fmt --all --check; fi
run python3 scripts/shared-features.py
run cargo clippy --workspace --all-targets -- -D warnings
if [ "$tests" = all ]; then
  run cargo test --workspace
elif [ ${#crates[@]} -gt 0 ] && [ "$tests" = changed ]; then
  run cargo test "${crates[@]}"
  echo "Green for the crates tested. --all also tests the ones that use them."
  exit
elif [ "$tests" = changed ]; then
  echo "No crate has changed, so no tests ran."
fi
echo "All green."
