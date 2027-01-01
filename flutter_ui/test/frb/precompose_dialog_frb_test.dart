// The Pre-compose dialogue (docs/07 §13.4).
//
// The dialogue's job is to turn two questions into the four arguments the
// engine call takes, so what is worth testing is that each answer reaches the
// document: attributes left behind or moved, the new comp trimmed to the
// selection or as long as this one, and the remembered answers coming back the
// next time it opens. The engine's own behaviour is covered on the Rust side;
// these drive the real bridge, so a wrong argument shows up as a wrong
// document rather than a passing mock.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/precompose_dialog_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  Future<
      ({
        CompositionReference comp,
        List<LayerReference> layers,
        Workspace workspace,
      })> open(
    WidgetTester tester, {
    int layerCount = 1,
  }) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    for (var i = 0; i < layerCount; i++) {
      comp.addSolidLayer();
    }
    final layers = comp.getLayers();
    p.uiState.setSelection(layers);

    await tester.pumpWidget(hostPanel(
      child: Builder(
        builder: (context) => GestureDetector(
          key: const ValueKey('open'),
          behavior: HitTestBehavior.opaque,
          onTap: () => showPrecomposeDialogFrb(
            context: context,
            comp: comp,
            selectedLayers: layers,
            ui: p.uiState,
            workspace: p.uiState.workspace,
          ),
          child: const SizedBox(width: 200, height: 40),
        ),
      ),
      state: p.state,
      uiState: p.uiState,
    ));
    await tester.tap(find.byKey(const ValueKey('open')));
    await tester.pumpAndSettle();
    return (comp: comp, layers: layers, workspace: p.uiState.workspace);
  }

  CompositionReference sourceComp(LayerReference layer) {
    final item = layer.getSourceItem();
    if (item case ItemReference_Composition(:final field0)) return field0;
    throw StateError('a Precomp layer draws from a composition');
  }

  testWidgets('moving the attributes packs the layers whole', (tester) async {
    final it = await open(tester, layerCount: 2);
    it.workspace.precomposeMoveAttributes = false;

    await tester.tap(find.byKey(const ValueKey('precompose-move')));
    await tester.enterText(
        find.byKey(const ValueKey('precompose-name')), 'Packed');
    await tester.tap(find.byKey(const ValueKey('precompose-confirm')));
    await tester.pumpAndSettle();

    final after = it.comp.getLayers();
    expect(after.length, 1, reason: 'both layers went into the new comp');
    expect(after.single.getName(), 'Packed');
    expect(sourceComp(after.single).getLayers().length, 2);
    expect(it.workspace.precomposeMoveAttributes, isFalse,
        reason: 'what one layer was last given is kept');
  });

  /// The choice is only offered for one layer, and it is the whole point of the
  /// option: the attributes stay on the layer left standing here.
  testWidgets('leaving the attributes keeps the effect on the Precomp layer',
      (tester) async {
    final it = await open(tester);
    it.layers.single.addEffect(name: 'blur');

    await tester.tap(find.byKey(const ValueKey('precompose-leave')));
    await tester.tap(find.byKey(const ValueKey('precompose-confirm')));
    await tester.pumpAndSettle();

    final precomp = it.comp.getLayers().single;
    expect(precomp.getEffects().length, 1, reason: 'the effect stayed behind');
    expect(sourceComp(precomp).getLayers().single.getEffects(), isEmpty,
        reason: 'and did not travel too, which would apply it twice');
  });
  testWidgets(
      'Cut precomposes only the selected clip and undo restores its neighbours',
      (tester) async {
    final session = freshProject();
    final ui = session.uiState;
    final project = session.state.project!;
    final comp = project.newComposition(name: 'Programme');
    final source = project.newComposition(name: 'Scene');
    final solid = source.addSolidLayer();
    final row = comp.addSequenceLayer();
    final step = source.durationFrames();
    for (final at in [0, step, step * 2]) {
      expect(comp.cutPlaceComp(comp: source, target: row, atFrame: at),
          BridgeCutResult.done);
    }
    List<BridgeClip> inTimelineOrder() => [...row.getClips()]
      ..sort((a, b) => a.startFrame.compareTo(b.startFrame));
    final before = inTimelineOrder();
    Object timing(BridgeClip c) =>
        (c.id, c.source, c.startFrame, c.endFrame, c.sourceIn, c.sourceOut);
    ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
    ui.setSelectedComp(comp);
    ui.selectTimelineClip(row, before[1].id);
    await tester.pumpWidget(hostPanel(
      state: session.state,
      uiState: ui,
      child: Builder(
          builder: (context) => GestureDetector(
                key: const ValueKey('open'),
                behavior: HitTestBehavior.opaque,
                onTap: () => showPrecomposeDialogFrb(
                    context: context,
                    comp: comp,
                    selectedLayers: [row],
                    selectedClips: ui.selectedCutPlacements,
                    ui: ui,
                    workspace: ui.workspace),
                child: const SizedBox(width: 200, height: 40),
              )),
    ));
    final history = project.historyEntries().length;
    await tester.tap(find.byKey(const ValueKey('open')));
    await tester.pumpAndSettle();
    await tester.enterText(
        find.byKey(const ValueKey('precompose-name')), 'Bumper');
    await tester.tap(find.byKey(const ValueKey('precompose-confirm')));
    await tester.pumpAndSettle();
    final clips = inTimelineOrder();
    expect(clips, hasLength(3));
    expect(timing(clips.first), timing(before.first));
    expect(timing(clips.last), timing(before.last));
    expect(clips[1].startFrame, step);
    expect(clips[1].endFrame, step * 2);
    expect(ui.cutClip.value?.clip, clips[1].id);
    final nested = comp.cutClipToComposition(clip: clips[1].id)!;
    expect(nested.getSettings().name, 'Bumper');
    expect(
        nested.getLayers().single.getClips().single.source, source.internalid);
    expect(source.getLayers().single, solid);
    expect(project.historyEntries(), hasLength(history + 1));
    project.undo();
    expect(inTimelineOrder().map(timing), before.map(timing));
    await tester.pumpWidget(const SizedBox.shrink());
  });
}
