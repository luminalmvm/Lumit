import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/group_clock.dart';

import 'frb_test_support.dart';

typedef Scene = ({
  LumitState state,
  LumitUiState uiState,
  CompositionReference comp
});

void main() {
  setUpAll(initEngineForTests);

  Scene scene() {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState.setSelectedComp(comp);
    return (state: p.state, uiState: p.uiState, comp: comp);
  }

  Future<void> mount(
      WidgetTester tester, Scene p, List<LayerReference> picked) async {
    p.uiState.setSelection(picked);
    p.uiState.model.refresh();
    tester.view.physicalSize = const Size(1280, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1280, 600),
    ));
    await tester.pumpAndSettle();
  }

  Rect bar(WidgetTester tester, LayerReference layer) => tester.getRect(
      find.byKey(ValueKey<String>('tl-bar-body-${layer.internallayerId}')));

  (int, int) ends(Scene p, LayerReference layer) {
    final span = layer.getSpan();
    return (
      p.comp.frameAtTime(time: span.inPoint),
      p.comp.frameAtTime(time: span.outPoint)
    );
  }

  Future<TestGesture> pull(WidgetTester tester, Offset from, double by) async {
    final gesture =
        await tester.startGesture(from, kind: PointerDeviceKind.mouse);
    await tester.pump();
    for (var i = 0; i < 10; i++) {
      await gesture.moveBy(Offset(by / 10, 0));
      await tester.pump();
    }
    return gesture;
  }

  void setEnds(Scene p, LayerReference layer, int from, int to) =>
      layer.setSpan(
        span: BridgeSpan(
          inPoint: p.comp.timeOfFrame(frame: from),
          outPoint: p.comp.timeOfFrame(frame: to),
          startOffset: p.comp.timeOfFrame(frame: 0),
        ),
      );

  testWidgets('dragging an end trims every selected layer as one step',
      (tester) async {
    final p = scene();
    final layers = [
      for (var i = 0; i < 4; i++) p.comp.addSolidLayer(),
    ];
    final [grabbed, mate, locked, apart] = layers;
    locked.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
    final was = [for (final l in layers) l.getSpan()];
    final edits = p.state.project!.historyEntries().length;
    await mount(tester, p, [grabbed, mate, locked]);

    final rect = bar(tester, grabbed);
    final before = bar(tester, mate);
    final gesture =
        await pull(tester, Offset(rect.right - 2, rect.center.dy), -120);
    expect(bar(tester, mate),
        bar(tester, grabbed).shift(Offset(0, before.top - rect.top)),
        reason: 'the other selected bar follows during the drag');
    expect(bar(tester, locked).right, rect.right);
    await gesture.up();
    await tester.pumpAndSettle();

    final (inAt, outAt) = ends(p, grabbed);
    expect(outAt, lessThan(p.comp.durationFrames().toInt()));
    expect(ends(p, mate), (inAt, outAt));
    expect(mate.getSpan().startOffset, was[1].startOffset);
    expect([locked.getSpan(), apart.getSpan()], [was[2], was[3]]);
    expect(p.state.project!.historyEntries().length, edits + 1);

    p.state.project!.undo();
    expect([for (final l in layers) l.getSpan()], was);
  });

  testWidgets('a layer outside the selection is trimmed by itself',
      (tester) async {
    final p = scene();
    final [a, b, c] = [for (var i = 0; i < 3; i++) p.comp.addSolidLayer()];
    final was = [a.getSpan(), b.getSpan()];
    await mount(tester, p, [a, b]);
    final rect = bar(tester, c);
    final gesture =
        await pull(tester, Offset(rect.left + 2, rect.center.dy), 100);
    await gesture.up();
    await tester.pumpAndSettle();
    expect(ends(p, c).$1, greaterThan(0));
    expect([a.getSpan(), b.getSpan()], was);
  });

  testWidgets('each layer stops at its own source and at one frame',
      (tester) async {
    final p = scene();
    final inner = p.state.project!.newComposition(name: 'Inner');
    final grabbed = p.comp.addSolidLayer();
    final short = p.comp.addSolidLayer();
    final clip = p.comp.addPrecompLayer(comp: inner);
    final source = inner.durationFrames().toInt();
    final length = p.comp.durationFrames().toInt();
    final half = length ~/ 2;
    setEnds(p, grabbed, 0, half);
    setEnds(p, short, half - 4, half);
    setEnds(p, clip, 0, source - 5);
    await mount(tester, p, [grabbed, short, clip]);

    var rect = bar(tester, grabbed);
    var gesture =
        await pull(tester, Offset(rect.right - 2, rect.center.dy), 100);
    await gesture.up();
    await tester.pumpAndSettle();
    final longer = ends(p, grabbed).$2 - half;
    expect(longer, greaterThan(5));
    expect(ends(p, short), (half - 4, half + longer));
    expect(ends(p, clip), (0, source));

    p.state.project!.undo();
    p.uiState.model.refresh();
    await tester.pumpAndSettle();
    rect = bar(tester, grabbed);
    gesture = await pull(tester, Offset(rect.right - 2, rect.center.dy), -60);
    await gesture.up();
    await tester.pumpAndSettle();
    final shorter = half - ends(p, grabbed).$2;
    expect(shorter, greaterThan(4));
    expect(ends(p, short), (half - 4, half - 3));
    expect(ends(p, clip), (0, source - 5 - shorter));
  });

  testWidgets('Escape puts every trimmed bar back', (tester) async {
    final p = scene();
    final a = p.comp.addSolidLayer();
    final b = p.comp.addSolidLayer();
    final was = [a.getSpan(), b.getSpan()];
    final edits = p.state.project!.historyEntries().length;
    await mount(tester, p, [a, b]);
    final rect = bar(tester, a);
    final other = bar(tester, b);
    final gesture =
        await pull(tester, Offset(rect.left + 2, rect.center.dy), 120);
    expect(bar(tester, b).left, greaterThan(other.left + 100));
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    expect(bar(tester, b), other);
    await gesture.up();
    await tester.pumpAndSettle();
    expect([a.getSpan(), b.getSpan()], was);
    expect(p.state.project!.historyEntries().length, edits);
  });

  testWidgets('a layer in a retimed group follows the same end on screen',
      (tester) async {
    final p = scene();
    final plain = p.comp.addSolidLayer();
    final inside = p.comp.addAdjustmentLayer();
    final frames = p.comp.durationFrames().toInt();
    final fps = p.uiState.model.fps;
    final seconds = frames ~/ fps;
    setEnds(p, inside, 0, frames ~/ 4);
    p.comp.setGroupRetime(
      group:
          p.comp.groupLayers(layerIds: [inside.internallayerId], name: 'Group'),
      enabled: true,
      value: BridgeScalar.keyframed([
        for (final (at, value) in [(0, 0.0), (seconds, seconds / 2)])
          BridgeKeyframe(
            time: BridgeRational(num: at, den: 1),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
      ]),
    );
    clearGroupClocks();
    setEnds(p, plain, 0, frames ~/ 2);
    await mount(tester, p, [plain, inside]);

    final rect = bar(tester, plain);
    expect(bar(tester, inside).right, closeTo(rect.right, 1.5));
    final gesture =
        await pull(tester, Offset(rect.right - 2, rect.center.dy), -120);
    expect(bar(tester, inside).right, closeTo(bar(tester, plain).right, 1.5));
    await gesture.up();
    await tester.pumpAndSettle();
    final cut = frames ~/ 2 - ends(p, plain).$2;
    expect(cut, greaterThan(10));
    expect(ends(p, inside).$2, closeTo(frames ~/ 4 - cut / 2, 1));
  });
}
