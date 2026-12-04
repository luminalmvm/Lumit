import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/audio_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeSpan;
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
    await show(const EffectControlsPanelFrb());
    await tester.tap(find.text('Open graph'));
    await tester.pump();
    expect(ui.workspace.activePreset, WorkspacePreset.nodes);
    expect(ui.clipGraph.value, graph);
    ui.clipGraph.value = null;
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.nodes);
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

    await tester.tap(find.text('Return to Cut'));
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
}
