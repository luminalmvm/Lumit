import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/export_strip.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:uuid/uuid.dart';

ui.Image _image() {
  final recorder = ui.PictureRecorder();
  ui.Canvas(recorder);
  return recorder.endRecording().toImageSync(16, 9);
}

CompositionReference _comp(int n) => CompositionReference(
    internalproject: const Uuid().v4obj(),
    internalid:
        UuidValue.fromString('00000000-0000-0000-0000-${'$n' * 12}'));

void main() {
  test('every place is read once, spread out first', () {
    expect(coarseFirst([0, 1, 2, 3, 4, 5, 6, 7]), [2, 6, 1, 3, 5, 7, 0, 4]);
    expect(coarseFirst([5]), [5]);
  });

  testWidgets('it waits while something plays or exports', (tester) async {
    var resting = false;
    final asked = <int>[];
    final gates = <Completer<ui.Image?>>[];
    final strip = ExportStrip(
        resting: () => resting,
        read: (_, frame, __, ___) {
          asked.add(frame);
          gates.add(Completer());
          return gates.last.future;
        });
    addTearDown(strip.dispose);
    final comp = _comp(1);
    strip.show(comp, 1, [0, 10, 20], 64);
    expect(asked, [20]);
    resting = true;
    gates.last.complete(null);
    await tester.pump();
    expect(asked, [20]);
    expect(strip.near(20, 0), isNull);

    strip.offer(comp, 11, _image());
    expect(strip.near(10, 0), isNotNull);

    resting = false;
    unawaited(strip.fill());
    for (final _ in [0, 1, 2]) {
      gates.last.complete(_image());
      await tester.pump();
    }
    expect(asked, [20, 20, 10, 0]);

    strip.show(comp, 2, [0, 10, 20], 64);
    expect(strip.near(0, 0), isNotNull);
    strip.show(_comp(2), 2, [0, 10, 20], 64);
    expect(strip.near(0, 0), isNull);
    strip.show(comp, 2, [0, 10, 20], 64);
    expect(strip.near(0, 0), isNotNull);
    gates.last.complete(null);
    await tester.pump();
  });

  testWidgets('a width gone back to is filled again', (tester) async {
    final strip =
        ExportStrip(resting: () => false, read: (_, __, ___, ____) async => _image());
    addTearDown(strip.dispose);
    final comp = _comp(1);
    for (final frames in const [
      [0, 10, 20],
      [3, 13],
      [0, 10, 20],
    ]) {
      strip.show(comp, 1, frames, 64);
      await tester.pump();
      expect([for (final f in frames) strip.near(f, 0)], everyElement(isNotNull));
    }
  });

  testWidgets('a picture that could not be had is asked for again',
      (tester) async {
    var busy = true;
    final strip = ExportStrip(
        resting: () => false,
        read: (_, __, ___, ____) async => busy ? null : _image());
    addTearDown(strip.dispose);
    strip.show(_comp(1), 1, [0, 10], 64);
    await tester.pump();
    expect(strip.near(0, 0), isNull);
    busy = false;
    unawaited(strip.fill());
    await tester.pump();
    expect(strip.near(0, 0), isNotNull);
  });

  testWidgets('a picture nobody wants any more is let go of', (tester) async {
    final left = <int>[];
    final gates = <Completer<ui.Image?>>[];
    final strip = ExportStrip(
        resting: () => false,
        read: (_, frame, __, unwanted) {
          unawaited(unwanted.then((_) => left.add(frame)));
          gates.add(Completer());
          return gates.last.future;
        });
    final comp = _comp(1);
    strip.show(comp, 1, [0, 10, 20], 64);
    gates.last.complete(_image());
    await tester.pump();
    expect(left, isEmpty);
    expect(gates.length, 2);
    strip.show(comp, 1, [0, 10, 20, 30], 64);
    await tester.pump();
    expect(left, isEmpty);
    strip.show(comp, 2, [0, 10, 20, 30], 64);
    await tester.pump();
    expect(left, [10]);
    gates.last.complete(null);
    await tester.pump();
    expect(left, [10]);
    expect(gates.length, 3);
    strip.dispose();
    await tester.pump();
    expect(left, [10, 20]);
    gates.last.complete(null);
    await tester.pump();
    expect(gates.length, 3);
  });
}
