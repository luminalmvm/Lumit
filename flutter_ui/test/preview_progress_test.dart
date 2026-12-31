
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/state/preview_progress.dart';

BridgeRenderProgress _report(double fraction, int stage, {bool done = false}) =>
    BridgeRenderProgress(
      frame: 7,
      stage: stage,
      fraction: fraction,
      done: done,
      view: 0,
    );

void main() {
  testWidgets('a later report moves the bar on, and a finished one clears it', (tester) async {
    final tracker = PreviewProgressTracker();
    addTearDown(tracker.dispose);

    tracker.report(_report(0.1, 1));
    await tester.pump(PreviewProgressTracker.appearsAfter);

    tracker.report(_report(0.8, 3));
    expect(tracker.fraction, closeTo(0.8, 1e-9));
    expect(tracker.label, 'Compositing');

    tracker.report(_report(0.5, 3));
    expect(tracker.fraction, closeTo(0.8, 1e-9),
        reason: 'within one frame the bar only goes on');

    tracker.report(_report(0.8, 3, done: true));
    expect(tracker.visible, isFalse);
    tracker.report(_report(0.1, 1));
    expect(tracker.fraction, closeTo(0.1, 1e-9));
    tracker.report(_report(0.1, 1, done: true));
  });
}
