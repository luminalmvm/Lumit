import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/fan_edit.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  late LumitState state;
  late LumitUiState ui;
  late CompositionReference comp;

  setUp(() {
    final p = freshProject();
    state = p.state;
    ui = p.uiState;
    comp = state.project!.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
  });

  BridgeKeyframe key(int frame, double value) => BridgeKeyframe(
        time: comp.timeOfFrame(frame: frame),
        value: value,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear(),
      );

  LayerReference solid(BridgeScalar opacity) {
    final layer = comp.addSolidLayer();
    layer.setTransform(prop: BridgeTransformProp.opacity, value: opacity);
    return layer;
  }

  double still(LayerReference layer) =>
      (layer.getTransform().opacity as BridgeScalar_Static).field0;
  List<BridgeKeyframe> keys(LayerReference layer) =>
      (layer.getTransform().opacity as BridgeScalar_Keyframed).field0;

  Future<void> open(WidgetTester tester, List<LayerReference> picked,
      LayerReference shown) async {
    tester.view.physicalSize = const Size(1280, 600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    ui.setSelection([]);
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: state,
      uiState: ui,
      size: const Size(1280, 600),
    ));
    await tester.pump();
    await tester.tap(
        find.byKey(ValueKey<String>('tl-twirl-${shown.internallayerId}')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Transform'));
    await tester.pumpAndSettle();
    ui.setSelection(picked);
    await tester.pumpAndSettle();
  }

  final field = find.byKey(const ValueKey('tl-tf-opacity'));

  Future<void> drag(WidgetTester tester, double dx) async {
    final gesture = await tester.startGesture(tester.getCenter(field));
    await tester.pump();
    for (var i = 0; i < 10; i++) {
      await gesture.moveBy(Offset(dx / 10, 0));
      await tester.pump(const Duration(milliseconds: 60));
    }
    await gesture.up();
    await tester.pumpAndSettle();
  }

  testWidgets('a drag moves every selected layer by the same amount',
      (tester) async {
    final a = solid(const BridgeScalar.static_(20));
    final b = solid(const BridgeScalar.static_(50));
    final other = solid(const BridgeScalar.static_(50));
    await open(tester, [a, b], a);

    await drag(tester, 30);

    final by = still(a) - 20;
    expect(by, greaterThan(2));
    expect(still(b), closeTo(50 + by, 1e-6));
    expect(still(other), 50);

    state.project!.undo();
    expect((still(a), still(b)), (20, 50));
  });

  testWidgets('a layer held at its limit comes back as the drag does',
      (tester) async {
    final a = solid(const BridgeScalar.static_(20));
    final b = solid(const BridgeScalar.static_(95));
    await open(tester, [a, b], a);

    final gesture = await tester.startGesture(tester.getCenter(field));
    await tester.pump();
    for (final dx in [10.0, 20.0, 20.0, -10.0, -20.0, -17.0]) {
      await gesture.moveBy(Offset(dx, 0));
      await tester.pump(const Duration(milliseconds: 60));
    }
    await gesture.up();
    await tester.pumpAndSettle();

    expect(still(b), closeTo((95 + still(a) - 20).clamp(0, 100), 1e-6));
  });

  testWidgets('a typed number is every selected layer\'s', (tester) async {
    final a = solid(const BridgeScalar.static_(20));
    final b = solid(BridgeScalar.keyframed([key(0, 10), key(60, 70)]));
    await open(tester, [a, b], a);

    Future<void> type(String text) async {
      await tester.tap(field);
      await tester.pumpAndSettle();
      await tester.enterText(
          find.descendant(of: field, matching: find.byType(EditableText)), text);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
    }

    await type('40');
    expect(still(a), 40);
    expect([for (final k in keys(b)) k.value], [40, 70]);

    b.setTransform(
        prop: BridgeTransformProp.opacity,
        value: const BridgeScalar.static_(5));
    ui.model.refresh();
    await tester.pumpAndSettle();
    await type('40');
    expect(still(b), 40);
  });

  testWidgets('the stopwatch keys each selected layer at its own value',
      (tester) async {
    final a = solid(const BridgeScalar.static_(20));
    final b = solid(const BridgeScalar.static_(50));
    final keyed = solid(BridgeScalar.keyframed([key(0, 10), key(60, 70)]));
    await open(tester, [a, b, keyed], a);
    final watch = find.byKey(const ValueKey('kf-stopwatch-tl-tf-opacity'));

    await tester.tap(watch);
    await tester.pumpAndSettle();
    expect(keys(a).single.value, 20);
    expect(keys(b).single.value, 50);
    expect(keys(keyed), hasLength(2));

    await tester.tap(watch);
    await tester.pumpAndSettle();
    expect((still(a), still(b), still(keyed)), (20, 50, 10));

    state.project!.undo();
    expect(keys(b).single.value, 50);
    expect(keys(keyed), hasLength(2));
  });

  testWidgets('a drag between keys leaves each layer one new key',
      (tester) async {
    final a = solid(BridgeScalar.keyframed([key(0, 20), key(60, 20)]));
    final b = solid(BridgeScalar.keyframed([key(0, 40), key(60, 40)]));
    await open(tester, [a, b], a);
    ui.playheadFrame.value = 30;
    await tester.pumpAndSettle();

    await drag(tester, 60);

    final by = keys(a)[1].value - 20;
    expect(by, greaterThan(5));
    expect(keys(a), hasLength(3));
    expect([for (final k in keys(b)) k.value],
        [40, closeTo(40 + by, 1e-6), 40]);
    state.project!.undo();
    expect((keys(a).length, keys(b).length), (2, 2));
  });

  testWidgets('keys picked on two layers move by the same amount',
      (tester) async {
    final a = solid(BridgeScalar.keyframed([key(0, 20), key(900, 30)]));
    final b = solid(BridgeScalar.keyframed([key(600, 40), key(1500, 50)]));
    await open(tester, [], a);
    await tester
        .tap(find.byKey(ValueKey<String>('tl-twirl-${b.internallayerId}')));
    await tester.pumpAndSettle();
    if (field.evaluate().length < 2) {
      await tester.tap(find.text('Transform').first);
      await tester.pumpAndSettle();
    }
    Finder at(LayerReference layer, int i) => find.byKey(ValueKey<String>(
        'tl-key-${layer.internallayerId}/transform/opacity#$i'));
    ui.playheadFrame.value = 900;
    await tester.tap(at(a, 1));
    await tester.pumpAndSettle();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.tap(at(b, 0));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pumpAndSettle();

    final rowOfA = tester.getCenter(at(a, 1)).dy;
    final well = field.evaluate().map((e) => find.byWidget(e.widget)).firstWhere(
        (f) => (tester.getCenter(f).dy - rowOfA).abs() < 8);
    final gesture = await tester.startGesture(tester.getCenter(well));
    await tester.pump();
    for (var i = 0; i < 10; i++) {
      await gesture.moveBy(const Offset(6, 0));
      await tester.pump(const Duration(milliseconds: 60));
    }
    await gesture.up();
    await tester.pumpAndSettle();

    final by = keys(a)[1].value - 30;
    expect(by, greaterThan(2));
    expect([for (final k in keys(a)) k.value], [20, 30 + by]);
    expect([for (final k in keys(b)) k.value], [closeTo(40 + by, 1e-6), 50]);
  });

  testWidgets('Ctrl+Alt shares the drag out in the order clicked',
      (tester) async {
    final layers = [
      for (var i = 0; i < 3; i++) solid(const BridgeScalar.static_(20))
    ];
    await open(tester, layers, layers.last);

    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    await drag(tester, 40);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);

    final whole = still(layers[2]) - 20;
    expect(whole, greaterThan(5));
    expect(still(layers[0]), 20);
    expect(still(layers[1]), closeTo(20 + whole / 2, 1e-6));
  });

  testWidgets('an effect pairs by kind, and a layer without it is skipped',
      (tester) async {
    final a = solid(const BridgeScalar.static_(100));
    final b = solid(const BridgeScalar.static_(100));
    final none = solid(const BridgeScalar.static_(100));
    a.addEffect(name: 'blur');
    b.addEffect(name: 'glow');
    b.addEffect(name: 'blur');
    ui.model.refresh();
    BridgeLayerEntry entry(LayerReference l) => ui.model.layers
        .firstWhere((e) => e.layer.internallayerId == l.internallayerId);
    final row =
        '${a.internallayerId}/effects/${entry(a).info.effects.single.id}/radius';
    expect(samePropertyOn(entry(a), row, entry(b)), [
      '${b.internallayerId}/effects/${entry(b).info.effects.last.id}/radius'
    ]);
    expect(samePropertyOn(entry(a), row, entry(none)), isEmpty);
  });

  testWidgets('Effect controls changes the effect on every selected layer',
      (tester) async {
    final a = solid(const BridgeScalar.static_(100));
    final b = solid(const BridgeScalar.static_(100));
    double radius(LayerReference layer) => switch (ui.model.layers
            .firstWhere((e) => e.layer.internallayerId == layer.internallayerId)
            .info.effects.single.values
            .firstWhere((v) => v.id == 'radius').value) {
          BridgeEffectValue_Float(field0: BridgeScalar_Static(:final field0)) =>
            field0,
          _ => double.nan,
        };
    a.addEffect(name: 'blur');
    b.addEffect(name: 'blur');
    ui.setSelection([a, b]);
    ui.model.refresh();
    final was = radius(b);
    await tester.pumpWidget(hostPanel(
      child: const EffectControlsPanelFrb(),
      state: state,
      uiState: ui,
      size: const Size(420, 700),
    ));
    await tester.pumpAndSettle();
    final id = a.getEffects().single.id();
    final well = find.byKey(ValueKey<String>('fx-float-$id-radius'));
    final gesture = await tester.startGesture(tester.getCenter(well));
    await tester.pump();
    for (var i = 0; i < 10; i++) {
      await gesture.moveBy(const Offset(6, 0));
      await tester.pump(const Duration(milliseconds: 60));
    }
    await gesture.up();
    await tester.pumpAndSettle();
    ui.model.refresh();
    expect(radius(a), greaterThan(was));
    expect(radius(b), closeTo(radius(a), 1e-6));

    state.project!.undo();
    ui.model.refresh();
    expect((radius(a), radius(b)), (was, was));
  });

  testWidgets('a picked colour keys every selected layer', (tester) async {
    final a = solid(const BridgeScalar.static_(100));
    final b = solid(const BridgeScalar.static_(100));
    for (final layer in [a, b]) {
      layer.addEffect(name: 'fill');
    }
    BridgeColour colour(LayerReference layer) => (ui.model.layers
            .firstWhere((e) => e.layer.internallayerId == layer.internallayerId)
            .info
            .effects
            .single
            .values
            .firstWhere((v) => v.id == 'colour')
            .value as BridgeEffectValue_Colour)
        .field0;
    List<(int, double)> keysOf(BridgeScalar s) => [
          for (final k in (s as BridgeScalar_Keyframed).field0)
            (comp.frameAtTime(time: k.time), k.value),
        ];
    ui.setSelection([a, b]);
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(
      child: const EffectControlsPanelFrb(),
      state: state,
      uiState: ui,
      size: const Size(420, 700),
    ));
    await tester.pumpAndSettle();
    final id = a.getEffects().single.id();
    await tester.tap(find.byKey(ValueKey<String>('kf-stopwatch-$id-colour')));
    await tester.pumpAndSettle();
    ui.model.refresh();
    expect(keysOf(colour(b).r), hasLength(1));

    ui.playheadFrame.value = 48;
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey<String>('fx-colour-$id-colour')));
    await tester.pumpAndSettle();
    final red = find.byKey(const Key('colour-picker-R'));
    final gesture = await tester.startGesture(tester.getCenter(red));
    await tester.pump();
    for (var i = 0; i < 10; i++) {
      await gesture.moveBy(const Offset(-6, 0));
      await tester.pump(const Duration(milliseconds: 60));
    }
    BridgeColour staged(LayerReference layer) => (layer
            .stagedInfo()
            .effects
            .single
            .values
            .firstWhere((v) => v.id == 'colour')
            .value as BridgeEffectValue_Colour)
        .field0;
    expect(keysOf(staged(a).r), hasLength(2));
    expect(keysOf(staged(a).r).last.$2, lessThan(0.99));
    expect(keysOf(staged(b).r), keysOf(staged(a).r));
    expect(keysOf(colour(b).r), hasLength(1));
    await gesture.up();
    await tester.pumpAndSettle();
    await tester.tap(red);
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(EditableText).first, '0');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    ui.model.refresh();
    for (final of in [
      (BridgeColour c) => c.r,
      (BridgeColour c) => c.g,
      (BridgeColour c) => c.b,
    ]) {
      expect(keysOf(of(colour(a))).map((k) => k.$1), [0, 48]);
      expect(keysOf(of(colour(b))), keysOf(of(colour(a))));
    }
  });

  testWidgets('the pointer is marked while a drag would be shared out',
      (tester) async {
    final layers = [
      for (var i = 0; i < 2; i++) solid(const BridgeScalar.static_(20))
    ];
    await open(tester, layers, layers.last);
    final mark = find.byKey(const ValueKey('share-pointer'));
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: Offset.zero);
    addTearDown(mouse.removePointer);
    await mouse.moveTo(tester.getCenter(field));
    await tester.pump();
    expect(mark, findsNothing);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    await tester.pump();
    expect(mark, findsOneWidget);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
    await tester.pump();
    expect(mark, findsNothing);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    await tester.pump();
    expect(mark, findsOneWidget);
    await mouse.moveTo(Offset.zero);
    await tester.pump();
    expect(mark, findsNothing);
    ui.setSelection([layers.last]);
    await mouse.moveTo(tester.getCenter(field));
    await tester.pumpAndSettle();
    expect(mark, findsNothing);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
  });

  double shown(LayerReference layer) =>
      (layer.stagedInfo().transform.opacity as BridgeScalar_Static).field0;

  Future<TestGesture> pull(WidgetTester tester, Finder well, double dx) async {
    final gesture = await tester.startGesture(tester.getCenter(well));
    await tester.pump();
    for (var i = 0; i < 10; i++) {
      await gesture.moveBy(Offset(dx / 10, 0));
      await tester.pump(const Duration(milliseconds: 60));
    }
    return gesture;
  }

  testWidgets('every layer moves while the drag is still held', (tester) async {
    final layers = [
      for (var i = 0; i < 3; i++) solid(const BridgeScalar.static_(20))
    ];
    await open(tester, layers, layers.last);
    var gesture = await pull(tester, field, 40);
    final by = shown(layers[2]) - 20;
    expect(by, greaterThan(5));
    expect(shown(layers[0]), closeTo(20 + by, 1e-6));
    expect(ui.liveTransforms.value[layers[0].internallayerId]!.opacity,
        BridgeScalar.static_(shown(layers[0])));
    expect([for (final l in layers) still(l)], [20, 20, 20]);
    await gesture.up();
    await tester.pumpAndSettle();
    expect([for (final l in layers) still(l)], everyElement(closeTo(20 + by, 1e-6)));
    expect(ui.liveTransforms.value, isEmpty);
    state.project!.undo();
    expect([for (final l in layers) still(l)], [20, 20, 20]);
    ui.model.refresh();
    await tester.pumpAndSettle();

    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    gesture = await pull(tester, field, 40);
    final whole = shown(layers[2]) - 20;
    expect(whole, greaterThan(5));
    expect(shown(layers[1]), closeTo(20 + whole / 2, 1e-6));
    expect(shown(layers[0]), 20);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    await gesture.up();
    await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pumpAndSettle();
    expect([for (final l in layers) still(l)], [20, 20, 20]);
    expect([for (final l in layers) shown(l)], [20, 20, 20]);
    expect(ui.liveTransforms.value, isEmpty);
  });

  testWidgets('an effect drag shows on every layer while it is held',
      (tester) async {
    final a = solid(const BridgeScalar.static_(100));
    final b = solid(const BridgeScalar.static_(100));
    for (final layer in [a, b]) {
      layer.addEffect(name: 'blur');
    }
    double radius(LayerReference layer) =>
        ((layer.stagedInfo().effects.single.values
                    .firstWhere((v) => v.id == 'radius')
                    .value as BridgeEffectValue_Float)
                .field0 as BridgeScalar_Static)
            .field0;
    ui.setSelection([a, b]);
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(
      child: const EffectControlsPanelFrb(),
      state: state,
      uiState: ui,
      size: const Size(420, 700),
    ));
    await tester.pumpAndSettle();
    final id = a.getEffects().single.id();
    final was = radius(b);
    final gesture = await pull(
        tester, find.byKey(ValueKey<String>('fx-float-$id-radius')), 60);
    expect(radius(a), greaterThan(was));
    expect(radius(b), closeTo(radius(a), 1e-6));
    await gesture.up();
    await tester.pumpAndSettle();
    expect(radius(b), closeTo(radius(a), 1e-6));
  });
}
