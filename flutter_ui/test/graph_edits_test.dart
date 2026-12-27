// The graph's linked-pair arithmetic: what the other axis of a linked Scale
// takes when the drawn curve is written. Pure, so it is checked here rather
// than through the engine, as graph_maths_test.dart checks the evaluator.

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/dynamic_ease.dart';
import 'package:lumit_flutter/panels/graph_edits.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';

BridgeKeyframe key(
  int seconds,
  double value, {
  BridgeSideInterp interpIn = const BridgeSideInterp.linear(),
  BridgeSideInterp interpOut = const BridgeSideInterp.linear(),
}) =>
    BridgeKeyframe(
        time: BridgeRational(num: seconds, den: 1),
        value: value,
        interpIn: interpIn,
        interpOut: interpOut);

List<double> valuesOf(BridgeScalar scalar) =>
    [for (final k in (scalar as BridgeScalar_Keyframed).field0) k.value];

void main() {
  test('a key beside a bounce or a hold has no handles to join', () {
    const side =
        BridgeSideInterp.bezier(BridgeBezierSide(speed: 4, influence: 0.3));
    const other =
        BridgeSideInterp.bezier(BridgeBezierSide(speed: 9, influence: 0.3));
    List<BridgeKeyframe> after(BridgeSideInterp first) => [
          key(0, 0, interpOut: first),
          key(1, 50, interpIn: side, interpOut: other),
          key(2, 100),
        ];
    expect(keyHandlesSplit(after(side), 1), isTrue);
    for (final first in [
      const BridgeSideInterp.hold(),
      const BridgeSideInterp.dynamic_(BridgeDynamicSide(
          kind: BridgeDynamicKind.bounce,
          direction: BridgeEaseDirection.out,
          amplitude: 1,
          period: 0.3,
          damping: 10)),
    ]) {
      expect(keyHandlesSplit(after(first), 1), isFalse);
    }
  });

  group('linkedPartnerScalar', () {
    const eased =
        BridgeSideInterp.bezier(BridgeBezierSide(speed: 40, influence: 0.3));
    final lead = BridgeScalar.keyframed([key(0, 100), key(1, 200)]);
    final partner = BridgeScalar.keyframed([key(0, 50), key(1, 100)]);
    final next = BridgeScalar.keyframed(
        [key(0, 100, interpOut: eased), key(2, 300, interpIn: eased)]);

    test('the partner takes the lead\'s keys at the ratio the pair held', () {
      final got = linkedPartnerScalar(lead, partner, next);
      expect(valuesOf(got), [50.0, 150.0]);
      final keys = (got as BridgeScalar_Keyframed).field0;
      expect([for (final k in keys) k.time],
          [for (final k in (next as BridgeScalar_Keyframed).field0) k.time]);
      const halved =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: 20, influence: 0.3));
      expect(keys.first.interpOut, halved,
          reason: 'speed is on the value axis, influence is not');
      expect(keys.last.interpIn, halved);
    });

    test('a lead at nought everywhere has no ratio, so the partner matches it',
        () {
      expect(
          valuesOf(linkedPartnerScalar(const BridgeScalar.static_(0),
              const BridgeScalar.static_(50), next)),
          [100.0, 300.0]);
    });

    test('easing a squash keeps the partner\'s own motion', () {
      const own =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: -10, influence: 0.5));
      final flat = BridgeScalar.keyframed([key(0, 100), key(1, 100)]);
      final squash =
          BridgeScalar.keyframed([key(0, 100, interpOut: own), key(1, 60)]);
      const easy =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 0.33));
      final got = linkedPartnerScalar(
          flat,
          squash,
          BridgeScalar.keyframed(
              [key(0, 100), key(1, 100, interpIn: easy)]));
      expect(valuesOf(got), [100.0, 60.0]);
      final keys = (got as BridgeScalar_Keyframed).field0;
      expect(keys.first.interpOut, own, reason: 'an untouched side is kept');
      expect(keys.last.interpIn, easy);
    });

    test('easing the lead leaves a partner\'s bounce whole', () {
      final bounce = BridgeSideInterp.dynamic_(defaultDynamicSide(
          BridgeDynamicKind.bounce, BridgeEaseDirection.out));
      final own =
          BridgeScalar.keyframed([key(0, 100, interpOut: bounce), key(2, 60)]);
      final got = linkedPartnerScalar(
          BridgeScalar.keyframed([key(0, 100), key(1, 150), key(2, 100)]),
          own,
          BridgeScalar.keyframed(
              [key(0, 100), key(1, 150, interpOut: eased), key(2, 100)]));
      expect(got, own);
    });

    test('deleting a key from a squash keeps the partner\'s other keys', () {
      final flat =
          BridgeScalar.keyframed([key(0, 100), key(1, 100), key(2, 100)]);
      final squash =
          BridgeScalar.keyframed([key(0, 100), key(1, 60), key(2, 80)]);
      final got = linkedPartnerScalar(flat, squash,
          BridgeScalar.keyframed([key(0, 100), key(2, 100)]));
      expect(valuesOf(got), [100.0, 80.0]);
    });

    test('a key moved past another keeps the partner\'s value with it', () {
      final flat =
          BridgeScalar.keyframed([key(0, 100), key(1, 100), key(2, 100)]);
      final squash =
          BridgeScalar.keyframed([key(0, 100), key(1, 60), key(2, 80)]);
      final got = linkedPartnerScalar(flat, squash,
          BridgeScalar.keyframed([key(0, 100), key(3, 100), key(2, 100)]));
      expect(valuesOf(got), [100.0, 80.0, 60.0]);
    });

    test('moving a lead key in time leaves a still partner where it was', () {
      final got = linkedPartnerScalar(
          BridgeScalar.keyframed([key(0, 100), key(4, 50)]),
          const BridgeScalar.static_(100),
          BridgeScalar.keyframed([key(0, 100), key(2, 50)]));
      expect(valuesOf(got), [100.0, 100.0]);
    });

    test('a partner left with no key becomes a still value', () {
      final got = linkedPartnerScalar(
          BridgeScalar.keyframed([key(0, 10), key(1, 20)]),
          BridgeScalar.keyframed([key(1, 40)]),
          BridgeScalar.keyframed([key(0, 10)]));
      expect(got, const BridgeScalar.static_(40));
    });

    test('a pair at one ratio takes the lead\'s own numbers', () {
      final both = BridgeScalar.keyframed([key(0, 25.1), key(1, 80)]);
      final got = linkedPartnerScalar(
          both, both, BridgeScalar.keyframed([key(0, 14.5), key(1, 80)]));
      expect(valuesOf(got), [14.5, 80.0]);
    });
  });
}
