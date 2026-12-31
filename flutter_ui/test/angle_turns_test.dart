// An angle reads as turns AND degrees, and the pair is only ever a *view* of
// one number (docs/07 §6.1).
//
// The split matters because 30° and 390° are the same picture but not the same
// animation: a key at 30 followed by a key at 390 travels a whole turn.

import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/angle_dial.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  test('an angle splits into turns and degrees and comes back', () {
    for (final v in <double>[-0.5, -30, 359.9, 360, -360, 390, -390]) {
      expect(
          TurnsAndDegreesField.turnsOf(v) * 360 +
              TurnsAndDegreesField.degreesOf(v),
          closeTo(v, 1e-9),
          reason: '$v');
    }
  });

  group('the dial winds through full turns', () {
    const size = 100.0;

    Future<List<double>> mount(WidgetTester tester, double degrees) async {
      final seen = <double>[];
      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Align(
            alignment: Alignment.topLeft,
            child: AngleDial(
              size: size,
              degrees: degrees,
              onChanged: seen.add,
              onChangeEnd: seen.add,
            ),
          ),
        ),
      ));
      return seen;
    }

    Offset rim(double clockwise) {
      final a = clockwise * math.pi / 180;
      return Offset(size / 2 + math.sin(a) * 40, size / 2 - math.cos(a) * 40);
    }

    Future<void> wind(WidgetTester tester, double turns) async {
      final gesture = await tester.startGesture(rim(0));
      final steps = (turns.abs() * 8).round();
      for (var i = 1; i <= steps; i++) {
        await gesture.moveTo(rim(turns.sign * i * 45));
        await tester.pump();
      }
      await gesture.up();
      await tester.pump();
    }

    testWidgets('a clockwise drag past twelve adds a turn', (tester) async {
      final seen = await mount(tester, 30);
      await wind(tester, 1);
      expect(seen.last, closeTo(390, 1e-6));
      expect(TurnsAndDegreesField.turnsOf(seen.last), 1);
    });
  });

  group('the degrees box crossing 360', () {
    /// The pair at [degrees], reporting every value a drag hands back. Each
    /// value is fed straight back in as the new angle, the way the row does
    /// with a live tick, since that rebuild is what the bug lived in.
    Future<List<double>> mount(WidgetTester tester, double degrees) async {
      final seen = <double>[];
      var shown = degrees;
      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Align(
            alignment: Alignment.topLeft,
            child: StatefulBuilder(
              builder: (context, setState) => TurnsAndDegreesField(
                keyName: 't',
                degrees: shown,
                onChanged: (v) => setState(() => seen.add(shown = v)),
                onCommit: (v) => setState(() => seen.add(shown = v)),
              ),
            ),
          ),
        ),
      ));
      return seen;
    }

    testWidgets('dragging the turns through zero loses none',
        (tester) async {
      final seen = await mount(tester, 30 * 360 + 30);
      final gesture = await tester.startGesture(tester
          .getCenter(find.byKey(const ValueKey<String>('angle-turns-t'))));
      for (var i = 0; i < 60; i++) {
        await gesture.moveBy(const Offset(-1, 0));
        await tester.pump();
      }
      await gesture.up();
      await tester.pump();
      expect(seen.last, lessThan(0));
      expect([
        for (var i = 1; i < seen.length; i++) (seen[i - 1] - seen[i]).round()
      ], everyElement(anyOf(0, 360)));
    });

    /// Scrubbing the degrees box from 350 up through 360 used to send the
    /// turns box racing: the box runs on from its own last tick, so it
    /// reported 361, 362, and the row added the turn it had just gained on
    /// top of each one. One turn is gained once, at 360, and no more.
    testWidgets('scrubbing past 360 gains exactly one turn', (tester) async {
      final seen = await mount(tester, 350);
      final box = find.byKey(const ValueKey<String>('angle-degrees-t'));
      final gesture = await tester.startGesture(tester.getCenter(box));
      await gesture.moveBy(const Offset(20, 0));
      await tester.pump();
      for (var i = 0; i < 10; i++) {
        await gesture.moveBy(const Offset(2, 0));
        await tester.pump();
      }
      await gesture.up();
      await tester.pump();

      expect(seen, isNotEmpty);
      for (var i = 1; i < seen.length; i++) {
        expect(seen[i] - seen[i - 1], inInclusiveRange(0, 30),
            reason: 'tick $i jumped from ${seen[i - 1]} to ${seen[i]}');
      }
      expect(seen.last, inInclusiveRange(360, 400));
      expect(TurnsAndDegreesField.turnsOf(seen.last), 1);
    });
  });
}
