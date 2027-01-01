// The graph editor's pure maths, against hand-computed values and the
// engine's own constants (crates/lumit-core/src/anim.rs — the two
// implementations are pinned to docs/impl/keyframe-eval.md together).

import 'dart:math' as math;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/dynamic_ease.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/volume_band_frb.dart' show thinnedKeys;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';

BridgeRational rat(int n, int d) => BridgeRational(num: n, den: d);

BridgeKeyframe key(
  int n,
  int d,
  double v, {
  BridgeSideInterp interpIn = const BridgeSideInterp.linear(),
  BridgeSideInterp interpOut = const BridgeSideInterp.linear(),
}) =>
    BridgeKeyframe(
        time: rat(n, d), value: v, interpIn: interpIn, interpOut: interpOut);

void main() {
  envelopeTests();
  envelopeShapeTests();
  tangentModeTests();

  test('reversed keys draw the same curve backwards', () {
    const ease = BridgeSideInterp.bezier(
        BridgeBezierSide(speed: 30, influence: 0.4));
    final keys = [
      key(1, 1, 0, interpOut: ease),
      key(3, 1, 100, interpIn: ease, interpOut: ease),
      key(6, 1, 40, interpIn: ease),
    ];
    final back = reversedKeys(keys, (s) => rat((s * 1000).round(), 1000));
    for (var t = 1.0; t <= 6; t += 0.25) {
      expect(evaluateKeys(back, 7 - t), closeTo(evaluateKeys(keys, t), 1e-9));
    }
    final trimmed = reversedKeys(keys, (s) => rat((s * 1000).round(), 1000),
        endsSum: 5);
    for (var t = 1.0; t <= 4; t += 0.25) {
      expect(evaluateKeys(trimmed, 5 - t), closeTo(evaluateKeys(keys, t), 1e-9));
    }
  });

  test('a Hold turned round is still a step, and comes back as it was', () {
    final keys = [
      key(0, 1, 0, interpOut: const BridgeSideInterp.hold()),
      key(2, 1, 10),
      key(3, 1, 20),
    ];
    BridgeRational at(double s) => rat((s * 1000).round(), 1000);
    final back = reversedKeys(keys, at);
    expect(evaluateKeys(back, 2.9), 10);
    expect(evaluateKeys(back, 0.5), 15);
    expect([for (final k in reversedKeys(back, at)) (k.interpIn, k.interpOut)],
        [for (final k in keys) (k.interpIn, k.interpOut)]);
  });

  test('Reset after Reverse plays the same source forwards', () {
    final out = resetEnvelope([key(0, 1, 9), key(4, 1, 5)]);
    expect(out.map((k) => k.value), [closeTo(5, 1e-9), closeTo(9, 1e-9)]);
  });

  test('keys filled in from the other axes leave the curve where it was', () {
    final random = math.Random(7);
    double some(double by) => (random.nextDouble() - 0.5) * by;
    BridgeSideInterp side({required bool out}) => switch (random.nextInt(6)) {
          0 => const BridgeSideInterp.linear(),
          1 when out => const BridgeSideInterp.hold(),
          2 => BridgeSideInterp.auto(BridgeAutoSide(
              influence: 0.1 + random.nextDouble() * 0.6,
              clamped: random.nextBool(),
              speed: some(80))),
          3 when out => BridgeSideInterp.dynamic_(defaultDynamicSide(
              BridgeDynamicKind.bounce, BridgeEaseDirection.out)),
          _ => BridgeSideInterp.bezier(BridgeBezierSide(
              speed: some(200), influence: 0.05 + random.nextDouble())),
        };
    for (var round = 0; round < 400; round++) {
      final own = <int>{
        for (var i = 0; i <= random.nextInt(5); i++) random.nextInt(24)
      }.toList()
        ..sort();
      final keys = [
        for (final n in own)
          key(n, 2, some(400),
              interpIn: side(out: false), interpOut: side(out: true)),
      ];
      final times = [
        for (var n = 0; n < 24; n++)
          if (own.contains(n) || random.nextInt(3) == 0) rat(n, 2),
      ];
      final filled = keysFilledAt(keys, times);
      final at = [for (final k in filled) rationalSeconds(k.time)];
      expect(at, [...at.toSet()]..sort());
      for (final time in times) {
        final t = rationalSeconds(time);
        final before = keys.lastWhere((k) => rationalSeconds(k.time) < t,
            orElse: () => keys.last);
        final inside = t > rationalSeconds(keys.first.time) &&
            t < rationalSeconds(keys.last.time);
        if (inside && before.interpOut is BridgeSideInterp_Dynamic) continue;
        expect(at, contains(t));
      }
      for (var t = -0.5; t <= 12.5; t += 0.13) {
        expect(evaluateKeys(filled, t), closeTo(evaluateKeys(keys, t), 0.05),
            reason: 'round $round at $t');
      }
    }
  });

  test('bounce, elastic and back spans match the engine', () {
    double shape(BridgeDynamicKind kind, BridgeEaseDirection direction,
            double u) =>
        dynamicShape(defaultDynamicSide(kind, direction), u);
    const back = BridgeDynamicKind.back, bounce = BridgeDynamicKind.bounce;
    expect(shape(back, BridgeEaseDirection.in_, 0.5), closeTo(-0.0876975, 1e-12));
    expect(shape(back, BridgeEaseDirection.out, 0.5), closeTo(1.0876975, 1e-12));
    expect(shape(bounce, BridgeEaseDirection.out, 0.5), closeTo(0.765625, 1e-12));
    expect(shape(bounce, BridgeEaseDirection.in_, 0.5), closeTo(0.234375, 1e-12));
    expect(shape(bounce, BridgeEaseDirection.inOut, 0.25),
        closeTo(0.1171875, 1e-12));
    expect(shape(BridgeDynamicKind.elastic, BridgeEaseDirection.out, 0.5),
        closeTo(1 + 31 / 2046, 1e-12));
    final spring = defaultDynamicSide(BridgeDynamicKind.elastic, BridgeEaseDirection.out);
    expect(dynamicShape(spring.withValues(damping: 4), 0.5), closeTo(1.1, 1e-12));
    for (final (kind, direction) in dynamicShapes) {
      final side = defaultDynamicSide(kind, direction);
      final keys = [
        key(1, 1, 10, interpOut: BridgeSideInterp.dynamic_(side)),
        key(15, 4, 110,
            interpIn: const BridgeSideInterp.auto(
                BridgeAutoSide(clamped: false, speed: 0, influence: 1 / 3))),
        key(5, 1, 40),
      ];
      expect(evaluateKeys(keys, 3.75), 110);
      expect(evaluateKeys(keys, 1 + 2.75 * 0.4),
          closeTo(10 + 100 * dynamicShape(side, 0.4), 1e-9));
    }
  });

  group('keyframeAmong', () {
    const hold = BridgeSideInterp.hold();
    const ease =
        BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 0.5));

    test('each half matches the side it faces', () {
      final keys = [
        key(0, 1, 0, interpOut: hold),
        key(2, 1, 10, interpIn: ease),
      ];
      final made = keyframeAmong(keys, rat(1, 1), 5);
      expect(made.interpIn, isA<BridgeSideInterp_Hold>(),
          reason: 'it arrives out of a hold');
      expect(made.interpOut, isA<BridgeSideInterp_Bezier>(),
          reason: 'and leaves into an ease');
    });
  });

  group('keysWithKeyOnCurve', () {
    test('an eased span keeps its curve through the new key', () {
      const out =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 0.9));
      const inn =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: -20, influence: 0.6));
      final keys = [
        key(0, 1, 100, interpOut: out),
        key(2, 1, 0, interpIn: inn),
      ];
      for (final at in [rat(1, 2), rat(1, 1), rat(7, 4)]) {
        final grown = keysWithKeyOnCurve(keys, at);
        expect(grown, hasLength(3));
        for (var t = 0.0; t <= 2; t += 1 / 64) {
          expect(evaluateKeys(grown, t), closeTo(evaluateKeys(keys, t), 1e-6),
              reason: 'at $t, with a key at ${rationalSeconds(at)}');
        }
      }
    });

    test('automatic neighbours keep the curve too', () {
      const auto = BridgeSideInterp.auto(
          BridgeAutoSide(clamped: false, speed: 0, influence: 1 / 3));
      final keys = [
        key(0, 1, 0, interpOut: auto),
        key(1, 1, 60, interpIn: auto, interpOut: auto),
        key(3, 1, 10, interpIn: auto),
      ];
      final grown = keysWithKeyOnCurve(keys, rat(2, 1));
      for (var t = 0.0; t <= 3; t += 1 / 64) {
        expect(evaluateKeys(grown, t), closeTo(evaluateKeys(keys, t), 1e-6));
      }
    });

    test('a straight span stays straight and linear', () {
      final keys = [key(0, 1, 0), key(2, 1, 10)];
      final grown = keysWithKeyOnCurve(keys, rat(1, 1));
      expect(grown[1].value, closeTo(5, 1e-9));
      expect(grown[1].interpIn, isA<BridgeSideInterp_Linear>());
    });
  });

  group('evaluateKeys', () {
    test('solveU round-trips x(u) = t', () {
      final cubic = CubicSpan.fromAe(0, 0, 1, 100,
          speedOut: 0, inflOut: 1.0, speedIn: 0, inflIn: 1.0);
      // Influence 1.0 both sides: dx/du = 0 at the endpoints — the spike case
      // the bracketed solve exists for.
      for (final t in [0.0, 0.001, 0.25, 0.5, 0.75, 0.999, 1.0]) {
        final u = cubic.solveU(t);
        expect(u, inInclusiveRange(0, 1));
        final x = 3 * (1 - u) * (1 - u) * u * cubic.x[1] +
            3 * (1 - u) * u * u * cubic.x[2] +
            u * u * u;
        expect(x, closeTo(t, 1e-9));
      }
    });

    test('acceleration is the slope of speed, and an influence can set it',
        () {
      BridgeSideInterp ease(double s, double b) =>
          BridgeSideInterp.bezier(BridgeBezierSide(speed: s, influence: b));
      final keys = [
        key(0, 1, 0, interpOut: ease(2, 0.2)),
        key(2, 1, 10, interpIn: ease(-1, 0.6)),
      ];
      const h = 1e-5;
      for (final t in [h, 0.3, 1.0, 1.7, 2 - h]) {
        final slope = (evaluateKeysSpeed(keys, t + h / 2) -
                evaluateKeysSpeed(keys, t - h / 2)) /
            h;
        expect(evaluateKeysAcceleration(keys, t), closeTo(slope, 1e-2));
      }
      expect(sideAccelerationAtKey(keys, 0, isOut: true),
          closeTo(evaluateKeysAcceleration(keys, h), 1e-2));
      expect(sideAccelerationAtKey(keys, 1, isOut: false),
          closeTo(evaluateKeysAcceleration(keys, 2 - h), 1e-2));

      final asked = sideAccelerationAtKey([
        key(0, 1, 0, interpOut: ease(2, 0.45)),
        keys[1],
      ], 0, isOut: true);
      expect(influenceForAcceleration(keys, 0, isOut: true, target: asked),
          closeTo(0.45, 1e-9));
    });
  });

  group('handle geometry', () {
    test('handleFromDrag inverts handleEndpoint', () {
      final e = handleEndpoint(
        keyTime: 2,
        keyValue: 10,
        neighbourTime: 4,
        isOut: true,
        speed: 15,
        influence: 0.4,
      );
      expect(e.time, closeTo(2.8, 1e-12));
      expect(e.value, closeTo(10 + 15 * 0.8, 1e-12));
      final back = handleFromDrag(
        keyTime: 2,
        keyValue: 10,
        neighbourTime: 4,
        isOut: true,
        dragTime: e.time,
        dragValue: e.value,
      );
      expect(back.speed, closeTo(15, 1e-9));
      expect(back.influence, closeTo(0.4, 1e-9));
    });
  });

  group('fit ranges', () {
    test('frames the keys, the handles and the overshoot, padded', () {
      final keys = [
        key(0, 1, 0,
            interpOut: const BridgeSideInterp.bezier(
                BridgeBezierSide(speed: 400, influence: 0.5))),
        key(1, 1, 10, interpIn: easyEase),
      ];
      final (lo, hi) = fitValueRange([keys], []);
      expect(lo, lessThanOrEqualTo(0));
      expect(hi, greaterThanOrEqualTo(200));
    });
  });

  group('keyframe clipboard text', () {
    test('easing survives the round trip, per column', () {
      const eased = BridgeSideInterp.bezier(
          BridgeBezierSide(speed: 12.5, influence: 0.25));
      final text = lumitClipboardText(
        version: '0.1.0',
        fps: 24,
        width: 1920,
        height: 1080,
        groups: [
          const LumitClipGroup(
            property: ['Transform', 'Position'],
            columns: ['X pixels', 'Y pixels'],
            rows: [
              LumitClipRow(
                frame: 12,
                values: [10, 20],
                eases: [
                  (eased, BridgeSideInterp.hold()),
                  (BridgeSideInterp.linear(), eased),
                ],
              ),
            ],
          ),
        ],
      );
      expect(text, contains('X pixels$easeInSuffix'));
      expect(text, contains('bezier(12.5,0.25)'));

      final row = parseClipboardText(text)!.groups.single.rows.single;
      expect(row.values, [10, 20]);
      expect(row.eases, hasLength(2));
      final firstIn = row.eases[0].$1 as BridgeSideInterp_Bezier;
      expect(firstIn.field0.speed, closeTo(12.5, 1e-9));
      expect(firstIn.field0.influence, closeTo(0.25, 1e-9));
      expect(row.eases[0].$2, isA<BridgeSideInterp_Hold>());
      expect(row.eases[1].$1, isA<BridgeSideInterp_Linear>());
      expect(row.eases[1].$2, isA<BridgeSideInterp_Bezier>());
    });

    test('a table with no easing columns still parses', () {
      const text = 'Some Editor 1.0 Keyframe Data\n'
          '\n'
          '\tUnits Per Second\t25\n'
          '\n'
          'Effects\tFL Depth Of Field #1\tfocal point #5\n'
          '\tFrame\t\n'
          '\t5\t208\t\n'
          '\n'
          'End of Keyframe Data\n';
      final parsed = parseClipboardText(text);
      expect(parsed, isNotNull);
      expect(parsed!.fps, 25);
      final row = parsed.groups.single.rows.single;
      expect(row.frame, 5);
      expect(row.values, [208]);
      expect(row.eases, isEmpty);
    });
  });

  group('gridLines', () {
    test('a range that is not a range rules nothing', () {
      // Every one of these used to spin a loop for ever on the
      // interface's own thread: the application froze where it stood and never
      // drew another frame. A test that fails by never finishing is the honest
      // shape for that.
      for (final (lo, hi) in const [
        (double.negativeInfinity, double.infinity),
        (0.0, double.infinity),
        (double.negativeInfinity, 0.0),
        (double.nan, 1.0),
        (0.0, double.nan),
      ]) {
        final (major, minor) = gridSteps(hi - lo, 360, 10);
        expect(minor, isNull);
        expect(gridLines(lo, hi, major), isEmpty);
      }
    });
  });

  // Blender's View2D steps (view2d_draw.cc): divided by 2, 3 or 5 from the
  // base while the lines stay 45 px apart, doubled until they are, hundredths
  // below one.
  group('gridSteps', () {
    test('values step from a base of ten', () {
      expect(gridSteps(100, 450, 10), (10.0, 5.0));
      expect(gridSteps(1000, 450, 10), (160.0, 80.0),
          reason: 'doubled up from ten');
      expect(gridSteps(1, 450, 10).$1, 0.25, reason: 'hundredths below one');
    });

    test('frames step from the frame rate', () {
      expect(gridSteps(600, 1200, 60).$1, 30);
    });

    test('no minor lines where they would crowd', () {
      expect(gridSteps(50, 450, 10), (5.0, null),
          reason: "fifths of a 45 px step would be 9 px apart");
    });

    test('labels take their places from the step', () {
      expect(gridStepLabel(20, 10), '20');
      expect(gridStepLabel(1.5, 0.5), '1.5');
      expect(gridStepLabel(0.25, 0.25), '0.25');
      expect(gridStepLabel(-0.0001, 0.005), '0.000');
    });
  });
}

