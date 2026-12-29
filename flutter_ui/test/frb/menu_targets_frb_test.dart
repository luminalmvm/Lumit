import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_commands.dart';
import 'package:lumit_flutter/panels/graph_channels.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart'
    show clipFoldPrefix, masksPath, retimePath;
import 'package:lumit_flutter/panels/retime_commands.dart';
import 'package:lumit_flutter/panels/shots_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_layer_menu_frb.dart';
import 'package:lumit_flutter/panels/timeline_mask_rows_frb.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart' show featherFollowing;
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show trimCompAction;
import 'package:lumit_flutter/shell/menu_layer_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/source_asks.dart';
import 'package:lumit_flutter/widgets/controls.dart' show DragValueField;
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

Future<BuildContext> _host(WidgetTester tester, ({LumitState state, LumitUiState uiState}) p) async {
  late BuildContext context;
  await tester.pumpWidget(hostPanel(
    state: p.state,
    uiState: p.uiState,
    child: Builder(builder: (c) {
      context = c;
      return const SizedBox();
    }),
  ));
  return context;
}

void main() {
  setUpAll(initEngineForTests);

  testWidgets('Ramp and Freeze frame reach a clip in a slowed group',
      (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final project = p.state.project!;
    final inner = project.newComposition(name: 'Inner');
    final comp = project.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    comp.cutPlaceComp(comp: inner, atFrame: 60);
    final layer = comp.getLayers().single;
    comp.editSelection(action:BridgeSelectionEdit.stretch(
      clips:[layer.getClips().single.id], frames:60, fromStart:false, ripple:false,linked:false));
    final group = comp.createLayerGroup(name: 'Slow');
    comp.moveGroupEntries(
        entries: [layer.internallayerId],
        target: group,
        drop: BridgeGroupDrop.inside);
    final fps = ui.model.fps;
    comp.setGroupRetime(
        group: group,
        enabled: true,
        value: BridgeScalar.keyframed([
          for (final (frame, value) in [(0, 0.0), (240, 120 / fps)])
            BridgeKeyframe(
                time: comp.timeOfFrame(frame: frame),
                value: value,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear()),
        ]));
    clearGroupClocks();
    ui.model.refresh();
    RetimeClip clip() => (layer: layer, clip: layer.getClips().first);
    expect((clip().clip.startFrame, clip().clip.endFrame), (60, 120));
    ui.playheadFrame.value = 150;
    final context = await _host(tester, p);
    rampClips(context, [clip()], 50, 20, SpeedCurve.linear);
    expect(
        keysOf(clip().clip.retime!).map((k) => rationalSeconds(k.time) * fps),
        containsAll([closeTo(15, .01), closeTo(25, .01)]));
    freezeClips(context, [clip()]);
    expect(layer.getClips().length, greaterThan(1));
    clearGroupClocks();
  });

  testWidgets('Enable Retime keeps the Retime a selected layer has',
      (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final project = p.state.project!;
    final inner = project.newComposition(name: 'Inner');
    final comp = project.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    final plain = comp.addPrecompLayer(comp: inner);
    final ramped = comp.addPrecompLayer(comp: inner);
    ramped.toggleRetimeProperty();
    ramped.stretch(speedPercent: 50);
    ui.model.refresh();
    ui.setSelection([plain, ramped]);
    final was = ramped.getRetimeProperty();
    final context = await _host(tester, p);
    layerMenuEntries(context, p.state, ui,
            ui.model.byId(plain.internallayerId)!)
        .firstWhere((e) => e.label == l10n.retime)
        .children!
        .firstWhere((e) => e.label == l10n.menuEnableRetime)
        .onPressed!();
    expect(plain.getRetimeProperty(), isNotNull);
    expect(ramped.getRetimeProperty(), was);
    project.undo();
    expect(plain.getRetimeProperty(), isNull);
  });

  testWidgets('Speed graph opens the clip under the playhead, or the layer',
      (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final project = p.state.project!;
    final inner = project.newComposition(name: 'Inner');
    final comp = project.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    comp.cutPlaceComp(comp: inner, atFrame: 0);
    final row = comp.getLayers().single;
    comp.editSelection(
        action: BridgeSelectionEdit.razor(
            layers: [row], atFrame: 40, linked: false));
    final plain = comp.addPrecompLayer(comp: inner);
    ui.model.refresh();
    ui.setSelection([]);
    final context = await _host(tester, p);
    expect(speedGraphRow(context, ui), isNull);
    ui
      ..setSelection([row])
      ..playheadFrame.value = 60;
    speedGraphRow(context, ui)!();
    final [left, right] = row.getClips();
    expect((left.retimed, right.retimed), (false, true));
    expect(ui.selectPropertyRequest.value,
        retimePath(clipFoldPrefix(right.id)));
    ui.model.refresh();
    ui.setSelection([plain]);
    speedGraphRow(context, ui)!();
    expect(plain.getRetimeProperty(), isNotNull);
    expect(ui.selectPropertyRequest.value,
        retimePath('${plain.internallayerId}'));
    expect(ui.selectPropertyShowsSpeed, isTrue);

    ui.model.refresh();
    BridgeLayerEntry entry(LayerReference l) => ui.model.heldLayers
        .singleWhere((e) => e.layer.internallayerId == l.internallayerId);
    ui.setSelection([plain, row]);
    speedGraphRow(context, ui, on: entry(row))!();
    expect(ui.selectPropertyRequest.value,
        retimePath(clipFoldPrefix(right.id)));

    project.newComposition(name: 'Ink').addSolidLayer();
    Iterable<ItemReference> under(List<ItemReference> items) => items.expand(
        (i) => i is ItemReference_Folder ? under(i.field0.getChildren()) : [i]);
    comp.cutPlaceSolid(
        target: row,
        solid: under(project.getItems())
            .whereType<ItemReference_Solid>()
            .first
            .field0,
        atFrame: 400);
    ui.model.refresh();
    final solid = row.getClips().singleWhere((c) => c.solid != null);
    ui.selectTimelineClips({'${solid.id}'}, primary: '${solid.id}');
    expect(speedGraphRow(context, ui, on: entry(row)), isNull);
  });

  testWidgets('a layer\'s menu asks for a speed, and for how long to freeze',
      (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    final layer = comp.addPrecompLayer(
        comp: project.newComposition(name: 'Inner'));
    ui.model.refresh();
    ui.setSelection([layer]);
    ui.scrubTo(10);
    final context = await _host(tester, p);
    BridgeLayerEntry entry() => ui.model.byId(layer.internallayerId)!;
    Future<void> pick(String label) async {
      layerMenuEntries(context, p.state, ui, entry())
          .firstWhere((e) => e.label == l10n.retime)
          .children!
          .firstWhere((e) => e.label == label)
          .onPressed!();
      await tester.pumpAndSettle();
    }

    final out = entry().info.outFrame;
    await pick(l10n.menuClipSpeed);
    await tester.tap(find.byKey(const ValueKey('speed-chip-50')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('stretch-confirm')));
    await tester.pumpAndSettle();
    expect(averageSpeed(entry(), ui.model.fps), closeTo(50, .1));
    expect(entry().info.outFrame, out);

    await pick(l10n.cutFreezeFrame);
    tester
        .widget<DragValueField>(find.byKey(const ValueKey('hold-length')))
        .onChanged(3);
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('hold-go')));
    await tester.pumpAndSettle();
    expect(ui.workspace.interface.retimeHoldSeconds, 3);
    final keys = retimeKeysOf(entry());
    expect(evaluateKeys(keys, 10 / ui.model.fps),
        closeTo(evaluateKeys(keys, 2.9), 1e-3));
  });

  testWidgets('a layer that takes no new speed keeps no other from it',
      (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final project = p.state.project!;
    final inner = project.newComposition(name: 'Inner');
    final comp = project.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    final layers = [for (var i = 0; i < 3; i++) comp.addPrecompLayer(comp: inner)];
    final [plain, locked, worked] = layers;
    worked
      ..toggleRetimeProperty()
      ..setRetimeProperty(
          value: const BridgeScalar.expression(
              'time * 2', BridgeExpressionLanguage.javaScript));
    locked.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
    plain.toggleRetimeProperty();
    ui.model.refresh();
    ui.setSelection(layers);
    ui.scrubTo(10);
    final context = await _host(tester, p);
    setSpeedAtPlayhead(context, retimeTargets(ui), 50);
    expect(keysOf(plain.getRetimeProperty()!), hasLength(greaterThan(2)));
    expect(worked.getRetimeProperty(), isA<BridgeScalar_Expression>());
    ui.model.refresh();
    setLayersSpeed(context, retimeTargets(ui), 50);
    expect(keysOf(plain.getRetimeProperty()!), hasLength(2));
    expect(keysOf(worked.getRetimeProperty()!), hasLength(2));
    expect(locked.getRetimeProperty(), isNull);
    expect(p.state.notice.value, isNull);
  });

  testWidgets('a reversed layer starts on its last frame', (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final project = p.state.project!;
    final inner = project.newComposition(name: 'Inner');
    final comp = project.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    final layer = comp.addPrecompLayer(comp: inner);
    ui.model.refresh();
    final context = await _host(tester, p);
    BridgeLayerEntry entry() => ui.model.byId(layer.internallayerId)!;
    final fps = ui.model.fps;
    final last = entry().info.outFrame.toInt() - 1;
    double at(int frame) => evaluateKeys(retimeKeysOf(entry()), frame / fps);
    reverseLayers(context, [entry()]);
    ui.model.refresh();
    expect(at(0) * fps, closeTo(last, 1e-3));
    expect(at(last) * fps, closeTo(0, 1e-3));
    reverseLayers(context, [entry()]);
    ui.model.refresh();
    expect(at(0) * fps, closeTo(0, 1e-3));
    expect(at(last) * fps, closeTo(last, 1e-3));
    reverseLayers(context, [entry()]);
    ui.model.refresh();
    resetSpeed(context, [entry()]);
    ui.model.refresh();
    expect(at(0) * fps, closeTo(0, 1e-3));
    expect(at(last) * fps, closeTo(last, 1e-3));
  });

  testWidgets('the path keyframe row keys every selected mask before it '
      'removes any', (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final comp = p.state.project!.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    final layer = comp.addSolidLayer();
    const corner = BridgeVertex(
        x: 0, y: 0, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0);
    final ids = [
      for (var i = 0; i < 2; i++) UuidValue.fromString(const Uuid().v4()),
    ];
    for (final id in ids) {
      layer.addMask(
          mask: BridgeMask(
        id: id,
        name: 'Mask',
        vertices: const [corner, corner, corner],
        closed: true,
        inverted: false,
        opacity: const BridgeScalar.static_(100),
        feather: const BridgeScalar.static_(0),
        vertexFeather: const [],
        expansion: const BridgeScalar.static_(0),
        mode: BridgeMaskMode.add,
        pathKeys: const [],
      ));
    }
    layer.toggleMaskPathKey(id: ids[0], time: comp.timeOfFrame(frame: 0));
    ui.model.refresh();
    final owner = '${layer.internallayerId}';
    ui.selectedProperties.value = [
      for (final id in ids) '${masksPath(owner)}/$id',
    ];
    void press() {
      maskAndShapePathRows(p.state, ui).first.onPressed!();
      ui.model.refresh();
    }

    List<int> keys() => [
          for (final m in ui.model.layers.single.info.masks) m.pathKeys.length,
        ];
    expect(pickedMasks(ui).single.$2.length, 2);
    press();
    expect(keys(), [1, 1]);
    press();
    expect(keys(), [0, 0]);
  });

  testWidgets('an effect menu reaches the effects picked on other layers',
      (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    final layers = [comp.addSolidLayer(), comp.addSolidLayer()];
    for (final layer in layers) {
      layer.addEffect(name: 'blur');
      layer.addEffect(name: 'twirl');
    }
    ui.model.refresh();
    final context = await _host(tester, p);
    EffectCommands commands() => EffectCommands(
          info: ui.model.byId(layers[0].internallayerId)!.info.effects.first,
          layer: layers[0],
          comp: comp,
          onStackChanged: ui.model.refresh,
          picked: () => [
            for (final e in ui.model.layers)
              (layer: e.layer, info: e.info.effects.first, style: false),
          ],
        );
    List<List<bool>> on() => [
          for (final e in ui.model.layers)
            [for (final fx in e.info.effects) fx.enabled],
        ];
    commands().setEnabled(context, false);
    expect(on(), [
      [false, true],
      [false, true]
    ]);
    commands().remove(context);
    expect(on(), [
      [true],
      [true]
    ]);
    project.undo();
    ui.model.refresh();
    expect(on(), [
      [false, true],
      [false, true]
    ]);
  });

  testWidgets('a locked shot is passed over when picked shots join a group',
      (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    final layers = [for (var i = 0; i < 3; i++) comp.addSolidLayer()];
    final locked = layers[1];
    locked.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
    ui.model.refresh();
    ui.setSelection(layers);
    const size = Size(700, 500);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: ui,
        size: size,
        child: const ShotsPanelFrb()));
    await tester.pumpAndSettle();
    final tile = find.byWidgetPredicate((w) =>
        w.key is ValueKey<String> &&
        (w.key! as ValueKey<String>).value.startsWith('shots-tile-'));
    await tester.tap(tile.first, buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('shots-group')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('shots-group-new')));
    await tester.pumpAndSettle();
    expect(project.getGradeGroups(), hasLength(1));
  });

  testWidgets('trimming to the work area keeps the playhead on its picture',
      (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final comp = p.state.project!.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    ui.model.refresh();
    comp.setWorkArea(
        span: BridgeSpan(
            inPoint: comp.timeOfFrame(frame: 40),
            outPoint: comp.timeOfFrame(frame: 60),
            startOffset: comp.timeOfFrame(frame: 0)));
    ui.playheadFrame.value = 50;
    trimCompAction(p.state, ui, comp)!();
    expect(ui.playheadFrame.value, 10);
  });

  test('a pasted path gives every one of its points a feather', () {
    BridgeVertex at(double x) => BridgeVertex(
        x: x, y: 0, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0);
    final mask = BridgeMask(
      id: UuidValue.fromString(const Uuid().v4()),
      name: 'Mask',
      vertices: [for (var i = 0; i < 4; i++) at(i.toDouble())],
      closed: true,
      inverted: false,
      opacity: const BridgeScalar.static_(100),
      feather: const BridgeScalar.static_(0),
      vertexFeather: List.filled(4, const BridgeScalar.static_(8)),
      expansion: const BridgeScalar.static_(0),
      mode: BridgeMaskMode.add,
      pathKeys: const [],
    );
    final six = [for (var i = 0; i < 6; i++) at(i + 0.5)];
    expect(featherFollowing(mask, six), hasLength(6));
  });

  test('a key between two frames is on the first of them', () {
    BridgeKeyframe key(int num) => BridgeKeyframe(
        time: BridgeRational(num: num, den: 1000),
        value: 0,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear());
    expect(keyHeldFrame(key(428), 25), 10);
    expect(keyHeldFrame(key(440), 25), 11);
  });

  testWidgets('Move out of group takes every selected layer', (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final comp = p.state.project!.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    final layers = [for (var i = 0; i < 3; i++) comp.addSolidLayer()];
    comp.groupLayers(
        layerIds: [for (final l in layers) l.internallayerId], name: 'Group');
    ui.model.refresh();
    ui.setSelection([layers[0], layers[1]]);
    late BuildContext context;
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: ui,
      child: Builder(builder: (c) {
        context = c;
        return const SizedBox();
      }),
    ));
    final entry = ui.model.layers.firstWhere(
        (e) => e.layer.internallayerId == layers[0].internallayerId);
    layerMenuEntries(context, p.state, ui, entry)
        .firstWhere((e) => e.label == l10n.moveOutOfGroup)
        .onPressed!();
    expect(ui.model.groups.single.members, [layers[2].internallayerId]);
  });

  testWidgets('a nested composition is asked for sound after a change in it',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final inner = project.newComposition(name: 'Inner');
    final outer = project.newComposition(name: 'Outer');
    outer.addPrecompLayer(comp: inner);
    p.uiState.setSelectedComp(outer);
    p.uiState.model.refresh();
    late BuildContext context;
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      child: Builder(builder: (c) {
        context = c;
        return const SizedBox();
      }),
    ));
    final asks = SourceAsks();
    final entry = p.uiState.model.layers.single;
    bool due() => asks.due(context, entry, settled: false);
    void change(ItemReference item) => p.state.handleChange(ScopedChange(
        project: project, item: item, items: false, local: true));
    expect(due(), isTrue);
    expect(due(), isFalse);
    change(ItemReference.composition(outer));
    expect(due(), isFalse);
    change(ItemReference.composition(inner));
    expect(due(), isTrue);
  });
}
