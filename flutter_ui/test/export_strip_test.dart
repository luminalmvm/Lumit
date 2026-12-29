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
        read: (_, frame, __) {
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
}
