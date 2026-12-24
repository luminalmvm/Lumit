import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/keyframe_controls_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

typedef Curve = List<(int, double)>;

const linear = BridgeSideInterp.linear();
const eased = BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 60));

const Map<String, (List<Curve>, BridgeSideInterp)> clocks = {
  'slower': ([[(0, 0), (4, 2)]], linear),
  'faster': ([[(0, 0), (4, 8)]], linear),
  'eased': ([[(0, 0), (4, 3)]], eased),
  'held': ([[(0, 0), (1, 1), (2, 1), (4, 3)]], linear),
  'reversed': ([[(0, 0), (2, 2), (4, 0)]], linear),
  'nested': ([[(0, 0), (4, 2)], [(0, 1), (2, 0), (4, 3)]], linear),
};

void main() {
  setUpAll(initEngineForTests);

  BridgeScalar keyed(Curve curve, BridgeSideInterp interp) =>
      BridgeScalar.keyframed([
        for (final (second, value) in curve)
          BridgeKeyframe(
              time: BridgeRational(num: second, den: 1),
              value: value,
              interpIn: interp,
              interpOut: interp),
      ]);

  (CompositionReference, LayerReference, dynamic) scene(
      List<Curve> curves, BridgeSideInterp interp) {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addAdjustmentLayer();
    UuidValue? outer;
    for (final curve in curves) {
      final group = comp.createLayerGroup(name: 'Group');
      comp.setGroupRetime(
          group: group, enabled: true, value: keyed(curve, interp));
      if (outer != null) {
        comp.moveGroupEntries(
            entries: [group], target: outer, drop: BridgeGroupDrop.inside);
      }
      outer = group;
    }
    comp.moveGroupEntries(
        entries: [layer.internallayerId],
        target: outer!,
        drop: BridgeGroupDrop.inside);
    p.uiState
      ..setSelectedComp(comp)
      ..setSelection([layer]);
    clearGroupClocks();
    return (comp, layer, p);
  }

  for (final MapEntry(key: name, value: (curves, interp)) in clocks.entries) {
    testWidgets('a key planted in a $name group is under the playhead',
        (tester) async {
      final (comp, layer, p) = scene(curves, interp);
      final fps = p.uiState.model.fps as double;
      final on = onClock(comp, layer);
      final clock = clockIn(on)!;
      for (var c = 0; c < 4 * fps; c++) {
        final time = on.timeOfFrame(frame: c);
        final own = rationalSeconds(time) * fps;
        expect(
            keyPlacesOf(0, clock, own).any((p) => p.frame <= c && c <= p.until),
            isTrue);
        final key = (scalarWithValueAt(
                const BridgeScalar.keyframed([]), 40, on, c)
            as BridgeScalar_Keyframed)
            .field0
            .single;
        expect(laneKeyFrame(key, fps, on, c.toDouble()), c);
        expect(
            laneKeyFrame(
                BridgeKeyframe(
                    time: timeOfSubframe(c.toDouble(), 0, 1, on),
                    value: 0,
                    interpIn: linear,
                    interpOut: linear),
                fps,
                on,
                c.toDouble()),
            c);
        for (final place in clock.showings(own)) {
          expect(clock.ownAt(place.from.clamp(0, double.infinity)),
              closeTo(own, 2e-3));
        }
      }
    });
  }

  testWidgets('a key in a reversed group is drawn at each place it is shown',
      (tester) async {
    final (comp, layer, p) = scene(clocks['reversed']!.$1, linear);
    final fps = p.uiState.model.fps as double;
    final one = fps.round();
    final on = onClock(comp, layer) as ClockedComp;
    layer.setTransform(
      prop: BridgeTransformProp.opacity,
      value: scalarWithValueAt(
          const BridgeScalar.keyframed([]), 40, on, one),
    );
    p.uiState.model.refresh();
    tester.view.physicalSize = const Size(1440, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1440, 600),
    ));
    await tester.pump();
    final id = layer.internallayerId;
    await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
    await tester.pump();
    await tester.tap(find.text('Transform'));
    await tester.pump();

    List<int> shown() => on
        .framesShowing((layer.getTransform().opacity as BridgeScalar_Keyframed)
            .field0
            .single
            .time)
        .toList();
    expect(shown(), [one, 3 * one]);

    Finder handle(String name) =>
        find.byKey(ValueKey<String>('tl-key-$id/transform/opacity#$name'));
    final lane = tester.getRect(
        find.byKey(ValueKey<String>('tl-keys-$id/transform/opacity')));
    final perFrame =
        (lane.width - TimelineAxis.pad * 2) / comp.durationFrames();
    double frameAt(String name) =>
        (tester.getCenter(handle(name)).dx - lane.left - TimelineAxis.pad) /
        perFrame;
    expect(frameAt('0'), closeTo(one, 0.01));
    expect(frameAt('0@1'), closeTo(3 * one, 0.01));

    await tester.drag(handle('0@1'), Offset(perFrame * 12, 0),
        kind: PointerDeviceKind.mouse);
    await tester.pumpAndSettle();
    expect(shown(), [one - 12, 3 * one + 12]);
    expect(frameAt('0@1'), closeTo(3 * one + 12, 0.01));
  });

  testWidgets('a key the group never shows waits at the nearest edge',
      (tester) async {
    final (comp, layer, p) = scene(clocks['held']!.$1, linear);
    final clock = clockIn(onClock(comp, layer))!;
    final fps = p.uiState.model.fps as double;
    final last = keyPlacesOf(0, clock, 100 * fps);
    expect(last.single.shown, isFalse);
    expect(last.single.frame, 4 * fps);
    final held = keyPlacesOf(0, clock, fps).single;
    expect((held.shown, held.frame, held.until), (true, fps, 2 * fps));
  });
}
