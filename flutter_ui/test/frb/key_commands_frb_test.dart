import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart' show RenderParagraph;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/widgets/controls.dart' show FloatSurface;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  late LumitState state;
  late LumitUiState ui;
  late CompositionReference comp;
  late LayerReference layer;

  setUp(() {
    final p = freshProject();
    state = p.state;
    ui = p.uiState;
    comp = state.project!.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    layer = comp.addSolidLayer();
    layer.setTransform(
      prop: BridgeTransformProp.opacity,
      value: BridgeScalar.keyframed([
        for (final (f, v) in [(300, 10.0), (600, 50.0), (900, 10.0), (1500, 80.0)])
          BridgeKeyframe(
            time: comp.timeOfFrame(frame: f),
            value: v,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
      ]),
    );
    ui.setSelection([layer]);
    ui.model.refresh();
  });

  List<(int, double)> keys() => [
        for (final k
            in (layer.getTransform().opacity as BridgeScalar_Keyframed).field0)
          (comp.frameAtTime(time: k.time), k.value),
      ];
  String path() => '${layer.internallayerId}/transform/opacity';
  Finder keyAt(int i) => find.byKey(ValueKey<String>('tl-key-${path()}#$i'));

  Future<void> open(WidgetTester tester) async {
    tester.view.physicalSize = const Size(1280, 600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: state,
      uiState: ui,
      size: const Size(1280, 600),
    ));
    await tester.pump();
    await tester.tap(
        find.byKey(ValueKey<String>('tl-twirl-${layer.internallayerId}')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Transform'));
    await tester.pumpAndSettle();
    ui.setSelection([layer]);
    await tester.pumpAndSettle();
  }

  Future<void> press(WidgetTester tester, LogicalKeyboardKey key,
      [List<LogicalKeyboardKey> held = const []]) async {
    for (final k in held) {
      await tester.sendKeyDownEvent(k);
    }
    await tester.sendKeyEvent(key);
    for (final k in held.reversed) {
      await tester.sendKeyUpEvent(k);
    }
    await tester.pumpAndSettle();
  }

  const alt = LogicalKeyboardKey.altLeft;
  const shift = LogicalKeyboardKey.shiftLeft;
  const ctrl = LogicalKeyboardKey.controlLeft;

  testWidgets('Alt+arrows move the picked keys a frame, and ten with Shift',
      (tester) async {
    await open(tester);
    await tester.tap(keyAt(1));
    await tester.pumpAndSettle();

    await press(tester, LogicalKeyboardKey.arrowRight, [alt]);
    expect(keys()[1], (601, 50));
    await press(tester, LogicalKeyboardKey.arrowLeft, [alt, shift]);
    expect(keys()[1], (591, 50));
    expect([for (final k in keys()) k.$1], [300, 591, 900, 1500]);
  });

  testWidgets('a reversed paste keeps its spacing and plays backwards',
      (tester) async {
    await open(tester);
    await tester.tap(keyAt(1));
    await tester.pump();
    await tester.sendKeyDownEvent(shift);
    await tester.tap(keyAt(2));
    await tester.sendKeyUpEvent(shift);
    await tester.pumpAndSettle();
    expect(ui.copyClaim!(), isTrue);
    ui.playheadFrame.value = 1800;
    await tester.pumpAndSettle();

    await press(tester, LogicalKeyboardKey.keyV, [ctrl, shift]);
    expect(keys().skip(4), [(1800, 10), (2100, 50)]);
    state.project!.undo();
    expect(keys(), hasLength(4));
  });

  testWidgets('the key menu picks the same value, and what comes before',
      (tester) async {
    await open(tester);
    Future<void> choose(String row) async {
      await tester.tap(keyAt(0), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('tl-key-menu-select')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(ValueKey<String>('tl-key-menu-$row')));
      await tester.pumpAndSettle();
    }

    await choose('select-same');
    await press(tester, LogicalKeyboardKey.arrowRight, [alt]);
    expect([for (final k in keys()) k.$1], [301, 600, 901, 1500]);

    await press(tester, LogicalKeyboardKey.f2, [shift]);
    await press(tester, LogicalKeyboardKey.arrowRight, [alt]);
    expect([for (final k in keys()) k.$1], [301, 600, 901, 1500]);
  });

  testWidgets('Shift and a letter adds a property to the ones revealed',
      (tester) async {
    await open(tester);
    Finder row(String prop) => find.byKey(ValueKey<String>('tl-tf-$prop'));

    await press(tester, LogicalKeyboardKey.keyT);
    expect(row('opacity'), findsOneWidget);
    expect(row('scaleX'), findsNothing);
    await press(tester, LogicalKeyboardKey.keyS, [shift]);
    expect(row('opacity'), findsOneWidget);
    expect(row('scaleX'), findsOneWidget);
    await press(tester, LogicalKeyboardKey.keyT, [shift]);
    expect(row('opacity'), findsNothing);
    expect(row('scaleX'), findsOneWidget);
  });

  testWidgets('EE shows the expressions, and SS only what was picked',
      (tester) async {
    layer.setTransform(
        prop: BridgeTransformProp.rotation,
        value: const BridgeScalar.expression('45', BridgeExpressionLanguage.rhai));
    ui.model.refresh();
    await open(tester);
    Finder row(String prop) => find.byKey(ValueKey<String>('tl-tf-$prop'));
    final rotation = find.byKey(
        ValueKey<String>('tl-keys-prop-${layer.internallayerId}/transform/rotation'));

    await tester.tap(keyAt(1));
    await tester.pumpAndSettle();
    await press(tester, LogicalKeyboardKey.keyS);
    await press(tester, LogicalKeyboardKey.keyS);
    expect(row('opacity'), findsOneWidget);
    expect(row('scaleX'), findsNothing);

    await press(tester, LogicalKeyboardKey.keyE);
    await press(tester, LogicalKeyboardKey.keyE);
    expect(row('opacity'), findsNothing);
    expect(rotation, findsOneWidget);
  });

  testWidgets('the arrows step a number being typed', (tester) async {
    await open(tester);
    ui.playheadFrame.value = 600;
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('tl-tf-opacity')));
    await tester.pumpAndSettle();

    await press(tester, LogicalKeyboardKey.arrowUp);
    expect(keys()[1].$2, 51);
    await press(tester, LogicalKeyboardKey.arrowDown, [shift]);
    expect(keys()[1].$2, 41);
    await press(tester, LogicalKeyboardKey.arrowUp, [ctrl]);
    expect(keys()[1].$2, closeTo(41.1, 1e-6));
  });

  testWidgets('a click with the stagger keys held turns Hold on and off',
      (tester) async {
    await open(tester);
    List<bool> held() => [
          for (final k
              in (layer.getTransform().opacity as BridgeScalar_Keyframed)
                  .field0)
            k.interpOut is BridgeSideInterp_Hold,
        ];
    Future<void> click(int i) async {
      await tester.sendKeyDownEvent(ctrl);
      await tester.sendKeyDownEvent(alt);
      await tester.tap(keyAt(i));
      await tester.sendKeyUpEvent(alt);
      await tester.sendKeyUpEvent(ctrl);
      await tester.pumpAndSettle();
    }

    await tester.tap(keyAt(3));
    await tester.pumpAndSettle();
    await click(1);
    expect(held(), [false, true, false, false]);
    await click(1);
    expect(held(), [false, false, false, false]);
    expect(keys(), hasLength(4));
  });

  testWidgets('Edit value writes one number on every picked key', (tester) async {
    await open(tester);
    await tester.tap(keyAt(0));
    await tester.pumpAndSettle();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.tap(keyAt(3));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pumpAndSettle();
    await tester.tap(keyAt(3), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('tl-key-menu-value')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(EditableText).last, '33');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(keys(), [(300, 33.0), (600, 50.0), (900, 10.0), (1500, 33.0)]);
    expect(find.byKey(const ValueKey('key-value-0')), findsNothing);
    state.project!.undo();
    expect(keys(), [(300, 10.0), (600, 50.0), (900, 10.0), (1500, 80.0)]);
  });

  List<BridgeKeyframe> whole() =>
      (layer.getTransform().opacity as BridgeScalar_Keyframed).field0;

  void write(List<(int, double, BridgeSideInterp, BridgeSideInterp)> keys) {
    layer.setTransform(
      prop: BridgeTransformProp.opacity,
      value: BridgeScalar.keyframed([
        for (final (f, v, into, out) in keys)
          BridgeKeyframe(
              time: comp.timeOfFrame(frame: f),
              value: v,
              interpIn: into,
              interpOut: out),
      ]),
    );
    ui.model.refresh();
  }

  Future<void> graph(WidgetTester tester) async {
    await open(tester);
    await tester.tap(find.byKey(const ValueKey('tl-graph')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Opacity').first);
    await tester.pumpAndSettle();
  }

  Finder graphKey(int i) =>
      find.byKey(ValueKey<String>('graph-key-${path()}@opacity#$i'));

  const line = BridgeSideInterp.linear();
  const soft = BridgeSideInterp.bezier(
      BridgeBezierSide(speed: 20, influence: 0.5));

  testWidgets('Hold in the graph keeps the key and its incoming ease',
      (tester) async {
    write([(300, 10, line, line), (600, 50, soft, soft), (900, 10, line, line)]);
    await graph(tester);
    for (final k in [ctrl, alt]) {
      await tester.sendKeyDownEvent(k);
    }
    await tester.tap(graphKey(1));
    for (final k in [alt, ctrl]) {
      await tester.sendKeyUpEvent(k);
    }
    await tester.pumpAndSettle();
    expect(whole(), hasLength(3));
    expect(whole()[1].interpOut, isA<BridgeSideInterp_Hold>());
    expect(whole()[1].interpIn, soft);
  });

  testWidgets('a held Alt+arrow keeps moving the keys', (tester) async {
    await open(tester);
    await tester.tap(keyAt(1));
    await tester.pumpAndSettle();
    await tester.sendKeyDownEvent(alt);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.arrowRight);
    for (var i = 0; i < 4; i++) {
      await tester.sendKeyRepeatEvent(LogicalKeyboardKey.arrowRight);
    }
    await tester.sendKeyUpEvent(LogicalKeyboardKey.arrowRight);
    await tester.sendKeyUpEvent(alt);
    await tester.pumpAndSettle();
    expect(keys()[1], (605, 50));
  });

  testWidgets('Edit value takes the number the first key already has',
      (tester) async {
    await open(tester);
    await tester.tap(keyAt(0));
    await tester.pumpAndSettle();
    await tester.sendKeyDownEvent(shift);
    await tester.tap(keyAt(3));
    await tester.sendKeyUpEvent(shift);
    await tester.pumpAndSettle();
    await tester.tap(keyAt(3), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('tl-key-menu-value')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(EditableText).last, '10');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect([for (final k in keys()) k.$2], [10, 50, 10, 10]);
  });

  testWidgets('Edit value opens the property that was clicked, in full',
      (tester) async {
    layer.setTransform(
        prop: BridgeTransformProp.rotation,
        value: BridgeScalar.keyframed([
          for (final f in [300, 900])
            BridgeKeyframe(
                time: comp.timeOfFrame(frame: f),
                value: 45,
                interpIn: line,
                interpOut: line),
        ]));
    ui.model.refresh();
    await open(tester);
    Finder turn(int i) => find.byKey(ValueKey<String>(
        'tl-key-${layer.internallayerId}/transform/rotation#$i'));
    for (final (i, first) in [turn(0), keyAt(1)].indexed) {
      if (i > 0) await tester.sendKeyDownEvent(shift);
      await tester.tap(first);
      if (i > 0) await tester.sendKeyUpEvent(shift);
      await tester.pumpAndSettle();
    }
    await tester.tap(keyAt(1), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('tl-key-menu-value')));
    await tester.pumpAndSettle();
    final box = find.byKey(const ValueKey('key-value-0'));
    final popup = find.ancestor(of: box, matching: find.byType(FloatSurface));
    final label = find.descendant(of: popup.first, matching: find.text('Opacity'));
    expect(label, findsOneWidget);
    expect(tester.renderObject<RenderParagraph>(label).didExceedMaxLines, isFalse);
  });

  testWidgets('a reversed paste takes the place of the keys it lands on',
      (tester) async {
    await open(tester);
    await tester.tap(keyAt(0));
    await tester.pump();
    await tester.sendKeyDownEvent(shift);
    await tester.tap(keyAt(1));
    await tester.tap(keyAt(3));
    await tester.sendKeyUpEvent(shift);
    await tester.pumpAndSettle();
    expect(ui.copyClaim!(), isTrue);
    ui.playheadFrame.value = 0;
    await tester.pumpAndSettle();
    await press(tester, LogicalKeyboardKey.keyV, [ctrl, shift]);
    expect(keys().where((k) => const {0, 900, 1200}.contains(k.$1)),
        [(0, 80), (900, 50), (1200, 10)]);
  });

  testWidgets('every keyframe is picked in the graph too', (tester) async {
    await tester.runAsync(() => ui.keymap.rebind(
        BridgeKeyContext.timeline, 'keyframe.select.all', 'Alt+F2'));
    await graph(tester);
    await press(tester, LogicalKeyboardKey.f2, [alt]);
    await press(tester, LogicalKeyboardKey.arrowRight, [alt]);
    expect([for (final k in keys()) k.$1], [301, 601, 901, 1501]);
  });
}
