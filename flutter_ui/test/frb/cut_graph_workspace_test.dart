import 'package:lumit_flutter/src/rust/api/presets.dart';
import 'package:lumit_flutter/panels/preset_actions.dart';
import 'package:lumit_flutter/panels/preset_library.dart';
import 'dart:async';
import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' show PointerDeviceKind;

import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/animation_lane_controls.dart';
import 'package:lumit_flutter/panels/animation_lanes.dart';
import 'package:lumit_flutter/panels/viewer_animation.dart';
import 'package:lumit_flutter/shell/menu_animation_frb.dart' show setKeyframeRow, toggleTransformKeys;
import 'package:lumit_flutter/panels/artwork_target.dart' show selectedViewerClip;
import 'package:lumit_flutter/panels/clip_artwork_controls.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/panels/node_panel.dart';
import 'package:lumit_flutter/panels/graph_samples.dart';
import 'package:lumit_flutter/panels/graph_editor_frb.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/properties_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_insert.dart';
import 'package:lumit_flutter/panels/text_animation_presets.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart' show GizmoHandle, ViewerGizmoLayer, scaleForGizmoHandle;
import 'package:lumit_flutter/panels/viewer_menus.dart' show ViewerMenuHost;
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_puppet.dart';
import 'package:lumit_flutter/state/effect_target.dart';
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
import 'package:lumit_flutter/src/rust/api/layer/clip_transform.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart'
    show
        BridgeBrushShape,
        BridgeMask,
        BridgeLayerSwitch,
        BridgePaintMode,
        BridgePuppet,
        BridgePuppetPin,
        BridgePuppetPinKind,
        BridgeSpan,
        BridgeStroke,
        BridgeStrokePoint,
        BridgeTransformProp,
        LayerReference,
        BridgeVertex;
