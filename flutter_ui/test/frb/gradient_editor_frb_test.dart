import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/gradient_stops_popover.dart';
import 'package:lumit_flutter/panels/shape_entries.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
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
        BridgeShapeItem Function() item,
      })> open(WidgetTester tester,
      {List<BridgeGradientStop> Function(CompositionReference comp)?
          stops}) async {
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
        vertices: [corner(0, 0), corner(60, 0), corner(60, 60), corner(0, 60)],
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
        gradientEndX: _still(60),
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
        pathKeys: const [],
      ),
    ]);
    p.uiState.model.refresh();
    tester.view.physicalSize = const Size(1280, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    addTearDown(closeLumitPopups);
    await tester.pumpWidget(hostPanel(
      child: const TimelinePanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1280, 900),
    ));
    await tester.pump();
    for (final key in [
      'tl-twirl-${layer.internallayerId}',
      'tl-group-${layer.internallayerId}/contents',
      'tl-shape-twirl-$id',
      'tl-shape-gradientStops-$id',
    ]) {
      final row = find.byKey(ValueKey<String>(key));
      await tester.ensureVisible(row);
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
    }
    expect(find.byKey(const ValueKey<String>('grad-editor')), findsOneWidget);
    return (
      state: p.state,
      ui: p.uiState,
      layer: layer,
      comp: comp,
      item: () => layer.getShapeContents().items.single,
    );
  }

  double still(BridgeScalar s) => (s as BridgeScalar_Static).field0;

  Future<bool> press(
      WidgetTester tester, LumitUiState ui, LogicalKeyboardKey key,
      {int repeats = 0}) async {
    var took = false;
    bool shell(KeyEvent event) {
      if (event is! KeyUpEvent &&
          FocusManager.instance.primaryFocus is! ControlFocusNode) {
        took = ui.penKeys.any((takes) => takes(event)) || took;
      }
      return took;
    }

    HardwareKeyboard.instance.addHandler(shell);
    await tester.sendKeyDownEvent(key);
    for (var i = 0; i < repeats; i++) {
      await tester.sendKeyRepeatEvent(key);
    }
    await tester.sendKeyUpEvent(key);
    HardwareKeyboard.instance.removeHandler(shell);
    await tester.pumpAndSettle();
    return took;
  }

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
        .startGesture(Offset(bar.left + 14 + (bar.width - 28) * 0.51, bar.top + 50));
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
        .tap(find.byKey(const ValueKey<String>('grad-stop-remove-0')));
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
    final middle = Offset(bar.center.dx, bar.top + 14 + 30 + 11);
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
    expect(p.item().gradientMidpoints.first, inInclusiveRange(65, 75));
    p.state.project!.undo();
    p.state.notifyDocumentChanged();
    await tester.pumpAndSettle();
    expect(p.item().gradientMidpoints.firstOrNull ?? 50, 50);
  });

  testWidgets('a gradient is kept, used again and forgotten', (tester) async {
    final p = await open(tester);
    await press(tester, p.ui, LogicalKeyboardKey.enter);
    Finder kept(String id) =>
        find.byKey(ValueKey<String>('grad-kept-$id'));
    await tester.tap(kept('add'));
    await tester.pumpAndSettle();
    expect(p.ui.workspace.keptGradients, hasLength(1));
    await press(tester, p.ui, LogicalKeyboardKey.delete);
    expect(p.item().gradientStops, isEmpty);

    await tester.tap(kept('0'));
    await tester.pumpAndSettle();
    expect(p.item().gradientStops, hasLength(1));

    await tester.tapAt(tester.getCenter(kept('0')), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester
        .tap(find.byKey(const ValueKey<String>('grad-kept-forget')));
    await tester.pumpAndSettle();
    expect(p.ui.workspace.keptGradients, isEmpty);
    expect(kept('0'), findsNothing);
    expect(p.item().gradientStops, hasLength(1));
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
