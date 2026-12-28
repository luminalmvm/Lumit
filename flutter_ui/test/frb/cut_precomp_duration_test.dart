import 'dart:async';
import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/clip_source_time.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/cut_timeline_tracks.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart' show EffectParamRowFrb;
import 'package:lumit_flutter/panels/graph_editor_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show PlacementTransform;
import 'package:lumit_flutter/panels/retime_commands.dart' show enableClipRetime, reverseClips, retimeClips;
import 'package:lumit_flutter/panels/timeline_key_lane_frb.dart';
import 'package:lumit_flutter/panels/timeline_metrics_frb.dart' show LazyBlocks;
import 'package:lumit_flutter/panels/timeline_navigator.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart' show CompTabsFrb;
import 'package:lumit_flutter/panels/timeline_panel_frb.dart'
    show TimelinePanelFrb;
import 'package:lumit_flutter/theme/theme.dart' show AnimationLevel, ThemeShape;
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';

import 'frb_test_support.dart';
import 'test_signal.dart';

class _StripCanvas extends TestRecordingCanvas {
  @override
  Rect getLocalClipBounds() => Rect.largest;
}

Iterable<CompositionReference> compositions(List<ItemReference> items) sync* {
  for (final item in items) {
    if (item case ItemReference_Composition(:final field0)) yield field0;
    if (item case ItemReference_Folder(:final field0)) {
      yield* compositions(field0.getChildren());
    }
  }
}

Future<void> tapClipChevron(WidgetTester tester, LayerReference layer, BridgeClip clip) async {
  final lane = find.byKey(ValueKey('ctl-lane-${layer.internallayerId}'));
  final rect = tester.getRect(lane);
  final painter = tester.widget<CustomPaint>(lane).painter! as CutTrackPainter;
  final placed = painter.track.clip(clip.id.toString())!;
  final (left, width) = cutClipBox(painter.axis, placed.startFrame, placed.endFrame);
  final box = Rect.fromLTWH(rect.left + left, rect.top + cutClipInset, width,
      rect.height - cutClipInset * 2);
  await tester.tapAt(cutClipChevron(box)!.center);
  await tester.pumpAndSettle();
}