import 'package:lumit_flutter/src/rust/api/project.dart' show compsInFile;
import 'package:lumit_flutter/src/rust/api/project_item.dart' show ItemReference_Solid;
import 'package:lumit_flutter/src/rust/api/shape.dart' show BridgeShapeEntryKind_Item;
import 'package:lumit_flutter/src/rust/api/solid.dart' show SolidReference;
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show newLayerFrb;
import 'package:lumit_flutter/panels/sequence_edges.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show clipFoldPrefix, puppetPinCopy;
import 'package:lumit_flutter/state/clip_key_times.dart';
import 'package:lumit_flutter/state/property_changes.dart' show PropertyChanges;
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/drag_payloads.dart';
import 'package:lumit_flutter/theme/theme.dart' show ThemeShape;
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/state/workspace.dart' show noViewerOverlays;
import 'package:lumit_flutter/widgets/colour_picker.dart' show ColourSwatchButton, PickedColour;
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

  testWidgets('a layered preset moves all curves together and undoes as one edit', (tester) async {
    final session=freshProject();
    final ui=session.uiState;
    final project=session.state.project!;
    final comp=project.newComposition(name:'Animation');
    ui.setSelectedComp(comp);
    final first=comp.addSequenceLayer();
    final second=comp.addSequenceLayer();
    ui.model.refresh();
    ui.setSelection([first,second]);
    BridgeKeyframe key(int frame,double value)=>BridgeKeyframe(
      time:comp.timeOfFrame(frame:frame),value:value,
      interpIn:const BridgeSideInterp.linear(),interpOut:const BridgeSideInterp.linear());
    final lane=BridgeAnimationLane(linked:false,id:UuidValue.fromString(const Uuid().v4()),name:'',enabled:true,
      blend:BridgeLaneBlend.additive,value:BridgeScalar.keyframed([key(20,10),key(30,20)]),weight:const BridgeScalar.static_(100));
    final encoded=await tester.runAsync(()=>encodePresetValues(values:[
      BridgeScalar.layered(BridgeScalar.keyframed([key(10,100),key(30,150)]),[lane]),
    ]));
    final item=LibraryPreset('Scale','test',PresetKind.animation,data:{
      'values':encoded,'rows':[{'prop':'scaleX','row':'transform/scaleX'}],
    });
    final applied=await tester.runAsync(()=>applyLibraryPreset(session.state,ui,item,frame:40));
    expect(applied,isTrue);
    for(final layer in [first,second]){
      final scale=layer.getTransform().scaleX;
      expect(scale.lanes.length,1);
      expect(sampleScalar(scalar:scale,time:comp.timeOfFrame(frame:50)),closeTo(135,.001));
    }
    project.undo();
    expect(first.getTransform().scaleX.lanes,isEmpty);
    expect(second.getTransform().scaleX.lanes,isEmpty);
    final placed=comp.cutInsertSolid(
        definition:const BridgeSolidDef(name:'Clip',width:320,height:180,
          colour:BridgeColourRgba(r:1,g:0,b:0,a:1)),
        target:second.internallayerId,startFrame:20,endFrame:90);
    first.setTransforms(props:const [BridgeTransformProp.scaleX],
      values:[BridgeScalar.keyframed([key(5,100),key(25,150)])]);
    final saved=first.savePresetParts(name:'Zoom',effects:const [],transformKeys:true,textAnimators:false);
    final owner=second.forGraph(placed.clip);
    owner.pasteEffects(text:saved,atFrame:40);
    final scale=second.getClips().single.placementTransform!.transform.scaleX;
    expect(sampleScalar(scalar:scale,time:comp.timeOfFrame(frame:50)),closeTo(125,.001));
    expect(second.getTransform().scaleX,isA<BridgeScalar_Static>());
    final again=owner.savePresetParts(name:'Again',effects:const [],transformKeys:true,textAnimators:false);
    second.pasteEffects(text:again,atFrame:15);
    expect(sampleScalar(scalar:second.getTransform().scaleX,time:comp.timeOfFrame(frame:25)),closeTo(125,.001));
    ui.model.refresh();
    final blur=await tester.runAsync(()=>encodePresetValues(values:[
      BridgeScalar.keyframed([key(0,0),key(10,20)]),
    ]));
    final curve=LibraryPreset('Blur','blur',PresetKind.animation,data:{
      'values':blur,'rows':[{'effect':'blur','slot':0,'param':'radius','axis':-1,'row':'radius'}],
    });
    final added=await tester.runAsync(()=>applyLibraryPreset(session.state,ui,curve,
        target:owner.graphTarget,frame:35));
    expect(added,isTrue);
    final effect=owner.graphTarget.appliedInstances().single;
    final radius=(effect.getValue(id:'radius') as BridgeEffectValue_Float).field0;
    expect(sampleScalar(scalar:radius,time:comp.timeOfFrame(frame:40)),closeTo(10,.001));
    project.undo();
    expect(owner.graphTarget.appliedInstances(),isEmpty);
  });

  testWidgets('overlapping animation lanes survive graph edits and undo',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Lanes');
    ui.setSelectedComp(comp);
    final layer = comp.addSequenceLayer();
    ui.model.refresh();
    final path = '${layer.internallayerId}/transform/scaleX';
    BridgeKeyframe key(int frame, double value) => BridgeKeyframe(
        time: comp.timeOfFrame(frame: frame), value: value,
        interpIn: const BridgeSideInterp.linear(), interpOut: const BridgeSideInterp.linear());
    BridgeAnimationLane lane(BridgeLaneBlend mode, double value) =>
        BridgeAnimationLane(linked:false,id: UuidValue.fromString(const Uuid().v4()), name: '', enabled: true,
            blend: mode, value: BridgeScalar.static_(value),
            weight: const BridgeScalar.static_(100));
    final add = lane(BridgeLaneBlend.additive, 20);
    final factor = lane(BridgeLaneBlend.multiply, 150);
    final replace = lane(BridgeLaneBlend.override, 80).change(
        weight: BridgeScalar.keyframed([key(30, 0), key(40, 50), key(50, 0)]));
    expect(commitChannelEdits({currentGraphChannels(ui,[path]).first:
        BridgeScalar.keyframed([key(15,100), key(60,145)])}),isTrue);
    ui.model.refresh();
    expect(changeLanes(ui,path,(lanes,_)=>lanes.addAll([add,factor,replace])),isTrue);
    ui.model.refresh();
    double at(int frame) => sampleScalar(scalar: layer.getTransform().scaleX,
        time: comp.timeOfFrame(frame:frame));
    expect(at(30),closeTo(202.5,0.001));
    expect(at(40),closeTo(148.75,0.001));
    expect(at(50),closeTo(232.5,0.001));
    final scale = layer.getTransform().scaleX;
    ui.animationTargets.focus(lanePath(path, factor, false));
    final result = viewerValue(ui, '${layer.internallayerId}', scale, 160, comp, 40);
    expect(result.baseCurve, scale.baseCurve);
    expect(result.lanes.first, add);
    expect(result.lanes.last, replace);
    expect(sampleScalar(scalar: result, time: comp.timeOfFrame(frame: 40)), closeTo(160, 0.001));
    ui.animationTargets.focus(lanePath(path, replace, false));
    expect(viewerValue(ui, '${layer.internallayerId}', scale, 160, comp, 30), scale);
    final child = currentGraphChannels(ui,[lanePath(path,add,false)]).first;
    expect(commitChannelEdits({child:BridgeScalar.keyframed([key(30,0),key(80,50)])}),isTrue);
    ui.model.refresh();
    expect(at(50),closeTo(232.5,0.001));
    expect(at(80),closeTo(292.5,0.001));
    final weight=currentGraphChannels(ui,[lanePath(path,factor,true)]).single;
    expect(commitChannelEdits({weight:const BridgeScalar.static_(0)}),isTrue);
    expect(at(80),closeTo(195,0.001));
    project.undo();
    expect(at(80),closeTo(292.5,0.001));
    expect(layer.getTransform().scaleX.lanes.length,3);
    ui.model.refresh();
    expect(putExpression(currentGraphChannels(ui, [lanePath(path, add, false)]),
        'value + 10.0', BridgeExpressionLanguage.javaScript), isTrue);
    ui.model.refresh();
    final offset = layer.getTransform().scaleX.lanes.first.value as BridgeScalar_Expression;
    expect(offset.field2, hasLength(2));
    expect(at(80), closeTo(307.5, 0.001));
    expect(putExpression(currentGraphChannels(ui, [lanePath(path, factor, true)]),
        '50.0', BridgeExpressionLanguage.rhai), isTrue);
    expect(at(80), closeTo(256.25, 0.001));
    project.undo();
    project.undo();
    expect(at(80), closeTo(292.5, 0.001));
    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    ui.selectedLayer.value = layer;
    ui.activePane.value = Panel.timeline.pane();
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(child: const TimelinePanelFrb(),
        state: session.state, uiState: ui));
    await tester.pumpAndSettle();
    Future<void> reveal() async {
      await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
      await tester.pumpAndSettle();
    }
    Set<String> visibleLanes() => {
      for (final row in tester.widgetList<AnimationLaneControl>(find.byType(AnimationLaneControl)))
        lanePath(row.parent, row.lane, row.weight),
    };
    final stack = {
      for (final l in [add, factor, replace]) lanePath(path, l, false),
      lanePath(path, replace, true),
    };
    await reveal();
    expect(visibleLanes(), stack);
    final group = find.byKey(ValueKey('tl-twirl-$path/lane'));
    await tester.tap(group);
    await tester.pumpAndSettle();
    final folded = tester.widget<KeyLane>(find.byKey(ValueKey('tl-keys-$path')));
    expect(summaryMarks(folded.keys, folded.fps).frames, [15, 60]);
    expect(summaryMarks(folded.summaryKeys, folded.fps).frames, [30, 40, 50, 80]);
    await tester.tap(group);
    await tester.pumpAndSettle();
    await reveal();
    expect(visibleLanes(), stack);
    await reveal();
    expect(visibleLanes(), isEmpty);
    await tester.pumpWidget(hostPanel(child: const EffectControlsPanelFrb(),
        state:session.state,uiState:ui));
    ui.selectedLayer.value = layer;
    ui.model.refresh();
    await tester.pumpAndSettle();
  });

  testWidgets('Delete takes every picked lane in one step and stops at a locked layer',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Lanes');
    ui.setSelectedComp(comp);
    final other = comp.addSolidLayer();
    final layer = comp.addSolidLayer();
    ui.model.refresh();
    BridgeAnimationLane lane() => BridgeAnimationLane(
        linked: false, id: UuidValue.fromString(const Uuid().v4()), name: '', enabled: true,
        blend: BridgeLaneBlend.additive, value: const BridgeScalar.static_(5),
        weight: const BridgeScalar.static_(100));
    final [turn, turnMore, kept, fade] = [for (var i = 0; i < 4; i++) lane()];
    final rotation = '${layer.internallayerId}/transform/rotation';
    final opacity = '${layer.internallayerId}/transform/opacity';
    expect(changeLanes(ui, rotation, (l, _) => l.addAll([turn, turnMore, kept])), isTrue);
    ui.model.refresh();
    expect(changeLanes(ui, opacity, (l, _) => l.add(fade)), isTrue);
    ui.model.refresh();
    ui.setSelection([layer, other]);
    (List<BridgeAnimationLane>, List<BridgeAnimationLane>) lanes() =>
        (layer.getTransform().rotation.lanes, layer.getTransform().opacity.lanes);
    final picked = [
      lanePath(rotation, turn, false),
      lanePath(rotation, turnMore, true),
      lanePath(opacity, fade, false),
    ];

    for (final (panel, child) in [
      (Panel.timeline, const TimelinePanelFrb()),
      (Panel.effectControls, const EffectControlsPanelFrb()),
    ]) {
      ui.activePane.value = panel.pane();
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(hostPanel(child: child, state: session.state, uiState: ui));
      await tester.pumpAndSettle();
      ui.selectedProperties.value = picked;
      await tester.pump();
      expect(ui.deleteClaim!(), isTrue);
      await tester.pumpAndSettle();
      expect(lanes().$1, [kept], reason: '$panel');
      expect(lanes().$2, isEmpty, reason: '$panel');
      expect(ui.selectedProperties.value.where((p) => p.contains('/lane/')), isEmpty);
      project.undo();
      ui.model.refresh();
      expect(lanes().$1, hasLength(3), reason: '$panel');
      expect(lanes().$2, hasLength(1), reason: '$panel');
      await tester.pumpAndSettle();
    }

    ui.activePane.value = Panel.timeline.pane();
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(), state: session.state, uiState: ui));
    layer.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
    ui.model.refresh();
    await tester.pumpAndSettle();
    ui.selectedProperties.value = picked;
    await tester.pump();
    expect(ui.deleteClaim!(), isTrue, reason: 'the shell would delete the other layer');
    expect(lanes().$1, hasLength(3));
    await tester.pumpAndSettle();
  });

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

  testWidgets('a box in a clip graph is keyed at the frame of the clip',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final comp = session.state.project!.newComposition(name: 'Programme');
    ui.setSelectedComp(comp);
    final title = _place(comp, const BridgeArtwork.title(name: 'Title'),
        startFrame: 4, endFrame: 60);
    final span = title.layer.getSpan();
    title.layer.setSpan(
        span: BridgeSpan(
            inPoint: span.inPoint,
            outPoint: span.outPoint,
            startOffset: comp.timeOfFrame(frame: 4)));
    final graph = comp.cutAddNodeGraph(clip: title.clip, name: 'Glow')!;
    final blur = graph.newGraphInstance(name: 'blur');
    final box = blur.id();
    final wiring = graph.getNodeGraph().wiring;
    graph.setNodeGraph(
        instances: [...graph.getNodeGraphInstances(), blur],
        wiring: BridgeCompWiring(
            reads: wiring.reads,
            inputs: wiring.inputs,
            output: wiring.output,
            edges: wiring.edges,
            layout: [
              ...wiring.layout,
              BridgeCompNodePosition(node: box, x: 60, y: 300),
            ],
            exposed: wiring.exposed,
            groups: wiring.groups));
    ui.model.refresh();
    ui.playheadFrame.value = 32;
    ui.selectTimelineClip(title.layer, title.clip);
    ui.editClipGraph(title.layer, title.clip, graph);
    tester.view.physicalSize = const Size(1200, 700);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
        state: session.state,
        uiState: ui,
        size: const Size(1200, 700),
        child: const Row(children: [
          SizedBox(width: 700, child: GraphPanelFrb()),
          Expanded(child: NodePanelFrb()),
        ])));
    await tester.pumpAndSettle();
    await tester.tapAt(tester.getCenter(
        find.byKey(ValueKey<String>('graph-node-node:$box'))));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey('kf-stopwatch-$box-radius')));
    await tester.pumpAndSettle();
    final radius = graph.getNodeGraphInstances()
        .firstWhere((node) => node.id() == box).getValue(id: 'radius');
    final keys = (radius as BridgeEffectValue_Float).field0 as BridgeScalar_Keyframed;
    expect(ui.nodeFrame(32), 28);
    expect(keys.field0.single.time, graph.timeOfFrame(frame: 28));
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

  testWidgets('a mask stays on its clip and a saved transform respects a different raster', (tester) async {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final track = comp.addSequenceLayer();
    final first = comp.cutInsertSolid(
        definition: const BridgeSolidDef(name: 'A', width: 1080, height: 1920,
            colour: BridgeColourRgba(r: 1, g: 0, b: 0, a: 1)),
        target: track.internallayerId, startFrame: 0, endFrame: 20);
    final second = comp.cutInsertSolid(
        definition: const BridgeSolidDef(name: 'B', width: 414, height: 468,
            colour: BridgeColourRgba(r: 0, g: 1, b: 0, a: 1)),
        target: track.internallayerId, startFrame: 20, endFrame: 50);
    BridgePlacementTransform picture() => track.getClips().first.placementTransform!;
    final canvas = comp.getSize();
    final x = canvas.width / 1080;
    final y = canvas.height / 1920;
    expect(picture().sizing, BridgePictureSizing.original);
    expect(picture().centre, (canvas.width / 2, canvas.height / 2));
    final layerTransform = track.getTransform();
    track.setTransforms(clip: first.clip, props: const [BridgeTransformProp.scaleX],
        values: const [BridgeScalar.static_(115)]);
    final creative = picture().transform;
    for (final (mode, factors) in [
      (BridgePictureSizing.fit, (y, y)),
      (BridgePictureSizing.fill, (x, x)),
      (BridgePictureSizing.stretch, (x, y)),
    ]) {
      track.setClipSizing(clip: first.clip, sizing: mode);
      expect(picture().factors, factors);
      expect(picture().transform.scaleX, creative.scaleX);
      expect(picture().transform.anchorX, const BridgeScalar.static_(540));
      expect(track.getTransform(), layerTransform);
      expect(track.getClips().last.placementTransform!.sizing, BridgePictureSizing.original);
    }
    project.undo();
    expect(picture().sizing, BridgePictureSizing.fill);
    project.redo();
    expect(picture().sizing, BridgePictureSizing.stretch);
    final target = track.forGraph(first.clip);
    target.addMask(mask: shapeMask(name: 'A', closed: true, vertices: [
      for (final (x, y) in [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0)])
        BridgeVertex(x: x, y: y, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
    ]));
    expect(target.getMasks(), hasLength(1));
    expect(track.getMasks(), isEmpty);
    final adjacent = track.forGraph(second.clip);
    final mask = target.getMasks().single;
    expect(PropertyChanges.run(track, (change) {
      change.bind(target).setMask(mask: maskWith(mask, vertices: [
        const BridgeVertex(x: 18, y: 25, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
        ...mask.vertices.skip(1),
      ]), at: comp.timeOfFrame(frame: 4));
      return true;
    }), isTrue);
    expect(picture().masks.single.vertices.first.x, 18);
    expect(track.getMasks(), isEmpty);
    expect(adjacent.getMasks(), isEmpty);
    project.undo();
    expect(target.getMasks().single.vertices.first.x, 0);
    project.undo();
    expect(target.getMasks(), isEmpty);
    final ui = session.uiState;
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.selectTimelineClip(track, second.clip);
    ui.scrubTo(24);
    adjacent.addMask(mask: shapeMask(name: 'B', closed: true, vertices: [
      for (final (x, y) in [(100.0, 100.0), (325.0, 100.0), (325.0, 340.0)])
        BridgeVertex(x: x, y: y, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
    ]));
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const ViewerPanelFrb()));
    await tester.pumpAndSettle();
    final view = find.byType(ViewerGizmoLayer);
    final box = tester.widget<ViewerGizmoLayer>(view).boxes.singleWhere((b) => b.clipId == second.clip);
    final drag = await tester.startGesture(
      tester.getTopLeft(view) + box.map.toScreen(100, 100),
      kind: PointerDeviceKind.mouse,
    );
    for (var tick = 0; tick < 6; tick++) {
      await drag.moveBy(const Offset(5, 3));
      await tester.pump();
    }
    await drag.up();
    await tester.pumpAndSettle();
    expect(adjacent.getMasks().single.vertices.first.x, greaterThan(100));
    expect(target.getMasks(), isEmpty);
    expect(track.getMasks(), isEmpty);
    project.undo();
    expect(adjacent.getMasks().single.vertices.first.x, 100);
    project.undo();
    ui.model.refresh();
    await tester.pumpAndSettle();
    final pin = BridgePuppetPin(
      id: const Uuid().v4obj(), name: 'Pin', kind: BridgePuppetPinKind.position,
      x: const BridgeScalar.static_(100), y: const BridgeScalar.static_(150),
      rotation: const BridgeScalar.static_(0), scale: const BridgeScalar.static_(100),
      amount: const BridgeScalar.static_(0), extent: 50);
    final reference = comp.timeOfFrame(frame: 24);
    adjacent.setPuppet(puppet: BridgePuppet(
        referenceTime: reference, density: 24, expansion: 3, pins: [pin]));
    expect(PropertyChanges.run(track, (change) {
      change.bind(adjacent).setPuppetPin(pin: puppetPinCopy(pin, x: const BridgeScalar.static_(120)));
      return true;
    }), isTrue);
    final puppet = track.getClips().last.placementTransform!.puppet!;
    expect(puppet.referenceTime, reference);
    expect(puppet.pins.single.x, const BridgeScalar.static_(120));
    expect(picture().puppet, isNull);
    expect(track.getPuppet(), isNull);
    adjacent.deletePuppetPin(id: pin.id);
    expect(adjacent.getPuppet(), isNull);
    expect(track.getClips().last.placementTransform?.puppet, isNull);
    project.undo();
    expect(adjacent.getPuppet()!.pins.single.x, const BridgeScalar.static_(120));
    project.redo();
    expect(adjacent.getPuppet(), isNull);
    project.undo();
    project.undo();
    expect(adjacent.getPuppet()!.pins.single.x, pin.x);
    project.undo();
    expect(adjacent.getPuppet(), isNull);
    track.addClipEffect(clip: first.clip, name: 'transform');
    final effect = track.getClipEffects(clip: first.clip, onCompClock: false).last;
    final preset = target.savePreset(name: 'Scale', only: effect.id());
    track.loadPreset(text: preset, clip: second.clip);
    final applied = track.getClipEffects(clip: second.clip, onCompClock: false).last;
    expect(applied.getValue(id: 'anchor_x'), const BridgeEffectValue.float(BridgeScalar.static_(207)));
    expect(applied.getValue(id: 'position_y'), const BridgeEffectValue.float(BridgeScalar.static_(234)));
  });

  test('portrait sizing and masks use their own pixels at both preview scales', () async {
    final project = LumitBridgeState.newProject();
    try {
      final comp = project.newComposition(name: 'Programme');
      final row = comp.addSequenceLayer();
      final item = comp.cutInsertSolid(
        definition: const BridgeSolidDef(name: 'Portrait', width: 1080, height: 1920,
          colour: BridgeColourRgba(r: 1, g: 0, b: 0, a: 1)),
        target: row.internallayerId, startFrame: 0, endFrame: 60);
      final canvas = comp.getSize();
      final flat = row.forGraph(item.clip);
      BridgeMask rect(double w, double h) => shapeMask(name: 'Area', closed: true, vertices: [
        for (final (x, y) in [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)])
          BridgeVertex(x: x, y: y, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
      ]);
      Future<void> check(List<bool> expected) async {
        for (final edge in [512, 256]) {
          final image = await comp.thumbnail(frame: 10, maxEdge: edge);
          expect(image, isNotNull);
          bool red(double x, double y) {
            final i = ((y * image!.height).floor() * image.width + (x * image.width).floor()) * 4;
            return image.rgba[i] > 128 && image.rgba[i+3] > 128;
          }
          expect([red(.2,.25), red(.4,.25), red(.6,.25), red(.4,.75)], expected);
        }
      }
      row.setClipSizing(clip: item.clip, sizing: BridgePictureSizing.fit);
      await check([false,true,true,true]);
      row.setClipSizing(clip: item.clip, sizing: BridgePictureSizing.fill);
      await check([true,true,true,true]);
      project.undo();
      flat.addMask(mask: rect(540, 1920));
      await check([false,true,false,true]);
      row.addMask(mask: rect(canvas.width.toDouble(),canvas.height/2));
      await check([false,true,false,false]);
    } finally {
      project.close();
    }
  });

  test('a sized picture keeps its placement and its own effect across a cut and reopening', () async {
    final project = LumitBridgeState.newProject();
    final directory = await Directory.systemTemp.createTemp('lumit-placement');
    try {
      final comp = project.newComposition(name: 'Programme');
      final row = comp.addSequenceLayer();
      final item = comp.cutInsertSolid(
        definition: const BridgeSolidDef(name: 'Portrait', width: 1080, height: 1920,
          colour: BridgeColourRgba(r: 1, g: 0, b: 0, a: 1)),
        target: row.internallayerId, startFrame: 0, endFrame: 60);
      row.setClipSizing(clip: item.clip, sizing: BridgePictureSizing.fit);
      row.setTransforms(clip: item.clip, props: const [BridgeTransformProp.scaleX],
          values: const [BridgeScalar.static_(123)]);
      final rotation=BridgeScalar.layered(const BridgeScalar.static_(10),[
        BridgeAnimationLane(linked:false,id:UuidValue.fromString(const Uuid().v4()),name:'Spin',
          enabled:true,blend:BridgeLaneBlend.additive,
          weight:BridgeScalar.keyframed([
            for(final frame in [12,20,30,51]) BridgeKeyframe(time:comp.timeOfFrame(frame:frame),
              value:frame==12 || frame==51 ? 0 : 50,interpIn:const BridgeSideInterp.linear(),
              interpOut:const BridgeSideInterp.linear())
          ]),value:BridgeScalar.keyframed([
            for(final frame in [10,40]) BridgeKeyframe(time:comp.timeOfFrame(frame:frame),
              value:frame.toDouble(),interpIn:const BridgeSideInterp.linear(),
              interpOut:const BridgeSideInterp.linear())
          ]))
      ]);
      row.setTransforms(clip:item.clip,props:const [BridgeTransformProp.rotation],values:[rotation]);
      row.addClipEffect(clip: item.clip, name: 'transform');
      expect(comp.cutRazor(layers: [row], atFrame: 25, linked: false), BridgeCutResult.done);
      final times={for(final f in [12,20,30,51]) f:comp.timeOfFrame(frame:f)};
      final path = '${directory.path}/Picture.lum';
      await project.save(path: path);
      final reopened = (await LumitBridgeState.openProject(path: path) as BridgeOpened_Opened).project;
      try {
        final saved = LayerReference(internalprojectId: reopened.internalid,
          internalcompId: comp.internalid, internallayerId: row.internallayerId);
        final clips = saved.getClips();
        expect(clips, hasLength(2));
        for (final part in clips) {
          expect(part.placementTransform!.sizing, BridgePictureSizing.fit);
          expect(part.placementTransform!.transform.scaleX, const BridgeScalar.static_(123));
          final curve=part.placementTransform!.transform.rotation;
          expect(curve.lanes.single.name,'Spin');
          for(final MapEntry(key:frame,value:t) in times.entries){
            if(frame<part.startFrame || frame>=part.endFrame)continue;
            expect(sampleScalar(scalar:curve,time:t),closeTo(sampleScalar(scalar:rotation,time:t),0.0001));
          }
          expect(part.transformEffect, part.id);
          expect(part.effects.where((fx) => fx.id != part.id).single.name, 'transform');
        }
      } finally {
        reopened.close();
      }
    } finally {
      project.close();
      await directory.delete(recursive: true);
    }
  });

  testWidgets('a shared solid stays put when one clip or one layer changes', (tester) async {
    final session = freshProject();
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final layer = comp.addSolidLayer();
    final copy = layer.duplicate();
    final asset = (layer.getSourceItem()! as ItemReference_Solid).field0;
    final track = comp.addSequenceLayer();
    for (final frame in [0, 200]) {
      expect(comp.cutPlaceSolid(target: track, solid: asset, atFrame: frame),
          BridgeCutResult.done);
    }
    final was = asset.getDefinition();
    final clip = track.getClips().first;
    final ui = session.uiState;
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.model.refresh();
    ui.selectTimelineClip(track, clip.id);
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const PropertiesPanelFrb()));
    await tester.pumpAndSettle();

    List<UuidValue> clips() => [for (final c in track.getClips()) c.source];
    UuidValue source(LayerReference l) =>
        (l.getSourceItem()! as ItemReference_Solid).field0.internalid;
    void untouched() {
      expect(clips(), [asset.internalid, asset.internalid]);
      expect([source(layer), source(copy)], [asset.internalid, asset.internalid]);
      expect(asset.getDefinition(), was);
    }

    final colour = find.byKey(const ValueKey('src-solid-colour'));
    final width = find.byKey(const ValueKey('src-solid-width'));
    expect(find.text('Colour'), findsOneWidget);
    for (final change in [
      () => tester
          .widget<ColourSwatchButton>(colour)
          .onPicked(const PickedColour(1, 0, 0)),
      () => tester.widget<DragValueField>(width).onChanged(640),
    ]) {
      change();
      await tester.pumpAndSettle();
      expect(clips().first, isNot(asset.internalid));
      expect(clips().last, asset.internalid);
      expect([source(layer), source(copy)], [asset.internalid, asset.internalid]);
      expect(asset.getDefinition(), was);
      project.undo();
      ui.model.refresh();
      await tester.pumpAndSettle();
      untouched();
    }

    ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
    ui.setSelection([layer]);
    await tester.pumpAndSettle();
    expect(colour, findsNothing);
    tester.widget<DragValueField>(width).onChanged(640);
    await tester.pumpAndSettle();
    expect(source(layer), isNot(asset.internalid));
    expect(source(copy), asset.internalid);
    expect(asset.getDefinition(), was);
    project.undo();
    untouched();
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
        ui.workspace.applyWorkspacePreset(WorkspacePreset.colour);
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
    ui.focusPictureProperty(box.transformProperty);
    await tester.pumpAndSettle();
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
    expect(ui.model.placement(right.toString())!.clip.programmeKeys(ui.model.fps)
        .map((frame) => frame.round()), [48]);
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
    ui.scrubTo(25);
    await tester.pumpAndSettle();
    await tester.tap(
        find.descendant(
            of: find.byKey(ValueKey('tl-keys-prop-$property')),
            matching: find.text('Scale')),
        buttons: kSecondaryButton);
    final menuKey = find.byKey(const ValueKey('param-menu-key'));
    for (var i = 0; i < 100 && menuKey.evaluate().isEmpty; i++) {
      await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 50)));
      await tester.pumpAndSettle();
    }
    await tester.tap(menuKey);
    await tester.pumpAndSettle();
    expect((leftLayer.getTransform().scaleX as BridgeScalar_Keyframed)
        .field0.map((key) => key.time),
        [for (final frame in [8, 13]) clock.timeOfFrame(frame: frame)]);
    project.undo();
    ui.model.refresh();
    ui.scrubTo(20);
    await tester.pumpAndSettle();
    expect(leftLayer.getTransform().scaleX, original);

    final addLane = find.byKey(ValueKey('animation-menu-$property-add'));
    await tester.ensureVisible(addLane);
    await tester.tap(addLane);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Additive').last);
    await tester.pumpAndSettle();
    final offset = leftLayer.getTransform().scaleX.lanes.single;
    expect(leftLayer.getTransform().scaleY.lanes.single.id, offset.id);
    expect(offset.linked, isTrue);
    final lane = lanePath(property,offset,false);
    final watch = find.byKey(ValueKey('kf-stopwatch-$lane'));
    expect(ui.selectedProperties.value, [lane]);
    expect(ui.animationTargets[property], offset.id.toString());
    await tester.ensureVisible(watch);
    await tester.tap(watch);
    await tester.pumpAndSettle();
    final layered = leftLayer.getTransform().scaleX;
    expect(layered.baseCurve,original);
    expect((layered.lanes.single.value as BridgeScalar_Keyframed).field0.single.time,
        clock.timeOfFrame(frame:8));
    ui.activePane.value = Panel.cutTimeline.pane();
    await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
    await tester.pumpAndSettle();
    final group = find.byKey(ValueKey('tl-twirl-$property/lane'));
    await tester.tap(group);
    await tester.pumpAndSettle();
    expect(watch, findsNothing);
    expect(ui.animationTargets[property], offset.id.toString());
    Iterable<int> stripKeys() => ui.model.placement(left.toString())!.clip
        .programmeKeys(ui.model.fps).map((frame) => frame.round());
    ui.scrubTo(29);
    for (final toggle in [
      () => setKeyframeRow(session.state, ui).press(),
      () => toggleTransformKeys(session.state, ui, 'scale'),
    ]) {
      expect(toggle(), isTrue);
      await tester.pumpAndSettle();
      final changed = leftLayer.getTransform().scaleX;
      expect(changed.baseCurve, original);
      final keys = (changed.lanes.single.value as BridgeScalar_Keyframed).field0;
      expect(keys.last.time, clock.timeOfFrame(frame: 17));
      expect(stripKeys(), contains(29));
      project.undo();
      ui.model.refresh();
      await tester.pumpAndSettle();
      expect(leftLayer.getTransform().scaleX, layered);
      expect(stripKeys(), isNot(contains(29)));
    }
    ui.scrubTo(20);
    await tester.tap(addLane);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Multiply').last);
    await tester.pumpAndSettle();
    final fresh = leftLayer.getTransform().scaleX.lanes.last;
    final valuePath = lanePath(property, fresh, false);
    await tester.tap(find.byKey(ValueKey('tl-twirl-$valuePath')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey('kf-stopwatch-${lanePath(property, fresh, true)}')));
    await tester.pumpAndSettle();
    await tester.tap(group);
    await tester.pumpAndSettle();
    expect(find.byType(AnimationLaneControl), findsNothing);
    await tester.tap(group);
    await tester.pumpAndSettle();
    expect(watch, findsOneWidget);
    expect(find.byKey(ValueKey('kf-stopwatch-${lanePath(property, fresh, true)}')), findsOneWidget);
    final weightKeys = leftLayer.getTransform().scaleX.lanes.last.weight as BridgeScalar_Keyframed;
    expect(weightKeys.field0.single.time, clock.timeOfFrame(frame: 8));
    project.undo();
    project.undo();
    ui.model.refresh();
    await tester.pumpAndSettle();
    expect(leftLayer.getTransform().scaleX, layered);
    await tester.pump(const Duration(milliseconds: 600));
    await tester.sendKeyEvent(LogicalKeyboardKey.keyU);
    await tester.pumpAndSettle();
    ui.requestRevealInGraph(lane);
    await tester.pumpAndSettle();
    final added = tester.widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
        .channels.where((c) => c.path == lane);
    expect(added, hasLength(2));
    for (final axis in added) {
      expect(axis.keys.single.time, comp.timeOfFrame(frame: 20));
    }
    project.undo();
    project.undo();
    ui.model.refresh();
    await tester.pumpAndSettle();
    expect(leftLayer.getTransform().scaleX, original);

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
    ui.activePane.value = Panel.timeline.pane();
    await tester.pumpWidget(hostPanel(
        state: session.state, uiState: ui, child: const TimelinePanelFrb()));
    await tester.pumpAndSettle();
    final compact = tester
        .widgetList<SequenceEdges>(find.byType(SequenceEdges))
        .expand((strip) => strip.edges)
        .where((edge) => edge.clip.id == left);
    final full = find.byKey(ValueKey('seq-clip-$left')).evaluate();
    expect(compact.length + full.length, 1);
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
          40 / graph.fps, 112, graph.fps);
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

  test('cropping a rotated layer preserves its placement and respects a custom pivot', () {
    final project = LumitBridgeState.newProject();
    try {
      final comp = project.newComposition(name: 'Programme');
      final layer = comp.addSolidLayer();
      layer.setTransforms(
          props: const [BridgeTransformProp.rotation, BridgeTransformProp.scaleX],
          values: const [BridgeScalar.static_(90), BridgeScalar.static_(150)]);
      double read(BridgeScalar s) => (s as BridgeScalar_Static).field0;
      final before = layer.getInfo().transform;
      void crop() {
        final effect = layer.stageTransformCrop();
        effect.setValue(id: 'left', value: const BridgeEffectValue.float(BridgeScalar.static_(40)));
        layer.adoptTransformCrop(crop: effect);
      }
      crop();
      final after = layer.getInfo().transform;
      final delta = read(before.anchorX) * 0.4;
      expect(delta, greaterThan(0));
      expect(read(after.anchorX), closeTo(read(before.anchorX) + delta, 1e-6));
      expect(read(after.positionX), closeTo(read(before.positionX), 1e-6));
      expect(read(after.positionY), closeTo(read(before.positionY) + delta * 1.5, 1e-6));
      project.undo();
      expect(layer.getInfo().transform.positionY, before.positionY);
      expect(layer.getEffects(), isEmpty);
      layer.setTransforms(props: const [BridgeTransformProp.anchorX],
          values: const [BridgeScalar.static_(11)]);
      crop();
      expect(read(layer.getInfo().transform.anchorX), 11);
      expect(layer.getInfo().transform.positionY, before.positionY);
    } finally {
      project.close();
    }
  });

  testWidgets('Transform crops stay with their picture and never replace a separate Crop',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState, project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final layer = comp.addSequenceLayer();
    final solid = comp.cutInsertSolid(
        definition: const BridgeSolidDef(name: 'Picture', width: 800, height: 600,
            colour: BridgeColourRgba(r: 1, g: 0, b: 0, a: 1)),
        target: layer.internallayerId, startFrame: 0, endFrame: 60);
    layer.addClipEffect(clip: solid.clip, name: 'crop');
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.model.refresh();
    ui.selectTimelineClip(layer, solid.clip);
    final EffectTarget target = (layer: layer, clip: solid.clip);
    final history = project.historyEntries().length;
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(state: session.state, uiState: ui,
        size: const Size(1400, 900), shape: ThemeShape.lantern,
        child: const Row(children: [
          Expanded(child: EffectControlsPanelFrb()),
          Expanded(child: ViewerPanelFrb()),
        ])));
    await tester.pumpAndSettle();
    final crop = find.byKey(const ValueKey('transform-crop'));
    await tester.ensureVisible(crop);
    await tester.pumpAndSettle();
    await tester.tap(crop);
    await tester.pumpAndSettle();
    expect(ui.selectedProperties.value, contains(target.cropPath));
    expect(project.historyEntries().length, history);
    final grip = find.byKey(ValueKey('viewer-crop-${target.emptyCrop.id}-left'));
    await settleFrb(tester, until: () => grip.evaluate().isNotEmpty);
    final viewer = find.byType(ViewerGizmoLayer);
    final before = tester.widget<ViewerGizmoLayer>(viewer).boxes.singleWhere((b) => b.clipId == solid.clip);
    final drag = await tester.startGesture(tester.getCenter(grip), kind: PointerDeviceKind.mouse);
    for (var tick = 0; tick < 6; tick++) {
      await drag.moveBy(const Offset(6, 0));
      await tester.pump();
    }
    await drag.up();
    await tester.pumpAndSettle();
    final stack = target.instances().where((fx) => fx.getInfo().name == 'crop').toList();
    expect(stack, hasLength(2));
    expect(stack.first.getInfo().transformCrop, isTrue);
    expect(stack.last.getInfo().transformCrop, isFalse);
    expect(stack.last.getValue(id: 'left'), const BridgeEffectValue.float(BridgeScalar.static_(0)));
    final after = tester.widget<ViewerGizmoLayer>(viewer).boxes.singleWhere((b) => b.clipId == solid.clip);
    final left = ((stack.first.getValue(id: 'left') as BridgeEffectValue_Float).field0 as BridgeScalar_Static).field0;
    expect(left, greaterThan(0));
    expect(after.frameRect.left, closeTo(800 * left / 100, 1e-5));
    expect(after.map.ax, closeTo(after.frameRect.center.dx, 1e-5));
    expect((after.corners[1] - before.corners[1]).distance, lessThan(0.001));
    expect(after.contains(before.corners[0]), isFalse);
    final edge = after.handleAt(GizmoHandle.left);
    final scaled = scaleForGizmoHandle(box: after, handle: GizmoHandle.left,
        pointer: edge, uniform: false);
    expect(scaled.$1, closeTo(after.map.sx * 100, 1e-5));
    expect(layer.getEffects(), isEmpty);
    expect(project.historyEntries().length, history + 1);
    project.undo();
    expect(target.instances().where((fx) => fx.getInfo().transformCrop), isEmpty);
  });

  testWidgets('a Transform effect handle edits only the chosen stack and undoes once',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState, project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final layer = comp.addSequenceLayer();
    final solid = comp.cutInsertSolid(
        definition: const BridgeSolidDef(name: 'Picture', width: 800, height: 600,
            colour: BridgeColourRgba(r: 1, g: 0, b: 0, a: 1)),
        target: layer.internallayerId, startFrame: 0, endFrame: 60);
    layer.addClipEffect(clip: solid.clip, name: 'transform');
    layer.addEffect(name: 'transform');
    ui.setSelectedComp(comp);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.model.refresh();
    final original = layer.getTransform();
    final picture = layer.getClips().single.placementTransform!.transform;
    for (final clip in [solid.clip, null]) {
      final EffectTarget target = (layer: layer, clip: clip);
      if (clip == null) {
        ui.clearTimelineClips();
        ui.setSelection([layer]);
      } else {
        ui.selectTimelineClip(layer, clip);
      }
      BridgeEffectInstance selected() => target.instances().singleWhere(
          (fx) => fx.id() != clip && fx.getInfo().name == 'transform');
      final effect = selected().id();
      final path = '${target.path}/effects/$effect/scale_x';
      final multiply = BridgeAnimationLane(linked:false,
          id: UuidValue.fromString(const Uuid().v4()), name: '', enabled: true,
          blend: BridgeLaneBlend.multiply, value: const BridgeScalar.static_(100),
          weight: const BridgeScalar.static_(100));
      expect(changeLanes(ui, path, (lanes, _) => lanes.add(multiply)), isTrue);
      ui.model.refresh();
      ui.animationTargets.focus(lanePath(path, multiply, false));
      ui.setEffectSelection(layer, [effect], clip: clip);
      await tester.pumpWidget(hostPanel(
          state: session.state, uiState: ui,
          shape: clip == null ? ThemeShape.studio : ThemeShape.lantern,
          child: const ViewerPanelFrb()));
      await tester.pumpAndSettle();
      final viewer = find.byType(ViewerGizmoLayer);
      final box = tester.widget<ViewerGizmoLayer>(viewer).boxes.singleWhere((b) => b.id == layer.internallayerId);
      expect(box.transformEffect, effect);
      final before = selected().getValue(id: 'scale_x');
      final corner = tester.getTopLeft(viewer) + box.handleAt(GizmoHandle.bottomRight);
      await tester.dragFrom(corner - const Offset(2, 2), const Offset(-45, -32));
      await tester.pumpAndSettle();
      final after = selected().getValue(id: 'scale_x') as BridgeEffectValue_Float;
      expect(after.field0.baseCurve, (before as BridgeEffectValue_Float).field0.baseCurve);
      expect(after.field0.lanes.single.value, isNot(multiply.value));
      expect(layer.getTransform(), original);
      expect(layer.getClips().single.placementTransform!.transform, picture);
      project.undo();
      ui.model.refresh();
      expect(selected().getValue(id: 'scale_x'), before);
    }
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
    final mark = find.byKey(ValueKey('viewer-fx-point-c:$clip/$id/centre_x'));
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

    expect(ui.addEffect(row, 'crop', clip: clip), isTrue);
    BridgeEffectInstance crop() => row.getClipEffects(clip: clip, onCompClock: false).last;
    final cropId = crop().id();
    ui.model.refresh();
    ui.setEffectSelection(row, [cropId], clip: clip);
    await tester.pumpAndSettle();
    for (final name in ['left', 'radius']) {
      final grip = find.byKey(ValueKey('viewer-crop-$cropId-$name'));
      final cropDrag = await tester.startGesture(tester.getCenter(grip), kind: PointerDeviceKind.mouse);
      for (var tick = 0; tick < 6; tick++) {
        await cropDrag.moveBy(const Offset(6, 3));
        await tester.pump();
      }
      await cropDrag.up();
      await tester.pumpAndSettle();
      double value() => ((crop().getValue(id: name) as BridgeEffectValue_Float).field0
          as BridgeScalar_Static).field0;
      expect(value(), greaterThan(0));
      session.state.project!.undo();
      expect(value(), 0);
      ui.model.refresh();
      await tester.pumpAndSettle();
    }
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
    expect(ui.model.placement(right.toString())!.clip.programmeKeys(ui.model.fps)
        .map((frame) => frame.round()), contains(130));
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
