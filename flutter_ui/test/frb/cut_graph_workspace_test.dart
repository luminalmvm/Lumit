import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/audio_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_insert.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeSpan;
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show clipFoldPrefix;
import 'package:lumit_flutter/state/dock.dart';

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  testWidgets(
      'a clip graph edits its placement with the programme in the Viewer',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    final first = comp.cutInsertGraphic(
        graphic: BridgeGraphic.title,
        name: 'Title',
        startFrame: 0,
        endFrame: 24);
    final second = comp.cutInsertGraphic(
        graphic: BridgeGraphic.title,
        name: 'Title',
        target: first.layer.internallayerId,
        startFrame: 24,
        endFrame: 60);
    final backdrop = comp.cutInsertGraphic(
        graphic: BridgeGraphic.rectangle,
        name: 'Box',
        target: first.layer.internallayerId,
        startFrame: 0,
        endFrame: 60);
    final span = second.layer.getSpan();
    second.layer.setSpan(
        span: BridgeSpan(
            inPoint: span.inPoint,
            outPoint: comp.timeOfFrame(frame: 80),
            startOffset: comp.timeOfFrame(frame: 4)));
    final graph = comp.cutAddNodeGraph(clip: second.clip, name: 'Title glow')!;
    ui.model.refresh();
    ui.playheadFrame.value = 32;
    ui.selectTimelineClip(second.layer, second.clip);
    final graphPicture = comp.addSequenceLayer();
    expect(comp.cutPlaceComp(target: graphPicture, comp: graph, atFrame: 90),
        BridgeCutResult.done);
    final placedGraph = graphPicture.getClips().single;
    expect(placedGraph.source, graph.internalid);
    expect(placedGraph.effects, isEmpty);
    expect(second.layer.getClips().firstWhere((c) => c.id == second.clip)
        .effects.single.nodeGraphComp, graph.internalid);
    final history = project.historyEntries().length;

    final panel = ValueNotifier<Widget>(const CutTimelinePanelFrb());
    await tester.pumpWidget(hostPanel(
        child: ValueListenableBuilder<Widget>(
            valueListenable: panel, builder: (context, panel, child) => panel),
        state: session.state,
        uiState: ui));
    Future<void> show(Widget next) async {
      panel.value = next;
      await tester.pump();
      await tester.pump();
    }

    await show(const CutTimelinePanelFrb());
    ui.focusTimelineLayers([second.clip], layer: second.layer);
    await tester.pump();
    expect(find.byKey(ValueKey('ctl-lane-${backdrop.layer.internallayerId}')),
        findsNothing);
    expect(find.byKey(ValueKey('ctl-lane-${second.layer.internallayerId}')),
        findsOneWidget);
    expect(ui.focusedTimelineLayers.value, {second.layer.internallayerId});
    ui.workspace.applyWorkspacePreset(WorkspacePreset.audio);
    await show(const EffectControlsPanelFrb());
    await tester.tap(find.text('Open graph'));
    await tester.pump();
    expect(ui.workspace.activePreset, WorkspacePreset.audio);
    expect(panelVisible(ui.split, Panel.graph), isTrue);
    expect(ui.clipGraph.value, graph);
    expect(ui.cutClip.value?.clip, second.clip);
    expect(graph.getNodeGraph().wiring.edges, hasLength(1));
    await show(const GraphPanelFrb());
    expect(ui.clipGraph.value, graph);
    expect(ui.nodeSubject, graph);
    expect(ui.nodeFrame(32), 28);
    ui.seekNodeFrame(27);
    expect(ui.playheadFrame.value, 31);
    ui.seekNodeFrame(28);
    expect(find.text('Title glow'), findsOneWidget,
        reason: tester
            .widgetList<Text>(find.byType(Text))
            .map((t) => t.data)
            .toString());
    expect(ui.selectedComp, comp);
    expect(ui.cutClip.value?.clip, second.clip);
    expect(ui.playheadFrame.value, 32);

    await tester.tap(find.text('Return to edit'));
    expect(ui.workspace.activePreset, WorkspacePreset.audio);
    expect(ui.clipGraph.value, isNull);
    expect(ui.selectedCutPlacements, [second.clip]);
    expect(ui.playheadFrame.value, 32);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.nodes);
    expect(ui.clipGraph.value, graph);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    await show(const AudioTimelinePanelFrb());
    await tester.tap(find.byKey(const ValueKey('timeline-show-all-layers')));
    await tester.pump();
    expect(ui.focusedTimelineLayers.value, isEmpty);
    await show(const CutTimelinePanelFrb());
    expect(ui.timelineClipIds.value, {second.clip.toString()});
    final source = comp.cutClipToComposition(clip: second.clip)!;
    ui.openTimelineSource(comp, second.layer, second.clip, source);
    expect(ui.playheadFrame.value, 4);
    ui.setSelectedComp(comp);
    expect(ui.playheadFrame.value, 32);
    expect(ui.cutClip.value?.clip, second.clip);
    expect(project.historyEntries().length, history);
    await tester.pumpWidget(const SizedBox.shrink());
    panel.dispose();
  });

  testWidgets('a clip transform commits once and stays addressable in Edit', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final title = comp.cutInsertGraphic(
        graphic: BridgeGraphic.title, name: 'Title', startFrame: 0, endFrame: 80);
    final history = project.historyEntries().length;
    final stack = title.layer.getClipEffects(
        clip: title.clip, onCompClock: true, includeTransform: true);
    expect(stack.single.getInfo().name, 'transform');
    final effectId = stack.single.id();
    expect(project.historyEntries().length, history);
    expect(title.layer.getClips().single.effects, isEmpty);
    stack.single.setValue(id: 'scale_x', value: const BridgeEffectValue.float(BridgeScalar.static_(125)));
    title.layer.setEffects(effects: stack);

    expect(project.historyEntries().length, history + 1);
    expect(title.layer.getClips().single.transformEffect, effectId);
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    ui.selectTimelineClip(title.layer, title.clip);
    final prefix = clipFoldPrefix(title.clip);
    ui.folds.timelineOpen.addAll([prefix, '$prefix/effects/$effectId']);
    await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(), state: session.state, uiState: ui));
    await tester.pumpAndSettle();
    expect(find.byKey(ValueKey('tl-fx-$effectId-scale_x')), findsOneWidget);
    expect(ui.cutClip.value?.clip, title.clip);
    project.undo();
    ui.model.refresh();
    await tester.pumpAndSettle();
    expect(title.layer.getClips().single.effects, isEmpty);
  });

  testWidgets('an adjustment moves, splits and opens its own graph', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final comp = session.state.project!.newComposition(name: 'Programme');
    final original = comp.addSequenceLayer();
    final target = comp.addSequenceLayer();
    final made = comp.cutInsertAdjustment(
        target: original.internallayerId, startFrame: 10, endFrame: 80);
    expect(made.layer, original);
    expect(original.getClips().single.sourceIsAdjustment, isTrue);
    original.addClipEffect(clip: made.clip, name: 'invert');
    expect(comp.cutMove(clips: [made.clip], grabbed: made.clip, byFrames: 0,
        target: target, linked: false,
        how: const BridgeCutMove(overlap: false, ripple: false, nudgeTicks: 0)),
        BridgeCutResult.done);
    expect(original.getClips(), isEmpty);
    expect(comp.cutTrim(clip: made.clip, startFrame: 15, endFrame: 70,
        linked: false, ripple: false, overlap: false), BridgeCutResult.done);
    expect(comp.cutRazor(layers: [target], atFrame: 45, linked: false), BridgeCutResult.done);
    final pieces = target.getClips();
    expect(pieces.map((c) => (c.startFrame, c.endFrame)), [(15, 45), (45, 70)]);
    expect(pieces.every((c) => c.sourceIsAdjustment && c.effects.single.name == 'invert'), isTrue);
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    await tester.pumpWidget(hostPanel(
        child: const CutTimelinePanelFrb(), state: session.state, uiState: ui));
    await tester.pumpAndSettle();
    final emptyLane = find.byKey(ValueKey('ctl-lane-${original.internallayerId}'));
    final painter = tester.widget<CustomPaint>(emptyLane).painter! as CutTrackPainter;
    final canvas = TestRecordingCanvas();
    painter.paint(canvas, tester.getSize(emptyLane));
    expect(canvas.invocations, isNot(contains(predicate<RecordedInvocation>(
        (record) => record.invocation.memberName == #drawRRect))));

    final right = pieces.last;
    final graph = comp.cutAddNodeGraph(clip: right.id, name: 'Adjustment')!;
    ui.model.refresh();
    await tester.pumpAndSettle();
    ui.playheadFrame.value = 50;
    ui.selectTimelineClip(target, right.id);
    ui.editClipGraph(target, right.id, graph);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.nodes);
    await tester.pumpWidget(hostPanel(
        child: const GraphPanelFrb(), state: session.state, uiState: ui));
    await tester.pumpAndSettle();
    expect(ui.selectedComp, comp);
    expect(ui.playheadFrame.value, 50);
    expect(ui.cutClip.value?.clip, right.id);
    expect(ui.nodeSubject, graph);
    expect(graph.getNodeGraph().nodes.map((node) => node.label),
        contains('Picture below'));
  });

  testWidgets('a generated solid occupies a gap on the selected Video track', (tester) async {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final track = comp.addSequenceLayer();
    final title = comp.cutInsertGraphic(
        graphic: BridgeGraphic.title, name: 'Title',
        target: track.internallayerId, startFrame: 0, endFrame: 20);
    final history = project.historyEntries().length;

    final solid = comp.cutInsertSolid(
        definition: const BridgeSolidDef(name: 'Slate', width: 1920, height: 1080,
            colour: BridgeColourRgba(r: 0.1, g: 0.2, b: 0.3, a: 1)),
        target: track.internallayerId, startFrame: 20, endFrame: 50);

    expect(solid.layer, track);
    expect(comp.getLayers(), [track]);
    final clips = track.getClips();
    expect(clips.map((clip) => clip.id), [title.clip, solid.clip]);
    expect(clips.last.sourceIsSolid, isTrue);
    expect(clips.last.sourceName, 'Slate');
    expect((clips.last.startFrame, clips.last.endFrame), (20, 50));
    expect(project.historyEntries().length, history + 1);
    project.undo();
    expect(track.getClips().single.id, title.clip);
  });

  testWidgets('inserting graphics keeps the marked time and placement on each page', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final comp = session.state.project!.newComposition(name: 'Programme');
    ui.setSelectedComp(comp);
    ui.cutTimeSelection.value = (comp: comp.internalid, start: 5, end: 29);
    for (final kind in BridgeGraphic.values) {
      final sources = <String>{};
      for (final page in [WorkspacePreset.edit, WorkspacePreset.audio, WorkspacePreset.cut]) {
        ui.workspace.applyWorkspacePreset(page);
        await insertCutGraphic(session.state, ui, comp, 0, null, kind);
        final pick = ui.cutClip.value!;
        final clip = pick.layer.getClips().firstWhere((c) => c.id == pick.clip);
        expect((clip.startFrame, clip.endFrame), (5, 29));
        sources.add(clip.source.toString());
        ui.workspace.applyWorkspacePreset(WorkspacePreset.effects);
        expect(ui.selectedCutPlacements, [pick.clip]);
        ui.setSelection([pick.layer]);
        expect(ui.selectedCutPlacements, isEmpty);
      }
      expect(sources, hasLength(1));
    }
  });

}
