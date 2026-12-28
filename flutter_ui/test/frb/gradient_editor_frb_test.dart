import 'dart:typed_data';

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/gradient_stops_popover.dart';
import 'package:lumit_flutter/panels/shape_entries.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

const _still = BridgeScalar.static_;

BridgeColour _colour(double r, double g, double b) =>
    BridgeColour(r: _still(r), g: _still(g), b: _still(b), a: _still(1));

void main() {
  setUpAll(initEngineForTests);

  Future<
      ({
        LumitState state,
        LumitUiState ui,
        LayerReference layer,
        CompositionReference comp,
        String id,
        BridgeShapeItem Function() item,
      })> open(WidgetTester tester,
      {List<BridgeGradientStop> Function(CompositionReference comp)? stops,
      bool viewer = false,
      bool editor = true}) async {
    final wide = viewer ? 1200.0 : 60.0;
    final size = viewer ? const Size(1280, 1400) : const Size(1280, 900);
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState.setSelectedComp(comp);
    BridgeVertex corner(double x, double y) =>
        BridgeVertex(x: x, y: y, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0);
    final id = UuidValue.fromString(const Uuid().v4());
    final layer = comp.addShapeLayer(name: 'Square', contents: [
      BridgeShapeItem(
        id: id,
        name: 'Square',
        vertices: [
          corner(0, 0),
          corner(wide, 0),
          corner(wide, wide),
          corner(0, wide),
        ],
        closed: true,
        fill: _colour(1, 0, 0),
        stroke: null,
        strokeWidth: _still(0),
        opacity: _still(100),
        dashes: const [],
        dashOffset: _still(0),
        gradient: 1,
        gradientColour: _colour(0, 0, 1),
        gradientStartX: _still(0),
        gradientStartY: _still(0),
        gradientEndX: _still(wide),
        gradientEndY: _still(0),
        gradientStartOpacity: _still(100),
        gradientEndOpacity: _still(100),
        gradientStartPosition: _still(0),
        gradientEndPosition: _still(100),
        gradientMidpoints: Float64List(0),
        gradientHighlight: _still(0),
        gradientHighlightAngle: _still(0),
        gradientStops: stops?.call(comp) ?? const [],
        gradientMixing: 0,
        combine: 0,
        hidden: false,
        fillHidden: false,
        strokeHidden: false,
        keepWidth: false,
        pathKeys: const [],
      ),
    ]);
    p.uiState.model.refresh();
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    addTearDown(closeLumitPopups);
    await tester.pumpWidget(hostPanel(
      child: Column(children: [
        if (viewer) const SizedBox(height: 500, child: ViewerPanelFrb()),
        const Expanded(child: TimelinePanelFrb()),
      ]),
      state: p.state,
      uiState: p.uiState,
      size: size,
    ));
    await tester.pump();
    for (final key in [
      'tl-twirl-${layer.internallayerId}',
      'tl-group-${layer.internallayerId}/contents',
      'tl-shape-twirl-$id',
      if (editor) 'tl-shape-gradientStops-$id',
    ]) {
      final row = find.byKey(ValueKey<String>(key));
      await tester.ensureVisible(row);
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
    }
    final row = '${layer.internallayerId}/contents/$id/gradientStops';
    if (!editor) p.uiState.selectedProperties.value = [row];
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey<String>('grad-editor')),
        editor ? findsOneWidget : findsNothing);
    return (
      state: p.state,
      ui: p.uiState,
      layer: layer,
      comp: comp,
      id: row,
      item: () => layer.getShapeContents().items.single,
    );
  }

  double still(BridgeScalar s) => (s as BridgeScalar_Static).field0;

  Future<bool> press(
      WidgetTester tester, LumitUiState ui, LogicalKeyboardKey key,
      {int repeats = 0, String? types}) async {
    var took = false;
    bool shell(KeyEvent event) {
      if (event is! KeyUpEvent &&
          FocusManager.instance.primaryFocus is! ControlFocusNode) {
        took = ui.penKeys.any((takes) => takes(event)) || took;
      }
      return took;
    }

    HardwareKeyboard.instance.addHandler(shell);
    await tester.sendKeyDownEvent(key, character: types);
    for (var i = 0; i < repeats; i++) {
      await tester.sendKeyRepeatEvent(key);
    }
    await tester.sendKeyUpEvent(key);
    HardwareKeyboard.instance.removeHandler(shell);
    await tester.pumpAndSettle();
    return took;
  }

  List<BridgeGradientStop> green(CompositionReference _) => [
        BridgeGradientStop(
            position: _still(40),
            colour: _colour(0, 1, 0),
            opacity: _still(100),
            midpoint: 50),
      ];

  Finder ring(String id, int stop) =>
      find.byKey(ValueKey<String>('viewer-ramp-stop-$id/$stop'));

  Future<TestGesture> pull(WidgetTester tester, Offset from, double by) async {
    final hand =
        await tester.startGesture(from, kind: PointerDeviceKind.mouse);
    for (var i = 0; i < 5; i++) {
      await hand.moveBy(Offset(by / 5, 0));
      await tester.pump();
    }
    return hand;
  }

  Future<void> drag(WidgetTester tester, Offset from, double by) async {
    await (await pull(tester, from, by)).up();
    await tester.pumpAndSettle();
  }

  Future<void> undo(WidgetTester tester, LumitState state) async {
    state.project!.undo();
    state.notifyDocumentChanged();
    await tester.pumpAndSettle();
  }

  Future<void> typeOpacity(WidgetTester tester) async {
    final field = find.byKey(const ValueKey<String>('grad-stop-opacity'));
    await tester.tap(field);
    await tester.pumpAndSettle();
    await tester.enterText(
        find.descendant(of: field, matching: find.byType(EditableText)), '30');
    await tester.pump();
  }

  Offset onBar(WidgetTester tester, double percent) {
    final bar = tester.getRect(find.byKey(const ValueKey<String>('grad-ramp')));
    return Offset(
        bar.left + 26 + (bar.width - 52) * percent / 100, bar.top + 24);
  }

  testWidgets('an undone drag stays undone when another colour is chosen',
      (tester) async {
    final p = await open(tester, viewer: true, stops: green);
    await drag(tester, onBar(tester, 40), 40);
    expect(still(p.item().gradientStops.single.position), greaterThan(50));
    await press(tester, p.ui, LogicalKeyboardKey.arrowDown);
    await undo(tester, p.state);
    await press(tester, p.ui, LogicalKeyboardKey.digit9, types: '9');
    expect(still(p.item().gradientEndPosition), 90);
    expect(still(p.item().gradientStops.single.position), 40);
  });

  testWidgets('a colour in hand and an undo do not cross', (tester) async {
    final p = await open(tester, viewer: true, stops: green);
    final bar = await pull(tester, onBar(tester, 0), 40);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    expect(await press(tester, p.ui, LogicalKeyboardKey.keyZ), isTrue);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await bar.up();
    await tester.pumpAndSettle();
    expect(still(p.item().gradientStartPosition), greaterThan(5));
    await undo(tester, p.state);
    expect(still(p.item().gradientStartPosition), 0);

    await drag(tester, tester.getCenter(ring(p.id, 2)), 60);
    expect(still(p.item().gradientStops.single.position), greaterThan(50));
    final hand = await pull(tester, tester.getCenter(ring(p.id, 1)), -60);
    await undo(tester, p.state);
    await hand.up();
    await tester.pumpAndSettle();
    expect(still(p.item().gradientStops.single.position), 40);
    expect(still(p.item().gradientEndPosition), 100);
    expect(p.ui.rampInHand.value?.ramp, isNull);
  });

  testWidgets('a number typed is kept when a ring in the Viewer is dragged',
      (tester) async {
    for (final stop in [0, 2]) {
      final p = await open(tester, viewer: true, stops: green);
      await typeOpacity(tester);
      await drag(tester, tester.getCenter(ring(p.id, stop)), 60);
      expect(still(p.item().gradientStartOpacity), 30);
      final at = stop == 0
          ? p.item().gradientStartPosition
          : p.item().gradientStops.single.position;
      expect(still(at), greaterThan(stop == 0 ? 5 : 45));
      closeLumitPopups();
      await tester.pumpAndSettle();
      await tester.pumpWidget(const SizedBox());
    }
  });

  testWidgets('the rings go when the editor closes on a typed number',
      (tester) async {
    final p = await open(tester, viewer: true, stops: green);
    await typeOpacity(tester);
    await tester.tapAt(const Offset(1270, 1390),
        kind: PointerDeviceKind.mouse);
    await tester.pumpAndSettle();
    p.ui.selectedProperties.value = [];
    await tester.pumpAndSettle();
    expect(still(p.item().gradientStartOpacity), 30);
    expect(p.ui.rampInHand.value?.open, isFalse);
    expect(ring(p.id, 0), findsNothing);
  });

  testWidgets('a ring in hand is put back when the tool or the marks go',
      (tester) async {
    final p =
        await open(tester, viewer: true, editor: false, stops: green);
    p.ui.workspace.interface.hideControlsWhilePlaying = true;
    for (final (gone, back) in [
      (
        () => p.ui.tools.select(ToolMode.hand),
        () => p.ui.tools.select(ToolMode.select)
      ),
      (() => p.ui.playing.value = true, () => p.ui.playing.value = false),
    ]) {
      final hand = await pull(tester, tester.getCenter(ring(p.id, 2)), 60);
      gone();
      await tester.pump();
      await tester.pump();
      expect(ring(p.id, 2), findsNothing);
      await hand.up();
      back();
      await tester.pumpAndSettle();
      expect(p.ui.rampInHand.value?.ramp, isNull);
      await drag(tester, tester.getCenter(ring(p.id, 0)), 30);
      expect(still(p.item().gradientStops.single.position), 40);
      await undo(tester, p.state);
    }
  });

  testWidgets('a colour an expression places stays where it is',
      (tester) async {
    const placed = BridgeScalar.expression(
        '30', BridgeExpressionLanguage.javaScript);
    final p = await open(tester,
        viewer: true,
        stops: (_) => [
              BridgeGradientStop(
                  position: placed,
                  colour: _colour(0, 1, 0),
                  opacity: _still(100),
                  midpoint: 50),
            ]);
    final was = tester.getCenter(ring(p.id, 2));
    for (final from in [was, onBar(tester, 30)]) {
      final hand = await pull(tester, from, 40);
      expect(tester.getCenter(ring(p.id, 2)), was);
      await hand.up();
      await tester.pumpAndSettle();
      expect(p.item().gradientStops.single.position, placed);
    }
  });

  testWidgets('keys add, choose, move and remove a colour, one step each',
      (tester) async {
    final p = await open(tester);
    expect(await press(tester, p.ui, LogicalKeyboardKey.enter), isTrue);
    expect(still(p.item().gradientStops.single.position), closeTo(50, 0.01));
    await press(tester, p.ui, LogicalKeyboardKey.arrowRight);
    expect(still(p.item().gradientStops.single.position), closeTo(51, 0.01));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await press(tester, p.ui, LogicalKeyboardKey.arrowLeft);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    expect(still(p.item().gradientStops.single.position), closeTo(41, 0.01));

    p.state.project!.undo();
    p.state.notifyDocumentChanged();
    await tester.pumpAndSettle();
    expect(still(p.item().gradientStops.single.position), closeTo(51, 0.01));
    await press(tester, p.ui, LogicalKeyboardKey.arrowRight, repeats: 8);
    expect(still(p.item().gradientStops.single.position), closeTo(60, 0.01));
    p.state.project!.undo();
    p.state.notifyDocumentChanged();
    await tester.pumpAndSettle();
    expect(still(p.item().gradientStops.single.position), closeTo(51, 0.01));

    await press(tester, p.ui, LogicalKeyboardKey.arrowDown);
    await press(tester, p.ui, LogicalKeyboardKey.arrowLeft);
    expect(still(p.item().gradientEndPosition), 99);
    await press(tester, p.ui, LogicalKeyboardKey.arrowUp);
    final bar = tester.getRect(find.byKey(const ValueKey<String>('grad-ramp')));
    final hand = await tester
        .startGesture(Offset(bar.left + 26 + (bar.width - 52) * 0.51, bar.center.dy));
    expect(await press(tester, p.ui, LogicalKeyboardKey.delete), isTrue);
    await hand.up();
    expect(p.item().gradientStops, hasLength(1),
        reason: 'a stop in hand stays, and the layer is not deleted');
    await press(tester, p.ui, LogicalKeyboardKey.delete, repeats: 3);
    expect(p.item().gradientStops, isEmpty);

    expect(await press(tester, p.ui, LogicalKeyboardKey.space), isFalse);
    closeLumitPopups();
    await tester.pumpAndSettle();
    expect(await press(tester, p.ui, LogicalKeyboardKey.delete), isFalse);
  });

  testWidgets('1 to 9 and = put a stop in place', (tester) async {
    final p = await open(tester);
    await press(tester, p.ui, LogicalKeyboardKey.enter);
    double place() => still(p.item().gradientStops.single.position);
    expect(await press(tester, p.ui, LogicalKeyboardKey.digit3, types: '3'),
        isTrue);
    expect(place(), 30);
    await press(tester, p.ui, LogicalKeyboardKey.equal, types: '=');
    expect(place(), 50);
    await press(tester, p.ui, LogicalKeyboardKey.arrowDown);
    await press(tester, p.ui, LogicalKeyboardKey.numpad9, types: '9');
    expect(still(p.item().gradientEndPosition), 90);
    await press(tester, p.ui, LogicalKeyboardKey.equal, types: '=');
    expect(still(p.item().gradientEndPosition), 90,
        reason: 'an end has one neighbour');
  });

  testWidgets('an end taken off hands its place on with its neighbour\'s keys',
      (tester) async {
    BridgeScalar keyed(CompositionReference comp) => BridgeScalar.keyframed([
          for (final (frame, value) in [(0, 40.0), (20, 60.0)])
            BridgeKeyframe(
                time: comp.timeOfFrame(frame: frame),
                value: value,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear()),
        ]);
    final p = await open(tester,
        stops: (comp) => [
              BridgeGradientStop(
                  position: keyed(comp),
                  colour: _colour(0, 1, 0),
                  opacity: _still(80),
                  midpoint: 30),
            ]);
    await tester
        .tap(find.byKey(const ValueKey<String>('grad-remove')));
    await tester.pumpAndSettle();
    final i = p.item();
    expect(i.gradientStops, isEmpty);
    expect(i.fill, _colour(0, 1, 0));
    expect(i.gradientStartOpacity, _still(80));
    expect(i.gradientMidpoints.first, 30);
    expect(
        [
          for (final k
              in (i.gradientStartPosition as BridgeScalar_Keyframed).field0)
            k.value
        ],
        [40, 60]);
    p.state.project!.undo();
    expect(p.item().gradientStops, hasLength(1));
    expect(p.item().fill, _colour(1, 0, 0));
  });

  testWidgets('opened from the keyboard, the keys are the editor\'s',
      (tester) async {
    final p = await open(tester);
    closeLumitPopups();
    await tester.pumpAndSettle();
    Focus.of(tester.element(find.descendant(
            of: find.byType(RampChip), matching: find.byType(CustomPaint))))
        .requestFocus();
    await tester.pumpAndSettle();
    expect(FocusManager.instance.primaryFocus, isA<ControlFocusNode>());
    await press(tester, p.ui, LogicalKeyboardKey.enter);
    expect(find.byKey(const ValueKey<String>('grad-editor')), findsOneWidget);
    expect(await press(tester, p.ui, LogicalKeyboardKey.enter), isTrue);
    expect(p.item().gradientStops, hasLength(1));
    closeLumitPopups();
    await tester.pumpAndSettle();
    expect(FocusManager.instance.primaryFocus, isA<ControlFocusNode>());
  });

  testWidgets('a midpoint dragged is one step, and Escape writes nothing',
      (tester) async {
    final p = await open(tester);
    final bar = tester.getRect(find.byKey(const ValueKey<String>('grad-ramp')));
    final middle = bar.center;
    final drag = await tester.startGesture(middle);
    await drag.moveBy(const Offset(20, 0));
    await tester.pump();
    await drag.moveBy(const Offset(60, 0));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await drag.up();
    await tester.pumpAndSettle();
    expect(p.item().gradientMidpoints.firstOrNull ?? 50, 50);

    final again = await tester.startGesture(middle);
    for (var i = 0; i < 6; i++) {
      await again.moveBy(const Offset(16, 0));
      await tester.pump();
    }
    await again.up();
    await tester.pumpAndSettle();
    expect(p.item().gradientMidpoints.first, closeTo(50 + 96 / 238 * 100, 0.5));
    p.state.project!.undo();
    p.state.notifyDocumentChanged();
    await tester.pumpAndSettle();
    expect(p.item().gradientMidpoints.firstOrNull ?? 50, 50);
  });

  testWidgets('Particulate writes both ends and what is between as one step',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    comp.addSolidLayer();
    final layer = comp.getLayers().single;
    layer.addEffect(name: 'particulate');
    final staged = layer.getEffects();
    staged.single
      ..setValue(
          id: 'colour', value: BridgeEffectValue.colour(_colour(1, 0, 0)))
      ..setValue(
          id: 'end_colour', value: BridgeEffectValue.colour(_colour(0, 0, 1)));
    layer.setEffects(effects: staged);
    p.uiState
      ..setSelectedComp(comp)
      ..selectedLayer.value = layer;
    p.uiState.model.refresh();
    tester.view.physicalSize = const Size(900, 4000);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    addTearDown(closeLumitPopups);
    await tester.pumpWidget(hostPanel(
      child: const EffectControlsPanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(480, 4000),
    ));
    await tester.pump();
    Map<String, BridgeEffectValue> values() => {
          for (final v in layer.getEffects().single.getInfo().values)
            v.id: v.value
        };
    final before = values();
    await tester.tap(find.text('Over life'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey<String>(
        'fx-gradient-${layer.getEffects().single.id()}-colour_over_life')));
    await tester.pumpAndSettle();
    await press(tester, p.uiState, LogicalKeyboardKey.enter);
    for (var i = 0; i < 3; i++) {
      await tester.tap(find.byKey(const ValueKey<String>('grad-reverse')));
      await tester.pumpAndSettle();
    }
    final after = values();
    BridgeColour colour(Map<String, BridgeEffectValue> of, String id) =>
        (of[id]! as BridgeEffectValue_Colour).field0;
    expect(after['colour_over_life'], isNot(before['colour_over_life']));
    expect(colour(after, 'colour').r, colour(before, 'end_colour').r);
    expect(colour(after, 'end_colour').r, colour(before, 'colour').r);

    p.state.project!.undo();
    expect(colour(values(), 'colour'), colour(before, 'colour'));
    p.state.project!.undo();
    p.state.project!.undo();
    expect(values()['colour_over_life'], isNot(before['colour_over_life']),
        reason: 'only the reverses are undone');
    p.state.project!.undo();
    expect(values()['colour_over_life'], before['colour_over_life']);
  });
}
