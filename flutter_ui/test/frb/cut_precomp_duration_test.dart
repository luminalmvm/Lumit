import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/graph_editor_frb.dart';
import 'package:lumit_flutter/panels/timeline_key_lane_frb.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';

import 'frb_test_support.dart';

Iterable<CompositionReference> compositions(List<ItemReference> items) sync* {
  for (final item in items) {
    if (item case ItemReference_Composition(:final field0)) yield field0;
    if (item case ItemReference_Folder(:final field0)) {
      yield* compositions(field0.getChildren());
    }
  }
}

void main() {
  setUpAll(initEngineForTests);
  test(
      'a cut keeps expression timing, language and underlying keys through save and reopen',
      () async {
    final directory = await Directory.systemTemp.createTemp('lumit-retime-');
    final path = '${directory.path}/ramp.lum';
    var project = LumitBridgeState.newProject();
    try {
      var comp = project.newComposition(name: 'Programme');
      final file = File('../web/src/assets/projects/stack.mp4').absolute;
      comp.addFootageLayer(
          footage: project.importFootage(path: file.path), asSequence: false);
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
      layer.setClipRetime(
          clip: right,
          value:
              BridgeScalar.expression('(${map.field0})', language, map.field2));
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
  testWidgets(
      'a Layers ramp stays editable on the programme clock after a Cut split and trim',
      (tester) async {
    final session = freshProject(),
        ui = session.uiState,
        project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final file = File('../web/src/assets/projects/stack.mp4').absolute;
    comp.addFootageLayer(
        footage: project.importFootage(path: file.path), asSequence: false);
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
        child: const CutTimelinePanelFrb(), state: session.state, uiState: ui));
    await tester.pump();
    final history = project.historyEntries().length;
    await tester.tap(find.byKey(const ValueKey('ctl-animation')));
    await tester.pump();
    expect(find.byType(GraphEditorFrb), findsOneWidget);
    expect(find.byType(KeyLane), findsOneWidget);
    expect(project.historyEntries().length, history);
    expect(
        tester
            .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
            .channels
            .single
            .keys
            .first
            .time,
        comp.timeOfFrame(frame: 12));
    await tester.tap(find.text('Add keyframe'));
    await tester.pump();
    final local =
        (layer.getClips().last.retime as BridgeScalar_Keyframed).field0;
    expect(local.any((k) => k.time == comp.timeOfFrame(frame: 18)), isTrue);
    expect(layer.getClips().first.retime, pieces.first.retime);
    expect(project.historyEntries().length, history + 1);
    project.undo();
    ui.model.refresh();
    expect(comp.cutMatchFrame(layer: layer, frame: 72)!.sourceTime, before[72]);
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
    await tester.tap(find.text('Add keyframe'));
    await tester.pump();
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
    final diamonds = find.byType(KeyLane);
    final keyAxis = tester.widget<KeyLane>(diamonds).axis;
    final bounds = tester.getRect(diamonds);
    final gesture = await tester.startGesture(
        Offset(bounds.left + keyAxis.xOf(72), bounds.center.dy),
        kind: PointerDeviceKind.mouse);
    await gesture.moveBy(Offset(keyAxis.perFrame * 6, 0));
    await tester.pump();
    await gesture.up();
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
    final lane = find.byKey(ValueKey('ctl-lane-${layer.internallayerId}'));
    CutTrackPainter painter() =>
        tester.widget<CustomPaint>(lane).painter! as CutTrackPainter;
    Future<void> command(String id) async {
      final rect = tester.getRect(lane);
      await tester.tapAt(
          Offset(rect.left + painter().axis.xOf(70), rect.center.dy),
          buttons: kSecondaryMouseButton);
      await tester.pumpAndSettle();
      final row = find.byKey(ValueKey(id));
      await tester.ensureVisible(row);
      await tester.tap(row);
      await tester.pumpAndSettle();
    }

    final afterKey = project.historyEntries().length;
    await command('ctl-mark-selected');
    expect(
        ui.activeCutTimeSelection, (comp: comp.internalid, start: 54, end: 90));
    final beforeZoom = painter().axis.perFrame;
    await command('ctl-zoom-selected');
    expect(painter().axis.perFrame, greaterThan(beforeZoom));
    expect(ui.playheadFrame.value, 72);
    expect(project.historyEntries().length, afterKey);
    ui.requestRevealInGraph('${layer.internallayerId}/transform/opacity');
    await tester.pump();
    await tester.pump();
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
    await tester.pumpWidget(const SizedBox.shrink());
  });
  testWidgets(
      'the Cut handles on authored text and shapes trim their original layers',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final host = project.newComposition(name: 'Programme');
    final picture = host.cutInsertGraphic(
        graphic: BridgeGraphic.rectangle, name: 'Rectangle', startFrame: 0);
    final comp = host.cutClipToComposition(clip: picture.clip)!;
    final shape = comp.getLayers().single;
    final text = comp.addTextLayer();
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.setSelectedComp(comp);
    for (final layer in [text, shape]) {
      final zero = comp.timeOfFrame(frame: 0);
      layer.setSpan(
          span: BridgeSpan(
              inPoint: zero,
              outPoint: comp.timeOfFrame(frame: 40),
              startOffset: zero));
    }
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(
        child: const CutTimelinePanelFrb(), state: session.state, uiState: ui));
    await tester.pump();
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
      expect(comp.frameAtTime(time: layer.getSpan().outPoint), lessThan(40));
      expect(layer.getSpan().startOffset, before.startOffset);
      expect(ui.selectedLayer.value, layer);
      expect(ui.selectedCutPlacements, isEmpty);
      project.undo();
      ui.model.refresh();
      await tester.pump();
      expect(layer.getSpan(), before);
    }
    expect(text.getText(), isNotNull);
    expect(comp.getLayers(), containsAll([text, shape]));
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
    expect(ui.activeCutTimeSelection, isNull);
    await drag(72, 48, inset: -1);
    expect(layer.getSpan(), original);
    final head = layer.getClips().single;
    expect(head.source, source.internalid);
    await drag(0, 24, inset: 1);
    expect(layer.getSpan().inPoint, programme.timeOfFrame(frame: 24));
    expect(layer.getSpan().startOffset, zero);
    await drag(60, 48);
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
      project = await reopen(project);
      comp = programmeOf(project);
      for (final row in comp.getLayers()) {
        expect(row.getClips().map((c) => c.source), [sharedId, sharedId]);
        final child = comp.cutClipToComposition(clip: row.getClips().last.id)!;
        expect(child.getLayers().single.getEffects(), hasLength(1));
      }
    } finally {
      project?.close();
      await directory.delete(recursive: true);
    }
  });
}
