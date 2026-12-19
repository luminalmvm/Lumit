import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/artwork_target.dart' show selectedViewerClip;
import 'package:lumit_flutter/panels/clip_artwork_controls.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/panels/graph_samples.dart';
import 'package:lumit_flutter/panels/graph_editor_frb.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/properties_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_insert.dart';
import 'package:lumit_flutter/panels/text_animation_presets.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart' show GizmoHandle, ViewerGizmoLayer;
import 'package:lumit_flutter/panels/viewer_menus.dart' show ViewerMenuHost;
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_puppet.dart';
import 'package:lumit_flutter/panels/viewer_shapes.dart' show shapeMask;
import 'package:lumit_flutter/panels/viewer_type.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/comp_graph.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/lib.dart' show F64Array4;
import 'package:lumit_flutter/src/rust/api/cut/place/graphics.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart'
    show
        BridgeBrushShape,
        BridgeLayerSwitch,
        BridgePaintMode,
        BridgePuppet,
        BridgePuppetPin,
        BridgePuppetPinKind,
        BridgeSpan,
        BridgeStroke,
        BridgeStrokePoint,
        BridgeTransformProp,
        BridgeVertex;
import 'package:lumit_flutter/src/rust/api/project.dart' show compsInFile;
import 'package:lumit_flutter/src/rust/api/shape.dart' show BridgeShapeEntryKind_Item;
import 'package:lumit_flutter/src/rust/api/solid.dart' show SolidReference;
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show newLayerFrb;
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show clipFoldPrefix;
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/drag_payloads.dart';
import 'package:lumit_flutter/theme/theme.dart' show ThemeShape;
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/state/workspace.dart' show noViewerOverlays;
import 'package:lumit_flutter/widgets/controls.dart' show BareLazyDropdown, DragValueField;
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

