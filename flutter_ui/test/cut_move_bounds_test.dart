import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_timeline_tracks.dart';

void main() {
  test('the earliest placement limits a whole-frame selection', () {
    expect(cutBoundMove(-100, 0, 7.25, 60), (-7, 0.0));
    expect(cutBoundMove(-5, 0, 7.25, 60), (-5, 0.0));
    expect(cutBoundMove(3, 0, 0, 60), (3, 0.0));
  });

  test('free audio stops at the first representable tick at zero', () {
    for (final fps in [24.0, 60.0, 30000 / 1001]) {
      for (final start in [0.0, .00025, 2.375, 120.125]) {
        final (frame, sub) =
            cutBoundMove(-200, 0, start, fps, fractional: true);
        final ticks = (sub / fps * 48000).round();
        final landed = (start + frame) / fps + ticks / 48000;
        expect(landed, greaterThanOrEqualTo(-1e-14));
        expect(landed, lessThan(1 / 48000 + 1e-14));
      }
    }
  });
}
