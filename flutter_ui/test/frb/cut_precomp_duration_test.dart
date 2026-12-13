import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/graph_maths.dart' show evaluateScalar;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);
  testWidgets('Cut trims and stretches only the grabbed precomp placement',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    CompositionReference composition(String name, int seconds) =>
        project.newComposition(
            name: name,
            settings: BridgeCompSettings(
              name: name,
              width: 64,
              height: 64,
              fpsNum: 24,
              fpsDen: 1,
              duration: BridgeRational(num: seconds, den: 1),
              background: BridgeCompSettings.defaults().background,
              shutterAngle: 180,
              motionBlurSamples: 4,
              motionBlurLimit: 16,
            ));
    final programme = composition('Programme', 20);
    final source = composition('Bumper', 5);
    final other = programme.addPrecompLayer(comp: source);
    final layer = programme.addPrecompLayer(comp: source);
    final zero = programme.timeOfFrame(frame: 0);
    layer.setSpan(
        span: BridgeSpan(
            inPoint: zero,
            outPoint: programme.timeOfFrame(frame: 120),
            startOffset: zero));
    final original = layer.getSpan();
    final otherSpan = other.getSpan();
    ui.setSelectedComp(programme);
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(
        child: const CutTimelinePanelFrb(), state: session.state, uiState: ui));
    await tester.pump();
    final lane = find.byKey(ValueKey('ctl-lane-${layer.internallayerId}'));
    Future<void> drag(int frame, int by,
        {double inset = 0, bool cancel = false}) async {
      final before = layer.getSpan();
      final axis =
          (tester.widget<CustomPaint>(lane).painter! as CutTrackPainter).axis;
      final rect = tester.getRect(lane);
      final gesture = await tester.startGesture(
          Offset(rect.left + axis.xOf(frame) + inset, rect.center.dy),
          kind: PointerDeviceKind.mouse);
      await gesture.moveBy(Offset(axis.perFrame * by, 0));
      await tester.pump();
      expect(layer.getSpan(), before);
      if (cancel) await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await gesture.up();
      await tester.pump();
    }

    await drag(120, -48, inset: -1, cancel: true);
    expect(layer.getSpan(), original);
    await drag(120, -48, inset: -1);
    expect(layer.getSpan().outPoint, programme.timeOfFrame(frame: 72));
    expect(ui.activeCutTimeSelection, isNull);
    await drag(72, 96, inset: -1);
    expect(layer.getSpan(), original);
    await drag(0, 24, inset: 1);
    expect(layer.getSpan().inPoint, programme.timeOfFrame(frame: 24));
    expect(layer.getSpan().startOffset, zero);
    await drag(60, 48);
    expect(layer.getSpan().startOffset, programme.timeOfFrame(frame: 48));
    expect(layer.getSpan().outPoint, programme.timeOfFrame(frame: 168));
    final beforeStretch = layer.getSpan();
    final history = project.historyEntries().length;
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await drag(168, 96, inset: -1);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    expect(layer.getSpan().outPoint, programme.timeOfFrame(frame: 264));
    expect(layer.getSpan().inPoint, beforeStretch.inPoint);
    final map = layer.getRetimeProperty()!;
    expect(evaluateScalar(map, 3), closeTo(1, 0.00001));
    expect(evaluateScalar(map, 7), closeTo(3, 0.00001));
    expect(evaluateScalar(map, 11), closeTo(5, 0.00001));
    expect(other.getSpan(), otherSpan);
    expect(other.getRetimeProperty(), isNull);
    expect(source.durationFrames(), 120);
    expect(programme.durationFrames(), 480);
    expect(project.historyEntries(), hasLength(history + 1));
    project.undo();
    expect(layer.getSpan(), beforeStretch);
    expect(layer.getRetimeProperty(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
  });
}
