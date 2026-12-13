import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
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

void main() {
  setUpAll(initEngineForTests);
  testWidgets('the Cut handles on authored text and shapes trim their original layers', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final host = project.newComposition(name: 'Programme');
    final picture = host.cutInsertGraphic(graphic: BridgeGraphic.rectangle, name: 'Rectangle', startFrame: 0);
    final comp = host.cutClipToComposition(clip: picture.clip)!;
    final shape = comp.getLayers().single;
    final text = comp.addTextLayer();
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.setSelectedComp(comp);
    for (final layer in [text, shape]) {
      final zero = comp.timeOfFrame(frame: 0);
      layer.setSpan(span: BridgeSpan(inPoint: zero, outPoint: comp.timeOfFrame(frame: 40), startOffset: zero));
    }
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(child: const CutTimelinePanelFrb(),
        state: session.state, uiState: ui));
    await tester.pump();
    for (final layer in [text, shape]) {
      final before = layer.getSpan();
      final bar = find.byKey(ValueKey('tl-bar-body-${layer.internallayerId}'));
      final bounds = tester.getRect(bar);
      final edge = Offset(bounds.right - 1, bounds.center.dy);
      final drag = await tester.startGesture(edge, kind: PointerDeviceKind.mouse);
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

    Iterable<CompositionReference> compositions(
        List<ItemReference> items) sync* {
      for (final item in items) {
        if (item case ItemReference_Composition(:final field0)) yield field0;
        if (item case ItemReference_Folder(:final field0)) {
          yield* compositions(field0.getChildren());
        }
      }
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
