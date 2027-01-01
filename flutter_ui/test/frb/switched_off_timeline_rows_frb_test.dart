import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:lumit_flutter/panels/graph_clipboard.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show copySelectionFrb;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/lens.dart';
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

  testWidgets('keys on a switched-off row are all there and can all be edited',
      (tester) async {
    final p = _scene();
    final off = _onLayer(p);
    BridgeScalar keyed(List<(int, double)> keys) => BridgeScalar.keyframed([
          for (final (frame, value) in keys)
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: frame),
              value: value,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]);
    final lane = UuidValue.fromString(const Uuid().v4());
    p.layer.setEffects(
        effects: p.layer.getEffects()
          ..first.setValue(
              id: off.param,
              value: BridgeEffectValue.float(BridgeScalar.layered(
                  keyed([(600, 4), (2400, 9)]), [
                BridgeAnimationLane(
                    id: lane,
                    name: '',
                    enabled: true,
                    linked: false,
                    blend: BridgeLaneBlend.additive,
                    value: keyed([(600, 1), (2400, 2)]),
                    weight: const BridgeScalar.static_(100)),
              ]))));
    final path = '${off.open.last}/${off.param}';
    p.uiState.setSelection([p.layer]);
    p.uiState.activePane.value = Panel.timeline.pane();
    await _mount(tester, p, [...off.open, '$path/lane']);

    BridgeScalar_Layered held() =>
        (p.layer.getEffects().single.getValue(id: off.param)
                as BridgeEffectValue_Float)
            .field0 as BridgeScalar_Layered;
    List<(int, double)> keysOf(BridgeScalar scalar) => [
          for (final k in (scalar as BridgeScalar_Keyframed).field0)
            (p.comp.frameAtTime(time: k.time), k.value)
        ];
    List<(int, double)> keys() => keysOf(held().field0);
    List<(int, double)> laneKeys() => keysOf(held().field1.single.value);

    final row = find.byKey(ValueKey<String>('tl-fx-${off.id}-${off.param}'));
    final lanePath = '$path/lane/$lane/value';
    final laneField = find.byKey(ValueKey<String>('animation-$lanePath-0'));
    Finder key(String path, int index) =>
        find.byKey(ValueKey<String>('tl-key-$path#$index'));
    Future<void> tryControls(String path, String rowKey) async {
      for (final button in ['stopwatch', 'toggle', 'next', 'prev']) {
        await tester.tap(
            find.byKey(ValueKey<String>('kf-$button-$rowKey')),
            warnIfMissed: false);
        await tester.pumpAndSettle();
      }
    }

    p.uiState.playheadFrame.value = 1200;
    await settleFrb(tester);
    expect(tester.widget<EffectParamRowFrb>(row).enabled, isFalse);
    final revision = p.comp.documentRevision();
    await tryControls(path, '${off.id}-${off.param}');
    await tryControls(lanePath, lanePath);
    await tester.drag(laneField, const Offset(40, 0), warnIfMissed: false);
    await tester.drag(
        find.byKey(ValueKey<String>('fx-float-${off.id}-${off.param}')),
        const Offset(40, 0),
        warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(p.comp.documentRevision(), revision);
    expect(p.uiState.playheadFrame.value, 1200);
    expect(find.byKey(ValueKey<String>('animation-menu-$path-add')),
        findsNothing);
    await tester.tap(row, buttons: kSecondaryButton);
    await settleFrb(tester);
    expect(find.byKey(const ValueKey('param-menu-stop')), findsOneWidget);
    closeLumitPopups();
    await tester.pumpAndSettle();

    for (final (path, read) in [(path, keys), (lanePath, laneKeys)]) {
      final before = read();
      expect(key(path, 0), findsOneWidget);
      expect(key(path, 1), findsOneWidget);

      await tester.tap(key(path, 0));
      await tester.pumpAndSettle();
      graphKeyClipboard = const [];
      expect(copySelectionFrb(p.uiState), isTrue);
      expect(graphKeyClipboard.single.keys, hasLength(1));

      await tester.drag(key(path, 0), const Offset(60, 0));
      await tester.pumpAndSettle();
      final moved = read();
      expect(moved.first.$1, greaterThan(before.first.$1));
      expect(moved.first.$2, before.first.$2);
      expect(moved.last, before.last);

      await tester.tap(key(path, 0));
      await tester.pumpAndSettle();
      expect(p.uiState.deleteClaim!(), isTrue);
      await settleFrb(tester);
      expect(read(), [before.last]);

      p.state.undo();
      await settleFrb(tester);
      expect(read(), moved);
    }

    final every = [keys(), laneKeys()];
    off.allow();
    p.uiState.model.refresh();
    await settleFrb(tester);
    expect([keys(), laneKeys()], every);
    expect(key(path, 0), findsOneWidget);
    expect(key(lanePath, 0), findsOneWidget);
    expect(find.byKey(ValueKey<String>('animation-menu-$path-add')),
        findsOneWidget);
    for (final (rowKey, read) in [
      ('${off.id}-${off.param}', keys),
      (lanePath, laneKeys)
    ]) {
      await tester.tap(find.byKey(ValueKey<String>('kf-toggle-$rowKey')));
      await settleFrb(tester);
      expect(read(), hasLength(3));
    }
  });

  for (final onGroup in [false, true]) {
    testWidgets(
        "a row a camera takes over on a ${onGroup ? 'group' : 'layer'} reads "
        'the same in both panels', (tester) async {
      final p = _scene();
      final UuidValue? group;
      if (onGroup) {
        group = p.comp
            .groupLayers(layerIds: [p.layer.internallayerId], name: 'Band');
        p.comp.setGroupPassThrough(group: group, enabled: false);
        p.comp.addGroupEffect(group: group, name: 'dof_pro');
      } else {
        group = null;
        p.layer.addEffect(name: 'dof_pro');
      }
      List<BridgeEffectInstance> stack() => group == null
          ? p.layer.getEffects()
          : p.comp.getGroupEffects(group: group);
      final id = stack().single.id();
      final camera = p.comp.addCameraLayer();
      void drive(bool drives) => camera.setCameraSettingsAndLens(
          settings: camera.getCameraSettings()!,
          lens: BridgeCameraLensChoice(
              drives: drives, lensModel: 17, character: 1));
      drive(true);
      p.uiState.setSelection([p.layer]);
      p.uiState.selectedGroupHeader.value = group;
      final root = group == null
          ? '${p.layer.internallayerId}'
          : groupFoldPrefix(group);
      await _mount(
          tester,
          p,
          [
            root,
            if (group != null) groupParamsPath(group),
            effectsPath(root),
            effectPath(root, '$id'),
          ],
          panel: const Row(children: [
            SizedBox(width: 760, child: TimelinePanelFrb()),
            Expanded(child: EffectControlsPanelFrb()),
          ]));

      Map<String, (bool, BridgeEffectValue?)> rows(String prefix) => {
            for (final row in tester.widgetList<EffectParamRowFrb>(
                find.byWidgetPredicate((w) =>
                    w is EffectParamRowFrb && '${w.key}'.contains('$prefix-$id-'))))
              row.param.id: (row.enabled, row.value),
          };
      void same() {
        final cards = rows('fx-row');
        final timeline = rows('tl-fx')
          ..removeWhere((id, _) => !cards.containsKey(id));
        expect(timeline, isNotEmpty);
        expect(timeline, {for (final id in timeline.keys) id: cards[id]});
      }

      final stop = find.byKey(ValueKey<String>('tl-fx-$id-fstop'));
      final own = stack().single.getValue(id: 'fstop');
      same();
      for (final param in ['lens_model', 'fstop', 'focus_m', 'focal_mm']) {
        expect(rows('tl-fx')[param]!.$1, isFalse, reason: param);
      }
      expect(rows('tl-fx')['fstop']!.$2, isNot(own));
      expect(await drawnBright(tester, stop), isFalse);
      final revision = p.comp.documentRevision();
      await tester.drag(
          find.byKey(ValueKey<String>('fx-float-$id-fstop')).first,
          const Offset(40, 0),
          warnIfMissed: false);
      await tester.pumpAndSettle();
      expect(p.comp.documentRevision(), revision);

      for (final change in [
        () => drive(false),
        () => drive(true),
        () => p.layer.setEffects(
            effects: stack()
              ..first.setValue(
                  id: 'ignore_camera',
                  value: const BridgeEffectValue.bool(true))),
      ]) {
        change();
        p.uiState.model.refresh();
        await settleFrb(tester);
        same();
      }
      expect(rows('tl-fx')['fstop'], (true, own));
      expect(await drawnBright(tester, stop), isTrue);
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
