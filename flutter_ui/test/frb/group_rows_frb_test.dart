import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/keyframe_controls_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/dock.dart';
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
  'reversed': ([[(0, 0), (2, 1), (4, 0)]], linear),
  'nested': ([[(0, 0), (4, 2)], [(0, 1), (2, 0), (4, 3)]], linear),
};

class _Previews extends BaseHandler {
  final frames = <int>[];

  @override
  S executeSync<S, E extends Object, WireSyncType>(
      SyncTask<S, E, WireSyncType> task) {
    if (task.constMeta.debugName == 'composition_reference_preview_selection') {
      frames.add(task.argValues[1] as int);
    }
    return super.executeSync(task);
  }
}

void main() {
  final previews = _Previews();
  setUpAll(() => initEngineForTests(handler: previews));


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
    tester.view.physicalSize = const Size(1506, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1506, 600),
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
        tester.widget<TimelineRuler>(find.byType(TimelineRuler)).axis.perFrame;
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

  testWidgets('a group playing backwards has the leaving half on the left',
      (tester) async {
    final (comp, layer, p) = scene([[(0, 4), (4, 0)]], linear);
    layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: keyed(
            [(0, 0), (2, 80), (4, 90)], const BridgeSideInterp.linear()));
    p.uiState.model.refresh();
    tester.view.physicalSize = const Size(1506, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1506, 600),
    ));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('tl-graph')));
    await tester.pump();
    final id = layer.internallayerId;
    await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
    await tester.pump();
    await tester.tap(find.text('Transform'));
    await tester.pump();
    await tester.tap(find.text('Opacity').first);
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
    await tester.pumpAndSettle();

    Finder part(String of, String side) => find.byKey(
        ValueKey<String>('graph-$of-$id/transform/opacity@opacity#1-$side'));
    final out = part('key', 'out');
    expect(tester.getRect(out).right,
        closeTo(tester.getRect(part('key', 'in')).left, 0.01));
    await tester.tap(out);
    await tester.pumpAndSettle();
    expect(tester.getCenter(part('handle', 'out')).dx,
        lessThan(tester.getRect(out).left));
  });

  testWidgets('a row in a slowed group reads its value where it is shown',
      (tester) async {
    final (comp, layer, p) = scene(clocks['slower']!.$1, linear);
    final fps = p.uiState.model.fps as double;
    layer.setTransform(
      prop: BridgeTransformProp.opacity,
      value: keyed([(0, 0), (4, 100)], linear),
    );
    p.uiState.model.refresh();
    p.uiState.playheadFrame.value = (2 * fps).round();
    tester.view.physicalSize = const Size(1506, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1506, 600),
    ));
    await tester.pump();
    final id = layer.internallayerId;
    await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
    await tester.pump();
    await tester.tap(find.text('Transform'));
    await tester.pump();
    final row = find.byKey(ValueKey<String>('tl-keys-prop-$id/transform/opacity'));
    expect(comp.durationFrames(), greaterThan(4 * fps));
    expect(find.descendant(of: row, matching: find.textContaining('25')),
        findsOneWidget);
  });

  testWidgets('a trim in a slowed group previews the edge where it is shown',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    comp.addFootageLayer(
        footage: project.importFootage(
            path: File('../web/src/assets/projects/stack.mp4').absolute.path));
    final layer = comp.getLayers().single;
    comp.setGroupRetime(
        group: comp.groupLayers(
            layerIds: [layer.internallayerId], name: 'Group'),
        enabled: true,
        value: keyed(clocks['slower']!.$1.single, linear));
    p.uiState.setSelectedComp(comp);
    clearGroupClocks();
    p.uiState.model.refresh();
    final clip = layer.getClips().first;
    final preview = ClipEditPreview()
      ..update(
          p.uiState,
          p.uiState.model.heldRevision!,
          layer,
          clip,
          BridgeSelectionEdit.trim(
              clip: clip.id,
              startFrame: clip.startFrame,
              endFrame: clip.startFrame + 21,
              ripple: false,
              linked: false,
              overlap: false));
    await tester.pump();
    preview.finish();
    expect(previews.frames, [compFrameOf(layer, clip.startFrame + 20)]);
    expect(previews.frames.single, closeTo(2 * (clip.startFrame + 20), 1));
  });

  for (final (name, curve, grab, by) in const [
    ('slowed', [(0, 0.0), (10, 5.0)], 96, -24),
    ('reversed', [(0, 10.0), (10, 0.0)], 192, 12),
  ]) {
    testWidgets('a clip in a $name group is trimmed where the pointer lands',
        (tester) async {
      final p = freshProject();
      CompositionReference made(String name) {
        final comp = p.state.project!.newComposition(name: name);
        final was = comp.getSettings();
        comp.setSettings(
            settings: BridgeCompSettings(
                name: name,
                width: was.width,
                height: was.height,
                fpsNum: 24,
                fpsDen: 1,
                duration: const BridgeRational(num: 10, den: 1),
                background: was.background,
                shutterAngle: was.shutterAngle,
                motionBlurSamples: was.motionBlurSamples,
                motionBlurLimit: was.motionBlurLimit));
        return comp;
      }

      final shot = made('Shot');
      final comp = made('Edit');
      final layer = comp.addSequenceLayer();
      comp.cutPlaceComp(target: layer, comp: shot, atFrame: 0);
      layer.trimClip(
          clip: layer.getClips().single.id, startFrame: 0, endFrame: 48);
      comp.setGroupRetime(
          group: comp.groupLayers(
              layerIds: [layer.internallayerId], name: 'Group'),
          enabled: true,
          value: keyed(curve, linear));
      clearGroupClocks();
      p.uiState
        ..setSelectedComp(comp)
        ..activePane.value = Panel.cutTimeline.pane();
      p.uiState.model.refresh();
      tester.view.physicalSize = const Size(1400, 500);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1400, 500),
        child: const CutTimelinePanelFrb(),
      ));
      await tester.pumpAndSettle();

      final lane = tester.getRect(
          find.byKey(const ValueKey<String>('ctl-lane-blocks')));
      final axis = tester.widget<TimelineRuler>(find.byType(TimelineRuler)).axis;
      final row = tester.getRect(find
          .byWidgetPredicate(
              (w) => w is CustomPaint && w.painter is CutTrackPainter)
          .first);
      final edge = Offset(lane.left + axis.xOf(grab), row.center.dy + 4);
      final inwards = Offset(by.sign * 2, 0);
      await tester.dragFrom(
          edge + inwards, Offset(axis.xOf(grab + by) - axis.xOf(grab), 0),
          kind: PointerDeviceKind.mouse);
      await tester.pump(const Duration(seconds: 1));
      expect(layer.getClips().single.endFrame.toInt(), 36);
    });
  }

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
