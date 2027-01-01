import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

typedef _Scene = ({
  LumitState state,
  LumitUiState uiState,
  CompositionReference comp,
  LayerReference layer,
});

typedef _Off = ({
  UuidValue id,
  List<String> open,
  String param,
  String why,
  VoidCallback allow,
});

_Scene _scene() {
  final p = freshProject();
  final comp = p.state.project!.newComposition(name: 'Scene');
  final layer = comp.addSolidLayer();
  p.uiState.setSelectedComp(comp);
  return (state: p.state, uiState: p.uiState, comp: comp, layer: layer);
}

_Off _glow(UuidValue id, List<String> open, LayerReference layer,
        List<BridgeEffectInstance> Function() stack) =>
    (
      id: id,
      open: open,
      param: 'edge_width',
      why: l10n.tipGreyedWhenIs('Glow from', 'Edges'),
      allow: () => layer.setEffects(
          effects: stack()
            ..first.setValue(
                id: 'glow_from', value: const BridgeEffectValue.choice(1))),
    );

_Off _onLayer(_Scene p) {
  p.layer.addEffect(name: 'glow');
  final id = p.layer.getEffects().single.id();
  final layer = '${p.layer.internallayerId}';
  return _glow(id, [layer, effectsPath(layer), effectPath(layer, '$id')],
      p.layer, p.layer.getEffects);
}

_Off _onGroup(_Scene p) {
  final group = p.comp
      .groupLayers(layerIds: [p.layer.internallayerId], name: 'Band');
  p.comp.addGroupEffect(group: group, name: 'glow');
  final id = p.comp.getGroupEffects(group: group).single.id();
  final root = groupFoldPrefix(group);
  return _glow(
      id,
      [root, groupParamsPath(group), effectsPath(root), effectPath(root, '$id')],
      p.layer,
      () => p.comp.getGroupEffects(group: group));
}

_Off _onClip(_Scene p) {
  final made = p.comp.createArtwork(
      artwork: const BridgeArtwork.title(name: 'Title'),
      span: const BridgeArtworkSpan(startFrame: 0, endFrame: 80));
  final clip = made.clip!;
  made.row.addClipEffect(clip: clip, name: 'glow');
  List<BridgeEffectInstance> stack() =>
      made.row.getClipEffects(clip: clip, onCompClock: true);
  final id = stack().single.id();
  final root = clipFoldPrefix(clip);
  p.uiState.workspace.applyWorkspacePreset(WorkspacePreset.edit);
  p.uiState.model.refresh();
  p.uiState.selectTimelineClip(made.row, clip);
  return _glow(id, [root, effectsPath(root), effectPath(root, '$id')],
      made.row, stack);
}

_Off _onDriver(_Scene p) {
  final made = p.layer.newDriver(name: 'beat_trigger');
  final id = made.id();
  p.layer.setGraph(drivers: [made], wiring: p.layer.getGraph().wiring);
  final layer = '${p.layer.internallayerId}';
  return (
    id: id,
    open: [layer, driversPath(layer), driverPath(layer, '$id')],
    param: 'band',
    why: l10n.tipGreyedUnlessIs('Events', ''),
    allow: () => p.layer.setGraph(
        drivers: p.layer.getGraphDrivers()
          ..first.setValue(
              id: 'events', value: const BridgeEffectValue.choice(1)),
        wiring: p.layer.getGraph().wiring),
  );
}

Future<void> _mount(WidgetTester tester, _Scene p, List<String> open,
    {Widget panel = const TimelinePanelFrb()}) async {
  const size = Size(1280, 900);
  tester.view
    ..physicalSize = size
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  p.uiState.folds.timelineOpen.addAll(open);
  p.uiState.model.refresh();
  await tester.pumpWidget(hostPanel(
      state: p.state, uiState: p.uiState, size: size, child: panel));
  await settleFrb(tester, minRounds: 4);
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  for (final (where, make) in [
    ('an effect', _onLayer),
    ("a group's effect", _onGroup),
    ("a clip's effect", _onClip),
    ('a driver', _onDriver),
  ]) {
    testWidgets('a Timeline row ruled out on $where is switched off',
        (tester) async {
      final p = _scene();
      final off = make(p);
      await _mount(tester, p, off.open);
      final row = find.byKey(ValueKey<String>('tl-fx-${off.id}-${off.param}'));
      final reason = find.descendant(
          of: row,
          matching: find.byWidgetPredicate(
              (w) => w is LumitTooltip && w.message == off.why));
      Iterable<FocusNode> stops() =>
          FocusManager.instance.rootScope.traversalDescendants.where((n) =>
              n.context
                  ?.findAncestorWidgetOfExactType<EffectParamRowFrb>()
                  ?.key ==
              tester.widget(row).key);

      expect(reason, findsWidgets);
      expect(await drawnBright(tester, row), isFalse);
      expect(stops(), isEmpty);
      final revision = p.comp.documentRevision();
      await tester.drag(
          find.descendant(of: row, matching: find.byType(Inert)).last,
          const Offset(40, 0),
          warnIfMissed: false);
      await tester.pumpAndSettle();
      expect(p.comp.documentRevision(), revision);

      off.allow();
      p.uiState.model.refresh();
      await tester.pump();
      expect(reason, findsNothing);
      expect(await drawnBright(tester, row), isTrue);
      expect(stops(), isNotEmpty);
    });
  }

  testWidgets('searching Effect controls keeps a ruled-out row switched off',
      (tester) async {
    final p = _scene();
    final off = _onLayer(p);
    p.uiState.setSelection([p.layer]);
    await _mount(tester, p, const [], panel: const EffectControlsPanelFrb());
    final row = find.byKey(ValueKey<String>('fx-row-${off.id}-${off.param}'));
    expect(tester.widget<EffectParamRowFrb>(row).enabled, isFalse);
    await tester.tap(find.byKey(const ValueKey('fx-filter-mark')));
    await tester.pumpAndSettle();
    await tester.enterText(
        find.descendant(
            of: find.byKey(const ValueKey('fx-filter')),
            matching: find.byType(EditableText)),
        'edge');
    await tester.pumpAndSettle();
    expect(tester.widget<EffectParamRowFrb>(row).enabled, isFalse);
  });
}