void main() {
  setUpAll(initEngineForTests);
  setUpAll(initTestSignals);
  tearDownAll(removeTestSignals);
  testWidgets('word timing and animated Position follow a title through drag, cancellation and release', (tester) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(1600, 900);
    addTearDown(tester.view.resetDevicePixelRatio);
    addTearDown(tester.view.resetPhysicalSize);
    final session = freshProject();
    final ui = session.uiState;
    final comp = session.state.project!.newComposition(name: 'Titles');
    final made = comp.createArtwork(
        artwork: const BridgeArtwork.title(name: 'One two'),
        span: const BridgeArtworkSpan(startFrame: 5, endFrame: 65));
    final layer = made.row;
    layer.enableWordTiming(clip: made.clip!);
    ui.setSelectedComp(comp);
    ui.model.refresh();
    final artwork = ui.artworkTargets.read(comp, ui.model, (layer: layer, clip: made.clip!))!;
    artwork.layer.setTransform(prop: BridgeTransformProp.positionX,
        value: BridgeScalar.keyframed([
          for (final frame in [12, 32])
            BridgeKeyframe(time: comp.timeOfFrame(frame: frame), value: frame * 2.0,
                interpIn: const BridgeSideInterp.linear(), interpOut: const BridgeSideInterp.linear()),
        ]));
    ui.activePane.value = Panel.cutTimeline.pane();
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(size: const Size(1600, 900),
        state: session.state, uiState: ui, animationLevel: AnimationLevel.all,
        child: const CutTimelinePanelFrb()));
    await tester.pumpAndSettle();
    final nav = tester.widget<TimelineNavigator>(find.byType(TimelineNavigator).first);
    nav.onWindow(0, 120, pan: false);
    nav.onWindowEnd?.call();
    await tester.pumpAndSettle();
    final id = layer.internallayerId;
    await tester.tap(find.byKey(ValueKey('ctl-words-$id')));
    await tester.pumpAndSettle();
    final lane = find.byKey(ValueKey('ctl-lane-$id'));
    final words = find.byKey(ValueKey('tl-captions-$id'));
    double firstWord() {
      final canvas = _StripCanvas();
      tester.widget<CustomPaint>(words).painter!.paint(canvas, tester.getSize(words));
      return canvas.invocations.map((r) => r.invocation)
          .where((call) => call.memberName == #drawRRect)
          .map((call) => call.positionalArguments.first as RRect)
          .firstWhere((box) => box.width > 20).left;
    }

    ui.selectTimelineClip(layer, made.clip!);
    await tester.pumpAndSettle();
    await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
    await tester.pumpAndSettle();
    final diamonds = find.descendant(of: find.byKey(const ValueKey('tl-lane-diamonds')),
        matching: find.byType(CustomPaint)).first;
    (double, double) paintedLane() {
      final canvas = _StripCanvas();
      tester.widget<CustomPaint>(diamonds).painter!.paint(canvas, tester.getSize(diamonds));
      final calls = canvas.invocations.map((r) => r.invocation);
      final key = calls.firstWhere((call) => call.memberName == #drawPath).positionalArguments[0] as Path;
      final band = calls.firstWhere((call) => call.memberName == #drawRect).positionalArguments[0] as Rect;
      final left = tester.getTopLeft(diamonds).dx;
      return (left + key.getBounds().center.dx, left + band.left);
    }

    final axis = (tester.widget<CustomPaint>(lane).painter! as CutTrackPainter).axis;
    final origin = firstWord();
    final (key, band) = paintedLane();
    void checkPlacement(double distance, String step) {
      final (diamond, shading) = paintedLane();
      expect(firstWord(), closeTo(origin + distance, .1), reason: step);
      expect(diamond, closeTo(key + distance, .1), reason: step);
      expect(shading, closeTo(band + distance, .1), reason: step);
    }

    for (final cancel in [true, false]) {
      final box = tester.getRect(lane);
      final move = await tester.startGesture(Offset(box.left + axis.xOf(24), box.center.dy),
          kind: PointerDeviceKind.mouse);
      final distance = axis.perFrame * 12;
      await move.moveBy(Offset(distance, 0));
      await tester.pump();
      checkPlacement(distance, 'during drag');
      if (cancel) {
        await move.cancel();
      } else {
        await move.up();
      }
      for (var i = 0; i < 16; i++) {
        await tester.pump(const Duration(milliseconds: 16));
        checkPlacement(cancel ? 0 : distance, 'release frame $i, cancel=$cancel');
      }
      await move.removePointer();
      await tester.pumpAndSettle();
    }
  });

  test('automatic output keeps a later audio ending after the picture is trimmed', () {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newTimeline(name: 'Mix');
    final sound = project.importFootage(path: toneWavFile());
    final empty = comp.getLayers().toSet();
    comp.addFootageLayer(footage: sound);
    final audio = comp.getLayers().singleWhere((l) => !empty.contains(l));
    final first = comp.timeOfFrame(frame: 200);
    final last = comp.timeOfFrame(frame: 220);
    audio.setSpan(span: BridgeSpan(inPoint: first, outPoint: last, startOffset: first));
    final picture = comp.addSolidLayer();
    final zero = comp.timeOfFrame(frame: 0);
    picture.setSpan(span: BridgeSpan(inPoint: zero,
        outPoint: comp.timeOfFrame(frame: 80), startOffset: zero));
    expect(comp.durationFrames(), 220);
    audio.setSpan(span: BridgeSpan(inPoint: zero,
        outPoint: comp.timeOfFrame(frame: 20), startOffset: zero));
    expect(comp.durationFrames(), 80);
    project.undo();
    expect(comp.durationFrames(), 220);
  });
  test('automatic output follows edits without changing a nested placement', () async {
    final dir = await Directory.systemTemp.createTemp('lumit-output-');
    final path = '${dir.path}/length.lum';
    var project = LumitBridgeState.newProject();
    try {
      final child = project.newComposition(name: 'Child');
      final fixed = child.durationFrames();
      final solid = child.addSolidLayer();
      final zero = child.timeOfFrame(frame: 0);
      solid.setSpan(span: BridgeSpan(inPoint: zero,
          outPoint: child.timeOfFrame(frame: 48), startOffset: zero));
      expect(child.durationInfo(), (false, 48));
      expect(child.durationFrames(), fixed);
      final parent = project.newTimeline(name: 'Parent');
      expect(parent.durationInfo(), (true, 0));
      final row = parent.getLayers().first;
      expect(parent.cutPlaceComp(comp: child, target: row, atFrame: 90), BridgeCutResult.done);
      final placed = 90 + fixed;
      expect(parent.durationFrames(), placed);
      child.setAutomaticDuration(automatic: true);
      expect(child.durationFrames(), 48);
      expect(parent.durationFrames(), placed);
      project.undo();
      expect(child.durationFrames(), fixed);
      project.redo();
      expect(child.durationFrames(), 48);
      expect(parent.cutDelete(clips: [row.getClips().single.id], ripple: false,
          linked: false), BridgeCutResult.done);
      expect(parent.durationInfo(), (true, 0));
      expect(parent.durationFrames(), 1);
      project.undo();
      expect(parent.durationFrames(), placed);
      await project.save(path: path);
      project.close();
      final opened = await LumitBridgeState.openProject(path: path);
      project = (opened as BridgeOpened_Opened).project;
      final saved = compositions(project.getItems()).firstWhere((c) => c.getSettings().name == 'Parent');
      expect(saved.durationInfo(), (true, placed));
      expect(saved.durationFrames(), placed);
    } finally {
      project.close();
      await dir.delete(recursive: true);
    }
  });
  testWidgets('a nested timeline returns to its placement through workspace changes', (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final ui = p.uiState;
    final root = project.newTimeline(name: '');
    expect(root.getSettings().name, 'Timeline 1');
    final layers = root.getModel().layers;
    expect(layers.map((r) => r.info.kind), [BridgeLayerKind.sequence, BridgeLayerKind.audio]);
    final picture = layers.first.layer;
    project.undo();
    expect(project.compositionKinds().where((k) => k.id == root.internalid), isEmpty);
    project.redo();
    expect(root.getLayers().first, picture);
    final child = project.newComposition(name: 'Bumper');
    expect(child.getLayers(), isEmpty);
    child.addSolidLayer().addEffect(name: 'blur');
    expect(root.cutPlaceComp(comp: child, target: picture, atFrame: 60), BridgeCutResult.done);
    expect(root.cutRazor(layers: [picture], atFrame: 100, linked: false), BridgeCutResult.done);
    final second = picture.getClips().last.id;
    ui.setSelectedComp(root, atFrame: 125);
    ui.openTimelineSource(root, picture, second, child);
    expect(ui.playheadFrame.value, 65);
    expect(ui.nestedSourceUses, 2);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.audio);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    expect(ui.selectedComp, child);
    expect(ui.timelineAncestors, [root]);
    ui.scrubTo(8);
    await tester.pumpWidget(hostPanel(state: p.state, uiState: ui,
        child: CompTabsFrb(state: p.state, uiState: ui, onExport: () {})));
    await tester.tap(find.byKey(ValueKey('timeline-parent-${root.internalid}')));
    await tester.pump();
    expect(ui.selectedComp, root);
    expect(ui.playheadFrame.value, 125);
    expect(ui.cutClip.value?.clip, second);
    expect(ui.hasTimelineParent, isFalse);
    expect(child.getLayers().single.getEffects(), hasLength(1));
    ui.openTimelineSource(root, picture, second, child);
    ui.setSelectedComp(root);
    ui.setSelectedComp(child);
    expect(ui.hasTimelineParent, isFalse);
  });
  for (final cut in [true, false]) {
    testWidgets('panning after the edit preserves time and output in ${cut ? "Cut" : "Edit"}',
        (tester) async {
      final session = freshProject();
      final ui = session.uiState, project = session.state.project!;
      final comp = project.newTimeline(name: 'Output');
      final solid = comp.addSolidLayer();
      final zero = comp.timeOfFrame(frame: 0);
      solid.setSpan(span: BridgeSpan(inPoint: zero,
          outPoint: comp.timeOfFrame(frame: 120), startOffset: zero));
      ui.setSelectedComp(comp);
      ui.workspace.applyWorkspacePreset(cut ? WorkspacePreset.cut : WorkspacePreset.edit);
      ui.activePane.value = (cut ? Panel.cutTimeline : Panel.timeline).pane();
      ui.model.refresh();
      await tester.pumpWidget(hostPanel(state: session.state, uiState: ui,
          child: cut ? const CutTimelinePanelFrb() : const TimelinePanelFrb()));
      await tester.pumpAndSettle();
      TimelineNavigator nav() => tester.widget<TimelineNavigator>(find.byType(TimelineNavigator).first);
      final scroll = nav().hScroll;
      final frames = nav().frames;
      final edge = scroll.position.maxScrollExtent;
      expect(edge, greaterThan(0));
      scroll.jumpTo(edge);
      await tester.pumpAndSettle();
      expect(nav().frames, greaterThan(frames));
      expect(scroll.offset, closeTo(edge, 0.1));
      expect(scroll.position.maxScrollExtent, greaterThan(edge));
      ui.scrubTo(210);
      await tester.pumpAndSettle();
      expect(ui.playheadFrame.value, 210);
      expect(comp.durationFrames(), 120);
      expect(comp.durationInfo(), (true, 120));
    });
    testWidgets('shared clip keys keep their own clocks and undo together in ${cut ? "Cut" : "Edit"}',
        (tester) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(1600, 900);
      addTearDown(tester.view.resetDevicePixelRatio);
      addTearDown(tester.view.resetPhysicalSize);
      final session = freshProject();
      final ui = session.uiState, project = session.state.project!;
      final comp = project.newComposition(name: 'Programme');
      final file = File('../web/src/assets/projects/stack.mp4').absolute;
      comp.addFootageLayer(footage: project.importFootage(path: file.path));
      final layer = comp.getLayers().single;
      layer.cutClipAt(frame: 80);
      layer.cutClipAt(frame: 40);
      final clips = layer.getClips();
      final paths = <String>[];
      for (final clip in clips.take(2)) {
        layer.addClipEffect(clip: clip.id, name: 'blur');
        final fx = layer.getClipEffects(clip: clip.id, onCompClock: false).single;
        final param = fx.getInfo().values.firstWhere((v) => v.value is BridgeEffectValue_Float);
        paths.add('c:${clip.id}/effects/${fx.id()}/${param.id}');
        fx.setValue(id: param.id, value: BridgeEffectValue.float(BridgeScalar.keyframed([
          BridgeKeyframe(time: comp.timeOfFrame(frame: 12), value: 30,
              interpIn: const BridgeSideInterp.linear(), interpOut: const BridgeSideInterp.linear()),
        ])));
        layer.setEffects(effects: [fx], clip: clip.id);
      }
      ui.setSelectedComp(comp);
      ui.workspace.applyWorkspacePreset(cut ? WorkspacePreset.cut : WorkspacePreset.edit);
      ui.activePane.value = (cut ? Panel.cutTimeline : Panel.timeline).pane();
      ui.model.refresh();
      ui.selectTimelineClip(layer, clips.first.id);
      await tester.pumpWidget(hostPanel(size: const Size(1600, 900),
          animationLevel: AnimationLevel.all,
          state: session.state, uiState: ui,
          child: cut ? const CutTimelinePanelFrb() : const TimelinePanelFrb()));
      await tester.pumpAndSettle();
      final nav = tester.widget<TimelineNavigator>(find.byType(TimelineNavigator).first);
      nav.onWindow(0, 120, pan: false);
      nav.onWindowEnd?.call();
      ui.playheadFrame.value = 12;
      await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
      await tester.pumpAndSettle();
      Finder lane(int i) => find.byKey(ValueKey('tl-keys-${paths[i]}'));
      expect(lane(0), findsOneWidget);
      await tester.tap(find.byKey(ValueKey('tl-key-${paths.first}#0')));
      await tester.pumpAndSettle();
      expect(ui.copyClaim!(), isTrue);
      ui.playheadFrame.value = 26;
      await tester.pump();
      layer.setTransforms(clip: clips.first.id,
          props: const [BridgeTransformProp.positionX],
          values: const [BridgeScalar.static_(123)]);
      expect(ui.pasteClaim!(), isTrue);
      await tester.pumpAndSettle();
      final pasted = layer.getClipEffects(clip: clips.first.id, onCompClock: false)
          .singleWhere((fx) => fx.id() != clips.first.id)
          .getInfo().values.firstWhere((v) => v.value is BridgeEffectValue_Float);
      final keys = (pasted.value as BridgeEffectValue_Float).field0 as BridgeScalar_Keyframed;
      expect(keys.field0.map((k) => comp.frameAtTime(time: k.time)), [12, 26]);
      project.undo();
      project.undo();
      ui.model.refresh();
      ui.playheadFrame.value = 12;
      await tester.pumpAndSettle();
      if (cut) {
        final row = tester.getRect(lane(0));
        final scale = tester.widget<KeyLane>(lane(0)).axis;
        final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
        Offset at(int frame) => Offset(row.left + scale.xOf(frame), row.center.dy);
        await mouse.addPointer(location: at(20));
        await mouse.down(at(20));
        await mouse.up();
        await tester.pumpAndSettle();
        final snapping = tester.widget<KeyLane>(lane(0)).magnet;
        for (final expected in [!snapping, snapping]) {
          await tester.sendKeyEvent(LogicalKeyboardKey.keyS);
          await tester.pumpAndSettle();
          expect(tester.widget<KeyLane>(lane(0)).magnet, expected);
        }
        await mouse.moveTo(at(23));
        await tester.sendKeyDownEvent(LogicalKeyboardKey.keyC);
        await mouse.moveTo(at(29));
        await tester.pump();
        expect(ui.playheadFrame.value, 29);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.keyC);
        final laneBox = tester.getRect(find.byKey(ValueKey('ctl-lane-${layer.internallayerId}')));
        final start = Offset(at(19).dx, laneBox.center.dy);
        await mouse.down(start);
        await mouse.moveBy(Offset(scale.perFrame * 8, 0));
        await tester.pump();
        expect(tester.getRect(lane(0)).left - row.left, closeTo(scale.perFrame * 8, 0.1));
        await mouse.cancel();
        await mouse.removePointer();
        ui.playheadFrame.value = 12;
        await tester.pumpAndSettle();
        expect(tester.getRect(lane(0)).left, closeTo(row.left, 0.1));
        final key = find.byKey(ValueKey('tl-key-${paths.first}#0'));
        final originalX = tester.getCenter(key).dx;
        final move = await tester.startGesture(start, kind: PointerDeviceKind.mouse);
        await move.moveBy(Offset(scale.perFrame * 8, 0));
        await tester.pump();
        final dropX = originalX + scale.perFrame * 8;
        expect(tester.getCenter(key).dx, closeTo(dropX, 0.1));
        await move.up();
        for (var i = 0; i < 4; i++) {
          await tester.pump(const Duration(milliseconds: 16));
          expect(tester.getCenter(key).dx, closeTo(dropX, 0.1), reason: 'release frame $i');
        }
        await move.removePointer();
        project.undo();
        ui.model.refresh();
        await tester.pumpAndSettle();
        final clipLane = find.byKey(ValueKey('ctl-lane-${layer.internallayerId}'));
        final motion = (tester.widget<CustomPaint>(clipLane).painter! as CutTrackPainter)
            .selectionMotion!;
        await tester.tapAt(Offset(at(60).dx, laneBox.center.dy));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 35));
        final entering = motion.amount(clips[1].id.toString(), true);
        final leaving = motion.amount(clips[0].id.toString(), false);
        expect(entering, inExclusiveRange(0, 1));
        expect(leaving, closeTo(1 - entering, 0.001));
        await tester.pumpAndSettle();
      }
      ui.selectTimelineClip(layer, clips[2].id);
      await tester.pumpAndSettle();
      expect(lane(0), findsNothing);
      ui.selectTimelineClip(layer, clips[1].id);
      await tester.pumpAndSettle();
      expect(lane(1), findsOneWidget);
      ui.selectTimelineClips({for (final c in clips.take(2)) c.id.toString()});
      await tester.pumpAndSettle();
      expect(tester.getRect(lane(0)), tester.getRect(lane(1)));
      Finder control(int i) => find.byKey(ValueKey('tl-keys-prop-${paths[i]}'));
      expect(control(0), findsOneWidget);
      ui.playheadFrame.value = 52;
      await tester.pumpAndSettle();
      expect(control(1), findsOneWidget);
      expect(control(0), findsNothing);
      ui.playheadFrame.value = 12;
      await tester.pumpAndSettle();
      int undoDepth() => project.historyEntries().where((entry) => !entry.undone).length;
      final before = undoDepth();
      final label = find.descendant(of: find.byKey(ValueKey('tl-keys-prop-${paths[0]}')),
          matching: find.text('Radius'));
      await tester.tap(label);
      await tester.pumpAndSettle();
      expect(tester.widget<KeyLane>(lane(1)).selectedKeys, {for (final p in paths) '$p#0'});
      List<int> times() => [
        for (final c in clips.take(2))
          comp.frameAtTime(time: ((layer.getClipEffects(clip: c.id, onCompClock: false)
              .single.getInfo().values.firstWhere((v) => v.value is BridgeEffectValue_Float)
              .value as BridgeEffectValue_Float).field0 as BridgeScalar_Keyframed).field0.single.time),
      ];
      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
      await tester.pumpAndSettle();
      expect(times(), [13, 13]);
      expect(layer.getClips().map((c) => c.startFrame), [0, 40, 80]);
      project.undo();
      ui.model.refresh();
      await tester.pumpAndSettle();
      expect(times(), [12, 12]);
      final axis = tester.widget<KeyLane>(lane(1)).axis;
      final bounds = tester.getRect(lane(1));
      final drag = await tester.startGesture(Offset(bounds.left + axis.xOf(32), bounds.center.dy),
          kind: PointerDeviceKind.mouse);
      await drag.moveBy(Offset(axis.perFrame * 6, 0));
      await tester.pump();
      await drag.up();
      await drag.removePointer();
      await tester.pumpAndSettle();
      expect(times(), [18, 18]);
      expect(undoDepth(), before + 1);
      project.undo();
      expect(times(), [12, 12]);
      ui.model.refresh();
      await tester.pumpAndSettle();
      final effect = tester.widget<EffectParamRowFrb>(find.descendant(
          of: control(0), matching: find.byType(EffectParamRowFrb)));
      effect.onWrite(effect.effectId, effect.param.id, BridgeEffectValue.float(BridgeScalar.keyframed([
        BridgeKeyframe(time: comp.timeOfFrame(frame: 12), value: 42,
            interpIn: const BridgeSideInterp.linear(), interpOut: const BridgeSideInterp.linear()),
      ])));
      await tester.pumpAndSettle();
      List<double> radii() => [
        for (final c in clips.take(2))
          ((layer.getClipEffects(clip: c.id, onCompClock: false)
              .single.getInfo().values.firstWhere((v) => v.value is BridgeEffectValue_Float)
              .value as BridgeEffectValue_Float).field0 as BridgeScalar_Keyframed).field0.single.value,
      ];
      expect(radii(), [42, 42]);
      expect(times(), [12, 12]);
      project.undo();
      expect(radii(), [30, 30]);
      ui.model.refresh();
      await tester.pumpAndSettle();
      Future<void> toggle(BridgeClip clip) async {
        if (cut) return tapClipChevron(tester, layer, clip);
        await tester.tap(find.byKey(ValueKey('tl-twirl-seq-${clip.id}')));
        await tester.pumpAndSettle();
      }
      await toggle(clips[1]);
      expect(lane(0), findsNothing);
      expect(lane(1), findsNothing);
      await toggle(clips.first);
      expect(find.byKey(ValueKey('tl-add-effect-c:${clips.first.id}')), findsOneWidget);
      await toggle(clips[1]);
      expect(find.byKey(ValueKey('tl-add-effect-c:${clips.first.id}')), findsNothing);
      expect(ui.timelineClipIds.value, {for (final c in clips.take(2)) c.id.toString()});
      layer.cutClipAt(frame: 6);
      ui.model.refresh();
      final halves = layer.getClips().take(2).toList();
      ui.selectTimelineClips({for (final half in halves) half.id.toString()},
          primary: halves.last.id.toString());
      await tester.pumpAndSettle();
      await tester.pump(const Duration(seconds: 1));
      await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
      await tester.pumpAndSettle();
      Finder diamond(BridgeClip half) {
        final effectId = half.effects.single.id;
        return find.byKey(ValueKey('tl-key-c:${half.id}/effects/$effectId/${paths.first.split('/').last}#0'));
      }
      final upper = tester.getCenter(diamond(halves.first));
      final lower = tester.getCenter(diamond(halves.last));
      expect(upper.dx, closeTo(lower.dx, 0.01));
      expect(upper.dy, lessThan(lower.dy));
      for (final half in halves) {
        final pt = tester.getCenter(diamond(half));
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.tapAt(pt - Offset(axis.perFrame * 3, 0));
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        await tester.pumpAndSettle();
        for (final h in halves) {
          final keys = ((layer.getClipEffects(clip: h.id, onCompClock: false)
              .single.getInfo().values.firstWhere((v) => v.value is BridgeEffectValue_Float)
              .value as BridgeEffectValue_Float).field0 as BridgeScalar_Keyframed).field0;
          expect(keys.length, h.id == half.id ? 2 : 1);
        }
        project.undo();
        ui.model.refresh();
        await tester.pumpAndSettle();
      }
      for (final half in halves) {
        await tester.tap(diamond(half));
        await tester.pumpAndSettle();
        expect(ui.deleteClaim!(), isTrue);
        await tester.pumpAndSettle();
        for (final other in halves) {
          expect(diamond(other), other.id == half.id ? findsNothing : findsOneWidget);
        }
        project.undo();
        ui.model.refresh();
        await tester.pumpAndSettle();
      }
      project.undo();
      ui.model.refresh();
      await tester.pumpWidget(const SizedBox.shrink());
      ui.selectTimelineClips({for (final c in clips.take(2)) c.id.toString()},
          primary: clips[1].id.toString());
      await tester.pumpWidget(hostPanel(size: const Size(800, 600),
          state: session.state, uiState: ui,
          child: const Align(child: SizedBox(width: 350, child: EffectControlsPanelFrb()))));
      await tester.pumpAndSettle();
      final field = find.byKey(const ValueKey('tl-tf-positionX'));
      expect(field, findsOneWidget);
      List<BridgeScalar> positions() => [
        for (final c in layer.getClips()) c.placementTransform!.transform.positionX,
      ];
      final initial = positions();
      await tester.drag(field, const Offset(45, 0), kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
      final moved = positions();
      expect(moved.first, isNot(initial.first));
      expect(moved[1], moved.first);
      expect(moved.last, initial.last);
      project.undo();
      expect(positions(), initial);
      ui.model.refresh();
      await tester.pumpAndSettle();
      final channels = currentGraphChannels(ui, [
        for (final c in clips.take(2)) c.transformPath(BridgeTransformProp.positionX),
      ]);
      expect(channels.where((c) => c.prop == BridgeTransformProp.positionX), hasLength(2));
      expect(commitChannelEdits({
        for (final c in channels.where((c) => c.prop == BridgeTransformProp.positionX))
          c: BridgeScalar.keyframed([
            BridgeKeyframe(time: comp.timeOfFrame(frame: c.clip!.startFrame + 12),
                value: 123, interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear()),
          ]),
      }), isTrue);
      final keyed = positions();
      for (final (i, value) in keyed.take(2).indexed) {
        final key = (value as BridgeScalar_Keyframed).field0.single;
        expect(key.value, 123);
        expect(comp.frameAtTime(time: key.time), clips[i].startFrame + 12);
      }
      expect(keyed.last, initial.last);
      project.undo();
      expect(positions(), initial);
      await tester.pumpWidget(const SizedBox.shrink());
    });
  }
  testWidgets('the expanded Cut layer adds effects to the heading that was clicked',
      (tester) async {
    const size = Size(1600, 900);
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    addTearDown(tester.view.resetDevicePixelRatio);
    addTearDown(tester.view.resetPhysicalSize);
    final session = freshProject();
    final ui = session.uiState, project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final file = File('../web/src/assets/projects/stack.mp4').absolute;
    comp.addFootageLayer(footage: project.importFootage(path: file.path));
    final layer = comp.getLayers().single;
    final layerId = layer.internallayerId;
    layer.cutClipAt(frame: 40);
    final first = layer.getClips().first, last = layer.getClips().last;
    comp.addFootageLayer(footage: project.importFootage(path: file.path));
    final otherLayer = comp.getLayers().firstWhere((l) => l != layer);
    final otherClip = otherLayer.getClips().single;
    otherLayer.addClipEffect(clip: otherClip.id, name: 'blur');
    comp.addEmptyAudioLayer();
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    await tester.pumpWidget(hostPanel(size: size, state: session.state, uiState: ui,
        child: const Row(children: [
          Expanded(child: CutTimelinePanelFrb()),
          SizedBox(width: 350, child: EffectControlsPanelFrb()),
        ])));
    await tester.pumpAndSettle();
    Finder keyed(String key) => find.byKey(ValueKey(key));
    Future<void> tap(Finder item) async {
      await tester.ensureVisible(item);
      await tester.tap(item);
      await tester.pumpAndSettle();
    }

    final lane = keyed('ctl-lane-$layerId');
    final header = keyed('tl-twirl-$layerId');
    final boundary = tester.getBottomLeft(lane).dy;
    expect(tester.widget<LazyBlocks>(keyed('ctl-lane-blocks')).controller.position.axisDirection, AxisDirection.up);
    await tester.tap(header);
    await tester.pumpAndSettle();
    expect(tester.getBottomLeft(keyed('tl-twirl-$layerId/transform')).dy,
        lessThanOrEqualTo(boundary + 0.01));
    final zoom = tester.widget<TimelineNavigator>(find.byType(TimelineNavigator).first);
    zoom.onWindow(0, 120, pan: false);
    zoom.onWindowEnd?.call();
    await tester.pumpAndSettle();
    final axis = (tester.widget<CustomPaint>(lane).painter! as CutTrackPainter).axis;
    final rect = tester.getRect(lane);
    final middle = (last.startFrame.toInt() + 16).clamp(last.startFrame.toInt(), last.endFrame.toInt() - 1);
    await tester.tapAt(Offset(rect.left + axis.xOf(middle), rect.center.dy));
    await tester.pumpAndSettle();
    expect(ui.cutClip.value?.clip, last.id);
    final trackRack = 'tl-add-effect-$layerId/effects';
    final clipRack = 'tl-add-effect-c:${last.id}';
    Future<void> addBlur(String rack) async {
      await tap(keyed(rack));
      await tap(keyed('fx-category-blur_sharpen'));
      await tap(find.text('Gaussian blur').last);
    }
    expect(keyed(clipRack), findsNothing);
    expect(keyed('tl-twirl-$layerId/effects'), findsNothing);
    expect(keyed('tl-twirl-$layerId/transform'), findsOneWidget);
    await tapClipChevron(tester, layer, last);
    expect(tester.getBottomLeft(keyed(clipRack)).dy, lessThanOrEqualTo(boundary + 0.01));
    Future<void> selectBody(LayerReference owner, BridgeClip clip) async {
      final headerY = tester.getTopLeft(lane).dy;
      final item = keyed('ctl-lane-${owner.internallayerId}');
      final r = tester.getRect(item);
      final x = (tester.widget<CustomPaint>(item).painter! as CutTrackPainter).axis.xOf(clip.startFrame + 18);
      await tester.tapAt(Offset(r.left + x, r.center.dy));
      await tester.pumpAndSettle();
      expect(ui.cutClip.value?.clip, clip.id);
      expect(tester.getTopLeft(lane).dy, closeTo(headerY, 0.01));
    }
    final timeline = ui.model;
    final otherId = otherClip.id.toString();
    expect(timeline.placement(otherId)!.clip.controlsLoaded, isFalse);
    await tapClipChevron(tester, otherLayer, otherClip);
    expect(ui.cutClip.value?.clip, otherClip.id);
    final beforeSwitch = timeline.placement(otherId)!.clip;
    expect(beforeSwitch.controlsLoaded, isTrue);
    expect(beforeSwitch.effects.single.values.map((v) => (v.id, v.value)),
        otherLayer.getClips().single.effects.single.values.map((v) => (v.id, v.value)));
    await tapClipChevron(tester, otherLayer, otherClip);
    await selectBody(otherLayer, otherClip);
    expect(keyed(clipRack), findsNothing);
    expect(keyed('tl-add-effect-c:${otherClip.id}'), findsNothing);
    await selectBody(layer, last);
    await tapClipChevron(tester, layer, first);
    expect(ui.cutClip.value?.clip, first.id);
    expect(keyed('tl-add-effect-c:${first.id}'), findsOneWidget);
    expect(keyed(clipRack), findsNothing);
    await selectBody(layer, first);
    await selectBody(layer, last);
    expect(keyed('tl-add-effect-c:${first.id}'), findsNothing);
    await addBlur(clipRack);
    final clipBlur = layer.getClips().last.effects.single;
    expect(layer.getClips().first.effects, isEmpty);
    expect(layer.getEffects(), isEmpty);
    expect(keyed('fx-twirl-${clipBlur.id}'), findsOneWidget);
    await addBlur(trackRack);
    final trackBlur = layer.getEffects().single.id();
    expect(trackBlur, isNot(clipBlur.id));
    expect(layer.getClips().first.id, first.id);
    expect(layer.getClips().last.effects.single.id, clipBlur.id);
    expect(keyed('tl-twirl-c:${last.id}/effects/${clipBlur.id}'), findsOneWidget);
    expect(keyed('tl-twirl-$layerId/effects/$trackBlur'), findsOneWidget);
    final clipPath = 'c:${last.id}/effects/${clipBlur.id}';
    final layerPath = '$layerId/effects/$trackBlur';
    await tap(header);
    expect(keyed('tl-twirl-$layerId/transform'), findsNothing);
    expect(keyed(clipRack), findsOneWidget);
    await tap(header);
    expect(keyed('tl-twirl-$layerId/transform'), findsOneWidget);
    for (final path in [clipPath, layerPath]) {
      final effect = keyed('tl-twirl-$path');
      await Scrollable.ensureVisible(tester.element(effect), alignment: 0.5);
      await tester.pumpAndSettle();
      final y = tester.getCenter(effect).dy;
      await tester.tap(effect);
      await tester.pumpAndSettle();
      expect(tester.getCenter(effect).dy, closeTo(y, 0.01));
    }
    final radius = clipBlur.values.firstWhere((v) => v.value is BridgeEffectValue_Float).id;
    Finder name(String path) => find.descendant(of: keyed('tl-keys-prop-$path/$radius'),
        matching: find.text('Radius'));
    tester.view.physicalSize = const Size(1600, 420);
    await tester.pumpAndSettle();
    final nav = tester.widget<TimelineNavigator>(find.byType(TimelineNavigator).first);
    nav.onWindow(40, 30, pan: false);
    nav.onWindowEnd?.call();
    await tester.pumpAndSettle();
    final history = project.historyEntries().length;
    final vertical = tester.widget<LazyBlocks>(keyed('ctl-lane-blocks')).controller;
    await tester.ensureVisible(name(layerPath));
    await tester.pumpAndSettle();
    for (final onName in [false, true]) {
      await Scrollable.ensureVisible(tester.element(name(layerPath)), alignment: 0.5);
      await tester.pumpAndSettle();
      final label = tester.getCenter(name(layerPath));
      final at = onName ? label : Offset(700, label.dy);
      final x = nav.hScroll.offset, y = vertical.offset;
      final dx = x > 20 ? 18.0 : -18.0;
      final scroll = vertical.position;
      expect(scroll.maxScrollExtent, greaterThan(20));
      final travel = y > scroll.maxScrollExtent / 2 ? -10.0 : 10.0;
      final dy = scroll.axisDirection == AxisDirection.up ? travel : -travel;
      final pan = await tester.startGesture(at,
          kind: PointerDeviceKind.mouse, buttons: kMiddleMouseButton);
      await pan.moveBy(Offset(dx, dy));
      await pan.up();
      await pan.removePointer();
      await tester.pump();
      expect(nav.hScroll.offset, closeTo(x - dx, 0.01));
      expect(vertical.offset, closeTo(y + travel, 0.01));
      expect(ui.cutClip.value?.clip, last.id);
      expect(project.historyEntries().length, history);
    }
    tester.view.physicalSize = size;
    await tester.pumpAndSettle();
    await tap(name(clipPath));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tap(name(layerPath));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tap(keyed('tl-graph'));
    final curves = tester.widget<GraphEditorFrb>(find.byType(GraphEditorFrb)).channels;
    expect(curves.map((c) => c.path), containsAll(['$clipPath/$radius', '$layerPath/$radius']));
    expect(curves.firstWhere((c) => c.clip != null).label, startsWith('Clip · '));
    expect(curves.firstWhere((c) => c.clip == null).label, startsWith('Layer · '));
    await tap(keyed('tl-view-lanes'));
    await tap(keyed('ctl-name-$layerId'));
    expect(ui.cutClip.value, isNull);
    expect(keyed('fx-twirl-$trackBlur'), findsOneWidget);
    expect(keyed('fx-twirl-${clipBlur.id}'), findsNothing);
    project.undo();
    ui.model.refresh();
    expect(layer.getEffects(), isEmpty);
    expect(layer.getClips().last.effects.single.id, clipBlur.id);
    await tester.pumpWidget(const SizedBox.shrink());
  });
  test(
      'a cut keeps expression timing, language and underlying keys through save and reopen',
      () async {
    final directory = await Directory.systemTemp.createTemp('lumit-retime-');
    final path = '${directory.path}/ramp.lum';
    var project = LumitBridgeState.newProject();
    try {
      var comp = project.newComposition(name: 'Programme');
      final file = File('../web/src/assets/projects/stack.mp4').absolute;
      final media = project.importFootage(path: '${file.path}.offline.mov');
      comp.addFootageLayer(footage: media);
      await media.relink(path: file.path);
      var layer = comp.getLayers().single;
      final layerId = layer.internallayerId;
      layer.setSpan(
          span: BridgeSpan(
              inPoint: comp.timeOfFrame(frame: 12),
              outPoint: comp.timeOfFrame(frame: 96),
              startOffset: comp.timeOfFrame(frame: 6)));
      layer.toggleRetimeProperty();
      BridgeKeyframe key(int frame, double value) => BridgeKeyframe(
          time: comp.timeOfFrame(frame: frame),
          value: value,
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear());
      layer.setRetimeProperty(
          value: BridgeScalar.keyframed([key(12, 0.3), key(36, 1.1)]));
      const language = BridgeExpressionLanguage.javaScript;
      layer.setRetimeProperty(
          value:
              const BridgeScalar.expression('loopOut("pingpong")', language));
      final before = {
        for (var f = 12; f < 96; f++)
          f: comp.cutMatchFrame(layer: layer, frame: f)!.sourceTime
      };
      expect(before[45], isNot(before[54]));
      expect(comp.cutRazor(layers: [layer], atFrame: 48, linked: true),
          BridgeCutResult.done);
      final right = layer.getClips().last.id;
      expect(
          comp.cutTrim(
              clip: right,
              startFrame: 54,
              endFrame: 88,
              linked: false,
              ripple: false,
              overlap: false),
          BridgeCutResult.done);
      final map = layer.getClips().last.retime as BridgeScalar_Expression;
      expect(map.field1, language);
      expect(map.field2!.map((k) => k.time),
          [comp.timeOfFrame(frame: -42), comp.timeOfFrame(frame: -18)]);
      expect(comp.editSelection(action: BridgeSelectionEdit.curves(linked: true, curves: [
        BridgeClipCurve(
            clip: right,
            value: BridgeScalar.expression('(${map.field0})', language, map.field2)),
      ])).result, BridgeCutResult.done);
      await project.save(path: path);
      project.close();
      project = (await LumitBridgeState.openProject(path: path)
              as BridgeOpened_Opened)
          .project;
      comp = compositions(project.getItems())
          .firstWhere((c) => c.getSettings().name == 'Programme');
      layer = comp.getLayers().firstWhere((l) => l.internallayerId == layerId);
      final saved = layer.getClips().last.retime as BridgeScalar_Expression;
      expect(saved.field0, '(${map.field0})');
      expect(saved.field1, language);
      expect(saved.field2, map.field2);
      final piece = layer.getClips().last;
      final ready = Completer<void>();
      final clocks = ClipClocks(ready.complete);
      final length = piece.placeDuration.num / piece.placeDuration.den;
      clocks.visible(piece, 0, length, 68);
      await ready.future.timeout(const Duration(seconds: 10));
      final visible = clocks.read(piece)!;
      expect(visible.turns, isNotEmpty);
      for (var i = 0; i < 34; ++i) {
        final source = before[54 + i]!;
        expect(visible.time(length * i / 34), closeTo(source.num / source.den, 1e-6));
      }
      for (final frame in [
        ...List.generate(36, (i) => i + 12),
        ...List.generate(34, (i) => i + 54)
      ]) {
        expect(comp.cutMatchFrame(layer: layer, frame: frame)!.sourceTime,
            before[frame]);
      }
    } finally {
      project.close();
      await directory.delete(recursive: true);
    }
  });
  for (final shape in [ThemeShape.studio, ThemeShape.lantern]) {
    testWidgets(
        'a Layers ramp stays editable on the programme clock after a Cut split and trim in ${shape.name}',
        (tester) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(1440, 900);
      addTearDown(tester.view.resetDevicePixelRatio);
      addTearDown(tester.view.resetPhysicalSize);
      final session = freshProject(),
          ui = session.uiState,
          project = session.state.project!;
      final comp = project.newComposition(name: 'Programme');
      final file = File('../web/src/assets/projects/stack.mp4').absolute;
      final media = project.importFootage(path: '${file.path}.offline.mov');
      comp.addFootageLayer(footage: media);
      await tester.runAsync(() => media.relink(path: file.path));
      final layer = comp.getLayers().single;
      layer.setSpan(
          span: BridgeSpan(
              inPoint: comp.timeOfFrame(frame: 12),
              outPoint: comp.timeOfFrame(frame: 96),
              startOffset: comp.timeOfFrame(frame: 6)));
      layer.toggleRetimeProperty();
      BridgeKeyframe key(int frame, double value) => BridgeKeyframe(
          time: comp.timeOfFrame(frame: frame),
          value: value,
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear());
      layer.setRetimeProperty(
          value: BridgeScalar.keyframed(
              [key(12, 0.2), key(36, 1.8), key(60, 1.8), key(96, 0.2)]));
      final before = {
        for (var f = 12; f < 96; f++)
          f: comp.cutMatchFrame(layer: layer, frame: f)!.sourceTime
      };
      ui.setSelectedComp(comp);
      ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
      expect(comp.cutRazor(layers: [layer], atFrame: 48, linked: true),
          BridgeCutResult.done);
      final pieces = layer.getClips();
      final right = pieces.last;
      expect(
          comp.cutTrim(
              clip: right.id,
              startFrame: 54,
              endFrame: 90,
              linked: true,
              ripple: false,
              overlap: false),
          BridgeCutResult.done);
      for (final frame in [
        ...List.generate(36, (i) => i + 12),
        ...List.generate(36, (i) => i + 54)
      ]) {
        expect(comp.cutMatchFrame(layer: layer, frame: frame)!.sourceTime,
            before[frame]);
      }
      ui.model.refresh();
      ui.selectTimelineClip(layer, right.id);
      ui.playheadFrame.value = 72;
      await tester.pumpWidget(hostPanel(
          shape: shape,
          size: const Size(1440, 900),
          child: const CutTimelinePanelFrb(),
          state: session.state,
          uiState: ui));
      await tester.pump();
      final history = project.historyEntries().length;
      Finder control(String key) => find.byKey(ValueKey(key));
      Future<void> tapControl(String key) async {
        final item = control(key);
        await tester.ensureVisible(item);
        await tester.tap(item);
        await tester.pump();
      }

      final twirl = 'tl-twirl-${layer.internallayerId}';
      final retime = 'c:${right.id}/retime';
      expect(find.byType(GraphEditorFrb), findsNothing);
      expect(control('tl-keys-$retime'), findsNothing);
      await tapControl(twirl);
      expect(control('tl-keys-$retime'), findsNothing);
      final initialWindow = tester.widget<TimelineNavigator>(find.byType(TimelineNavigator).first);
      initialWindow.onWindow(0, 220, pan: false);
      initialWindow.onWindowEnd?.call();
      await tester.pumpAndSettle();
      await tapClipChevron(tester, layer, right);
      expect(tester.widget<KeyLane>(control('tl-keys-$retime')).keys.first.time,
          comp.timeOfFrame(frame: 12));
      expect(control('ctl-speed-${layer.internallayerId}'), findsOneWidget);
      ui.requestRevealInGraph(retime);
      await tester.pumpAndSettle();
      expect(find.byType(GraphEditorFrb), findsOneWidget);
      expect(control('ctl-lane-${layer.internallayerId}'), findsNothing);
      expect(project.historyEntries().length, history);
      final channel = tester
          .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
          .channels
          .single;
      expect(channel.keys.first.time, comp.timeOfFrame(frame: 12));
      final editedIndex = channel.keys.indexWhere(
          (key) => key.time == comp.timeOfFrame(frame: 60));
      final point = control('graph-key-$retime#$editedIndex');
      final drag = await tester.startGesture(tester.getCenter(point),
          kind: PointerDeviceKind.mouse);
      await tester.pump();
      for (var step = 0; step < 4; step++) {
        await drag.moveBy(const Offset(0, 9));
        await tester.pump();
      }
      await drag.up();
      await drag.removePointer();
      await tester.pumpAndSettle();
      final local =
          (layer.getClips().last.retime as BridgeScalar_Keyframed).field0;
      expect(
          local.singleWhere((k) => k.time == comp.timeOfFrame(frame: 6)).value,
          isNot(closeTo(channel.keys[editedIndex].value, 1e-6)));
      expect(layer.getClips().first.retime, pieces.first.retime);
      expect(project.historyEntries().length, history + 1);
      project.undo();
      ui.model.refresh();
      expect(
          comp.cutMatchFrame(layer: layer, frame: 72)!.sourceTime, before[72]);
      layer.addClipEffect(clip: right.id, name: 'blur');
      ui.model.refresh();
      final effect = layer.getClips().last.effects.single;
      final parameter =
          effect.values.firstWhere((v) => v.value is BridgeEffectValue_Float);
      ui.requestRevealInGraph(
          'c:${right.id}/effects/${effect.id}/${parameter.id}');
      await tester.pump();
      await tester.pump();
      expect(
          tester
              .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
              .channels
              .single
              .param!
              .id,
          parameter.id);
      await tapControl('tl-view-lanes');
      await tapControl('kf-stopwatch-${effect.id}-${parameter.id}');
      final values = layer
          .getClipEffects(clip: right.id, onCompClock: false)
          .single
          .getInfo()
          .values;
      final scalar = (values.firstWhere((v) => v.id == parameter.id).value
              as BridgeEffectValue_Float)
          .field0;
      expect((scalar as BridgeScalar_Keyframed).field0.single.time,
          comp.timeOfFrame(frame: 18));
      expect(layer.getClips().first.effects, isEmpty);
      expect(layer.getEffects(), isEmpty);
      await tapControl('ctl-snap');
      final diamonds =
          control('tl-keys-c:${right.id}/effects/${effect.id}/${parameter.id}');
      await tester.ensureVisible(diamonds);
      final keyAxis = tester.widget<KeyLane>(diamonds).axis;
      final bounds = tester.getRect(diamonds);
      final gesture = await tester.startGesture(
          Offset(bounds.left + keyAxis.xOf(72), bounds.center.dy),
          kind: PointerDeviceKind.mouse);
      await gesture.moveBy(Offset(keyAxis.perFrame * 6, 0));
      await tester.pump();
      await gesture.up();
      await gesture.removePointer();
      await tester.pump();
      final moved = layer
          .getClips()
          .last
          .effects
          .single
          .values
          .firstWhere((v) => v.id == parameter.id);
      expect(
          ((moved.value as BridgeEffectValue_Float).field0
                  as BridgeScalar_Keyframed)
              .field0
              .single
              .time,
          comp.timeOfFrame(frame: 24));
      ui.activePane.value = Panel.cutTimeline.pane();
      expect(ui.deleteClaim!.call(), isTrue);
      await tester.pump();
      expect(layer.getClips().map((c) => c.id), [pieces.first.id, right.id]);
      expect(tester.widget<KeyLane>(diamonds).keys, isEmpty);
      project.undo();
      ui.model.refresh();
      await tester.pump();
      expect(tester.widget<KeyLane>(diamonds).keys.single.time,
          comp.timeOfFrame(frame: 78));
      final lane = find.byKey(ValueKey('ctl-lane-${layer.internallayerId}'));
      CutTrackPainter painter() =>
          tester.widget<CustomPaint>(lane).painter! as CutTrackPainter;
      Set<int> stripDiamonds() {
        final strip = painter();
        final canvas = _StripCanvas();
        strip.paint(canvas, tester.getSize(lane));
        return {
          for (final call in canvas.invocations.map((r) => r.invocation))
            if (call.memberName == #drawPath &&
                (call.positionalArguments[1] as Paint).color.toARGB32() == strip.keyInk.colour.toARGB32())
              strip.axis.frameAt((call.positionalArguments[0] as Path).getBounds().center.dx),
        };
      }

      expect(stripDiamonds(), contains(78));
      expect(stripDiamonds(), isNot(contains(24)));
      Future<void> command(String id) async {
        final rect = tester.getRect(lane);
        await tester.tapAt(
            Offset(rect.left + painter().axis.xOf(70), rect.center.dy),
            buttons: kSecondaryMouseButton);
        await tester.pumpAndSettle();
        final row = find.byKey(ValueKey(id));
        expect(ui.cutClip.value?.clip, right.id);
        await tester.ensureVisible(row);
        await tester.pumpAndSettle();
        final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
        await mouse.addPointer(location: tester.getCenter(row));
        await mouse.moveTo(tester.getCenter(row));
        await tester.pump();
        await mouse.down(tester.getCenter(row));
        await mouse.up();
        await mouse.removePointer();
        await tester.pumpAndSettle();
      }

      final beforeGraph = project.historyEntries().length;
      await tapControl('tl-graph');
      await tapControl('graph-scope');
      final graph = tester.widget<GraphEditorFrb>(find.byType(GraphEditorFrb));
      expect(graph.magnet, isFalse);
      final curves = graph.channels;
      expect(
          curves.map((c) => c.path),
          containsAll(
              [retime, 'c:${right.id}/effects/${effect.id}/${parameter.id}']));
      await tapControl('tl-view-lanes');
      await tapControl(twirl);
      expect(project.historyEntries().length, beforeGraph);
      layer.setTransform(prop: BridgeTransformProp.opacity,
          value: BridgeScalar.keyframed([key(70, 0.8)]));
      ui.model.refresh();
      await tester.pumpAndSettle();
      expect(stripDiamonds(), containsAll([70, 78]));
      expect(comp.cutMove(clips: [right.id], grabbed: right.id, byFrames: 8,
          target: layer, linked: false,
          how: const BridgeCutMove(overlap: false, ripple: false, nudgeTicks: 0)),
          BridgeCutResult.done);
      ui.model.refresh();
      await tester.pumpAndSettle();
      expect(stripDiamonds(), containsAll([70, 86]));
      expect(stripDiamonds(), isNot(contains(78)));
      project.undo();
      project.undo();
      ui.model.refresh();
      await tester.pumpAndSettle();
      final afterKey = project.historyEntries().length;
      await command('ctl-mark-selected');
      expect(ui.activeCutTimeSelection,
          (comp: comp.internalid, start: 54, end: 90));
      final beforeZoom = painter().axis.perFrame;
      await command('ctl-zoom-selected');
      expect(painter().axis.perFrame, greaterThan(beforeZoom));
      expect(ui.playheadFrame.value, 72);
      expect(project.historyEntries().length, afterKey);
      ({double start, double end}) visibleWindow() {
        final navigator = tester
            .widget<TimelineNavigator>(find.byType(TimelineNavigator).first);
        final pos = navigator.hScroll.position;
        return navigatorWindow(
            offset: pos.pixels,
            viewport: pos.viewportDimension,
            content: pos.viewportDimension + pos.maxScrollExtent,
            frames: navigator.frames,
            pad: navigator.pad);
      }

      final cutWindow = visibleWindow();
      ui.requestRevealInGraph('${layer.internallayerId}/transform/opacity');
      await tester.pump();
      await tester.pump();
      await tester.pumpAndSettle();
      final graphWindow = visibleWindow();
      expect(graphWindow.start, closeTo(cutWindow.start, 1));
      expect(graphWindow.end, closeTo(cutWindow.end, 1));
      final opacity = tester
          .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
          .channels
          .single;
      expect(opacity.prop, BridgeTransformProp.opacity);
      expect(opacity.clip, isNull);
      expect(ui.cutClip.value, isNull);
      expect(project.historyEntries().length, afterKey);
      ui.activePane.value = Panel.cutTimeline.pane();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.f3);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();
      expect(find.byType(GraphEditorFrb), findsNothing);
      await tester.pumpAndSettle();
      expect(visibleWindow().start, closeTo(cutWindow.start, 1));
      expect(visibleWindow().end, closeTo(cutWindow.end, 1));
      ui.selectTimelineClip(layer, right.id);
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.keyU);
      await tester.pump();
      expect(painter().handles, isTrue);
      expect(control('tl-keys-$retime'), findsOneWidget);
      expect(diamonds, findsOneWidget);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.keyU);
      expect(project.historyEntries().length, afterKey);
      await tester.pumpWidget(const SizedBox.shrink());
      ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
      ui.activePane.value = Panel.timeline.pane();
      await tester.pumpWidget(hostPanel(
          shape: shape,
          size: const Size(1440, 900),
          child: const TimelinePanelFrb(),
          state: session.state,
          uiState: ui));
      ui.requestRevealInGraph(
          'c:${right.id}/effects/${effect.id}/${parameter.id}');
      await tester.pumpAndSettle();
      final editCurve = tester
          .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
          .channels
          .single;
      expect(editCurve.clip?.id, right.id);
      expect(editCurve.keys.single.time, comp.timeOfFrame(frame: 78));
      expect(project.historyEntries().length, afterKey);
      await tester.pumpWidget(const SizedBox.shrink());
    });
  }
  testWidgets(
      'a layer composition keeps its work when its layers move and trim on Cut',
      (tester) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(1600, 900);
    addTearDown(tester.view.resetDevicePixelRatio);
    addTearDown(tester.view.resetPhysicalSize);
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final host = project.newComposition(name: 'Programme');
    final comp = project.newComposition(name: 'Motion graphics');
    comp.createArtwork(artwork: const BridgeArtwork.rectangle(name: 'Rectangle'));
    expect(host.cutPlaceComp(comp: comp, atFrame: 0), BridgeCutResult.done);
    final picture = host.getLayers().single;
    final placed = picture.getClips().single.id;
    ui.setSelectedComp(host, atFrame: 18);
    ui.openTimelineSource(host, picture, placed, comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    final shape = comp.getLayers().single;
    final text = comp.addTextLayer();
    for (final layer in [text, shape]) {
      final zero = comp.timeOfFrame(frame: 0);
      layer.setSpan(
          span: BridgeSpan(
              inPoint: zero,
              outPoint: comp.timeOfFrame(frame: 40),
              startOffset: zero));
    }
    text.setParent(parent: shape.internallayerId, frame: 0);
    final key = BridgeKeyframe(
        time: comp.timeOfFrame(frame: 10),
        value: 110,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear(),
    );
    BridgeKeyframe scaleKey(LayerReference layer) =>
        (layer.getTransform().scaleX as BridgeScalar_Keyframed).field0.single;
    text.setTransform(prop: BridgeTransformProp.scaleX, value: BridgeScalar.keyframed([key]));
    (int, double, BridgeSideInterp, BridgeSideInterp) layerKey(LayerReference layer) {
      final key = scaleKey(layer);
      return (
        comp.frameAtTime(time: key.time) -
            comp.frameAtTime(time: layer.getSpan().startOffset),
        key.value,
        key.interpIn,
        key.interpOut,
      );
    }
    final authoredKey = layerKey(text);
    final placement = picture.getClips().single;
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.scrubTo(100);
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(
        child: const CutTimelinePanelFrb(), state: session.state, uiState: ui));
    await tester.pumpAndSettle();
    final bar = find.byKey(ValueKey('tl-bar-body-${text.internallayerId}'));
    final beforeMove = text.getSpan();
    final move = await tester.startGesture(tester.getCenter(bar),
        kind: PointerDeviceKind.mouse);
    await move.moveBy(const Offset(24, 0));
    await tester.pump();
    await move.moveBy(const Offset(48, 0));
    await tester.pump();
    await move.up();
    await tester.pumpAndSettle();
    final moved = text.getSpan();
    expect(comp.frameAtTime(time: moved.startOffset), greaterThan(0));
    expect(layerKey(text), authoredKey);
    expect(text.getParent(), shape.internallayerId);
    for (final layer in [text, shape]) {
      final before = layer.getSpan();
      final bar = find.byKey(ValueKey('tl-bar-body-${layer.internallayerId}'));
      final bounds = tester.getRect(bar);
      final edge = Offset(bounds.right - 1, bounds.center.dy);
      final drag =
          await tester.startGesture(edge, kind: PointerDeviceKind.mouse);
      await drag.moveBy(Offset(-bounds.width / 4, 0));
      await tester.pump();
      await drag.moveBy(Offset(-bounds.width / 4, 0));
      await drag.up();
      await tester.pump();
      expect(comp.frameAtTime(time: layer.getSpan().outPoint),
          lessThan(comp.frameAtTime(time: before.outPoint)));
      expect(layer.getSpan().startOffset, before.startOffset);
      expect(ui.selectedLayer.value, layer);
      expect(ui.selectedCutPlacements, isEmpty);
      project.undo();
      ui.model.refresh();
      await tester.pump();
      expect(layer.getSpan(), before);
    }
    project.undo();
    ui.model.refresh();
    await tester.pump();
    expect(text.getSpan(), beforeMove);
    project.redo();
    ui.model.refresh();
    await tester.pump();
    expect(text.getSpan(), moved);

    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    expect(ui.selectedComp, comp);
    expect(comp.getLayers(), containsAll([text, shape]));
    expect(layerKey(text), authoredKey);
    expect(text.getParent(), shape.internallayerId);
    expect(text.getText(), isNotNull);
    ui.returnToTimeline(host);
    expect(ui.playheadFrame.value, 18);
    expect(ui.cutClip.value?.clip, placed);
    final programmeClip = picture.getClips().single;
    expect(
      (programmeClip.id, programmeClip.source, programmeClip.startFrame,
       programmeClip.endFrame, programmeClip.sourceIn, programmeClip.sourceOut),
      (placement.id, placement.source, placement.startFrame,
       placement.endFrame, placement.sourceIn, placement.sourceOut),
    );

    final savedKey = scaleKey(text);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.runAsync(() async {
      final directory = await Directory.systemTemp.createTemp('lumit-revise');
      try {
        final path = '${directory.path}/Revise.lum';
        await project.save(path: path);
        await session.state.openProject(path, recover: false, ask: false);
        final opened = session.state.project!;
        expect(opened.internalid, isNot(project.internalid));
        final reopened = CompositionReference(
            internalproject: opened.internalid, internalid: comp.internalid);
        final layer = reopened.getLayers().singleWhere(
            (layer) => layer.internallayerId == text.internallayerId);
        expect(layer.getSpan(), moved);
        expect(scaleKey(layer), savedKey);
        expect(layer.getParent(), shape.internallayerId);
      } finally {
        await session.state.newProject(ask: false, blank: true);
        await directory.delete(recursive: true);
      }
    });
    await tester.pump(const Duration(milliseconds: 200));
    ui.previewProgress.stop();
  });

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
    final other = programme.addSequenceLayer();
    expect(programme.cutPlaceComp(target: other, comp: source, atFrame: 300),
        BridgeCutResult.done);
    final layer = programme.addPrecompLayer(comp: source);
    final zero = programme.timeOfFrame(frame: 0);
    layer.setSpan(
        span: BridgeSpan(
            inPoint: zero,
            outPoint: programme.timeOfFrame(frame: 120),
            startOffset: zero));
    final original = layer.getSpan();
    final dropped = other.getClips().single;
    Object timing(BridgeClip c) =>
        (c.id, c.source, c.startFrame, c.endFrame, c.sourceIn, c.sourceOut);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.setSelectedComp(programme);
    ui.model.refresh();
    final initialHistory = project.historyEntries();
    final projected = programme
        .getModel()
        .layers
        .firstWhere((row) => row.layer == layer)
        .cutInfo!
        .clips
        .single;
    expect(projected.source, dropped.source);
    expect(programme.cutClipToComposition(clip: projected.id), source);
    expect(
        programme.cutNestedFrame(
            layer: layer.internallayerId, clip: projected.id, frame: 48),
        48);
    expect(layer.getSourceItem(), isA<ItemReference_Composition>());
    ui.selectPlacedLayers([layer]);
    expect(ui.selectedCutPlacements, [projected.id]);
    for (final page in [
      WorkspacePreset.edit,
      WorkspacePreset.nodes,
      WorkspacePreset.audio,
      WorkspacePreset.cut
    ]) {
      ui.workspace.applyWorkspacePreset(page);
      expect(ui.cutClip.value?.clip, projected.id);
      expect(ui.model.byId(layer.internallayerId)?.info.kind,
          BridgeLayerKind.precomp);
      expect(
          ui.model
              .byId(layer.internallayerId, placement: true)
              ?.info
              .clips
              .single
              .id,
          projected.id);
    }
    expect(project.historyEntries().length, initialHistory.length);
    await tester.pumpWidget(hostPanel(
        child: const CutTimelinePanelFrb(), state: session.state, uiState: ui));
    await tester.pump();
    await tester.tap(find.byKey(ValueKey('ctl-name-${layer.internallayerId}')));
    await tester.pump();
    expect(ui.selectedLayer.value, layer);
    expect(ui.selectedCutPlacements, isEmpty);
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
    expect(layer.getSourceItem(), isA<ItemReference_Composition>());
    expect(ui.activeCutTimeSelection, isNull);
    await drag(72, 48, inset: -1);
    expect(layer.getSpan(), original);
    final head = layer.getClips().single;
    expect(head.source, source.internalid);
    await drag(0, 24, inset: 1);
    expect(layer.getSpan().inPoint, programme.timeOfFrame(frame: 24));
    expect(layer.getSpan().startOffset, zero);
    expect(layer.getSourceItem(), isA<ItemReference_Composition>());
    await drag(60, 48);
    expect(layer.getSpan().startOffset, programme.timeOfFrame(frame: 48));
    expect(layer.getSourceItem(), isA<ItemReference_Composition>());
    expect(layer.getClips().single.startFrame, 72);
    expect(layer.getSpan().outPoint, programme.timeOfFrame(frame: 168));
    final beforeStretch = layer.getSpan();
    final history = project.historyEntries().length;
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await drag(168, 96, inset: -1);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    expect(layer.getSpan().outPoint, programme.timeOfFrame(frame: 264));
    expect(layer.getSpan().inPoint, beforeStretch.inPoint);
    final stretched = layer.getClips().single;
    expect(stretched.retimed, isTrue);
    expect(layer.getSourceItem(), isA<ItemReference_Composition>());
    expect(layer.getRetimeProperty(), isA<BridgeScalar_Keyframed>());
    expect(stretched.id, projected.id);
    int sourceFrame(int frame) => programme.cutNestedFrame(
        layer: layer.internallayerId, clip: stretched.id, frame: frame);
    expect(sourceFrame(72), 24);
    expect(sourceFrame(168), 72);
    expect(timing(other.getClips().single), timing(dropped));
    expect(source.durationFrames(), 120);
    expect(programme.durationFrames(), 480);
    expect(project.historyEntries(), hasLength(history + 1));
    project.undo();
    expect(layer.getSpan(), beforeStretch);
    expect(layer.getClips().single.retimed, isFalse);
    ui.model.refresh();
    final current = layer.getClips().single;
    ui.selectTimelineClip(layer, current.id);
    enableClipRetime(tester.element(lane), retimeClips(ui));
    final line = layer.getClips().single.retime as BridgeScalar_Keyframed;
    expect(line.field0.map((k) => programme.frameAtTime(time: k.time)), [0,96]);
    expect(sourceFrame(72), 24);
    expect(sourceFrame(167), 119);
    project.undo();
    ui.model.refresh();
    expect(ui.model.placement(current.id.toString())!.clip.retimed, isFalse);
    await tester.pumpWidget(const SizedBox.shrink());
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(), state: session.state, uiState: ui));
    await tester.pumpAndSettle();
    reverseClips(tester.element(find.byType(TimelinePanelFrb)), retimeClips(ui));
    expect(sourceFrame(72), 119);
    expect(sourceFrame(96), 95);
    expect(sourceFrame(144), 47);
    project.undo();
    ui.model.refresh();
    expect(sourceFrame(144), 96);
    await tester.pumpWidget(const SizedBox.shrink());
    expect(programme.cutRazor(layers: [layer], atFrame: 96, linked: false),
        BridgeCutResult.done);
    final pieces = layer.getClips();
    expect(pieces, hasLength(2));
    expect(
        pieces.map((piece) => piece.source), everyElement(source.internalid));
    expect(
        programme.cutNestedFrame(
            layer: layer.internallayerId, clip: pieces.last.id, frame: 96),
        48);
    const move = BridgeCutMove(overlap: false, ripple: false, nudgeTicks: 0);
    expect(
        programme.cutMove(
            clips: [pieces.last.id],
            grabbed: pieces.last.id,
            byFrames: 100,
            target: other,
            linked: false,
            how: move),
        BridgeCutResult.done);
    final moved = other.getClips().firstWhere((c) => c.id == pieces.last.id);
    expect(moved.startFrame, 196);
    expect(
        programme.cutNestedFrame(
            layer: other.internallayerId, clip: moved.id, frame: 196),
        48);
    expect(programme.cutDelete(clips: [moved.id], ripple: true, linked: false),
        BridgeCutResult.done);
    expect(other.getClips().single.id, dropped.id);
    expect(other.getClips().single.startFrame,
        300 - (moved.endFrame - moved.startFrame));
    project.undo();
    expect(other.getClips().map(timing), contains(timing(moved)));
    expect(source.durationFrames(), 120);
  });
  test(
      'a saved precomposition and a Project placement split and reopen on the same source frame',
      () async {
    final directory = await Directory.systemTemp.createTemp('lumit-placement-');
    final path = '${directory.path}/programme.lum';
    ProjectReference? project;
    Future<ProjectReference> reopen(ProjectReference previous) async {
      await previous.save(path: path);
      previous.close();
      final opened = await LumitBridgeState.openProject(path: path);
      return (opened as BridgeOpened_Opened).project;
    }

    CompositionReference programmeOf(ProjectReference p) =>
        compositions(p.getItems())
            .firstWhere((c) => c.getSettings().name == 'Programme');
    try {
      project = LumitBridgeState.newProject();
      var comp = project.newComposition(name: 'Programme');
      final solid = comp.addSolidLayer();
      final start = comp.timeOfFrame(frame: 12);
      final end = comp.timeOfFrame(frame: 72);
      solid.setSpan(
          span: BridgeSpan(inPoint: start, outPoint: end, startOffset: start));
      solid.addEffect(name: 'blur');
      final original = comp.precompose(
          layerIds: [solid.internallayerId],
          name: 'Bumper',
          leaveAttributes: false,
          adjustDuration: true);
      final shared =
          (original.getSourceItem() as ItemReference_Composition).field0;
      final sharedId = shared.internalid;
      final dropped = comp.addSequenceLayer();
      expect(comp.cutPlaceComp(comp: shared, target: dropped, atFrame: 96),
          BridgeCutResult.done);
      final nativeId = original.internallayerId;
      final droppedId = dropped.internallayerId;
      BridgeLayerEntry rowFor(LayerReference row) =>
          comp.getModel().layers.firstWhere((entry) => entry.layer == row);
      final stable = rowFor(original).cutInfo!.clips.single.id;
      project = await reopen(project);
      comp = programmeOf(project);
      final native =
          comp.getLayers().firstWhere((r) => r.internallayerId == nativeId);
      final fromProject =
          comp.getLayers().firstWhere((r) => r.internallayerId == droppedId);
      expect(rowFor(native).cutInfo!.clips.single.id, stable);
      expect(project.isDirty(), isFalse);
      final history = project.historyEntries().length;
      expect(comp.cutRazor(layers: [native], atFrame: 32, linked: false),
          BridgeCutResult.done);
      expect(project.historyEntries(), hasLength(history + 1));
      project.undo();
      expect(native.getSourceItem(), isA<ItemReference_Composition>());
      expect(rowFor(native).cutInfo!.clips.single.id, stable);
      native.addClipEffect(clip: stable, name: 'blur');
      expect(native.getClipEffects(clip: stable, onCompClock: false),
          hasLength(1));
      expect(native.getEffects(), isEmpty);
      expect(
          fromProject.getClipEffects(
              clip: fromProject.getClips().single.id, onCompClock: false),
          isEmpty);
      project.undo();
      expect(native.getSourceItem(), isA<ItemReference_Composition>());
      native.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
      expect(comp.cutDelete(clips: [stable], ripple: true, linked: false),
          BridgeCutResult.locked);
      expect(native.getSourceItem(), isA<ItemReference_Composition>());
      native.setSwitch(switch_: BridgeLayerSwitch.locked, on_: false);
      expect(comp.cutRazor(layers: [native], atFrame: 32, linked: false),
          BridgeCutResult.done);
      expect(comp.cutRazor(layers: [fromProject], atFrame: 116, linked: false),
          BridgeCutResult.done);
      for (final (row, frame) in [(native, 32), (fromProject, 116)]) {
        final halves = row.getClips();
        expect(halves.map((c) => c.source), [sharedId, sharedId]);
        expect(
            comp.cutNestedFrame(
                layer: row.internallayerId, clip: halves.last.id, frame: frame),
            20);
      }
      final halves = fromProject.getClips();
      final parent = fromProject.getTransform();
      fromProject.setTransforms(clip: halves.last.id,
          props: const [BridgeTransformProp.scaleX, BridgeTransformProp.scaleY],
          values: const [BridgeScalar.static_(85), BridgeScalar.static_(85)]);
      final placement = fromProject.getClipEffects(
          clip: halves.last.id, onCompClock: true).single;
      expect(() => fromProject.removeEffect(effect: placement), throwsA(isA<BridgeError>()));
      expect(fromProject.getTransform(), parent);
      project = await reopen(project);
      comp = programmeOf(project);
      for (final row in comp.getLayers()) {
        expect(row.getClips().map((c) => c.source), [sharedId, sharedId]);
        if (row.internallayerId == droppedId) {
          final clips = row.getClips();
          expect(clips.first.placementTransform!.transform.scaleX, const BridgeScalar.static_(100));
          expect(clips.last.placementTransform!.transform.scaleX, const BridgeScalar.static_(85));
        }
        final child = comp.cutClipToComposition(clip: row.getClips().last.id)!;
        expect(child.getLayers().single.getEffects(), hasLength(1));
      }
    } finally {
      project?.close();
      await directory.delete(recursive: true);
    }
  });
}
