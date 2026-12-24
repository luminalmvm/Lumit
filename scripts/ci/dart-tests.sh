#!/usr/bin/env bash
# The Flutter test files, in three lists. Every file is in exactly one.
#   plain     loads no engine library
#   project   opens a project, so it has to run alone (flutter_ui/dart_test.yaml)
#   engine    the rest
# Naming the files keeps `flutter test` from loading all of them to find a few.
#   scripts/ci/dart-tests.sh plain|project|engine
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/../../flutter_ui"
all() { find test -name '*_test.dart' | sort -u; }
loads_engine() {
  {
    find test/frb -name '*_test.dart'
    grep -rlE 'frb_test_support|ExternalLibrary\.open|BridgeLib\.init' test --include='*_test.dart'
  } | sort -u
}
opens_project() { grep -rl 'opens-project' test --include='*_test.dart' | sort -u; }
case "${1:-}" in
  plain) comm -23 <(all) <(sort -u <(loads_engine) <(opens_project)) ;;
  project) opens_project ;;
  engine) comm -23 <(loads_engine) <(opens_project) ;;
  *) sed -n '2,7p' "$0" >&2; exit 2 ;;
esac
