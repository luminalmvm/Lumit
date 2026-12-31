// The easing curve's conversion. The mapping under test is the one derived in
// docs/impl/keyframe-eval.md §1: a normalised shape becomes a (speed,
// influence) pair per span, and speed carries the span's chord slope while
// influence does not.

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/easing_curve.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';

void main() {
  group('EasingCurve', () {
    test('clamps x into the span and y into the editor view', () {
      // x is time and must stay in the span for the curve to be x-monotone
      // (keyframe-eval.md §1). y may leave the box — overshoot is the point of
      // it — but only as far as the editor draws, or the handle lands where no
      // pointer can reach it back.
      final past = EasingCurve(-1, -2, 5, 3);
      expect(past.x1, minTangentReach);
      expect(past.x2, 1 - minTangentReach);
      expect(past.y1, -easingHandleReach);
      expect(past.y2, 1 + easingHandleReach);
    });

    test('a shape put on a span reads back off it', () {
      final curve = EasingCurve(0.2, 1.3, 0.6, 0.9);
      final sides = curve.sidesFor((140 - 20) / 2);
      final keys = [
        BridgeKeyframe(
            time: BridgeRational(num: 1, den: 1),
            value: 20,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: sides.out),
        BridgeKeyframe(
            time: BridgeRational(num: 3, den: 1),
            value: 140,
            interpIn: sides.inTo,
            interpOut: const BridgeSideInterp.linear()),
      ];
      final back = easingCurveOfSpan(keys, 0)!;
      expect(back.x1, closeTo(curve.x1, 1e-9));
      expect(back.y1, closeTo(curve.y1, 1e-9));
      expect(back.x2, closeTo(curve.x2, 1e-9));
      expect(back.y2, closeTo(curve.y2, 1e-9));
    });
  });
}
