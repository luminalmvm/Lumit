#!/usr/bin/env bash
# The Flutter test files that load the engine library, or the ones that don't.
# Every file is in exactly one of the two lists.
#   scripts/ci/dart-tests.sh engine|plain
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/../../flutter_ui"
engine() {
  {
    find test/frb -name '*_test.dart'
    grep -rlE 'frb_test_support|ExternalLibrary\.open|BridgeLib\.init' test --include='*_test.dart'
  } | sort -u
}
case "${1:-}" in
  engine) engine ;;
  plain) comm -13 <(engine) <(find test -name '*_test.dart' | sort -u) ;;
  *) sed -n '2,4p' "$0" >&2; exit 2 ;;
esac