/// Tangent modes — Auto / Clamp / Free (docs/impl/keyframe-eval.md §6,
/// docs/impl/timeline-interaction.md §6.3). The numbers here are the ones
/// `crates/lumit-core/src/anim.rs`'s own tests assert, so the two ports are
/// held to one answer.
void tangentModeTests() {
  BridgeSideInterp auto({bool clamped = false}) => BridgeSideInterp.auto(
      BridgeAutoSide(clamped: clamped, speed: 0, influence: 1 / 3));

  group('automatic tangents', () {
    test('clamped, they do not overshoot a peak', () {
      List<BridgeKeyframe> peak(BridgeSideInterp side) => [
            key(0, 1, 0),
            key(1, 1, 10, interpIn: side, interpOut: side),
            key(2, 1, 9),
          ];
      final clamped = peak(auto(clamped: true));
      expect(autoSpeedAt(clamped, 1, clamped: true), 0);
      for (var i = 0; i <= 100; i++) {
        expect(evaluateKeys(clamped, i / 50), lessThanOrEqualTo(10 + 1e-9));
      }
      final smooth = peak(auto());
      expect(autoSpeedAt(smooth, 1, clamped: false), closeTo(4.5, 1e-12));
      var high = double.negativeInfinity;
      for (var i = 0; i <= 100; i++) {
        final v = evaluateKeys(smooth, i / 50);
        if (v > high) high = v;
      }
      expect(high, greaterThan(10 + 1e-6));
    });
  });

  group('tangent mode switching', () {
    test('Free → Auto → Free keeps the custom ease', () {
      const custom = BridgeSideInterp.bezier(
          BridgeBezierSide(speed: 7.25, influence: .82));
      final automatic = withTangentMode(custom, TangentMode.auto);
      expect((automatic as BridgeSideInterp_Auto).field0.clamped, isFalse);
      final clamped = withTangentMode(automatic, TangentMode.clamp);
      expect((clamped as BridgeSideInterp_Auto).field0.clamped, isTrue);
      expect(withTangentMode(clamped, TangentMode.free), custom);
    });
  });
}

