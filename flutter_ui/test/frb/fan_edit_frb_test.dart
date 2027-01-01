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
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart';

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
      final box = find.descendant(of: field, matching: find.byType(EditableText));
      await tester.enterText(box, '');
      await tester.enterText(box, text);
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

  Future<void> type(WidgetTester tester, Finder well, String text) async {
    await tester.tap(well);
    await tester.pumpAndSettle();
    await tester.enterText(
        find.descendant(of: well, matching: find.byType(EditableText)), text);
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
  }

  Future<void> controls(WidgetTester tester, List<LayerReference> picked) async {
    tester.view.physicalSize = const Size(700, 1000);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    ui.setSelection(picked);
    ui.model.refresh();
    await tester.pumpWidget(hostPanel(
      child: const EffectControlsPanelFrb(),
      state: state,
      uiState: ui,
      size: const Size(700, 1000),
    ));
    await tester.pumpAndSettle();
  }

  BridgeEffectValue held(LayerReference layer, String param) =>
      layer.getEffects().last.getValue(id: param);
  double number(LayerReference layer, String param) =>
      ((held(layer, param) as BridgeEffectValue_Float).field0
              as BridgeScalar_Static)
          .field0;
  void put(LayerReference layer, String param, BridgeEffectValue value) {
    final stack = layer.getEffects();
    stack.last.setValue(id: param, value: value);
    layer.setEffects(effects: stack);
  }

  group('Scale', () {
    LayerReference scaled(double x, double y, {bool linked = true}) {
      final layer = comp.addSolidLayer();
      layer.setTransforms(props: const [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: [
        BridgeScalar.static_(x),
        BridgeScalar.static_(y),
      ]);
      if (!linked) {
        layer.setAxisMode(
            pair: BridgeTransformPair.scale, mode: BridgeAxisMode.combined);
      }
      return layer;
    }

    (double, double) size(LayerReference layer) {
      final t = layer.getTransform();
      return (
        (t.scaleX as BridgeScalar_Static).field0,
        (t.scaleY as BridgeScalar_Static).field0
      );
    }

    final x = find.byKey(const ValueKey('tl-tf-scaleX'));

    testWidgets('linked keeps the shape of every layer', (tester) async {
      final a = scaled(100, 100), b = scaled(50, 100);
      await open(tester, [a, b], a);
      await type(tester, x, '200');
      expect(size(a), (200, 200));
      expect(size(b), (200, 400));
      state.project!.undo();
      expect((size(a), size(b)), ((100, 100), (50, 100)));
    });

    testWidgets('linked reaches both halves of a layer that is not',
        (tester) async {
      final a = scaled(100, 100), b = scaled(50, 80, linked: false);
      await open(tester, [a, b], a);
      final gesture = await pull(tester, x, 40);
      await gesture.up();
      await tester.pumpAndSettle();
      final by = size(a).$1 - 100;
      expect(by, greaterThan(5));
      expect(size(b).$1, closeTo(50 + by, 1e-6));
      expect(size(b).$2, closeTo(80 + by, 1e-6));
    });
  });

  testWidgets('Enter after the arrows keeps the steps on the other layers',
      (tester) async {
    final a = solid(const BridgeScalar.static_(20));
    final b = solid(const BridgeScalar.static_(50));
    await open(tester, [a, b], a);
    await tester.tap(field);
    await tester.pumpAndSettle();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pumpAndSettle();
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect((still(a), still(b)), (21, 51));
  });

  testWidgets('Enter with nothing typed changes no layer', (tester) async {
    final a = solid(const BridgeScalar.static_(20));
    final b = solid(const BridgeScalar.static_(50));
    await open(tester, [a, b], a);
    await tester.tap(field);
    await tester.pumpAndSettle();
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect((still(a), still(b)), (20, 50));
  });

  testWidgets('a held arrow is one undo', (tester) async {
    final a = solid(const BridgeScalar.static_(20));
    final b = solid(const BridgeScalar.static_(50));
    await open(tester, [a, b], a);
    await tester.tap(field);
    await tester.pumpAndSettle();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.arrowUp);
    for (var i = 0; i < 5; i++) {
      await tester.pump();
      await tester.sendKeyRepeatEvent(LogicalKeyboardKey.arrowUp);
    }
    await tester.sendKeyUpEvent(LogicalKeyboardKey.arrowUp);
    await tester.pumpAndSettle();
    expect((still(a), still(b)), (26, 56));
    state.project!.undo();
    expect((still(a), still(b)), (20, 50));
  });

  testWidgets('an effect drag leaves the boxes in the Viewer alone',
      (tester) async {
    final a = solid(const BridgeScalar.static_(100));
    final b = solid(const BridgeScalar.static_(100));
    for (final layer in [a, b]) {
      layer.addEffect(name: 'blur');
    }
    await controls(tester, [a, b]);
    final id = a.getEffects().single.id();
    final gesture = await pull(
        tester, find.byKey(ValueKey<String>('fx-float-$id-radius')), 60);
    expect(ui.liveTransforms.value, isEmpty);
    await gesture.up();
    await tester.pumpAndSettle();
    expect(number(b, 'radius'), number(a, 'radius'));
  });

  testWidgets('typing the number shown still reaches the others',
      (tester) async {
    final a = solid(const BridgeScalar.static_(100));
    final b = solid(const BridgeScalar.static_(100));
    for (final (layer, radius) in [(a, 7.0), (b, 30.0)]) {
      layer.addEffect(name: 'blur');
      put(layer, 'radius',
          BridgeEffectValue.float(BridgeScalar.static_(radius)));
    }
    await controls(tester, [a, b]);
    final id = a.getEffects().single.id();
    await type(
        tester, find.byKey(ValueKey<String>('fx-float-$id-radius')), '7');
    expect((number(a, 'radius'), number(b, 'radius')), (7, 7));
  });

  testWidgets('a slider, a list, a switch and Reset reach every layer',
      (tester) async {
    final a = solid(const BridgeScalar.static_(100));
    final b = solid(const BridgeScalar.static_(100));
    for (final layer in [a, b]) {
      layer.addEffect(name: 'linear_wipe');
    }
    await controls(tester, [a, b]);
    final id = a.getEffects().single.id();
    final was = (number(a, 'completion'), number(b, 'completion'));

    final box =
        tester.getRect(find.byKey(ValueKey<String>('fx-slider-$id-completion')));
    await tester.dragFrom(
        Offset(box.left + 4, box.center.dy), Offset(box.width * 0.5, 0));
    await tester.pumpAndSettle();
    expect(number(a, 'completion'), isNot(was.$1));
    expect(number(b, 'completion'), closeTo(number(a, 'completion'), 1e-6));

    await tester.tap(find.byKey(ValueKey<String>('fx-reset-$id-completion')));
    await tester.pumpAndSettle();
    expect((number(a, 'completion'), number(b, 'completion')), was);
  });

  testWidgets('a setting a wire decides is left alone', (tester) async {
    final a = solid(const BridgeScalar.static_(100));
    final b = solid(const BridgeScalar.static_(100));
    for (final layer in [a, b]) {
      layer.addEffect(name: 'blur');
    }
    final made = b.newDriver(name: 'wiggle');
    b.setGraph(
      drivers: [made],
      wiring: BridgeGraphWiring(
        edges: [
          BridgeGraphEdge(
            from: BridgeOutputRef.driver(node: made.id(), port: 'value'),
            to: BridgeInputRef.param(
                node: BridgeNodeRef.effect(b.getEffects().single.id()),
                port: 'radius'),
          ),
        ],
        layout: const [],
        exposed: const [],
        groups: const [],
        outUnwired: false,
      ),
    );
    final was = number(b, 'radius');
    await controls(tester, [a, b]);
    final id = a.getEffects().single.id();
    await type(
        tester, find.byKey(ValueKey<String>('fx-float-$id-radius')), '77');
    expect(number(a, 'radius'), 77);
    expect(number(b, 'radius'), was);
  });

  testWidgets('the hidden Transform of a reaction is never the other half',
      (tester) async {
    final a = solid(const BridgeScalar.static_(100));
    final b = solid(const BridgeScalar.static_(100));
    b.react(
        effect: null,
        params: const ['scale_x', 'scale_y'],
        reaction: 'pulse',
        hearing: const BridgeHearing.comp(),
        frame: 0);
    final hidden = b.getEffects().single;
    a.addEffect(name: hidden.name());
    ui.model.refresh();
    BridgeLayerEntry entry(LayerReference l) =>
        ui.model.byId(l.internallayerId)!;
    final own = a.getEffects().single.id();
    expect(
        samePropertyOn(entry(a), '${a.internallayerId}/effects/$own/scale_x',
            entry(b)),
        isEmpty);
  });
}