BridgeGraphicPlacement _place(CompositionReference comp, BridgeArtwork artwork,
    {required int startFrame, required int endFrame, UuidValue? target}) {
  final made = comp.createArtwork(
    artwork: artwork,
    span: BridgeArtworkSpan(target: target, startFrame: startFrame, endFrame: endFrame),
  );
  return BridgeGraphicPlacement(layer: made.row, clip: made.clip!);
}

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
    final first = _place(comp, const BridgeArtwork.title(name: 'Title'),
        startFrame: 0,
        endFrame: 24);
    final second = _place(comp, const BridgeArtwork.title(name: 'Title'),
        target: first.layer.internallayerId,
        startFrame: 24,
        endFrame: 60);
    final backdrop = _place(comp, const BridgeArtwork.rectangle(name: 'Box'),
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
    await show(const CutTimelinePanelFrb(audio: true));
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

    final wiring = graph.getNodeGraph().wiring;
    final plate = BridgeInputNode(
        id: UuidValue.fromString(const Uuid().v4()),
        input: BridgeGraphInput(
            id: 'plate',
            label: 'Plate',
            kind: BridgeInputKind.picture,
            default_: F64Array4(Float64List(4)),
            min: 0,
            max: 1,
            unit: BridgeUnit.raw));
    graph.setNodeGraph(
        instances: graph.getNodeGraphInstances(),
        wiring: BridgeCompWiring(
            reads: wiring.reads,
            inputs: [...wiring.inputs, plate],
            output: wiring.output,
            edges: wiring.edges,
            layout: wiring.layout,
            exposed: wiring.exposed,
            groups: wiring.groups));
    ui.model.refresh();
    await show(const EffectControlsPanelFrb());
    BridgeEffectInstanceInfo applied() => second.layer.getClips()
        .firstWhere((c) => c.id == second.clip).effects.single;
    final picker = find.byKey(ValueKey('fx-layer-${applied().id}-plate'));
    final choice = tester.widget<BareLazyDropdown<UuidValue?>>(find.descendant(
        of: picker, matching: find.byType(BareLazyDropdown<UuidValue?>)));
    expect(choice.options().any((o) => o.$1 == backdrop.clip), isTrue);
    choice.onChanged(backdrop.clip);
    await tester.pump();
    expect(applied().values.firstWhere((v) => v.id == 'plate').value,
        BridgeEffectValue.layer(backdrop.clip));
    await tester.pumpWidget(const SizedBox.shrink());
    panel.dispose();
  });

  for (final shape in [ThemeShape.studio, ThemeShape.lantern]) {
    testWidgets('a Project graph lands on the addressed clip, layer or effect slot in $shape',
        (tester) async {
      final session = freshProject();
      final ui = session.uiState;
      final project = session.state.project!;
      final comp = project.newComposition(name: 'Scene');
      final graph = project.newNodeGraph(name: 'Tint');
      final path = File('../web/src/assets/projects/stack.mp4').absolute.path;
      comp.addFootageLayer(footage: project.importFootage(path: path));
      final layer = comp.getLayers().single;
      layer.cutClipAt(frame: 48);
      ui.setSelectedComp(comp);
      ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
      ui.model.refresh();
      Future<void> show(Widget panel) async {
        await tester.pumpWidget(hostPanel(
          shape: shape, state: session.state, uiState: ui,
          child: Column(children: [
            Draggable<CompDragData>(
              data: NodeGraphDragData(graph, 'Tint'),
              dragAnchorStrategy: pointerDragAnchorStrategy,
              hitTestBehavior: HitTestBehavior.opaque,
              feedback: const SizedBox(width: 8, height: 8),
              child: const SizedBox(key: ValueKey('source'), width: 60, height: 20),
            ),
            Expanded(child: panel),
          ]),
        ));
        await tester.pumpAndSettle();
      }

      Future<void> drop(Offset position) async {
        final start = tester.getCenter(find.byKey(const ValueKey('source')));
        await tester.dragFrom(start, position - start);
        await tester.pumpAndSettle();
      }

      await show(const CutTimelinePanelFrb());
      final lane = find.byKey(ValueKey('ctl-lane-${layer.internallayerId}'));
      final rect = tester.getRect(lane);
      final painter = tester.widget<CustomPaint>(lane).painter! as CutTrackPainter;
      await drop(Offset(rect.left + painter.axis.xOf(24), rect.center.dy));
      expect(layer.getClips().first.effects.single.nodeGraphComp, graph.internalid);
      expect(layer.getClips().last.effects, isEmpty);
      expect(layer.getEffects(), isEmpty);
      await drop(Offset(rect.left - 60, rect.center.dy));
      expect(layer.getEffects().single.getInfo().nodeGraphComp, graph.internalid);
      expect(layer.getClips().first.effects, hasLength(1));
      expect(comp.getLayers(), hasLength(1));
      final clip = layer.getClips().last.id;
      layer.addClipEffect(clip: clip, name: 'blur');
      ui.model.refresh();
      ui.selectTimelineClip(layer, clip);
      await tester.pumpWidget(const SizedBox.shrink());
      await show(const EffectControlsPanelFrb());
      final card = find.byWidgetPredicate((w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('fx-card-clip-'));
      expect(card, findsOneWidget, reason: tester.widgetList<Text>(find.byType(Text))
          .map((t) => t.data).toString());
      await drop(tester.getTopLeft(card.first) + const Offset(45, 10));
      expect(layer.getClips().last.effects.map((f) => f.name), ['node_graph', 'blur']);
      project.undo();
      expect(layer.getClips().last.effects.single.name, 'blur');
      await tester.pumpWidget(const SizedBox.shrink());
      ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
      ui.model.refresh();
      await show(const TimelinePanelFrb());
      final name = find.descendant(
        of: find.byKey(ValueKey('tl-name-${layer.internallayerId}')),
        matching: find.text(layer.getName()),
      );
      final strip = find.byKey(ValueKey('seq-clip-$clip'));
      if (strip.evaluate().isEmpty) {
        await tester.tap(name);
        await tester.pump(const Duration(milliseconds: 60));
        await tester.tap(name);
        await tester.pumpAndSettle();
      }
      await drop(tester.getRect(strip).centerLeft + const Offset(12, 0));
      expect(layer.getClips().last.effects.map((f) => f.name), ['blur', 'node_graph']);
      expect(layer.getEffects(), hasLength(1));
      expect(comp.getLayers(), hasLength(1));
    });
  }

  testWidgets('a clip transform commits once and stays addressable in Edit', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final title = _place(comp, const BridgeArtwork.title(name: 'Title'),
        startFrame: 0, endFrame: 80);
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
    final authored = comp.artworkLayer(layer: original.internallayerId, clip: made.clip)!;
    expect(original.getClips().single.artworkLabel, authored.getInfo().label);
    authored.addMask(mask: shapeMask(name: 'Coverage', closed: true, vertices: [
      for (final (x, y) in [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (0.0, 200.0)])
        BridgeVertex(x: x, y: y, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
    ]));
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
    expect(comp.artworkLayer(layer: target.internallayerId, clip: right.id), authored);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(hostPanel(
        child: const PropertiesPanelFrb(), state: session.state, uiState: ui));
    await tester.pumpAndSettle();
    ui.playheadFrame.value = 50;
    ui.selectTimelineClip(target, right.id);
    await tester.pumpAndSettle();
    expect(ui.artworkTargets.read(comp, ui.model, (layer: target, clip: right.id))?.layer, authored);
    expect(selectedViewerClip(ui)?.clip, right.id);
    expect(find.byType(ClipArtworkControls), findsOneWidget);
    final sections = tester.widget<LayerPropertySections>(find.byType(LayerPropertySections));
    final bound = sections.artwork!;
    expect(bound.target.clip, right.id);
    final mask = bound.info.masks.single;
    final invert = find.byKey(ValueKey('tl-mask-invert-${mask.id}'));
    await tester.ensureVisible(invert);
    await tester.tap(invert);
    await tester.pumpAndSettle();
    final left = comp.artworkLayer(layer: target.internallayerId, clip: pieces.first.id)!;
    final edited = comp.artworkLayer(layer: target.internallayerId, clip: right.id)!;
    expect(left.getMasks().single.inverted, isFalse);
    expect(edited.getMasks().single.inverted, isTrue);

    await tester.pumpWidget(const SizedBox.shrink());
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    final adjustmentPrefix = clipFoldPrefix(right.id);
    ui.folds.timelineOpen.addAll([
      adjustmentPrefix,
      '$adjustmentPrefix/artwork/masks',
    ]);
    await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(), state: session.state, uiState: ui));
    await tester.pumpAndSettle();
    final editedMask = edited.getMasks().single;
    final editInvert = find.byKey(ValueKey('tl-mask-invert-${editedMask.id}'));
    await tester.ensureVisible(editInvert);
    await tester.tap(editInvert);
    await tester.pumpAndSettle();
    expect(edited.getMasks().single.inverted, isFalse);
    expect(left.getMasks().single.inverted, isFalse);

    final graph = comp.cutAddNodeGraph(clip: right.id, name: 'Adjustment')!;
    ui.model.refresh();
    await tester.pumpAndSettle();
    ui.playheadFrame.value = 50;
    ui.selectTimelineClip(target, right.id);
    ui.editClipGraph(target, right.id, graph);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.nodes);
    await tester.pumpWidget(const SizedBox.shrink());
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
    final title = _place(comp, const BridgeArtwork.title(name: 'Title'),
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
    expect(clips.last.solid, isNotNull);
    expect(clips.last.sourceName, 'Slate');
    expect((clips.last.startFrame, clips.last.endFrame), (20, 50));
    expect(project.historyEntries().length, history + 1);
    final asset = SolidReference(internalproject: comp.internalproject,
        internalid: clips.last.source);
    final ui = session.uiState;
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.model.refresh();
    ui.selectTimelineClip(track, solid.clip);
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const PropertiesPanelFrb()));
    await tester.pumpAndSettle();
    tester.widget<DragValueField>(find.byKey(const ValueKey('src-solid-width')))
        .onChanged(1280);
    await tester.pumpAndSettle();
    expect(asset.getDefinition().width, 1280);
    final oldLayer = track.getTransform();
    final field = find.byKey(const ValueKey('tf-scaleX'));
    await tester.ensureVisible(field);
    tester.widget<DragValueField>(field).onChanged(123);
    await tester.pumpAndSettle();
    final transform = track.getClipEffects(clip: solid.clip, onCompClock: true).single;
    expect(transform.getValue(id: 'scale_x'),
        const BridgeEffectValue.float(BridgeScalar.static_(123)));
    expect(track.getTransform(), oldLayer);
    expect(track.getClipEffects(clip: title.clip, onCompClock: false), isEmpty);
    project.undo();
    project.undo();
    expect(asset.getDefinition().width, 1920);
    project.undo();
    expect(track.getClips().single.id, title.clip);
  });

  testWidgets('inserting graphics keeps the marked time and placement on each page', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final comp = session.state.project!.newComposition(name: 'Programme');
    ui.setSelectedComp(comp);
    ui.cutTimeSelection.value = (comp: comp.internalid, start: 5, end: 29);
    for (final kind in const [BridgeArtwork.title(name: 'Title'), BridgeArtwork.rectangle(name: 'Box')]) {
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
      expect(sources, hasLength(3));
    }
    const menuAnchor = ValueKey('new-layer-anchor');
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const SizedBox(key: menuAnchor)));
    final context = tester.element(find.byKey(menuAnchor));
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    await newLayerFrb(context, ui, comp, 'layer.new.text');
    await tester.pumpAndSettle();
    final layer = ui.selectedLayer.value!;
    final text = layer.getText()!;
    expect(layer.getClips(), isEmpty);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    await newLayerFrb(context, ui, comp, 'layer.new.text');
    await tester.pumpAndSettle();
    final pick = ui.cutClip.value!;
    final clipText = comp.artworkLayer(
        layer: pick.layer.internallayerId, clip: pick.clip)!.getText()!;
    expect((clipText.text, clipText.size, clipText.fill, clipText.paragraph),
        (text.text, text.size, text.fill, text.paragraph));
    expect((clipText.style.family, clipText.style.face, clipText.style.kerning),
        (text.style.family, text.style.face, text.style.kerning));
  });

  testWidgets('the Cut viewer edits the existing title when clicking its words',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.tools.select(ToolMode.typeHorizontal);
    ui.cutTimeSelection.value = (comp: comp.internalid, start: 5, end: 29);
    ui.playheadFrame.value = 6;
    final size = comp.getSize();
    final canvas = Size(size.width.toDouble(), size.height.toDouble());
    final scale = 480 / canvas.width;
    await tester.pumpWidget(hostPanel(
      state: session.state,
      uiState: ui,
      child: ListenableBuilder(
        listenable: Listenable.merge([ui.tools, ui.workspace]),
        builder: (_, __) => ViewerStage(
            comp: comp,
            viewId: ui.views.active?.engineId ?? 0,
            uiState: ui,
            fitted: Offset.zero & canvas * scale,
            showPicture: false,
            grid: false,
            overlays: noViewerOverlays,
            pictureKey: GlobalKey(),
            snapshot: null,
            snapshotArea: null,
            wireframes: true,
            channel: ViewerChannel.rgb,
            compSize: size,
            footage: const [],
            onPan: (_) {},
            onChanged: ui.model.refresh,
            onZoomAt: (_, {required out}) {},
            onZoomBox: (_, {required out}) {},
            menus: ViewerMenuHost()),
      ),
    ));
    final view = find.byType(ViewerTypeLayer);
    final before = project.historyEntries().length;
    await tester.tapAt(tester.getTopLeft(view) + const Offset(80, 80));
    await tester.pump();
    await tester.enterText(find.byType(EditableText), 'Native words');
    expect(comp.getLayers(), isEmpty);
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    final picked = ui.cutClip.value!;
    final clip = picked.layer.getClips().single;
    expect((clip.startFrame, clip.endFrame), (5, 29));
    expect(comp.artworkLayer(layer: picked.layer.internallayerId, clip: clip.id)!
        .getText()!.text, 'Native words');
    expect(project.historyEntries().length, before + 1);
    await tester.pump();
    expect(tester.widget<ViewerTypeLayer>(view).artwork, isNotNull);
    final title = comp.artworkLayer(layer: picked.layer.internallayerId, clip: clip.id)!;
    final source = CompositionReference(
        internalproject: title.internalprojectId, internalid: title.internalcompId);
    expect(addTextPreset(title, TextAnimationPreset.fadeByLetter, source, 0), isTrue);
    ui.model.refresh();
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('viewer-range-0-0-offset')), findsOneWidget);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    await tester.pumpAndSettle();
    expect(tester.widget<ViewerTypeLayer>(view).artwork?.scope.target, picked);
    expect(find.byKey(const ValueKey('viewer-range-0-0-offset')), findsOneWidget);
    project.undo();
    ui.model.refresh();
    ui.tools.select(ToolMode.select);
    await tester.pump();
    final gizmo = tester.widget<ViewerGizmoLayer>(find.byType(ViewerGizmoLayer));
    final box = gizmo.boxes.singleWhere((box) => box.placement != null);
    expect(box.layer, comp.artworkLayer(layer: picked.layer.internallayerId, clip: clip.id));
    expect(box.scalable, isTrue);
    final oldLayer = box.layer.getTransform();
    final oldTrack = picked.layer.getTransform();
    await tester.dragFrom(
        tester.getTopLeft(find.byType(ViewerGizmoLayer)) +
            box.handleAt(GizmoHandle.bottomRight),
        const Offset(45, 28));
    await tester.pumpAndSettle();
    expect(box.layer.getTransform().scaleX, isNot(oldLayer.scaleX));
    expect(picked.layer.getTransform(), oldTrack);
    expect(ui.cutClip.value, picked);
    project.undo();
    ui.model.refresh();
    ui.tools.select(ToolMode.brush);
    await tester.pumpAndSettle();
    await tester.tapAt(tester.getTopLeft(view) + const Offset(85, 75));
    await tester.pumpAndSettle();
    expect(box.layer.getPaint(), hasLength(1));
    expect(picked.layer.getPaint(), isEmpty);
    project.undo();
    ui.model.refresh();
    ui.tools.select(ToolMode.typeHorizontal);
    await tester.pump();
    await tester.tapAt(tester.getTopLeft(view) + const Offset(85, 75));
    await tester.pump();
    expect(tester.widget<EditableText>(find.byType(EditableText)).controller.text,
        'Native words');
    await tester.enterText(find.byType(EditableText), 'Edited in Edit');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(comp.getLayers(), [picked.layer]);
    expect(picked.layer.getClips().single.id, clip.id);
    expect(comp.artworkLayer(layer: picked.layer.internallayerId, clip: clip.id)!
        .getText()!.text, 'Edited in Edit');
    project.undo();
    expect(comp.artworkLayer(layer: picked.layer.internallayerId, clip: clip.id)!
        .getText()!.text, 'Native words');
    project.undo();
    expect(comp.getLayers(), isEmpty);
    ui.model.refresh();
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    final existing = comp.addSequenceLayer();
    ui.model.refresh();
    ui.setSelection([existing]);
    await tester.pump();
    await tester.tapAt(tester.getTopLeft(view) + const Offset(80, 80));
    await tester.pump();
    await tester.enterText(find.byType(EditableText), 'Compositing words');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(existing.getClips(), isEmpty);
    expect(comp.getLayers().where((layer) => layer != existing).single.getText()!.text,
        'Compositing words');
  });

  test('a split title keeps its other half through edits and reopening', () async {
    final project = LumitBridgeState.newProject();
    final directory = await Directory.systemTemp.createTemp('lumit-artwork');
    var closed = false;
    try {
      final comp = project.newComposition(name: 'Programme');
      final made = comp.createArtwork(artwork: const BridgeArtwork.title(name: 'Before'),
          span: const BridgeArtworkSpan(startFrame: 5, endFrame: 40));
      final row = made.row.internallayerId;
      expect(comp.cutRazor(layers: [made.row], atFrame: 25, linked: false), BridgeCutResult.done);
      final halves = made.row.getClips();
      final first = halves.first.id;
      final latter = halves.last;
      expect(latter.startFrame, 25);
      expect(comp.artworkLayer(layer: row, clip: latter.id), made.content);
      project.beginUndoGroup();
      try {
        final content = comp.editArtworkLayer(layer: row, clip: latter.id)!;
        expect(content, isNot(made.content));
        content.setText(document: content.getText()!.copyWith(text: 'After'));
      } finally {
        project.endUndoGroup();
      }
      expect(comp.artworkLayer(layer: row, clip: first)!.getText()!.text, 'Before');
      expect(comp.artworkLayer(layer: row, clip: latter.id)!.getText()!.text, 'After');
      project.undo();
      expect(comp.artworkLayer(layer: row, clip: latter.id), made.content);
      expect(made.content.getText()!.text, 'Before');
      expect(made.row.getClips().map((clip) => (clip.startFrame, clip.endFrame)),
          [(5, 25), (25, 40)]);
      project.redo();
      final path = '${directory.path}/Artwork.lum';
      await project.save(path: path);
      expect((await compsInFile(path: path))!.map((comp) => comp.name), ['Programme']);
      project.close();
      closed = true;
      final opened = (await LumitBridgeState.openProject(path: path) as BridgeOpened_Opened).project;
      try {
        final host = CompositionReference(internalproject: opened.internalid,
            internalid: comp.internalid);
        expect(host.artworkLayer(layer: row, clip: first)!.getText()!.text, 'Before');
        expect(host.artworkLayer(layer: row, clip: latter.id)!.getText()!.text, 'After');
      } finally {
        opened.close();
      }
    } finally {
      if (!closed) project.close();
      await directory.delete(recursive: true);
    }
  });

  testWidgets('Cut reuses the native title controls with clip-local keys',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    ui.workspace.interface.transformInEffectControls = true;
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    final title = comp.createArtwork(artwork: const BridgeArtwork.title(name: 'Before'),
        span: const BridgeArtworkSpan(startFrame: 12, endFrame: 80));
    comp.cutRazor(layers: [title.row], atFrame: 40, linked: false);
    final halves = title.row.getClips();
    final left = halves.first.id;
    final right = halves.last.id;
    final row = title.row.internallayerId;
    final titleColour = title.content.getInfo().label;
    expect(halves.map((clip) => clip.artworkLabel), everyElement(titleColour));
    title.row.setClipLabel(clip: right, label: (titleColour + 1) % 16);
    final recoloured = title.row.getClips().last;
    expect(recoloured.label, isNot(titleColour));
    expect(recoloured.artworkLabel, titleColour);
    title.row.setClipLabel(clip: right, label: null);
    ui.model.refresh();
    ui.playheadFrame.value = 48;
    ui.selectTimelineClip(title.row, right);
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const EffectControlsPanelFrb()));
    await tester.pump();
    final words = find.descendant(
        of: find.byKey(const ValueKey('src-text')), matching: find.byType(EditableText));
    await tester.enterText(words, 'After');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    await tester.pump();
    expect(comp.artworkLayer(layer: row, clip: left)!.getText()!.text, 'Before');
    final edited = comp.artworkLayer(layer: row, clip: right)!;
    expect(edited.getText()!.text, 'After');
    expect(ui.selectedComp, comp);
    expect(find.byKey(const ValueKey('text-size')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('kf-stopwatch-artwork-src-text')));
    await tester.pump();
    final clock = CompositionReference(internalproject: edited.internalprojectId,
        internalid: edited.internalcompId);
    final keys = edited.getText()!.keys!.index as BridgeScalar_Keyframed;
    expect(keys.field0.single.time, clock.timeOfFrame(frame: 36));
    expect(title.content.getText()!.keys, isNull);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const PropertiesPanelFrb()));
    await tester.pumpAndSettle();
    final shared = tester.widget<LayerPropertySections>(find.byType(LayerPropertySections));
    expect(shared.artwork?.layer, edited);
    expect(find.byKey(const ValueKey('text-size')), findsOneWidget);
    final prefix = clipFoldPrefix(left);
    ui.folds.timelineOpen.add(prefix);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const CutTimelinePanelFrb()));
    await tester.pumpAndSettle();
    final inlineTransform = find.descendant(
        of: find.byKey(ValueKey('tl-keys-prop-$prefix/artwork/transform')),
        matching: find.text('Transform'));
    expect(inlineTransform, findsOneWidget);
    expect(find.text('Transform'), findsOneWidget);
    final inlineSource = find.descendant(
        of: find.byKey(ValueKey('tl-keys-prop-$prefix/artwork/text')),
        matching: find.text('Source'));
    await tester.ensureVisible(inlineSource);
    await tester.tap(inlineSource);
    await tester.pumpAndSettle();
    final inlineWords = find.descendant(
        of: find.byKey(const ValueKey('tl-text-words')), matching: find.byType(EditableText));
    await tester.ensureVisible(inlineWords);
    await tester.enterText(inlineWords, 'First half');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(ui.cutClip.value?.clip, left);
    expect(comp.artworkLayer(layer: row, clip: left)!.getText()!.text, 'First half');
    expect(comp.artworkLayer(layer: row, clip: right)!.getText()!.text, 'After');
    final leftLayer = comp.artworkLayer(layer: row, clip: left)!;
    final addAnimator = find.byKey(ValueKey('tl-text-animate-${leftLayer.internallayerId}/animators'));
    await tester.ensureVisible(addAnimator);
    await tester.tap(addAnimator);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('text-animate-preset-typeOn')));
    await tester.pumpAndSettle();
    expect(leftLayer.getText()!.animators, hasLength(1));
    expect(edited.getText()!.animators, isEmpty);
    final scalePath = '${leftLayer.internallayerId}/transform';
    await tester.tap(find.byKey(ValueKey('tl-twirl-$scalePath')));
    await tester.pumpAndSettle();
    ui.scrubTo(20);
    final scaleKey = find.byKey(const ValueKey('kf-stopwatch-tl-tf-scaleX'));
    await tester.ensureVisible(scaleKey);
    await tester.tap(scaleKey);
    await tester.pumpAndSettle();
    final property = '$prefix/artwork/transform/scaleX';
    expect(ui.selectedProperties.value, [property]);
    final original = leftLayer.getTransform().scaleX as BridgeScalar_Keyframed;
    expect(original.field0.single.time, clock.timeOfFrame(frame: 8));

    ui.requestRevealInGraph(property);
    await tester.pumpAndSettle();
    final channel = tester
        .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
        .channels
        .singleWhere((curve) => curve.path == property);
    expect(channel.keys.single.time, comp.timeOfFrame(frame: 20));
    final otherHalf = edited.getTransform();
    commitChannelEdits({
      channel: BridgeScalar.keyframed([
        BridgeKeyframe(
          time: comp.timeOfFrame(frame: 22),
          value: 130,
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear(),
        ),
      ]),
    });
    final key = (leftLayer.getTransform().scaleX as BridgeScalar_Keyframed)
        .field0.single;
    expect(key.time, clock.timeOfFrame(frame: 10));
    expect(key.value, 130);
    expect(edited.getTransform(), otherHalf);
    project.undo();
    expect(leftLayer.getTransform().scaleX, original);

    await tester.pumpWidget(const SizedBox.shrink());
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const TimelinePanelFrb()));
    await tester.pumpAndSettle();
    expect(find.byKey(ValueKey('seq-clip-$left')), findsOneWidget);
    final titleWords = find.descendant(
        of: find.byKey(ValueKey('tl-keys-prop-$prefix/artwork/text/words')),
        matching: find.byType(EditableText));
    expect(tester.widget<EditableText>(titleWords).controller.text, 'First half');
    expect(find.byKey(ValueKey('tl-keys-$property')), findsOneWidget);
    ui.requestRevealInGraph(property);
    await tester.pumpAndSettle();
    final editChannel = tester
        .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
        .channels
        .singleWhere((curve) => curve.path == property);
    expect(editChannel.keys.single.time, comp.timeOfFrame(frame: 20));
    expect(ui.cutClip.value?.clip, left);

    BridgeKeyframe point(int at, int source) {
      final time = clock.timeOfFrame(frame: source);
      return BridgeKeyframe(
        time: comp.timeOfFrame(frame: at), value: time.num / time.den,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear());
    }

    expect(
        ui.writeClipCurves([
          BridgeClipCurve(
              clip: left,
              value: BridgeScalar.keyframed([
                point(0, 0),
                point(8, 16),
                point(20, 16),
                point(28, 0),
              ])),
        ]),
        isTrue);
    ui.model.refresh();
    await tester.pumpAndSettle();
    final repeated = tester
        .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
        .channels
        .singleWhere((curve) => curve.path == property);
    expect(repeated.keys.map((k) => comp.frameAtTime(time: k.time)), [16, 36]);
    final placement = repeated.artwork!.target;
    expect(placement.programmeFrame(8, 34), 36);
    expect(placement.programmeFrame(8, 19), 16);
    expect(placement.programmeFrame(16, 26), 26);
    expect(placement.sourceFrame(36), 8);
    commitChannelEdits({
      repeated: BridgeScalar.keyframed([
        repeated.keys.first,
        BridgeKeyframe(
            time: comp.timeOfFrame(frame: 35),
            value: 123,
            interpIn: const BridgeSideInterp.bezier(
                BridgeBezierSide(speed: 12, influence: 0.4)),
            interpOut: const BridgeSideInterp.bezier(
                BridgeBezierSide(speed: -4, influence: 0.25))),
      ])
    });
    final updated = (leftLayer.getTransform().scaleX as BridgeScalar_Keyframed)
        .field0
        .single;
    expect(updated.time, clock.timeOfFrame(frame: 10));
    expect((updated.interpIn as BridgeSideInterp_Bezier).field0.speed,
        closeTo(2, 1e-8));
    expect((updated.interpOut as BridgeSideInterp_Bezier).field0.speed,
        closeTo(-6, 1e-8));
    expect((updated.interpOut as BridgeSideInterp_Bezier).field0.influence, .4);
    expect(updated.value, 123);
    expect(edited.getTransform(), otherHalf);
    project.undo();
    expect(leftLayer.getTransform().scaleX, original);

    BridgeKeyframe scale(int frame, double value) => BridgeKeyframe(
        time: clock.timeOfFrame(frame: frame),
        value: value,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear());
    final slope = BridgeScalar.keyframed([scale(0, 100), scale(24, 172)]);
    leftLayer.setTransform(prop: BridgeTransformProp.scaleX, value: slope);
    ui.model.refresh();
    await tester.pumpAndSettle();
    final ramp = tester
        .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
        .channels
        .singleWhere((curve) => curve.path == property);
    double at(int frame) {
      final t = comp.timeOfFrame(frame: frame);
      return ramp.drawnValueAt(ramp.keys, t.num / t.den);
    }

    expect(at(16), closeTo(124, 1e-6));
    expect(at(24), closeTo(148, 1e-6));
    expect(at(36), closeTo(124, 1e-6));
    final graph = tester.widget<GraphEditorFrb>(find.byType(GraphEditorFrb));
    final dragged = [scale(12, 130), ramp.keys.last];
    for (final frame in [16, 36]) {
      expect(ramp.drawnValueAt(dragged, frame / graph.fps), closeTo(144, 1e-6));
    }
    expect(ramp.curve(dragged, GraphLens.speed)(16 / graph.fps),
        closeTo(3.5 * graph.fps, 1e-5));
    expect(ramp.curve(dragged, GraphLens.speed)(36 / graph.fps),
        closeTo(-3.5 * graph.fps, 1e-5));
    bool plant(int frame) => plantKeyOnChannels(
          channels: [ramp],
          frame: frame.toDouble(),
          fps: graph.fps,
          fpsNum: graph.fpsNum,
          fpsDen: graph.fpsDen,
        );
    expect(plant(16), isTrue);
    final inserted =
        (leftLayer.getTransform().scaleX as BridgeScalar_Keyframed).field0;
    expect(inserted.map((k) => k.time),
        [scale(0, 100).time, scale(8, 124).time, scale(24, 172).time]);
    expect(inserted[1].value, closeTo(124, 1e-6));
    expect(inserted[2].value, 172);
    project.undo();
    expect(leftLayer.getTransform().scaleX, slope);
    leftLayer.setTransform(
        prop: BridgeTransformProp.scaleX,
        value: BridgeScalar.expression('100.0 + time * ${graph.fps}',
            BridgeExpressionLanguage.rhai, null));
    ui.model.refresh();
    await tester.pumpAndSettle();
    final expression = tester
        .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
        .channels
        .singleWhere((curve) => curve.path == property);
    expect(expression.needsSamples, isTrue);
    await tester.runAsync(() async {
      final loaded = Completer<void>();
      final samples = GraphSamples(loaded.complete);
      samples.visible([expression], ui.model.heldRevision, 12 / graph.fps,
          40 / graph.fps, 112);
      await loaded.future.timeout(const Duration(seconds: 10));
      final read = samples.curve(expression, expression.keys, GraphLens.value)!;
      expect(read(16 / graph.fps), closeTo(108, 1e-5));
      expect(read(24 / graph.fps), closeTo(116, 1e-5));
      expect(read(36 / graph.fps), closeTo(108, 1e-5));
      samples.clear();
    });
    final held =
        BridgeScalar.keyframed([scale(8, 123), scale(16, 140), scale(24, 175)]);
    leftLayer.setTransform(prop: BridgeTransformProp.scaleX, value: held);
    ui.model.refresh();
    await tester.pumpAndSettle();
    expect(
        ui.writeClipCurves([
          BridgeClipCurve(
              clip: left,
              value: BridgeScalar.keyframed([
                BridgeKeyframe(
                    time: point(0, 8).time,
                    value: point(0, 8).value,
                    interpIn: const BridgeSideInterp.linear(),
                    interpOut: const BridgeSideInterp.hold()),
                point(12, 16),
                point(28, 24)
              ])),
        ]),
        isTrue);
    ui.model.refresh();
    await tester.pumpAndSettle();
    final jumped = tester
        .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
        .channels
        .singleWhere((curve) => curve.path == property);
    expect(jumped.keys.map((k) => k.value), [123, 140, 175]);
    expect(jumped.keys.first.interpOut, const BridgeSideInterp.hold());
    final onHold = jumped.curve(jumped.keys, GraphLens.value);
    expect(onHold(23 / graph.fps), closeTo(123, 1e-6));
    expect(onHold(24 / graph.fps), closeTo(140, 1e-6));
    expect(
        commitChannelEdits({
          jumped: BridgeScalar.keyframed([
            jumped.keys.first,
            jumped.keys[1],
            scale(40, 181),
          ])
        }),
        isTrue);
    final changed =
        (leftLayer.getTransform().scaleX as BridgeScalar_Keyframed).field0;
    expect(changed.map((k) => k.value), [123, 140, 181]);
    expect(jumped.artwork!.target.programmeFrame(8, 31), 23);
    project.undo();
    expect(leftLayer.getTransform().scaleX,held);
  });

  testWidgets('a shape control on Cut edits only the chosen half after a split',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final comp = session.state.project!.newComposition(name: 'Programme');
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    final artwork = comp.createArtwork(
        artwork: const BridgeArtwork.rectangle(name: 'Backdrop'),
        span: const BridgeArtworkSpan(startFrame: 0, endFrame: 80));
    artwork.content.setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
    ui.model.refresh();
    final whole = artwork.row.getClips().single.id;
    ui.selectTimelineClip(artwork.row, whole);
    ui.playheadFrame.value = 45;
    ui.folds.timelineOpen.add(clipFoldPrefix(whole));
    expect(ui.commitClipEdit(BridgeSelectionEdit.razor(
        layers: [artwork.row], atFrame: 40, linked: false)), isTrue);
    final right = artwork.row.getClips().last.id;
    expect(ui.cutClip.value?.clip, right);
    expect(ui.folds.timelineOpen, contains(clipFoldPrefix(right)));
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const CutTimelinePanelFrb()));
    await tester.pumpAndSettle();
    final content = find.text('Contents');
    expect(content, findsOneWidget);
    await tester.ensureVisible(content);
    await tester.tap(content);
    await tester.pumpAndSettle();
    final source = artwork.content;
    final item = (source.getInfo().shapeContents.single.kind as BridgeShapeEntryKind_Item).field0;
    final heading = find.byKey(ValueKey('tl-shape-twirl-${item.id}'));
    await tester.ensureVisible(heading);
    await tester.tap(heading);
    await tester.pumpAndSettle();
    final property = find.byWidgetPredicate((w) =>
        w is DragValueField && w.key.toString().contains('tl-shape-shapeWidth-'));
    expect(property, findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const TimelinePanelFrb()));
    await tester.pumpAndSettle();
    final field = tester.widget<DragValueField>(property);
    field.onChanged(field.value + 30);
    await tester.pumpAndSettle();
    expect((source.getInfo().shapeContents.single.kind as BridgeShapeEntryKind_Item)
        .field0.primitive!.width, item.primitive!.width);
    final edited = comp.artworkLayer(layer: artwork.row.internallayerId, clip: right)!;
    final after = (edited.getInfo().shapeContents.single.kind as BridgeShapeEntryKind_Item).field0;
    expect(after.primitive!.width, BridgeScalar.static_(field.value.toDouble() + 30));
    final geometry = source.getMaterials().singleWhere((material) =>
        material.getInfo().name == 'geometry_options');
    final depthPath = '${clipFoldPrefix(right)}/artwork/materials/${geometry.id()}/extrusion_depth';
    ui.requestRevealInGraph(depthPath);
    await tester.pumpAndSettle();
    final depth = tester.widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
        .channels.singleWhere((curve) => curve.path == depthPath);
    commitChannelEdits({depth: const BridgeScalar.static_(24)});
    BridgeEffectValue extrusion(BridgeEffectInstance material) =>
        material.getValue(id: 'extrusion_depth');
    expect(extrusion(edited.getMaterials().singleWhere((material) =>
        material.getInfo().name == 'geometry_options')),
        const BridgeEffectValue.float(BridgeScalar.static_(24)));
    expect(extrusion(source.getMaterials().singleWhere((material) =>
        material.getInfo().name == 'geometry_options')),
        const BridgeEffectValue.float(BridgeScalar.static_(0)));
    await tester.pumpWidget(const SizedBox.shrink());
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const CutTimelinePanelFrb()));
    await tester.pumpAndSettle();
    final key = find.byKey(ValueKey('kf-stopwatch-artwork-tl-shape-shapeWidth-${after.id}'));
    await tester.ensureVisible(key);
    await tester.tap(key);
    await tester.pumpAndSettle();
    ui.activePane.value = Panel.cutTimeline.pane();
    final height = find.byKey(ValueKey('kf-stopwatch-artwork-tl-shape-shapeHeight-${after.id}'));
    final folds = {...ui.folds.timelineOpen};
    expect(height, findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
    await tester.pumpAndSettle();
    expect(key, findsOneWidget);
    expect(height, findsNothing);
    expect(ui.folds.timelineOpen, folds);
    await tester.pump(const Duration(milliseconds: 600));
    await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
    await tester.pumpAndSettle();
    expect(key, findsOneWidget);
    expect(height, findsOneWidget);
    expect(ui.folds.timelineOpen, folds);
  });

  testWidgets('a Viewer point drag changes the clip effect on its own clock',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final comp = session.state.project!.newComposition(name: 'Programme');
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    final artwork = comp.createArtwork(artwork: const BridgeArtwork.title(name: 'Title'),
        span: const BridgeArtworkSpan(startFrame: 60, endFrame: 180));
    final row = artwork.row;
    final clip = artwork.clip!;
    expect(ui.addEffect(row, 'radial_blur', clip: clip), isTrue);
    row.addEffect(name: 'radial_blur');
    BridgeEffectInstance clipEffect() => row.getClipEffects(clip: clip, onCompClock: false).single;
    BridgeScalar centre(BridgeEffectInstance fx) =>
        (fx.getValue(id: 'centre_x') as BridgeEffectValue_Float).field0;
    final fx = clipEffect();
    final id = fx.id();
    final initial = centre(fx) as BridgeScalar_Static;
    final expected = BridgeScalar.keyframed([
      BridgeKeyframe(time: comp.timeOfFrame(frame: 0), value: initial.field0,
          interpIn: const BridgeSideInterp.linear(), interpOut: const BridgeSideInterp.linear()),
    ]);
    fx.setValue(id: 'centre_x', value: BridgeEffectValue.float(expected));
    row.setEffects(effects: [fx]);
    final layerValue = centre(row.getEffects().single);
    ui.model.refresh();
    ui.selectTimelineClip(row, clip);
    ui.setEffectSelection(row, [id], clip: clip);
    ui.scrubTo(80);
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const ViewerPanelFrb()));
    await tester.pumpAndSettle();
    final mark = find.byKey(ValueKey('viewer-fx-point-${row.internallayerId}/$id/centre_x'));
    final drag = await tester.startGesture(tester.getCenter(mark));
    for (var tick = 0; tick < 8; tick++) {
      await drag.moveBy(const Offset(6, 4));
      await tester.pump();
    }
    await drag.up();
    await tester.pumpAndSettle();
    final keys = centre(clipEffect()) as BridgeScalar_Keyframed;
    expect(keys.field0.map((k) => comp.frameAtTime(time: k.time)), [0, 20]);
    expect(centre(row.getEffects().single), layerValue);
    session.state.project!.undo();
    expect(centre(clipEffect()), expected);
  });

  testWidgets('a Puppet drag edits the selected split at its source time', (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final comp = session.state.project!.newComposition(name: 'Programme');
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    final artwork = comp.createArtwork(artwork: const BridgeArtwork.title(name: 'Title'),
        span: const BridgeArtworkSpan(startFrame: 60, endFrame: 180));
    final pin = BridgePuppetPin(
        id: UuidValue.fromString(const Uuid().v4()),
        name: 'Pin',
        kind: BridgePuppetPinKind.position,
        x: BridgeScalar.keyframed([
          BridgeKeyframe(time: comp.timeOfFrame(frame: 0), value: 10,
              interpIn: const BridgeSideInterp.linear(), interpOut: const BridgeSideInterp.linear()),
        ]),
        y: const BridgeScalar.static_(20),
        rotation: const BridgeScalar.static_(0),
        scale: const BridgeScalar.static_(100),
        amount: const BridgeScalar.static_(0),
        extent: 50);
    artwork.content.setPuppet(puppet: BridgePuppet(
        referenceTime: comp.timeOfFrame(frame: 0), density: 24, expansion: 3, pins: [pin]));
    final stroke = BridgeStroke(
      id: UuidValue.fromString(const Uuid().v4()),
      name: 'Brush',
      points: const [
        BridgeStrokePoint(x: 10, y: 10, pressure: 1),
        BridgeStrokePoint(x: 40, y: 25, pressure: 1),
      ],
      colour: const BridgeColourRgba(r: 1, g: 0, b: 0, a: 1),
      width: 20,
      hardness: 0.8,
      shape: BridgeBrushShape.round,
      opacity: 100,
      start: pin.x,
      end: const BridgeScalar.static_(100),
      mode: BridgePaintMode.paint,
      blend: 0,
      cloneOffsetX: 0,
      cloneOffsetY: 0,
    );
    artwork.content.addStroke(stroke: stroke);
    comp.cutRazor(layers: [artwork.row], atFrame: 100, linked: false);
    final right = artwork.row.getClips().last.id;
    ui.model.refresh();
    ui.selectTimelineClip(artwork.row, right);
    ui.scrubTo(130);
    ui.tools.select(ToolMode.puppetPosition);
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const ViewerPanelFrb()));
    await tester.pumpAndSettle();
    final overlay = find.byWidgetPredicate(
        (w) => w is CustomPaint && w.painter is PuppetOverlayPainter);
    final painter = tester.widget<CustomPaint>(overlay).painter! as PuppetOverlayPainter;
    final start = tester.getTopLeft(overlay) + painter.map!.toScreen(10, 20);
    final drag = await tester.startGesture(start);
    for (var tick = 0; tick < 8; tick++) {
      await drag.moveBy(const Offset(5, 4));
      await tester.pump();
    }
    await drag.up();
    await tester.pumpAndSettle();
    final row = artwork.row.internallayerId;
    final edited = comp.artworkLayer(layer: row, clip: right)!;
    expect(artwork.content.getPuppet()!.pins.single.x, pin.x);
    final source = CompositionReference(internalproject: edited.internalprojectId,
        internalid: edited.internalcompId);
    final x = edited.getPuppet()!.pins.single.x as BridgeScalar_Keyframed;
    expect(x.field0.map((k) => source.frameAtTime(time: k.time)), [0, 70]);
    final pinPath = '${clipFoldPrefix(right)}/artwork/puppet/${pin.id}/positionX';
    void checkPin() {
      ui.model.refresh();
      final target = ui.artworkTargets.read(comp, ui.model, (layer: artwork.row, clip: right))!;
      final local = target.layer.getPuppet()!.pins.single.id;
      final path = '${target.layer.internallayerId}/puppet/$local/positionX';
      expect(target.propertyPath(path), pinPath);
      expect(target.layerPath(pinPath), path);
    }
    checkPin();
    session.state.project!.undo();
    expect(comp.artworkLayer(layer: row, clip: right), artwork.content);
    checkPin();
    session.state.project!.redo();
    checkPin();
    session.state.project!.undo();
    checkPin();

    await tester.pumpWidget(const SizedBox.shrink());
    ui.model.refresh();
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    ui.activePane.value = Panel.timeline.pane();
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const TimelinePanelFrb()));
    await tester.pumpAndSettle();
    await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
    await tester.pumpAndSettle();
    final strokePath = '${clipFoldPrefix(right)}/artwork/paint/${stroke.id}/start';
    final puppetPath = '${clipFoldPrefix(right)}/artwork/puppet/${pin.id}/positionX';
    expect(find.byKey(ValueKey('tl-keys-$puppetPath')), findsOneWidget);
    expect(find.byKey(ValueKey('tl-keys-$strokePath')), findsOneWidget);
    ui.requestRevealInGraph(strokePath);
    await tester.pumpAndSettle();
    final channel = tester.widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
        .channels.singleWhere((curve) => curve.path == strokePath);
    expect(channel.keys.single.time, comp.timeOfFrame(frame: 60));
    commitChannelEdits({channel: const BridgeScalar.static_(80)});
    expect(artwork.content.getPaint().single.start, stroke.start);
    final painted = comp.artworkLayer(layer: row, clip: right)!;
    expect(painted.getPaint().single.start, const BridgeScalar.static_(80));
    expect(painted.getPuppet()!.pins.single.x, pin.x);
    session.state.project!.undo();
    expect(comp.artworkLayer(layer: row, clip: right), artwork.content);
  });
}
