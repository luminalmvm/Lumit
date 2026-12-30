import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/dynamic_ease.dart';
import 'package:lumit_flutter/panels/keyframe_controls_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';
import 'package:lumit_flutter/state/comp_time.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  BridgeKeyframe key(BridgeRational time, double value,
          {BridgeSideInterp into = const BridgeSideInterp.linear(),
          BridgeSideInterp out = const BridgeSideInterp.linear()}) =>
      BridgeKeyframe(
          time: time, value: value, interpIn: into, interpOut: out);

  BridgeSideInterp bezier(double speed, double influence) =>
      BridgeSideInterp.bezier(
          BridgeBezierSide(speed: speed, influence: influence));

  BridgeSideInterp auto(bool clamped, double influence) =>
      BridgeSideInterp.auto(
          BridgeAutoSide(clamped: clamped, speed: 12, influence: influence));

  group('A value read under the playhead (frb)', () {
    test('is what the engine reads, whatever the two sides of the span', () {
      final sides = [
        const BridgeSideInterp.hold(),
        const BridgeSideInterp.linear(),
        bezier(0, 1 / 3),
        bezier(-340.7, 0.81),
        bezier(95.3, 2.6),
        bezier(41, 0),
        bezier(-7, 14),
        for (final clamped in [false, true])
          for (final influence in [1 / 3, 1.9]) auto(clamped, influence),
        for (final (kind, direction) in dynamicShapes)
          BridgeSideInterp.dynamic_(defaultDynamicSide(kind, direction)),
        const BridgeSideInterp.dynamic_(BridgeDynamicSide(
            kind: BridgeDynamicKind.elastic,
            direction: BridgeEaseDirection.inOut,
            amplitude: 1.7, damping: 10,
            period: 0.45)),
        const BridgeSideInterp.dynamic_(BridgeDynamicSide(
            kind: BridgeDynamicKind.bounce,
            direction: BridgeEaseDirection.out,
            amplitude: 1.4, damping: 10,
            period: 0.6)),
      ];
      for (final out in sides) {
        for (final into in sides) {
          final scalar = BridgeScalar.keyframed([
            for (final (frame, value) in [
              (3, 2.0),
              (10, -75.5),
              (17, 310.25),
              (18, 310.25),
              (41, 12.0),
            ])
              key(BridgeRational(num: frame * 1001, den: 30000), value,
                  into: into, out: out),
          ]);
          for (var half = 0; half <= 90; half++) {
            final time = BridgeRational(num: half * 1001, den: 60000);
            final ours = sampledScalar(scalar, time);
            final theirs = sampleScalar(scalar: scalar, time: time);
            if (ours != theirs) {
              fail('$out into $into at half frame $half: $ours, not $theirs');
            }
          }
        }
      }
    });

    test('is what the engine reads with no span to read', () {
      const expression =
          BridgeScalar.expression('40 + 2', BridgeExpressionLanguage.rhai);
      for (final scalar in [
        const BridgeScalar.static_(7.25),
        const BridgeScalar.keyframed([]),
        BridgeScalar.keyframed([key(const BridgeRational(num: 1, den: 2), 9)]),
        BridgeScalar.keyframed([
          key(const BridgeRational(num: 0, den: 1), 3),
          key(const BridgeRational(num: 1, den: 1), 5),
        ]),
        expression,
      ]) {
        for (final time in const [
          BridgeRational(num: -1, den: 3),
          BridgeRational(num: 1, den: 2),
          BridgeRational(num: 9, den: 4),
          BridgeRational(num: 5, den: 0),
        ]) {
          expect(sampledScalar(scalar, time),
              sampleScalar(scalar: scalar, time: time),
              reason: '$scalar at $time');
        }
      }
      expect(
          sampledScalar(expression, const BridgeRational(num: 0, den: 1)), 42);
    });
  }, skip: !engineAvailable);

  testWidgets('the keys on a frame are the ones the engine puts there',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final was = comp.getSettings();
    comp.setSettings(
      settings: BridgeCompSettings(
        name: was.name,
        width: was.width,
        height: was.height,
        fpsNum: 30000,
        fpsDen: 1001,
        duration: was.duration,
        background: was.background,
        shutterAngle: was.shutterAngle,
        motionBlurSamples: was.motionBlurSamples,
        motionBlurLimit: was.motionBlurLimit,
      ),
    );
    clearCompTimeCache();
    final thousandths = {
      for (var i = 0; i < 400; i++) i * 317,
      for (var frame = 0; frame < 127; frame++) frame * 1000,
    }.toList()
      ..sort();
    final keys = [
      for (final at in thousandths)
        key(BridgeRational(num: at * 1001, den: 30000000), 0),
    ];
    final frames = [for (final k in keys) comp.frameAtTime(time: k.time)];
    for (var frame = -1; frame <= 130; frame++) {
      expect(keysOnFrame(comp, keys, frame), [
        for (final (i, on) in frames.indexed)
          if (on == frame) i,
      ]);
    }
  }, skip: !engineAvailable);
}
