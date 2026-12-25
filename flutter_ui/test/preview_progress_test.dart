
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/state/preview_progress.dart';

BridgeRenderProgress _report(double fraction, int stage) =>
    BridgeRenderProgress(
      frame: 7,
      stage: stage,
      fraction: fraction,
      done: false,
      view: 0,
    );

void main() {
  testWidgets('a later report moves the bar on', (tester) async {
    final tracker = PreviewProgressTracker();
    addTearDown(tracker.dispose);

    tracker.report(_report(0.1, 1));
    await tester.pump(PreviewProgressTracker.appearsAfter);

    tracker.report(_report(0.8, 3));
    expect(tracker.fraction, closeTo(0.8, 1e-9));
    expect(tracker.label, 'Compositing');
  });
}
