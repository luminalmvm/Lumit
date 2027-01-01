// The Grade panel grades the shot it shows: a picked Cut clip's own stack,
// never the Sequence layer the clip sits on.

import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/grade_actions.dart';
import 'package:lumit_flutter/panels/grade_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_grade_windows.dart';
import 'package:lumit_flutter/src/rust/api/colour.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/state/dropper.dart';
import 'package:lumit_flutter/state/grade_target.dart';
import 'package:lumit_flutter/widgets/ui_scale.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a wheel drag on a picked clip grades that clip, as one step',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    final seq = comp.addSequenceLayer();
    final footage = project.importFootage(path: 'C:/clips/shot.mov');
    seq.addClip(footage: footage, atFrame: 0, overlap: false);
    p.uiState
      ..setSelectedComp(comp)
      ..selectedLayer.value = seq;
    final clip = p.uiState.model.byId(seq.internallayerId)!.info.clips.single.id;
    p.uiState.selectTimelineClip(seq, clip);

    const size = Size(480, 760);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
        child: const GradePanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: size));
    await tester.pump();

    await tester.drag(
        find.byKey(const ValueKey('grade-wheel-lift')), const Offset(40, 0));
    // Past the wheel's double-click window, so no timer outlives the test.
    await tester.pump(const Duration(milliseconds: 500));

    List<String> clipEffects() => [
          for (final e in seq.getClipEffects(clip: clip, onCompClock: false))
            e.name()
        ];
    expect(clipEffects(), ['correction'],
        reason: 'the first touch adds Correction 1 to the clip');
    expect(seq.getEffects(), isEmpty,
        reason: 'the Sequence layer itself is left alone');

    await tester.tap(find.byKey(const ValueKey('grade-wheel-lift-0')));
    await tester.pump(const Duration(milliseconds: 500));
    expect(clipEffects(), ['correction'],
        reason: 'a click on a number keeps the drag before it');

    project.undo();
    expect(clipEffects(), isEmpty,
        reason: 'the drag and the node it added are one undo step');
  });

  testWidgets('picking a shot on a track picks its clip, not the whole track',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    final seq = comp.addSequenceLayer();
    final footage = project.importFootage(path: 'C:/clips/shot.mov');
    seq.addClip(footage: footage, atFrame: 0, overlap: false);
    seq.addClip(footage: footage, atFrame: 100, overlap: false);
    p.uiState.setSelectedComp(comp);

    final shot = comp.shots().last;
    expect(shot.clip, isNotNull);
    pickShots(p.uiState, shot);
    await tester.pump();

    expect(p.uiState.selectedLayer.value?.internallayerId, seq.internallayerId);
    expect(p.uiState.gradeShot.value?.clip, shot.clip);
  });

  testWidgets('deselecting mid-drag closes the step the drag had open',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    p.uiState
      ..setSelectedComp(comp)
      ..selectedLayer.value = layer;
    const size = Size(480, 760);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
        child: const GradePanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: size));
    await tester.pump();

    final hand = await tester.startGesture(
        tester.getCenter(find.byKey(const ValueKey('grade-wheel-lift'))));
    await hand.moveBy(const Offset(30, 0));
    await hand.moveBy(const Offset(30, 0));
    p.uiState.selectedLayer.value = null;
    await tester.pump();
    await hand.moveBy(const Offset(10, 0));
    await hand.up();
    await tester.pump(const Duration(milliseconds: 500));

    comp.addSolidLayer();
    project.undo();
    expect(layer.getEffects(), isNotEmpty,
        reason: 'the layer after the drag is a step of its own');
  });

  testWidgets('Enter in a number nobody changed adds no grade', (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    p.uiState
      ..setSelectedComp(comp)
      ..selectedLayer.value = layer;
    const size = Size(480, 760);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
        child: const GradePanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: size));
    await tester.pump();

    final field = find.byKey(const ValueKey('grade-wheel-lift-0'));
    Future<void> type([String? text]) async {
      await tester.tap(field);
      await tester.pump(const Duration(milliseconds: 500));
      final box = find.descendant(of: field, matching: find.byType(EditableText));
      if (text != null) await tester.enterText(box, text);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump(const Duration(milliseconds: 500));
    }

    await type();
    expect(layer.getEffects(), isEmpty);
    await type('0.2');
    expect(layer.getEffects(), hasLength(1));
    project.undo();
    expect(layer.getEffects(), isEmpty);
    project.undo();
    expect(comp.getLayers(), isEmpty,
        reason: 'the untouched number left no step');
  });

  testWidgets('a node reset is offered for a change on another picked shot',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layers = [comp.addSolidLayer(), comp.addSolidLayer()];
    for (final layer in layers) {
      layer.addEffect(name: 'cdl');
    }
    final stack = layers[1].getEffects();
    stack.single.setValue(
        id: 'saturation',
        value: const BridgeEffectValue.float(BridgeScalar.static_(0.5)));
    layers[1].setEffects(effects: stack);
    p.uiState.setSelectedComp(comp);
    p.uiState.setSelection(layers);
    p.uiState.selectedLayer.value = layers.first;
    const size = Size(480, 760);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
        child: const GradePanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: size));
    await tester.pump();
    final reset = find.byWidgetPredicate((w) =>
        w.key is ValueKey<String> &&
        (w.key! as ValueKey<String>).value.startsWith('grade-reset-'));
    await tester.tap(reset);
    await tester.pump(const Duration(milliseconds: 500));
    final now = layers[1].getEffects().single.getInfo().values;
    expect(now.firstWhere((v) => v.id == 'saturation').value,
        isNot(const BridgeEffectValue.float(BridgeScalar.static_(0.5))));
  });

  for (final closed in [false, true]) {
    testWidgets(
        'a neutral pick reads the picture, not its own preview'
        '${closed ? ', with the panel closed' : ''}', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      p.uiState
        ..setSelectedComp(comp)
        ..setSelection([layer])
        ..grade.page.value = GradePage.adjust;
      p.uiState.model.refresh();
      const size = Size(480, 760);
      await tester.pumpWidget(hostPanel(
          child: const GradePanelFrb(),
          state: p.state,
          uiState: p.uiState,
          size: size));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('dropper-grade-neutral')));
      await tester.pump(const Duration(milliseconds: 500));

      if (closed) await tester.pumpWidget(const SizedBox());
      const sample = DropperSample(
          r: 0.6, g: 0.5, b: 0.4, depth: 0, x: 0, y: 0, xFrac: 0, yFrac: 0, region: 1);
      p.uiState.dropper.value!
        ..onPreview!(sample)
        ..onPick(sample);
      await tester.pump(const Duration(milliseconds: 500));

      final want =
          whiteBalanceFor(r: 0.6, g: 0.5, b: 0.4, temperature: 0, tint: 0);
      final values = layer.getEffects().single.getInfo().values;
      double held(String id) =>
          switch (values.firstWhere((v) => v.id == id).value) {
            BridgeEffectValue_Float(field0: BridgeScalar_Static(:final field0)) =>
              field0,
            _ => double.nan,
          };
      expect(held('temperature'), closeTo(want.temperature, 0.01));
      expect(held('tint'), closeTo(want.tint, 0.01));
    });
  }

  testWidgets('a window dragged in the Viewer keeps an expression on it',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    layer.addEffect(name: 'correction');
    final stack = layer.getEffects();
    void set(String id, BridgeEffectValue value) =>
        stack.single.setValue(id: id, value: value);
    const text = BridgeScalar.expression(
        '200 + 200', BridgeExpressionLanguage.javaScript);
    set('win1_shape', const BridgeEffectValue.choice(1));
    set('win1_x', const BridgeEffectValue.float(text));
    for (final (id, v) in [('y', 300.0), ('w', 300.0), ('h', 200.0)]) {
      set('win1_$id', BridgeEffectValue.float(BridgeScalar.static_(v)));
    }
    layer.setEffects(effects: stack);
    p.uiState
      ..setSelectedComp(comp)
      ..setSelection([layer]);
    p.uiState.model.refresh();
    p.uiState.grade
      ..shot.value = GradeShot(layer)
      ..window.value = 1;
    const size = Size(800, 600);
    await tester.pumpWidget(hostPanel(
        child: Stack(children: [
          ViewerGradeWindows(
              uiState: p.uiState,
              comp: comp,
              fitted: Offset.zero & size,
              compSize: size,
              mapOf: (_) => null),
        ]),
        state: p.state,
        uiState: p.uiState,
        size: size));
    await tester.pump();
    final grip = find.byKey(const ValueKey('viewer-window-1-centre'));
    expect(tester.getCenter(grip), const Offset(400, 300));
    await tester.drag(grip, const Offset(60, 40));
    await tester.pump(const Duration(milliseconds: 500));
    BridgeScalar at(String id) => switch (layer
            .getEffects()
            .single
            .getInfo()
            .values
            .firstWhere((v) => v.id == id)
            .value) {
          BridgeEffectValue_Float(:final field0) => field0,
          _ => const BridgeScalar.static_(-1),
        };
    expect(at('win1_x'), isA<BridgeScalar_Expression>());
    expect(at('win1_y'), isNot(const BridgeScalar.static_(300)));
  });

  testWidgets('a window handle stays under the pointer when the interface is '
      'scaled', (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    layer.addEffect(name: 'correction');
    final stack = layer.getEffects();
    stack.single
        .setValue(id: 'win1_shape', value: const BridgeEffectValue.choice(1));
    for (final (id, v) in [('x', 300.0), ('y', 200.0), ('w', 200.0), ('h', 160.0)]) {
      stack.single.setValue(
          id: 'win1_$id',
          value: BridgeEffectValue.float(BridgeScalar.static_(v)));
    }
    layer.setEffects(effects: stack);
    p.uiState
      ..setSelectedComp(comp)
      ..setSelection([layer]);
    p.uiState.model.refresh();
    p.uiState.grade
      ..shot.value = GradeShot(layer)
      ..window.value = 1;
    const size = Size(800, 600);
    await tester.pumpWidget(hostPanel(
        child: UiScaleView(
            scale: 1.0,
            child: Stack(children: [
              ViewerGradeWindows(
                  uiState: p.uiState,
                  comp: comp,
                  fitted: Offset.zero & size,
                  compSize: size,
                  mapOf: (_) => null),
            ])),
        state: p.state,
        uiState: p.uiState,
        size: size));
    await tester.pump();
    for (final (name, by) in [
      ('centre', const Offset(60, 40)),
      ('edge-x1', const Offset(50, 0)),
      ('edge-y1', const Offset(0, 30)),
    ]) {
      final grip = find.byKey(ValueKey('viewer-window-1-$name'));
      final from = tester.getCenter(grip);
      await tester.drag(grip, by);
      await tester.pump(const Duration(milliseconds: 500));
      expect((tester.getCenter(grip) - from - by).distance, lessThan(0.5),
          reason: name);
    }
  });

  testWidgets('Delete on a window point is not left for the layer',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    layer.addEffect(name: 'correction');
    final stack = layer.getEffects();
    void set(String id, BridgeEffectValue value) =>
        stack.single.setValue(id: id, value: value);
    for (final n in [1, 2]) {
      set('win${n}_shape', const BridgeEffectValue.choice(3));
      for (final (id, v) in [('x', 400.0), ('y', 300.0), ('w', 300.0), ('h', 200.0)]) {
        set('win${n}_$id', BridgeEffectValue.float(BridgeScalar.static_(v)));
      }
      set(
          'win${n}_points',
          BridgeEffectValue.shape([
            for (final (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)])
              Float32List.fromList([x, y]),
          ]));
    }
    layer.setEffects(effects: stack);
    p.uiState
      ..setSelectedComp(comp)
      ..setSelection([layer]);
    p.uiState.model.refresh();
    p.uiState.grade
      ..shot.value = GradeShot(layer)
      ..window.value = 1;
    const size = Size(800, 600);
    await tester.pumpWidget(hostPanel(
        child: Stack(children: [
          ViewerGradeWindows(
              uiState: p.uiState,
              comp: comp,
              fitted: Offset.zero & size,
              compSize: size,
              mapOf: (_) => null),
        ]),
        state: p.state,
        uiState: p.uiState,
        size: size));
    await tester.pump();
    int points([int n = 1]) => switch (layer
            .getEffects()
            .single
            .getInfo()
            .values
            .firstWhere((v) => v.id == 'win${n}_points')
            .value) {
          BridgeEffectValue_Shape(:final field0) => field0.length,
          _ => -1,
        };
    expect(points(), 4);
    await tester.tap(find.byKey(const ValueKey('viewer-window-1-point-0')));
    await tester.pump(const Duration(milliseconds: 500));
    bool press() => p.uiState.penKeys.any((takes) => takes(const KeyDownEvent(
        physicalKey: PhysicalKeyboardKey.backspace,
        logicalKey: LogicalKeyboardKey.backspace,
        timeStamp: Duration.zero)));
    p.uiState.grade.window.value = 2;
    await tester.pump();
    press();
    expect(points(2), 4, reason: 'nothing is picked on this window');
    p.uiState.grade.window.value = 1;
    await tester.pump();
    expect(press(), isTrue);
    expect(points(), 3);
  });

  test('a comparison with a shot ends with its composition', () {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    comp.addSolidLayer();
    final other = project.newComposition(name: 'Other');
    p.uiState.setSelectedComp(comp);
    p.uiState.grade.compareWith(GradeReference.shot(
        GradeShot(comp.getLayers().single),
        frame: 0,
        name: 'Shot'));
    p.uiState.setSelectedComp(comp);
    expect(p.uiState.grade.reference.value, isNotNull);
    p.uiState.setSelectedComp(other);
    expect(p.uiState.grade.reference.value, isNull);
    expect(p.uiState.grade.comparing.value, isFalse);
  });
}