void envelopeTests() {
  group('the Vegas speed envelope', () {
    test('a backwards line laid on another clip ends where its footage starts',
        () {
      final laid = envelopeStretchedOnto([key(0, 1, 9), key(2, 1, 7)], 4, 3,
          (s) => rat((s * 1000).round(), 1000));
      expect(laid.map((k) => k.value), [closeTo(7, 1e-9), closeTo(3, 1e-9)]);
    });

    test('a line copied from a reversed clip keeps its first and last frame', () {
      final laid = envelopeStretchedOnto([key(-1, 10, 9), key(19, 10, 7)], 4, 3,
          (s) => rat((s * 1000).round(), 1000));
      expect(evaluateKeys(laid, 0), closeTo(6.9, 1e-9));
      expect(evaluateKeys(laid, 3.9), closeTo(3, 1e-9));
    });

    test('setting a speed re-integrates the frames after it, start pinned', () {
      final keys = [key(0, 1, 0.0), key(2, 1, 2.0), key(4, 1, 4.0)];
      final out = setEnvelopeSpeed(keys, 0, 300);
      expect(out[0].value, closeTo(0.0, 1e-9), reason: 'the start is pinned');
      expect(out[1].value, closeTo(4.0, 1e-9));
      expect(out[2].value, closeTo(6.0, 1e-9));
      expect([for (final k in out) rationalSeconds(k.time)], [0.0, 2.0, 4.0]);
    });

    test('a speed set after a freeze leaves the freeze as it was', () {
      final keys = [
        key(0, 1, 0.0),
        key(4, 1, 4.0, interpOut: const BridgeSideInterp.hold()),
        key(6, 1, 4.0),
        key(10, 1, 8.0),
      ];
      final out =
          envelopeWithSpeedAt(keys, 8, 200, (s) => rat((s * 1000).round(), 1000));
      expect(evaluateKeys(out, 2), closeTo(2, 1e-9));
      expect(evaluateKeys(out, 4), closeTo(4, 1e-9));
      expect(evaluateKeys(out, 5), closeTo(4, 1e-9));
      expect(evaluateKeys(out, 6), closeTo(4, 1e-9));
    });

    /// **The invariant the whole envelope rests on**, checked after the
    /// operation that used to break it.
    ///
    /// A key's stored tangent is a speed; its span's chord is an average. Move
    /// a key in time and the chord changes while the tangent does not, so a
    /// span that was straight stopped being straight — the curve bulged and
    /// the graph described playback the points did not say. It looked like it
    /// fixed itself, because the next speed drag re-ran the integration.
    test('moving a point in time leaves every span straight', () {
      final keys = [key(0, 1, 0.0), key(2, 1, 2.0), key(6, 1, 10.0)];
      final ramped = setEnvelopeSpeed(keys, 1, 250);
      final speedsBefore = envelopeSpeeds(ramped);

      final moved = moveEnvelopePoint(ramped, 1, rat(3, 1));

      expect(rationalSeconds(moved[1].time), closeTo(3.0, 1e-9));
      expect(
          envelopeSpeeds(moved),
          [
            closeTo(speedsBefore[0], 1e-6),
            closeTo(speedsBefore[1], 1e-6),
            closeTo(speedsBefore[2], 1e-6),
          ],
          reason: 'the point keeps the speed it had');

      for (var span = 0; span + 1 < moved.length; span++) {
        final t0 = rationalSeconds(moved[span].time);
        final t1 = rationalSeconds(moved[span + 1].time);
        final v0 = envelopeSpeeds(moved)[span];
        final v1 = envelopeSpeeds(moved)[span + 1];
        for (var i = 1; i < 8; i++) {
          final f = i / 8;
          final t = t0 + (t1 - t0) * f;
          expect(evaluateKeysSpeed(moved, t) * 100,
              closeTo(v0 + (v1 - v0) * f, 1e-4),
              reason: 'span \$span at t=\$t sits on its own straight line');
        }
      }
    });

    test('a span keeps its curve through speed and time edits', () {
      final keys = [key(0, 1, 0.0), key(2, 1, 2.0), key(4, 1, 4.0)];
      var out = setEnvelopeCurve(keys, 0, SpeedCurve.fast);
      out = setEnvelopeCurve(out, 1, SpeedCurve.hold);
      out = setEnvelopeSpeed(out, 1, 300);
      out = moveEnvelopePoint(out, 1, rat(1, 1));
      expect(envelopeCurves(out), [SpeedCurve.fast, SpeedCurve.hold]);
      final fast = setEnvelopeCurve(keys, 0, SpeedCurve.fast);
      final back = reversedKeys(fast, (s) => rat((s * 1000).round(), 1000));
      expect(envelopeCurves(back), [SpeedCurve.linear, SpeedCurve.slow]);
      expect(envelopeSpeeds(out), [
        closeTo(100, 1e-6),
        closeTo(300, 1e-6),
        closeTo(100, 1e-6),
      ]);
      expect(out[1].value, closeTo((100 + 200 * 2 / 3) / 100, 1e-9));
      expect(evaluateKeysSpeed(out, 2.5), closeTo(3, 1e-6));
      expect(out[2].value - out[1].value, closeTo(3 * 3, 1e-9));
    });

    test('Thin drops only points that do nothing',
        () {
      final keys = [
        key(0, 1, 0.0),
        key(1, 1, 1.0),
        key(2, 1, 2.0),
        key(3, 1, 3.0),
      ];
      var out = setEnvelopeSpeed(keys, 0, 300);
      out = setEnvelopeSpeed(out, 1, 200);
      out = setEnvelopeSpeed(out, 2, 100);
      out = setEnvelopeSpeed(out, 3, 150);
      final thin = thinEnvelope(out);
      expect(envelopeSpeeds(thin),
          [closeTo(300, 1e-6), closeTo(100, 1e-6), closeTo(150, 1e-6)]);
      expect(thin.last.value, closeTo(out.last.value, 1e-9));
      final gentle = envelopeToKeys(keys, [100, 100.0135, 100.009, 100]);
      expect(thinEnvelope(gentle), hasLength(3));

      final dipped = setEnvelopeSpeed(keys, 1, 25);
      final lifted = envelopeWithout(dipped, 1);
      expect(lifted, hasLength(3));
      expect(evaluateKeysSpeed(lifted, 1), closeTo(1, 1e-6));
      expect(envelopeWithout(dipped, 0), dipped);
      final ride = [for (var i = 0; i <= 200; i++) key(i, 30, 0.0005 * i * i)];
      final thinned = thinnedKeys(ride, 0.05);
      expect(thinned.length, lessThan(30));
      expect(evaluateKeys(thinned, 50 / 30), closeTo(1.25, 0.05));
    });
  });
}

