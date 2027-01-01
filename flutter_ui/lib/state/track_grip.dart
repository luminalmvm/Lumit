import 'dart:math' as math;

import 'package:lumit_flutter/src/rust/api/state.dart';

const int _across = 280;
const int _half = 5;

enum TrackGrip { holds, slips, plain }

int gripReach(int width) => (_half + 1) * math.max(1, (width / _across).round());

TrackGrip gripAt(BridgeSampledPixels window, int x, int y) {
  final step = math.max(1, (window.width / _across).round());
  const side = _half * 2 + 3;
  final grid = List<double?>.filled(side * side, null);
  final half = window.window ~/ 2;
  final (left, top) = (window.x - half, window.y - half);
  final bytes = window.rgba;
  for (var j = 0; j < side; j++) {
    for (var i = 0; i < side; i++) {
      final cx = x + (i - _half - 1) * step - left - step ~/ 2;
      final cy = y + (j - _half - 1) * step - top - step ~/ 2;
      if (cx < 0 ||
          cy < 0 ||
          cx + step > window.window ||
          cy + step > window.window) {
        continue;
      }
      var sum = 0.0;
      for (var v = 0; v < step; v++) {
        var at = ((cy + v) * window.window + cx) * 4;
        for (var u = 0; u < step; u++, at += 4) {
          sum += bytes[at] * 0.299 + bytes[at + 1] * 0.587 + bytes[at + 2] * 0.114;
        }
      }
      grid[j * side + i] = sum / (step * step);
    }
  }
  var (a, b, c, n) = (0.0, 0.0, 0.0, 0);
  for (var j = 1; j < side - 1; j++) {
    for (var i = 1; i < side - 1; i++) {
      final at = j * side + i;
      final (l, r) = (grid[at - 1], grid[at + 1]);
      final (u, d) = (grid[at - side], grid[at + side]);
      if (l == null || r == null || u == null || d == null) continue;
      final (gx, gy) = ((r - l) / 2, (d - u) / 2);
      a += gx * gx;
      b += gx * gy;
      c += gy * gy;
      n++;
    }
  }
  if (n == 0) return TrackGrip.plain;
  final weakest =
      (a + c - math.sqrt((a - c) * (a - c) + 4 * b * b)) / 2 / n;
  return weakest > 100
      ? TrackGrip.holds
      : weakest > 35
          ? TrackGrip.slips
          : TrackGrip.plain;
}
