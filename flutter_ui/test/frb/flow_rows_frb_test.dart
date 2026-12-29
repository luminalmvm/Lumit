// The Flow group on frb: the layer option, specified then built.
//
// Two things are being pinned here. That flow is reachable *only* as a switch —
// it left the in-between-frames dropdown, so it can no longer be picked as if
// it were a peer of Nearest and Blend — and that every parameter behind it
// actually reaches the document, which is what the whole group exists for after
// two decisions' worth of engine sat with no control surface at all.

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/flow_rows_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/widgets/controls.dart' show Caret;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Flow group (frb)', () {
    ({LumitState state, LumitUiState uiState, CompositionReference comp})
        withComp() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      return (state: p.state, uiState: p.uiState, comp: comp);
    }

    LayerReference footageLayer(dynamic p) {
      final footage =
          (p.state as LumitState).project!.importFootage(path: 'C:/c/shot.mov');
      (p.comp as CompositionReference)
          .addFootageLayer(footage: footage);
      final layer = (p.comp as CompositionReference).getLayers().single;
      (p.uiState as LumitUiState).selectedLayer.value = layer;
      return layer;
    }

    Future<void> mount(WidgetTester tester, dynamic p) async {
      (p.uiState as LumitUiState)
          .workspace
          .interface
          .transformInEffectControls = true;
      await tester.pumpWidget(hostPanel(
        child: const EffectControlsPanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: const Size(560, 900),
      ));
      await tester.pump();
    }

    testWidgets('the group is in the Timeline fold-out, where Transform lives',
        (tester) async {
      // The regression this pins: the group was first built into the Effect
      // controls panel, which hides its layer sections behind a setting that
      // is *off* by default — so turning flow on showed no controls at all.
      // The decision says "in the expanded layer", and the expanded layer is
      // the Timeline's twirl-down, which is where Transform actually is.
      final p = withComp();
      final layer = footageLayer(p);
      layer.setFlowEnabled(on_: true);

      final rows = layerFoldRows(
        entry: p.comp.getModel().layers.single,
        open: {flowPath(layer.internallayerId.toString())},
        hasAudio: false,
      );
      expect(
        rows.whereType<FoldGroupRow>().map((g) => g.label),
        contains('Flow'),
      );
      expect(
        rows.whereType<FoldFlowRow>().map((r) => r.kind).toSet(),
        FlowRowKind.values.toSet(),
        reason: 'every parameter has a row',
      );

      layer.setFlowEnabled(on_: false);
      final without = layerFoldRows(
        entry: p.comp.getModel().layers.single,
        open: const {},
        hasAudio: false,
      );
      expect(
        without.whereType<FoldGroupRow>().map((g) => g.label),
        isNot(contains('Flow')),
      );
    });

    testWidgets('the engine is a row in the group, with two engines on it',
        (tester) async {
      final p = withComp();
      final layer = footageLayer(p);
      layer.setFlowEnabled(on_: true);
      await mount(tester, p);

      // Two, in the order the engine stores them: the code is the index, so a
      // list drawn the other way round would rename what stored projects say.
      expect(flowEngineOptions, ['Built in', 'RIFE']);

      await tester.tap(find.byKey(const ValueKey('flow-engine')));
      await tester.pumpAndSettle();
      expect(find.text('Built in'), findsWidgets);
      await tester.tap(find.text('RIFE').last);
      await tester.pumpAndSettle();

      // Written whole, as every row in this group is: one undo step, and the
      // seven settings beside it come back untouched.
      final after = layer.getFlowParams();
      expect(after.engine, 1, reason: 'the chosen engine reaches the document');
      expect(after.resolution, 0);
      expect(after.detail, 1);
      expect(after.smoothness, 50);
      expect(after.hudGuard, isTrue);
      expect(after.always, isFalse);
    });

    testWidgets('a cadence preset writes the rate it names', (tester) async {
      final p = withComp();
      final layer = footageLayer(p);
      layer.setFlowEnabled(on_: true);
      await mount(tester, p);

      // "On 2s" is 12 fps on 24 fps footage — the arithmetic an editor should
      // not have to do at the point of use.
      await tester.tap(find.descendant(
          of: find.byKey(const ValueKey('flow-input-rate')),
          matching: find.byType(Caret)));
      await tester.pumpAndSettle();
      await tester.tap(find.text('On 2s'));
      await tester.pumpAndSettle();

      final rate = layer.getFlowInputRate();
      expect(rate, isA<BridgeScalar_Static>());
      expect((rate as BridgeScalar_Static).field0, 12.0);

      p.state.project!.undo();
      expect((layer.getFlowInputRate() as BridgeScalar_Static).field0, 0.0);
    });

    testWidgets('Escape on a drag from Auto adds no keyframe', (tester) async {
      final p = withComp();
      final layer = footageLayer(p);
      layer.setFlowEnabled(on_: true);
      layer.setFlowInputRate(
          value: BridgeScalar.keyframed([
        BridgeKeyframe(
          time: p.comp.timeOfFrame(frame: 0),
          value: 0,
          interpIn: const BridgeSideInterp.hold(),
          interpOut: const BridgeSideInterp.hold(),
        ),
      ]));
      p.uiState.playheadFrame.value = 20;
      await mount(tester, p);

      final box = find.byKey(const ValueKey('flow-input-rate'));
      final drag = await tester.startGesture(
          tester.getTopLeft(box) + const Offset(20, 10),
          kind: PointerDeviceKind.mouse);
      for (var i = 0; i < 8; i++) {
        await drag.moveBy(const Offset(6, 0));
        await tester.pump(const Duration(milliseconds: 50));
      }
      expect(find.descendant(of: box, matching: find.text('Auto')), findsNothing);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await drag.up();
      await tester.pumpAndSettle();
      expect((layer.getFlowInputRate() as BridgeScalar_Keyframed).field0,
          hasLength(1));
      p.state.project!.undo();
      expect(layer.getFlowInputRate(), isA<BridgeScalar_Static>(),
          reason: 'the last step is still the one that set the keyframe');
    });

  }, skip: !engineAvailable);
}