void envelopeShapeTests() {
  final keys = [key(0, 1, 0.0), key(4, 1, 8.0), key(8, 1, 12.0)];
  final base = envelopeToKeys(keys, [100, 300, 100],
      curves: const [SpeedCurve.linear, SpeedCurve.linear]);

  double at(List<BridgeKeyframe> k, double t) => evaluateKeysSpeed(k, t) * 100;
  List<BridgeKeyframe> level(List<BridgeKeyframe> k, int i, double reach,
          {required bool isOut}) =>
      setEnvelopeHandle(k, i, reach,
          (isOut ? envelopeSpeeds(k) : envelopeArrivals(k))[i],
          isOut: isOut);
  double steep(List<BridgeKeyframe> k, int i, {required bool isOut}) {
    final curve = envelopeCurves(k)[isOut ? i : i - 1];
    final point = (isOut ? envelopeSpeeds(k) : envelopeArrivals(k))[i];
    return (envelopeHandleSpeed(k, i, isOut: isOut) - point) /
        (isOut ? curve.out : -curve.into);
  }

  test('a handle lies along the curve it leaves, whichever way it is pulled', () {
    expect(envelopeHandleSpeed(base, 0, isOut: true), closeTo(500 / 3, 1e-6));
    expect(envelopeHandleSpeed(base, 1, isOut: false), closeTo(700 / 3, 1e-6));
    for (final from in [
      base,
      setEnvelopeCurve(base, 0, SpeedCurve.smooth),
      setEnvelopeSpeed(base, 1, 100),
    ]) {
      for (final reach in [0.1, 0.3, 0.6]) {
        for (final percent in [-200.0, 60.0, 100.0, 140.0, 450.0]) {
          final out = setEnvelopeHandle(from, 0, reach, percent, isOut: true);
          final why = '$percent at $reach';
          expect(envelopeSpeeds(out).first, closeTo(100, 1e-6), reason: why);
          expect(envelopeSpeeds(out)[1],
              closeTo(envelopeSpeeds(from)[1], 1e-6), reason: why);
          expect(envelopeCurves(out).first.out, closeTo(reach, 0.006));
          expect(envelopeHandleSpeed(out, 0, isOut: true),
              closeTo(percent, 0.02 * (percent - 100).abs() + 0.01),
              reason: why);
          final off = (percent - 100) / (reach * 4);
          expect((at(out, 1e-4) - at(out, 1e-8)) / 1e-4,
              closeTo(off, 0.03 * off.abs() + 0.1), reason: why);
        }
      }
    }
  });

  test('a pulled handle takes the speed past its point and keeps it in view', () {
    final flat = setEnvelopeSpeed(base, 1, 100);
    final bent = setEnvelopeHandle(flat, 0, 0.3, 200, isOut: true);
    expect(at(bent, 2), greaterThan(150));
    expect(fitEnvelopeRange([bent]).$2, greaterThan(at(bent, 2)));
    expect(envelopeSpeedAt(setEnvelopeSpeed(bent, 2, 50), 2),
        closeTo(at(bent, 2), 1e-6));
    final planted = envelopeWithPoint(bent, rat(1, 1));
    for (var t = 0.1; t < 8; t += 0.1) {
      expect(at(planted, t), closeTo(at(bent, t), 1e-6));
    }
  });

  test('the far handle keeps pointing its way while a length lets it', () {
    final eased = level(level(base, 1, 0.5, isOut: false), 0, 0.2, isOut: true);
    final settled = level(eased, 1, 0.5, isOut: false);
    expect(steep(settled, 1, isOut: false), closeTo(0, 1e-3));
    for (final percent in [110.0, 130.0, 160.0]) {
      final out = setEnvelopeHandle(settled, 0, 0.2, percent, isOut: true);
      expect(steep(out, 1, isOut: false), closeTo(0, 1), reason: '$percent');
    }
  });

  test('a handle holds its point\'s speed for longer and never overshoots', () {
    for (final reach in [0.05, 0.34, 0.6, 0.9]) {
      final out = level(base, 0, reach, isOut: true);
      expect(envelopeSpeeds(out), [
        closeTo(100, 1e-6),
        closeTo(300, 1e-6),
        closeTo(100, 1e-6),
      ]);
      expect(out.first.value, 0);
      final curve = envelopeCurves(out).first;
      expect(curve.out, closeTo(reach, 0.006));
      expect(curve.out + curve.into, lessThanOrEqualTo(1 + 1e-9));
      for (var t = 0.05; t < 4; t += 0.05) {
        expect(at(out, t), inInclusiveRange(at(out, t - 0.04) - 1e-6, 300.0001));
      }
      expect(envelopeCurves(setEnvelopeSpeed(out, 2, 50)).first.out,
          closeTo(curve.out, 1e-9),
          reason: 'editing another point leaves the handle where it is');
    }
    expect(at(level(base, 0, 0.9, isOut: true), 2),
        lessThan(at(base, 2) - 50));
    expect(at(level(base, 1, 0.9, isOut: false), 2),
        greaterThan(at(base, 2) + 50));
  });

  test('a named curve\'s handles start from the shape it has', () {
    for (final curve in SpeedCurve.values) {
      if (curve == SpeedCurve.hold) continue;
      final named = setEnvelopeCurve(base, 0, curve);
      final nudged =
          setEnvelopeHandle(named, 0, curve.out + 0.004,
              envelopeHandleSpeed(named, 0, isOut: true), isOut: true);
      for (var t = 0.2; t < 4; t += 0.2) {
        expect(at(nudged, t), closeTo(at(named, t), 6), reason: '$curve at $t');
      }
    }
  });

  test('a point planted on a shaped span leaves its speed alone', () {
    final shaped = level(
        level(base, 0, 0.7, isOut: true), 1, 0.2,
        isOut: false);
    final planted = envelopeWithPoint(shaped, rat(5, 2));
    expect(planted, hasLength(4));
    final again = envelopeToKeys(planted, envelopeSpeeds(planted));
    for (var t = 0.1; t < 8; t += 0.1) {
      expect(at(planted, t), closeTo(at(shaped, t), 1e-6));
      expect(at(again, t), closeTo(at(shaped, t), 1e-3));
    }
  });

  test('a speed point parts where it stands, drags by halves and joins', () {
    final apart = setEnvelopeApart(base, 1, true);
    expect(envelopeApart(base, 1), isFalse);
    expect(envelopeApart(apart, 1), isTrue);
    for (var t = 0.1; t < 8; t += 0.1) {
      expect(at(apart, t), closeTo(at(base, t), 1e-3));
    }
    final jump = setEnvelopeSpeed(apart, 1, 50, isOut: true);
    expect(envelopeArrivals(jump)[1], closeTo(300, 1e-6));
    expect(envelopeSpeeds(jump)[1], closeTo(50, 1e-6));
    expect(at(jump, 3.999), closeTo(300, 0.1));
    expect(at(jump, 4.001), closeTo(50, 0.1));
    expect(evaluateKeys(jump, 4), closeTo(evaluateKeys(base, 4), 1e-9));
    for (final kept in [
      setEnvelopeSpeed(jump, 0, 200),
      moveEnvelopePoint(jump, 1, rat(5, 1)),
      level(jump, 1, 0.5, isOut: false),
      thinEnvelope(jump),
    ]) {
      expect(envelopeArrivals(kept)[1], closeTo(300, 1e-6));
      expect(envelopeSpeeds(kept)[1], closeTo(50, 1e-6));
    }
    final joined = setEnvelopeApart(jump, 1, false);
    expect(envelopeApart(joined, 1), isFalse);
    expect(envelopeSpeeds(joined)[1], closeTo(175, 1e-6));
  });

  test('a key\'s two sides part and join on speed and on acceleration', () {
    const ease = BridgeSideInterp.bezier(
        BridgeBezierSide(speed: 20, influence: 0.4));
    final eased = [
      key(0, 1, 0),
      key(2, 1, 100, interpIn: ease, interpOut: ease),
      key(5, 1, 130),
    ];
    List<BridgeKeyframe> withKey(BridgeKeyframe k) => [eased[0], k, eased[2]];
    expect(sidesTogether(eased, 1), isTrue);
    final parted = withKey(keyWithSidesApart(eased, 1));
    expect(sidesTogether(parted, 1), isFalse);
    expect(evaluateKeys(parted, 3), closeTo(evaluateKeys(eased, 3), 1e-6));
    expect(sidesTogether(withKey(keyWithOneSpeed(parted, 1)), 1), isTrue);

    expect(sidesTogether(eased, 1, acceleration: true), isFalse);
    final met = withKey(keyWithOneAcceleration(eased, 1)!);
    expect(sidesTogether(met, 1, acceleration: true), isTrue);
    expect(sidesTogether(met, 1), isTrue, reason: 'one speed as well');
    final now = sideAccelerationAtKey(met, 1, isOut: true);
    final moved = withKey(keyWithAcceleration(met, 1, now * 3)!);
    for (final isOut in [false, true]) {
      expect(sideAccelerationAtKey(moved, 1, isOut: isOut),
          closeTo(now * 3, now.abs() * 1e-6));
    }
    final alone = withKey(keyWithSidesApart(met, 1, acceleration: true));
    expect(sidesTogether(alone, 1, acceleration: true), isFalse);
    expect(evaluateKeys(alone, 3), closeTo(evaluateKeys(met, 3), 1e-3));
  });

  test('a key planted on a fast curve far along the time is one point', () {
    const ease = BridgeSideInterp.bezier(
        BridgeBezierSide(speed: 24000, influence: 0.3));
    final keys = [
      key(3600, 1, 0, interpOut: ease),
      key(3604, 1, 90000, interpIn: ease),
    ];
    for (var at = 1; at < 100; at++) {
      final grown = keysWithKeyOnCurve(keys, rat(90000 + at, 25));
      expect(sidesTogether(grown, 1), isTrue, reason: 'at $at');
    }
  });

  test('a half parted from a straight key turns on the acceleration graph', () {
    for (final fast in [1.0, 5000.0]) {
      final keys = [key(0, 1, 0), key(2, 1, 2 * fast), key(5, 1, 5 * fast)];
      expect(sidesTogether(keys, 1, acceleration: true), isTrue);
      final parted = [
        keys[0],
        keyWithSidesApart(keys, 1, acceleration: true),
        keys[2]
      ];
      expect(sidesTogether(parted, 1, acceleration: true), isFalse);
      final (lo, hi) = fitAccelerationRange([parted]);
      expect(hi - lo, greaterThan(0.1),
          reason: 'the first step apart does not fill the graph');
      for (final target in [40.0, -40.0]) {
        final turned = [
          keys[0],
          keyWithAcceleration(parted, 1, target, isOut: true)!,
          keys[2]
        ];
        expect(sideAccelerationAtKey(turned, 1, isOut: true),
            closeTo(target, 1e-3));
        expect(sideAccelerationAtKey(turned, 1, isOut: false).abs(),
            lessThan(1e-3 * fast));
      }
    }
  });

  test('straight keys on one fast line are one point on acceleration', () {
    BridgeKeyframe on(int frame) => BridgeKeyframe(
        time: rat(frame, 25),
        value: frame / 25 * 24000.7,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear());
    const third = 1 / 3;
    for (var at = 90001; at < 90100; at += 7) {
      final keys = [on(at - 1), on(at), on(at + 3)];
      double speed(int a) =>
          (keys[a + 1].value - keys[a].value) /
          (rationalSeconds(keys[a + 1].time) - rationalSeconds(keys[a].time));
      BridgeSideInterp side(double speed) => BridgeSideInterp.bezier(
          BridgeBezierSide(speed: speed, influence: third));
      final eased = [
        for (final (i, k) in keys.indexed)
          BridgeKeyframe(
              time: k.time,
              value: k.value,
              interpIn: side(speed(i == 0 ? 0 : i - 1)),
              interpOut: side(speed(i == 2 ? 1 : i)))
      ];
      expect(sidesTogether(eased, 1, acceleration: true), isTrue,
          reason: 'at $at');
      final parted = [
        eased[0],
        keyWithSidesApart(eased, 1, acceleration: true),
        eased[2]
      ];
      expect(sidesTogether(parted, 1, acceleration: true), isFalse,
          reason: 'at $at');
    }
  });

  test('parting a point keeps its arriving side as it was', () {
    final keys = [key(0, 1, 0), key(2, 1, 100), key(5, 1, 250)];
    final parted = keyWithSidesApart(keys, 1);
    expect(parted.interpIn, isA<BridgeSideInterp_Linear>());
    expect(sidesTogether([keys[0], parted, keys[2]], 1), isFalse);
    final still = [key(0, 1, 5), key(2, 1, 5), key(4, 1, 5)];
    final (lo, hi) = fitSpeedRange([
      [still[0], keyWithSidesApart(still, 1), still[2]]
    ]);
    expect(hi - lo, greaterThan(0.1),
        reason: 'the first step apart does not fill the graph');
  });

  test('joining on acceleration keeps how long both sides are', () {
    BridgeSideInterp side(double speed, double influence) =>
        BridgeSideInterp.bezier(
            BridgeBezierSide(speed: speed, influence: influence));
    final keys = [
      key(0, 1, 0),
      key(2, 1, 100, interpIn: side(0, 0.7), interpOut: side(0, 0.2)),
      key(5, 1, 130),
    ];
    final met = keyWithOneAcceleration(keys, 1)!;
    expect(sideInfluence(met.interpIn), closeTo(0.7, 1e-9));
    expect(sideInfluence(met.interpOut), closeTo(0.2, 1e-9));
  });

  test('a shaped span played backwards keeps both its handles', () {
    final shaped = level(
        level(base, 0, 0.34, isOut: true), 1, 0.2,
        isOut: false);
    final back = reversedKeys(shaped, (s) => rat((s * 1000).round(), 1000));
    final was = envelopeCurves(shaped).first;
    final curve = envelopeCurves(back).last;
    expect(curve.out, closeTo(was.into, 1e-9));
    expect(curve.into, closeTo(was.out, 1e-9));
  });

  test('a ramp from a point where the speed jumps keeps the arriving speed',
      () {
    final jump =
        setEnvelopeSpeed(setEnvelopeApart(base, 1, true), 1, 50, isOut: true);
    final ramped = rampEnvelope(jump, 4, 6, 400, SpeedCurve.linear,
        (s) => rat((s * 1000).round(), 1000));
    expect(at(ramped, 3.99), closeTo(at(jump, 3.99), 1e-3));
    expect(at(ramped, 4.001), closeTo(50, 1));
  });
}
