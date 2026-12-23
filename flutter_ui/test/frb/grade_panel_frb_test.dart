// The Grade panel grades the shot it shows: a picked Cut clip's own stack,
// never the Sequence layer the clip sits on.

import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/grade_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_grade_windows.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/state/grade_target.dart';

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
    p.uiState.cutClip.value = (layer: seq, clip: clip);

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

  testWidgets('Delete on a window point is not left for the layer',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    layer.addEffect(name: 'correction');
    final stack = layer.getEffects();
    void set(String id, BridgeEffectValue value) =>
        stack.single.setValue(id: id, value: value);
    set('win1_shape', const BridgeEffectValue.choice(3));
    for (final (id, v) in [('x', 400.0), ('y', 300.0), ('w', 300.0), ('h', 200.0)]) {
      set('win1_$id', BridgeEffectValue.float(BridgeScalar.static_(v)));
    }
    set(
        'win1_points',
        BridgeEffectValue.shape([
          for (final (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)])
            Float32List.fromList([x, y]),
        ]));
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
    int points() => switch (layer
            .getEffects()
            .single
            .getInfo()
            .values
            .firstWhere((v) => v.id == 'win1_points')
            .value) {
          BridgeEffectValue_Shape(:final field0) => field0.length,
          _ => -1,
        };
    expect(points(), 4);
    await tester.tap(find.byKey(const ValueKey('viewer-window-1-point-0')));
    await tester.pump(const Duration(milliseconds: 500));
    expect(
        p.uiState.penKeys.any((takes) => takes(const KeyDownEvent(
            physicalKey: PhysicalKeyboardKey.backspace,
            logicalKey: LogicalKeyboardKey.backspace,
            timeStamp: Duration.zero))),
        isTrue);
    expect(points(), 3);
  });
}
