#!/usr/bin/env bash
# drop-unused-libs.sh <bundle>. FFmpeg's device library is for cameras and
# screens, which Lumit doesn't use. It stays if anything in the bundle links it.
set -euo pipefail
needed="$(readelf -d "$1"/lumit[-_]* "$1"/lib/*.so*)"
if grep -q 'NEEDED.*libavdevice' <<< "$needed"; then
  echo "::warning::Something links libavdevice, so it ships"
else
  rm "$1"/lib/libavdevice.so*
fi
