
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/graph_curve_list.dart'
    show GraphCurveList, curveListFolded;
import 'package:lumit_flutter/panels/graph_editor_frb.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart'
    show TimelineAxis;
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/tools.dart' show ToolMode;
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

Future<void> pressStrip(WidgetTester tester, String key, String label) async {
  final button = find.byKey(ValueKey<String>(key));
  if (button.hitTestable().evaluate().isNotEmpty) {
    await tester.tap(button);
    return;
  }
  await tester.tap(find.byKey(const ValueKey('tl-lane-bar-overflow')));
  await tester.pumpAndSettle();
  await tester.tap(find.text(label).last);
}

class _Drawn implements Canvas {
  _Drawn(this.clip);
  final Rect clip;
  final paths = <Path>[];

  @override
  Rect getLocalClipBounds() => clip;

  @override
  void drawPath(Path path, Paint paint) => paths.add(path);

  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}

void main() {
  setUpAll(initEngineForTests);

  group('Graph editor (frb)', () {
    ({
      LumitState state,
      LumitUiState uiState,
      CompositionReference comp,
      LayerReference layer,
    }) withLayer() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addAdjustmentLayer();
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      return (state: p.state, uiState: p.uiState, comp: comp, layer: layer);
    }

    void animateOpacity(
      CompositionReference comp,
      LayerReference layer, {
      List<int> frames = const [0, 100],
    }) {
      layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          for (final f in frames)
            BridgeKeyframe(
              time: comp.timeOfFrame(frame: f),
              value: f.toDouble(),
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
    }

    List<BridgeKeyframe> opacityKeys(LayerReference layer) =>
        (layer.getTransform().opacity as BridgeScalar_Keyframed).field0;

    /// The opacity channel's key ids, as the pane names them.
    String opacityKey(LayerReference layer, int index) =>
        'graph-key-${layer.internallayerId}/transform/opacity@opacity#$index';

    /// Click a property's name in Graph mode's own outline — the filtered
    /// animated list (§3.3), whose rows are already flat, so the name is the
    /// whole gesture. A **still** property is not on the Animated list, so
    /// Show is flipped to All to reach it. The outline's row is the first of
    /// that name: the graph's list of curves names it too.
    Future<void> pickProperty(WidgetTester tester, String label) async {
      await tester.tap(find.text(label).first);
      await tester.pump();
    }

    /// Mount the panel in Graph mode with a property picked.
    ///
    /// **The outline is the Layers outline**: the graph's own
    /// colour-ticked filtered list is gone, so a property is reached by
    /// twirling the layer open exactly as it is in Layers mode, and the
    /// `layersOutline` flag those tests used to pass has nothing left to
    /// switch.
    Future<void> mountGraph(WidgetTester tester, dynamic p,
        {bool selectOpacity = true}) async {
      // The outline alone is ~740 px of columns; the default 800×600 test
      // surface would push the graph pane off screen, and a plot under
      // 560 px folds the graph switch to one word.
      tester.view.physicalSize = const Size(1440, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: const Size(1440, 600),
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('tl-graph')));
      await tester.pump();
      if (!selectOpacity) return;
      final layer = (p as dynamic).layer as LayerReference;
      await tester.tap(
          find.byKey(ValueKey<String>('tl-twirl-${layer.internallayerId}')));
      await tester.pump();
      await tester.tap(find.text('Transform'));
      await tester.pump();
      await pickProperty(tester, 'Opacity');
    }

    /// The same chain with the playhead **between** keys: the drag
    /// starts by planting a key at the playhead — holding the value already
    /// there, so nothing moves — and the graph then carries that key live.
    /// This is the everyday shape of the reported bug: nobody drags a value
    /// while parked exactly on an existing key.
    testWidgets('a drag between keys plants one and the graph carries it',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer);
      // Frame 31, not a rounder number: 31/60 s as a double times 60 is not
      // 31.0, which is exactly the float mismatch that made the old preview
      // insert a duplicate key instead of replacing. Frame 50 is
      // float-exact and cannot catch it.
      p.uiState.scrubTo(31);
      await mountGraph(tester, p);

      expect(opacityKeys(p.layer).length, 2);

      final field = find.byKey(const ValueKey<String>('tl-tf-opacity'));
      final gesture = await tester.startGesture(tester.getCenter(field));
      await tester.pump();
      // The first move is spent crossing the recogniser's slop; the second is
      // the first that ticks.
      await gesture.moveBy(const Offset(30, 0));
      await tester.pump();
      await gesture.moveBy(const Offset(30, 0));
      await tester.pump();

      expect(opacityKeys(p.layer).length, 3,
          reason: 'the drag planted a key at the playhead as it began');
      expect(rowValueDrag.value, isNotNull);
      // Exactly three glyphs. The preview once matched keys by *float* frame
      // equality, and frame 31 at 60 fps does not read back as 31.0, so the
      // drag's key was inserted BESIDE the planted one instead of replacing
      // it — one extra key, every later diamond one index off, the dragged
      // key drawn at the next key's place.
      expect(
          find.byWidgetPredicate((w) =>
              w.key is ValueKey<String> &&
              ((w.key as ValueKey<String>).value)
                  .startsWith('graph-key-${p.layer.internallayerId}/')),
          findsNWidgets(3),
          reason: 'replaced in place, never duplicated');
      final planted = find.byKey(ValueKey<String>(opacityKey(p.layer, 1)));
      expect(planted, findsOneWidget,
          reason: 'and the graph shows the planted key mid-gesture');
      final during = tester.getCenter(planted);
      final lastBefore = tester
          .getCenter(find.byKey(ValueKey<String>(opacityKey(p.layer, 2))));

      await gesture.moveBy(const Offset(30, 0));
      await tester.pump();
      expect(tester.getCenter(planted).dy, lessThan(during.dy),
          reason: 'the planted key follows the pointer');
      expect(
          tester
              .getCenter(find.byKey(ValueKey<String>(opacityKey(p.layer, 2)))),
          lastBefore,
          reason: 'the keys after the playhead do not move with the drag');

      await gesture.up();
      await tester.pump();
      expect(rowValueDrag.value, isNull);
      expect(opacityKeys(p.layer).length, 3);
      p.state.project!.undo();
      expect(opacityKeys(p.layer).length, 2,
          reason: 'the planted key and the drag are one undo step');
    });

    testWidgets('a handle under the value hint still drags', (tester) async {
      final p = withLayer();
      final (from, to) = (
        p.comp.timeOfFrame(frame: 100),
        p.comp.timeOfFrame(frame: 1100)
      );
      final speed = -100 / (rationalSeconds(to) - rationalSeconds(from));
      p.layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          for (final (time, value) in [(from, 100.0), (to, 0.0)])
            BridgeKeyframe(
              time: time,
              value: value,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: BridgeSideInterp.bezier(
                  BridgeBezierSide(speed: speed, influence: 0.03)),
            ),
        ]),
      );
      await mountGraph(tester, p);
      await tester
          .tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 0))));
      await tester.pumpAndSettle();

      final handle = find.byKey(ValueKey<String>(
          '${opacityKey(p.layer, 0).replaceFirst('key', 'handle')}-out'));
      expect(
          tester
              .getRect(find.byKey(const ValueKey('graph-value-hint')))
              .contains(tester.getCenter(handle)),
          isTrue);
      await _drag(tester, handle, const Offset(60, 0));
      expect(sideInfluence(opacityKeys(p.layer).first.interpOut),
          greaterThan(0.1));
    });

    testWidgets('dragging a key moves it in time and value as one undo step',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer);
      await mountGraph(tester, p);

      final before = opacityKeys(p.layer);
      final beforeFrame = p.comp.frameAtTime(time: before[1].time);

      await _drag(tester, find.byKey(ValueKey<String>(opacityKey(p.layer, 1))),
          const Offset(60, 40));

      final after = opacityKeys(p.layer);
      expect(after, hasLength(2));
      expect(p.comp.frameAtTime(time: after[1].time), greaterThan(beforeFrame),
          reason: 'it moved later');
      expect(after[1].value, lessThan(before[1].value),
          reason: 'and dragging down lowered the value in the same gesture');

      p.state.project!.undo();
      final undone = opacityKeys(p.layer);
      expect(p.comp.frameAtTime(time: undone[1].time), beforeFrame,
          reason: 'one undo puts back both the time and the value');
      expect(undone[1].value, before[1].value);
    });

    testWidgets('a key dragged onto its neighbour does not land there',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 10]);
      await mountGraph(tester, p);

      await _drag(tester, find.byKey(ValueKey<String>(opacityKey(p.layer, 1))),
          const Offset(-900, 0));

      final keys = opacityKeys(p.layer);
      expect(keys, hasLength(2), reason: 'neither key was lost');
      final frames = keys.map((k) => p.comp.frameAtTime(time: k.time)).toList();
      expect(frames[0], isNot(frames[1]), reason: 'they still differ in time');
    });

    testWidgets('a linked key dragged past another keeps its own Y value',
        (tester) async {
      final p = withLayer();
      BridgeScalar scale(List<double> values) => BridgeScalar.keyframed([
            for (final (i, v) in values.indexed)
              BridgeKeyframe(
                time: p.comp.timeOfFrame(frame: 10 * (i + 1)),
                value: v,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear(),
              ),
          ]);
      p.layer.setTransforms(props: [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: [
        scale([100, 150, 200]),
        scale([50, 180, 90]),
      ]);
      await mountGraph(tester, p, selectOpacity: false);
      await tester.tap(
          find.byKey(ValueKey<String>('tl-twirl-${p.layer.internallayerId}')));
      await tester.pump();
      await tester.tap(find.text('Transform'));
      await tester.pump();
      await pickProperty(tester, 'Scale');

      final second = find.byWidgetPredicate((w) => switch (w.key) {
            ValueKey<String>(:final value) =>
              value.startsWith('graph-key-') && value.endsWith('#1'),
            _ => false,
          });
      await _drag(tester, second.first, const Offset(2000, 0));

      List<double> values(BridgeScalar s) =>
          [for (final k in (s as BridgeScalar_Keyframed).field0) k.value];
      final after = p.layer.getTransform();
      expect(values(after.scaleX), [100, 200, 150]);
      expect(values(after.scaleY), [50, 90, 180]);
    });

    testWidgets('the bottom bar buttons and F9 set the selected keys\' easing',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer);
      await mountGraph(tester, p);

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 0))));
      await tester.pump();

      await pressStrip(tester, 'graph-interp-hold', l10n.easeHold);
      await tester.pumpAndSettle();
      expect(opacityKeys(p.layer)[0].interpOut, isA<BridgeSideInterp_Hold>());

      await pressStrip(tester, 'graph-interp-bezier', l10n.easeEasy);
      await tester.pumpAndSettle();
      expect(opacityKeys(p.layer)[0].interpOut, isA<BridgeSideInterp_Bezier>());

      await pressStrip(tester, 'graph-interp-linear', l10n.easeLinear);
      await tester.pumpAndSettle();
      expect(opacityKeys(p.layer)[0].interpOut, isA<BridgeSideInterp_Linear>());

      await tester.sendKeyEvent(LogicalKeyboardKey.f9);
      await tester.pumpAndSettle();
      expect(opacityKeys(p.layer)[0].interpIn, isA<BridgeSideInterp_Bezier>(),
          reason: 'F9 easy-eases the selection');
    });

    /// The bottom bar's Tangents run — Auto / Clamp / Free (§6.3). The mode is
    /// stored per key side, and the round trip out to Auto and back hands the
    /// custom ease over untouched, which is the study's explicit bar.
    testWidgets('the Tangents buttons set the mode and keep the custom ease',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer);
      await mountGraph(tester, p);

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 0))));
      await tester.pump();

      await pressStrip(tester, 'graph-interp-bezier', l10n.easeEasy);
      await tester.pumpAndSettle();
      final custom = opacityKeys(p.layer)[0].interpOut;
      expect(custom, isA<BridgeSideInterp_Bezier>());

      await pressStrip(tester, 'graph-tangent-auto', l10n.graphTangentAuto);
      await tester.pumpAndSettle();
      final automatic = opacityKeys(p.layer)[0].interpOut;
      expect(automatic, isA<BridgeSideInterp_Auto>());
      expect((automatic as BridgeSideInterp_Auto).field0.clamped, isFalse);

      await pressStrip(tester, 'graph-tangent-clamp', l10n.graphTangentClamp);
      await tester.pumpAndSettle();
      final clamped = opacityKeys(p.layer)[0].interpOut;
      expect(clamped, isA<BridgeSideInterp_Auto>());
      expect((clamped as BridgeSideInterp_Auto).field0.clamped, isTrue);

      await pressStrip(tester, 'graph-tangent-free', l10n.graphTangentFree);
      await tester.pumpAndSettle();
      expect(opacityKeys(p.layer)[0].interpOut, custom,
          reason: 'Free → Auto → Free gives the shaped ease back');
      expect(opacityKeys(p.layer)[0].interpIn, isA<BridgeSideInterp_Bezier>(),
          reason: 'the mode is per side, and the strip sets both');
    });

    /// The shaped ease: a curve drawn once in the unit box, stamped on
    /// every **span** whose two ends are selected — and only from the value
    /// lens, because the shape is drawn against value travel.
    ///
    /// Driven through the button's *popup* mode, because this test mounts the
    /// Timeline alone: in panel mode the button docks a pane that only the full
    /// shell renders, and what is under test here is the stamping, not where
    /// the editor is shown. `easing_panel_frb_test.dart` covers the panel, and
    /// the two tests below cover which of them the button reaches for.
    testWidgets('the Easing button stamps one shape across the spans',
        (tester) async {
      final p = withLayer();
      p.uiState.workspace.interface.easingInPopup = true;
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      await mountGraph(tester, p);

      // The editor is a popup: a click outside it takes it back, so the
      // selection is made first and the box opened over it.
      Future<void> openEditor() async {
        await pressStrip(tester, 'graph-interp-easing', l10n.easeCustom);
        await tester.pumpAndSettle();
      }

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 0))));
      await tester.pump();
      await openEditor();
      // The popup keeps the smallest layout: the overlay would offer it the
      // whole window to grow into, and the panel is where width is spent.
      expect(
          tester.getSize(find.byKey(const ValueKey('easing-box'))).width, 236);
      // A tile now applies as it loads, and the Apply press repeats
      // it — both are no-ops on a lone key.
      await tester.ensureVisible(find.byKey(const ValueKey('easing-preset-slowStart')));
      await tester.tap(find.byKey(const ValueKey('easing-preset-slowStart')));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('Apply'));
      await tester.tap(find.text('Apply'));
      await tester.pumpAndSettle();
      expect(opacityKeys(p.layer)[0].interpOut, isA<BridgeSideInterp_Linear>(),
          reason: 'one key on its own has no span to shape');
      await tester.ensureVisible(find.text('Close'));
      await tester.tap(find.text('Close'));
      await tester.pumpAndSettle();

      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 1))));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();
      await openEditor();
      await tester.ensureVisible(find.byKey(const ValueKey('easing-preset-slowStart')));
      await tester.tap(find.byKey(const ValueKey('easing-preset-slowStart')));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('Apply'));
      await tester.tap(find.text('Apply'));
      await tester.pumpAndSettle();

      final keys = opacityKeys(p.layer);
      final out0 = keys[0].interpOut;
      expect(out0, isA<BridgeSideInterp_Bezier>());
      // Slow start: flat out of the first key, and the reach is the handle's
      // own x — a third of the span (docs/impl/keyframe-eval.md §1).
      expect((out0 as BridgeSideInterp_Bezier).field0.speed, closeTo(0, 1e-9));
      expect(out0.field0.influence, closeTo(1 / 3, 1e-9));
      expect(keys[1].interpOut, isA<BridgeSideInterp_Linear>(),
          reason: 'the span past the selection was left alone');

      // The speed lens takes the button away, so a shape cannot be stamped on a
      // graph the user is not looking at.
      await tester.ensureVisible(find.text('Close'));
      await tester.tap(find.text('Close'));
      await tester.pumpAndSettle();
      await tester
          .ensureVisible(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('graph-interp-easing')), findsNothing);
    });

    /// A joined pair moves *together and live*: the partner must follow while
    /// the pointer is down, not jump into place on release.
    testWidgets('dragging one handle swings its partner live', (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      await mountGraph(tester, p);

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 1))));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.f9);
      await tester.pumpAndSettle();

      final base =
          'graph-handle-${p.layer.internallayerId}/transform/opacity@opacity#1';
      final outHandle = find.byKey(ValueKey<String>('$base-out'));
      final inHandle = find.byKey(ValueKey<String>('$base-in'));
      expect(outHandle, findsOneWidget);
      expect(inHandle, findsOneWidget);

      final keyPoint = tester
          .getCenter(find.byKey(ValueKey<String>(opacityKey(p.layer, 1))));
      final inBefore = tester.getCenter(inHandle);
      final lengthBefore = (inBefore - keyPoint).distance;

      final gesture = await tester.startGesture(tester.getCenter(outHandle));
      await tester.pump();
      for (var i = 0; i < 6; i++) {
        await gesture.moveBy(const Offset(-2, -8));
        await tester.pump();
      }
      final outMid = tester.getCenter(outHandle);
      final inMid = tester.getCenter(inHandle);
      expect(inMid.dy, greaterThan(inBefore.dy + 2),
          reason: 'the partner swung the opposite way during the drag');

      // Opposite through the key, at the length it started with: a handle
      // keeps its *visual* length however far the pair swings.
      final outDir = outMid - keyPoint;
      final inDir = inMid - keyPoint;
      final cross = outDir.dx * inDir.dy - outDir.dy * inDir.dx;
      expect(cross.abs() / (outDir.distance * inDir.distance), lessThan(0.08),
          reason: 'the two handles stayed in one straight line');
      expect(inDir.distance, closeTo(lengthBefore, 1),
          reason: 'the partner kept its on-screen length');

      await gesture.up();
      await tester.pumpAndSettle();
      final key = opacityKeys(p.layer)[1];
      expect(key.interpIn, isA<BridgeSideInterp_Bezier>());
      expect(key.interpOut, isA<BridgeSideInterp_Bezier>());
    });

    testWidgets('the pair breaks on whichever modifier is set',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      // A bridge future only lands on a real event-loop turn.
      await tester.runAsync(() =>
          keymapSetBreakHandles(modifier: BridgeHandleModifier.ctrl));
      addTearDown(() => keymapLoadPreset(preset: BridgeKeymapPreset.lumit));
      p.uiState.keymap.refresh();
      await mountGraph(tester, p);

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 1))));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.f9);
      await tester.pumpAndSettle();

      final base =
          'graph-handle-${p.layer.internallayerId}/transform/opacity@opacity#1';
      final inHandle = find.byKey(ValueKey<String>('$base-in'));
      final outHandle = find.byKey(ValueKey<String>('$base-out'));

      Future<double> partnerTravel(LogicalKeyboardKey key) async {
        final before = tester.getCenter(inHandle);
        await tester.sendKeyDownEvent(key);
        final gesture = await tester.startGesture(tester.getCenter(outHandle));
        await tester.pump();
        for (var i = 0; i < 6; i++) {
          await gesture.moveBy(const Offset(-2, -8));
          await tester.pump();
        }
        final travel = (tester.getCenter(inHandle) - before).distance;
        await gesture.up();
        await tester.sendKeyUpEvent(key);
        await tester.pumpAndSettle();
        return travel;
      }

      expect(await partnerTravel(LogicalKeyboardKey.altLeft), greaterThan(2),
          reason: 'Alt no longer breaks the pair once Ctrl has the job');
      expect(await partnerTravel(LogicalKeyboardKey.controlLeft), lessThan(2),
          reason: 'the broken partner did not follow');
    });

    testWidgets('Break handles on the strip breaks the pair with no key held',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      await mountGraph(tester, p);

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 1))));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.f9);
      await tester.pumpAndSettle();

      await pressStrip(
          tester, 'graph-break-handles', l10n.graphBreakHandles);
      await tester.pump();

      final base =
          'graph-handle-${p.layer.internallayerId}/transform/opacity@opacity#1';
      final inBefore =
          tester.getCenter(find.byKey(ValueKey<String>('$base-in')));

      final gesture = await tester.startGesture(
          tester.getCenter(find.byKey(ValueKey<String>('$base-out'))));
      await tester.pump();
      for (var i = 0; i < 6; i++) {
        await gesture.moveBy(const Offset(-2, -8));
        await tester.pump();
      }
      final inMid = tester.getCenter(find.byKey(ValueKey<String>('$base-in')));
      expect((inMid - inBefore).distance, lessThan(2),
          reason: 'the partner did not follow');
      await gesture.up();
      await tester.pumpAndSettle();
    });

    testWidgets('a speed point is one until its sides are separated',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.pumpAndSettle();

      final base =
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#1';
      final into = find.byKey(ValueKey<String>('$base-in'));
      final out = find.byKey(ValueKey<String>('$base-out'));
      double speed({required bool isOut}) =>
          sideSpeedAtKey(opacityKeys(p.layer), 1, isOut: isOut);
      Future<void> separate(Finder dot) async {
        await tester.tap(dot, buttons: kSecondaryButton);
        await tester.pumpAndSettle();
        await tester
            .tap(find.byKey(const ValueKey('graph-key-menu-separate')));
        await tester.pumpAndSettle();
      }

      expect(into, findsNothing, reason: 'one speed, one point');
      final flat = speed(isOut: true);
      await _drag(tester, out, const Offset(0, 60));
      expect(speed(isOut: true), isNot(closeTo(flat, 1e-3)));
      expect(speed(isOut: false), speed(isOut: true),
          reason: 'both sides went with the point');
      expect(
          tester
              .widget<GraphEditorFrb>(find.byType(GraphEditorFrb))
              .selectedKeys,
          hasLength(1),
          reason: 'its handles are up for the next drag');

      await separate(out);
      expect(into, findsOneWidget);
      expect(tester.getCenter(into).dy, closeTo(tester.getCenter(out).dy, 0.5),
          reason: 'the halves start where the point was');
      expect(tester.getRect(into).right,
          lessThanOrEqualTo(tester.getRect(out).left + 0.01),
          reason: 'either can be caught at the same height');
      final before = speed(isOut: true);
      await _drag(tester, into, const Offset(0, -40));
      expect(speed(isOut: true), before);
      expect(speed(isOut: false), isNot(closeTo(before, 1e-3)));

      final frame = opacityKeys(p.layer)[1].time;
      await _drag(tester, into,
          tester.getCenter(out) - tester.getCenter(into) + const Offset(0, 2));
      expect(into, findsNothing, reason: 'brought level, they are one again');
      expect(opacityKeys(p.layer)[1].time, frame,
          reason: 'dropping one on the other is not a move in time');

      await separate(out);
      await _drag(tester, out, const Offset(0, 40));
      await separate(out);
      expect(into, findsNothing, reason: 'the ticked row joins them');
      expect(speed(isOut: false), speed(isOut: true));
    });

    testWidgets('an acceleration point joins and moves both sides',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 200, 400]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 1))));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.f9);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('graph-lens-acceleration')));
      await tester.pumpAndSettle();

      final base =
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#1';
      final into = find.byKey(ValueKey<String>('$base-in'));
      final out = find.byKey(ValueKey<String>('$base-out'));
      double turn({required bool isOut}) =>
          sideAccelerationAtKey(opacityKeys(p.layer), 1, isOut: isOut);
      expect(into, findsOneWidget, reason: 'an ease turns both ways at its key');
      expect(turn(isOut: true) * turn(isOut: false), lessThan(0));
      await tester.tap(out, buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('graph-key-menu-separate')));
      await tester.pumpAndSettle();
      expect(into, findsNothing);
      final joined = turn(isOut: true);
      expect(joined, closeTo(turn(isOut: false), 1e-6));
      await _drag(tester, out, const Offset(0, -40));
      expect(turn(isOut: true), isNot(closeTo(joined, 1e-3)));
      expect(turn(isOut: false),
          closeTo(turn(isOut: true), turn(isOut: true).abs() * 1e-5),
          reason: 'both sides went with the point');

      final was = opacityKeys(p.layer)[1].time;
      await _drag(tester, out, const Offset(30, 0));
      expect(opacityKeys(p.layer)[1].time, isNot(was));
      expect(into, findsNothing, reason: 'one point wherever it goes in time');
    });

    testWidgets('a key after a hold is one point while it is at one height',
        (tester) async {
      final p = withLayer();
      p.layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          for (final (f, out) in const [
            (0, BridgeSideInterp.hold()),
            (100, BridgeSideInterp.linear()),
            (200, BridgeSideInterp.linear()),
          ])
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: f),
              value: 40,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: out,
            ),
        ]),
      );
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.pumpAndSettle();
      final base =
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#1';
      final out = find.byKey(ValueKey<String>('$base-out'));
      expect(find.byKey(ValueKey<String>('$base-in')), findsNothing);
      await _drag(tester, out, const Offset(0, -40));
      final keys = opacityKeys(p.layer);
      expect(keys[0].interpOut, isA<BridgeSideInterp_Hold>());
      expect(sideSpeedAtKey(keys, 1, isOut: true).abs(), greaterThan(1e-3));
    });

    testWidgets('a point leaves room for its own handles, and they join halves',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 200, 300, 400]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.pumpAndSettle();
      final base =
          '${p.layer.internallayerId}/transform/opacity@opacity#1';
      final point = find.byKey(ValueKey<String>('graph-key-$base-out'));
      final into = find.byKey(ValueKey<String>('graph-key-$base-in'));
      final handle = find.byKey(ValueKey<String>('graph-handle-$base-out'));
      await tester.tap(point);
      await tester.pumpAndSettle();
      expect(tester.getCenter(handle).dx - tester.getCenter(point).dx,
          lessThan(16),
          reason: 'near enough for the two to share the space');
      expect(tester.getRect(point).right,
          lessThanOrEqualTo(tester.getRect(handle).left + 1.01));

      await _drag(tester, point, const Offset(0, -30));
      await tester.tap(point, buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('graph-key-menu-separate')));
      await tester.pumpAndSettle();
      final level = tester.getCenter(handle);
      await _drag(tester, handle, const Offset(0, 40));
      expect(into, findsOneWidget);
      await _drag(tester, handle, level - tester.getCenter(handle));
      expect(into, findsNothing,
          reason: 'a handle brought level makes them one as a half does');
    });

    testWidgets('halves of points close together never cover each other',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 200, 240, 400]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.pumpAndSettle();
      Finder half(int i, String side) => find.byKey(ValueKey<String>(
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#$i-$side'));
      for (final i in [1, 2]) {
        if (half(i, 'in').evaluate().isNotEmpty) continue;
        await tester.tap(half(i, 'out'), buttons: kSecondaryButton);
        await tester.pumpAndSettle();
        await tester
            .tap(find.byKey(const ValueKey('graph-key-menu-separate')));
        await tester.pumpAndSettle();
      }
      final first = tester.getRect(half(1, 'out'));
      final second = tester.getRect(half(2, 'in'));
      expect(second.right - first.left, lessThan(32));
      expect(first.right, lessThanOrEqualTo(second.left + 0.01));
    });

    testWidgets('the graph switch sits in the graph, not on the strip',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      await mountGraph(tester, p);

      final pill = find.byKey(const ValueKey('graph-lens-switch'));
      expect(pill, findsOneWidget);
      expect(
          find.descendant(
              of: find.byType(LaneBottomBar),
              matching: find.byKey(const ValueKey('graph-lens-speed'))),
          findsNothing);
      final graph = tester.getRect(find.byType(GraphEditorFrb));
      expect(graph.contains(tester.getCenter(pill)), isTrue);

      await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.pumpAndSettle();
      final base =
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#1';
      expect(find.byKey(ValueKey<String>('$base-out')), findsOneWidget,
          reason: 'one click, the speed graph');

      await tester.tap(find.byKey(const ValueKey('tl-view-lanes')));
      await tester.pumpAndSettle();
      expect(pill, findsNothing);
    });

    testWidgets('Shift keeps a speed dot level while it moves in time',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 200, 400]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.pumpAndSettle();

      final base =
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#1';
      final before = opacityKeys(p.layer)[1];
      final speedBefore = sideSpeedAtKey(opacityKeys(p.layer), 1, isOut: true);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await _drag(tester, find.byKey(ValueKey<String>('$base-out')),
          const Offset(40, 25));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);

      final keys = opacityKeys(p.layer);
      expect(p.comp.frameAtTime(time: keys[1].time),
          isNot(p.comp.frameAtTime(time: before.time)),
          reason: 'the key moved in time');
      expect(keys[1].value, before.value, reason: 'its value stayed');
      expect(sideSpeedAtKey(keys, 1, isOut: true),
          closeTo(speedBefore, 1e-6),
          reason: 'Shift held the speed where it started');

      final moved = keys[1];
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await _drag(tester, find.byKey(ValueKey<String>('$base-out')),
          const Offset(2, -40));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      final after = opacityKeys(p.layer);
      expect(p.comp.frameAtTime(time: after[1].time),
          p.comp.frameAtTime(time: moved.time),
          reason: 'the key stayed in time');
      expect(sideSpeedAtKey(after, 1, isOut: true),
          isNot(closeTo(speedBefore, 1e-6)),
          reason: 'the speed moved');
    });

    testWidgets('a speed dot dragged past its neighbour stays the picked key',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 100, 140, 400]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.pumpAndSettle();
      final id = '${p.layer.internallayerId}/transform/opacity@opacity';
      final value = opacityKeys(p.layer)[1].value;
      p.uiState.activePane.value = Panel.timeline.pane();
      final dot = find.byKey(ValueKey<String>('graph-key-$id#1-out'));
      await tester.tap(dot);
      await tester.pump(kDoubleTapTimeout);
      await _drag(tester, dot, const Offset(90, 0));
      expect(opacityKeys(p.layer).indexWhere((k) => k.value == value), 2,
          reason: 'it went past its neighbour');
      expect(p.uiState.deleteClaim!(), isTrue);
      await tester.pumpAndSettle();
      final left = [for (final k in opacityKeys(p.layer)) k.value];
      expect(left, hasLength(3));
      expect(left, isNot(contains(value)), reason: 'the dragged key went');
    });

    /// A picked key's readout in the speed and acceleration graphs is its
    /// frame alone; the acceleration graph's double-click types the
    /// acceleration each side has at the key.
    testWidgets('the acceleration graph types a key\'s acceleration',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 200, 400]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-acceleration')));
      await tester.pumpAndSettle();

      final base =
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#1';
      final dot = find.byKey(ValueKey<String>('$base-out'));
      await tester.tap(dot);
      await tester.pumpAndSettle();
      final frame = p.comp.frameAtTime(time: opacityKeys(p.layer)[1].time);
      final pill = find.byKey(const ValueKey('graph-value-hint'));
      expect(
          find.descendant(of: pill, matching: find.text('F$frame')),
          findsOneWidget,
          reason: 'the frame alone');

      await tester.pump(kDoubleTapMinTime);
      await tester.tap(dot);
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('graph-accel-in')), findsOneWidget);
      expect(find.byKey(const ValueKey('graph-accel-out')), findsOneWidget);

      await _type(tester, 'graph-accel-out', '-3');
      final keys = opacityKeys(p.layer);
      expect(sideAccelerationAtKey(keys, 1, isOut: true), closeTo(-3, 1e-3),
          reason: 'the out side now has the typed acceleration');
      expect(keys, hasLength(3));
    });

    testWidgets('the first key\'s acceleration box has its Out field',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 200, 400]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-acceleration')));
      await tester.pumpAndSettle();

      final dot =
          find.byKey(ValueKey<String>('${opacityKey(p.layer, 0)}-out'));
      await tester.tap(dot);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(dot);
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('graph-accel-frame')), findsOneWidget);
      expect(find.byKey(const ValueKey('graph-accel-in')), findsNothing);
      expect(find.byKey(const ValueKey('graph-accel-out')), findsOneWidget);
    });

    testWidgets('gravity grows a second key from rest', (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-acceleration')));
      await tester.pumpAndSettle();

      final dot =
          find.byKey(ValueKey<String>('${opacityKey(p.layer, 0)}-out'));
      await tester.tap(dot);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(dot);
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('graph-accel-out')), findsNothing,
          reason: 'one key alone has no side to shape');

      await tester.tap(find.byKey(const ValueKey('graph-motion-gravity')));
      await tester.pumpAndSettle();
      await _type(tester, 'graph-gravity-acceleration', '20');
      expect(opacityKeys(p.layer), hasLength(1),
          reason: 'an acceleration with no end yet writes nothing');
      await _type(tester, 'graph-gravity-value', '90');

      final keys = opacityKeys(p.layer);
      expect(keys, hasLength(2));
      expect(keys[1].value, closeTo(90, 1e-9));
      expect(rationalSeconds(keys[1].time), closeTo(3, 1e-3),
          reason: '90 from rest at 20 a second squared takes 3 seconds');
      for (final t in [0.5, 1.5, 2.5]) {
        expect(evaluateKeysAcceleration(keys, t), closeTo(20, 1e-3));
      }
      expect(evaluateKeysSpeed(keys, 2.5),
          greaterThan(evaluateKeysSpeed(keys, 0.5)),
          reason: 'the speed grows');
    });

    testWidgets('a speed profile speeds up, holds, slows down',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-acceleration')));
      await tester.pumpAndSettle();

      final dot =
          find.byKey(ValueKey<String>('${opacityKey(p.layer, 0)}-out'));
      await tester.tap(dot);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(dot);
      await tester.pumpAndSettle();

      await _type(tester, 'graph-profile-acceleration', '20');
      await _type(tester, 'graph-profile-deceleration', '20');
      await _type(tester, 'graph-profile-cruise', '20');
      await _type(tester, 'graph-profile-value', '60');

      final keys = opacityKeys(p.layer);
      expect(keys, hasLength(4));
      expect(rationalSeconds(keys[1].time), closeTo(1, 1e-3));
      expect(rationalSeconds(keys[2].time), closeTo(3, 1e-3));
      expect(rationalSeconds(keys[3].time), closeTo(4, 1e-3));
      expect(keys[3].value, closeTo(60, 1e-3));
      expect(evaluateKeysAcceleration(keys, 0.5), closeTo(20, 1e-2));
      expect(evaluateKeysSpeed(keys, 2), closeTo(20, 1e-2),
          reason: 'the cruise speed');
      expect(evaluateKeysAcceleration(keys, 2), closeTo(0, 1e-2));
      expect(evaluateKeysAcceleration(keys, 3.5), closeTo(-20, 1e-2));

      await _type(tester, 'graph-profile-value', '80');
      final further = opacityKeys(p.layer);
      expect(further, hasLength(4));
      expect(rationalSeconds(further[3].time), closeTo(5, 1e-3));
      expect(further[3].value, closeTo(80, 1e-3));
      await _type(tester, 'graph-profile-value', '30');
      final shorter = opacityKeys(p.layer);
      expect(shorter.last.value, closeTo(30, 1e-3));
      expect(rationalSeconds(shorter.last.time), closeTo(2.5, 1e-3));

      expect(find.byKey(const ValueKey('graph-box-refused')), findsNothing);
      await _type(tester, 'graph-profile-value', '900000');
      expect(find.byKey(const ValueKey('graph-box-refused')), findsOneWidget);
      expect(opacityKeys(p.layer).last.value, closeTo(30, 1e-3));
    });

    testWidgets('the acceleration lens drags an influence handle',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 200, 400]);
      await mountGraph(tester, p);

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 1))));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.f9);
      await tester.pumpAndSettle();

      final lens = find.byKey(const ValueKey('graph-lens-acceleration'));
      await tester.ensureVisible(lens);
      await tester.tap(lens);
      await tester.pumpAndSettle();

      final base =
          'graph-handle-${p.layer.internallayerId}/transform/opacity@opacity#1';
      final outHandle = find.byKey(ValueKey<String>('$base-out'));
      expect(outHandle, findsOneWidget,
          reason: 'a selected key shows its influence handles');
      expect(find.byKey(ValueKey<String>('$base-in')), findsOneWidget);

      final before = opacityKeys(p.layer)[1];
      final inBefore = (before.interpIn as BridgeSideInterp_Bezier).field0;
      // The list of curves stands below the acceleration readout, over this
      // handle at this size: folded, it is out of the way.
      addTearDown(() => curveListFolded.value = false);
      curveListFolded.value = true;
      await tester.pumpAndSettle();
      await _drag(tester, outHandle, const Offset(60, 0));
      final after = opacityKeys(p.layer)[1];
      final out = (after.interpOut as BridgeSideInterp_Bezier).field0;
      expect(out.influence, greaterThan(1 / 3 + 0.01),
          reason: 'dragged outwards, the influence grew');
      expect(out.speed, closeTo(0, 1e-9), reason: 'the speed stayed put');
      final inAfter = (after.interpIn as BridgeSideInterp_Bezier).field0;
      expect(inAfter.influence, closeTo(inBefore.influence, 1e-9),
          reason: 'the other side did not move');
    });

    testWidgets('copy and paste land keys on the playhead', (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 20]);
      await mountGraph(tester, p);

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 1))));
      await tester.pump();
      // The chord itself is the shell's — it asks the claim this panel
      // registers, which is what a shell test drives end to end
      // (`Ctrl+C with keyframes selected copies those`). Here the claim is
      // called directly, because this test mounts the panel and not the shell.
      expect(p.uiState.copyClaim!(), isTrue);
      await tester.pump();

      p.uiState.playheadFrame.value = 75;
      await tester.pump();
      p.comp.addSolidLayer();
      expect(p.uiState.pasteClaim!(), isTrue);
      await tester.pumpAndSettle();

      final frames = opacityKeys(p.layer)
          .map((k) => p.comp.frameAtTime(time: k.time))
          .toList();
      expect(frames, contains(75),
          reason: 'the earliest pasted key lands on the playhead');
      expect(frames, hasLength(3));
    });

    /// Delete is claimed the same way, and for the same reason: it was
    /// answered on the hardware keyboard here, which claims nothing — every
    /// handler runs on every key, so deleting a graph key also let the shell
    /// delete the layer the key belonged to.
    testWidgets('a picked graph key claims Delete', (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 20, 40]);
      await mountGraph(tester, p);
      p.uiState.activePane.value = Panel.timeline.pane();

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 1))));
      await tester.pump();

      expect(p.uiState.deleteClaim!(), isTrue,
          reason: 'the picked key is what Delete is about, and a claim is what '
              'makes the shell stand down from the layer');
      await tester.pumpAndSettle();
      expect(opacityKeys(p.layer), hasLength(2), reason: 'the key went');
    });

    testWidgets('a picked graph key is the one deleted after an earlier one goes',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 20, 40, 60]);
      await mountGraph(tester, p);
      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 2))));
      await tester.pump();
      animateOpacity(p.comp, p.layer, frames: [20, 40, 60]);
      p.uiState.model.refresh();
      await tester.pump();

      p.uiState.activePane.value = Panel.timeline.pane();
      expect(p.uiState.deleteClaim!(), isTrue);
      await tester.pumpAndSettle();
      expect([for (final k in opacityKeys(p.layer)) k.value], [20, 60]);
    });

    /// **A closed range graphs like the float it is**. The Slider kind
    /// says which control to draw, not how the number is stored — docs/08 §1.2
    /// names the graph editor among the affordances it keeps. When the four
    /// wipes' Completion adopted the kind, this channel resolver was still
    /// asking for `Float` by name and dropped it, so a keyframed Completion
    /// could no longer be opened as a curve at all.
    testWidgets('graphChannels resolves a closed-range effect parameter',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'linear_wipe');
      final staged = p.layer.getEffects();
      final fxId = staged.single.id();
      for (final instance in staged) {
        instance.setValue(
          id: 'completion',
          value: BridgeEffectValue.float(BridgeScalar.keyframed([
            for (final (f, v) in [(0, 0.0), (100, 100.0)])
              BridgeKeyframe(
                time: p.comp.timeOfFrame(frame: f),
                value: v,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear(),
              ),
          ])),
        );
      }
      p.layer.setEffects(effects: staged);
      final id = p.layer.internallayerId.toString();
      p.uiState.model.refresh();

      final channels = graphChannels(
        layers: p.uiState.model.layers,
        selected: ['$id/effects/$fxId/completion'],
      );
      expect(channels, hasLength(1),
          reason: 'a Slider kind is a float and belongs in the graph');
      expect(channels.single.keys, hasLength(2));

      // **M28 leftover.** The parameter's hard range reaches the graph, so the
      // line drawn while a key is dragged can be held inside the range the
      // engine will put the value in. Completion is closed 0..100.
      expect(channels.single.hardBounds, (0.0, 100.0));
      expect(channels.single.clampToBounds(140), 100);
      expect(channels.single.clampToBounds(-20), 0);
      expect(channels.single.clampToBounds(40), 40);

      // **And the line drawn between two in-range keys is held there too** —
      // the rest of M28. Both keys below sit exactly on the bound and both
      // lean away from it, so the cubic between them bulges past 100: a
      // completion the parameter cannot hold, drawn as if it could.
      const lean =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: 240, influence: 60));
      final bulging = [
        for (final (f, v) in [(0, 100.0), (100, 100.0)])
          BridgeKeyframe(
            time: p.comp.timeOfFrame(frame: f),
            value: v,
            interpIn: lean,
            interpOut: lean,
          ),
      ];
      final at = [
        for (var f = 1; f < 100; f++)
          rationalSeconds(p.comp.timeOfFrame(frame: f))
      ];
      expect(at.map((t) => evaluateKeys(bulging, t)).reduce(math.max),
          greaterThan(100),
          reason: 'the span really does overshoot — otherwise this proves '
              'nothing about the clamp');
      expect(
          at
              .map((t) => channels.single.drawnValueAt(bulging, t))
              .reduce(math.max),
          100);
    });

    Future<void> openRetime(WidgetTester tester, dynamic p,
        {required bool vegas}) async {
      (p.uiState as LumitUiState).workspace.interface.retimeOpensToSpeed =
          vegas;
      final layer = (p as dynamic).layer as LayerReference;
      layer.toggleRetimeProperty();
      tester.view.physicalSize = const Size(1280, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: const Size(1280, 600),
      ));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('tl-graph')));
      await tester.pump();
      // The graph's outline is the Layers outline, so the Retime row
      // is reached by twirling the layer open, as it is in Layers mode.
      await tester.tap(
          find.byKey(ValueKey<String>('tl-twirl-${layer.internallayerId}')));
      await tester.pump();
      await tester.tap(find.text('Retime').first);
      await tester.pump();
    }

    testWidgets('dragging an envelope point re-times without moving a key',
        (tester) async {
      final p = withLayer();
      await openRetime(tester, p, vegas: true);

      List<BridgeKeyframe> retimeKeys() =>
          keysOf(p.layer.getRetimeProperty() as BridgeScalar);
      final timesBefore = [
        for (final k in retimeKeys()) p.comp.frameAtTime(time: k.time)
      ];
      final lastBefore = retimeKeys().last.value;

      await _drag(
          tester,
          find.byKey(ValueKey<String>(
              'graph-key-${p.layer.internallayerId}/retime#0-out')),
          const Offset(0, -60));

      final after = retimeKeys();
      expect(after.last.value, greaterThan(lastBefore),
          reason: 'speeding the first span up advances further into the '
              'source by the end');
      expect(after.first.value, closeTo(0, 1e-6),
          reason: 'the start is pinned — a clip still begins where it began');
      expect([
        for (final k in after) p.comp.frameAtTime(time: k.time)
      ], timesBefore, reason: 'no keyframe moved in time: beats stay synced');
    });

    testWidgets('a curve is drawn once through a point, wherever it is sampled',
        (tester) async {
      List<Offset> drawn(double Function(TimelineAxis axis) point, double off) {
        final paint = tester.widget<CustomPaint>(find.byWidgetPredicate((w) =>
            w is CustomPaint && '${w.painter.runtimeType}' == '_GraphPainter'));
        final size = tester.getSize(find.byWidget(paint));
        final at = point((paint.painter as dynamic).axis as TimelineAxis);
        final canvas = _Drawn(
            Rect.fromLTRB(at - 20 - off, 0, at + 20, size.height));
        paint.painter!.paint(canvas, size);
        return [
          for (final part in canvas.paths.last.computeMetrics())
            for (var d = 0.0; d <= part.length; d += 0.25)
              part.getTangentForOffset(d)!.position,
        ];
      }

      final p = withLayer();
      const frames = [157, 463, 787, 1103, 1427];
      p.layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          for (final (i, f) in frames.indexed)
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: f),
              value: i.isOdd ? 90 : 0,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-lens-speed')));
      await tester.pumpAndSettle();
      for (final f in frames) {
        for (final off in [0.0, 1.1]) {
          final line = drawn((axis) => axis.xOf(f), off);
          var climbed = 0.0;
          for (var i = 1; i < line.length; i++) {
            climbed += (line[i].dy - line[i - 1].dy).abs();
          }
          final jump = (line.last.dy - line.first.dy).abs();
          expect(jump, greaterThan(20));
          expect(climbed, closeTo(jump, 1), reason: 'key $f, $off before it');
        }
      }

      await tester.pumpWidget(const SizedBox());
      final r = withLayer();
      await openRetime(tester, r, vegas: true);
      final last = keysOf(r.layer.getRetimeProperty() as BridgeScalar).last;
      for (final off in [0.0, 1.1]) {
        final line = drawn(
            (axis) => axis.xOf(r.comp.frameAtTime(time: last.time)), off);
        expect({for (final at in line) at.dy.round()}, hasLength(1),
            reason: 'the speed holds to the last point');
        expect(line.last.dx - line.first.dx, closeTo(20 + off, 0.3));
      }
    });

    testWidgets('a speed point\'s handle eases the speed beside it',
        (tester) async {
      final p = withLayer();
      await openRetime(tester, p, vegas: true);
      List<BridgeKeyframe> retimeKeys() =>
          keysOf(p.layer.getRetimeProperty() as BridgeScalar);
      final id = '${p.layer.internallayerId}/retime#0-out';
      await _drag(tester, find.byKey(ValueKey<String>('graph-key-$id')),
          const Offset(0, -60));
      final speeds = envelopeSpeeds(retimeKeys());
      final half = (rationalSeconds(retimeKeys().first.time) +
              rationalSeconds(retimeKeys().last.time)) /
          2;
      final middle = envelopeSpeedAt(retimeKeys(), half);

      final handle = find.byKey(ValueKey<String>('graph-handle-$id'));
      expect(handle, findsOneWidget, reason: 'the point dragged is picked');
      await _drag(tester, handle, const Offset(80, 30));
      final after = retimeKeys();
      expect(envelopeCurves(after).first.isShaped, isTrue);
      expect(envelopeSpeeds(after),
          [closeTo(speeds.first, 1e-6), closeTo(speeds.last, 1e-6)],
          reason: 'a handle leaves the points\' speeds alone');
      expect(envelopeSpeedAt(after, half), greaterThan(middle + 1),
          reason: 'a longer handle holds its point\'s speed for longer');

      await tester.tap(handle, buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('graph-key-menu-speed')), findsOneWidget,
          reason: 'its menu is the speed point\'s own');
    });

    // The straightness invariant this lens shares with the sequence view —
    // moving a point in time keeps its speed and re-works the values, so each
    // span stays the line its two points describe — is pinned in
    // `graph_maths_test.dart` against `moveEnvelopePoint` itself. A widget
    // test here cannot see it: a dot's speed comes from the pointer's own
    // height, so *every* drag re-integrates on commit and the bend never
    // survives to be asserted on. The unit test fails without the fix; this
    // one could not, so it is not written.

    testWidgets('double-clicking the curve plants a key without moving it',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 100]);
      await mountGraph(tester, p);

      final before = opacityKeys(p.layer);
      expect(before, hasLength(2));
      final atHalf = evaluateKeys(before, 0.5);

      final base =
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity';
      final a = tester.getCenter(find.byKey(ValueKey<String>('$base#0')));
      final b = tester.getCenter(find.byKey(ValueKey<String>('$base#1')));
      final mid = Offset((a.dx + b.dx) / 2, (a.dy + b.dy) / 2);
      await tester.tapAt(mid);
      await tester.pump(kDoubleTapMinTime);
      await tester.tapAt(mid);
      await tester.pumpAndSettle();

      final after = opacityKeys(p.layer);
      expect(after, hasLength(3), reason: 'a key was planted');
      expect(evaluateKeys(after, 0.5), closeTo(atHalf, 1e-6));
    });

    testWidgets('Alt-clicking a key lifts it', (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      await mountGraph(tester, p);
      expect(opacityKeys(p.layer), hasLength(3));

      final key = find.byKey(ValueKey<String>(
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#1'));
      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await tester.tap(key);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
      await tester.pumpAndSettle();

      expect(opacityKeys(p.layer), hasLength(2), reason: 'the middle key went');
    });

    /// The Pen is usually left armed for drawing in the Viewer: a click on a
    /// key in the graph selects it and never deletes it.
    testWidgets('a click on a key with the Pen armed keeps it', (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      p.uiState.tools.select(ToolMode.pen);
      await mountGraph(tester, p);

      await tester.tap(find.byKey(ValueKey<String>(
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#1')));
      await tester.pumpAndSettle();

      expect(opacityKeys(p.layer), hasLength(3), reason: 'no key went');
    });

    testWidgets('Shift holds a key drag to one axis', (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      await mountGraph(tester, p);

      final id =
          'graph-key-${p.layer.internallayerId}/transform/opacity@opacity#1';
      // Compared as sets, because a key dragged far enough in time overtakes
      // its neighbour and the list re-sorts — which says nothing about
      // whether the constraint held.
      List<double> values() =>
          [for (final k in opacityKeys(p.layer)) k.value]..sort();
      List<int> frames() => [
            for (final k in opacityKeys(p.layer))
              p.comp.frameAtTime(time: k.time)
          ]..sort();
      final beforeValues = values();
      final beforeFrames = frames();

      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await _drag(
          tester, find.byKey(ValueKey<String>(id)), const Offset(40, -12));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);

      expect(frames(), isNot(beforeFrames), reason: 'it moved in time');
      for (var i = 0; i < beforeValues.length; i++) {
        expect(values()[i], closeTo(beforeValues[i], 1e-6),
            reason: 'and not at all in value');
      }
    });

    /// Keys spread across the whole composition, so a handle's reach — a third
    /// of the gap to its neighbour — is worth enough pixels to aim at. Keys a
    /// few frames apart on a long comp draw their handles *on top of* the key,
    /// which is honest geometry and useless for a test about which of the two
    /// the pointer grabbed.
    void spreadOpacity(dynamic p) {
      final last = (p.comp as CompositionReference).durationFrames() - 1;
      animateOpacity(p.comp as CompositionReference, p.layer as LayerReference,
          frames: [0, last ~/ 2, last]);
    }

    void animatePositionX(
      CompositionReference comp,
      LayerReference layer, {
      List<int> frames = const [0, 100],
      double scale = 10,
    }) {
      layer.setTransform(
        prop: BridgeTransformProp.positionX,
        value: BridgeScalar.keyframed([
          for (final f in frames)
            BridgeKeyframe(
              time: comp.timeOfFrame(frame: f),
              value: f * scale,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
    }

    /// **A property row is what puts a curve on the pane**, in both
    /// views — the tick that used to do it went with the graph's own outline,
    /// and selecting a row was always the other way in.
    testWidgets('picking a property row puts its curve on the pane',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer);
      animatePositionX(p.comp, p.layer);
      await mountGraph(tester, p, selectOpacity: false);
      final id = p.layer.internallayerId;

      Finder glyph(String channel) =>
          find.byKey(ValueKey<String>('graph-key-$id/$channel#0'));

      await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id')));
      await tester.pump();
      await tester.tap(find.text('Transform'));
      await tester.pump();

      await tester.tap(find.text('Opacity').first);
      await tester.pump();
      expect(glyph('transform/opacity@opacity'), findsOneWidget);

      // A second row, added to the selection rather than replacing it: both
      // curves share the pane, on one value scale (the per-curve ranges died
      // with Normalise).
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.tap(find.text('Position').first);
      await tester.pump();
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      expect(glyph('transform/opacity@opacity'), findsOneWidget,
          reason: 'the first curve stayed');
      expect(glyph('transform/positionX@positionX'), findsOneWidget);

      // One value scale for both, so 100 and 1000 are nowhere near each other
      // — which is what "the curves share the value scale again" means.
      double topOf(String channel) => tester
          .getCenter(find.byKey(ValueKey<String>('graph-key-$id/$channel#1')))
          .dy;
      expect(
          (topOf('transform/opacity@opacity') -
                  topOf('transform/positionX@positionX'))
              .abs(),
          greaterThan(20));
    });

    /// Put two keys in hand — the first and the last of a ramp spread across
    /// the whole composition ([spreadOpacity]), so the box is worth aiming at
    /// in both axes and the key between them is a witness that only the
    /// selection moves. Keys a few frames apart on a long comp draw a box a
    /// dozen pixels wide, whose edges sit under their own keys' targets.
    Future<void> selectEnds(WidgetTester tester, dynamic p) async {
      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 0))));
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 2))));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
    }

    testWidgets("the box's right edge scales time about the left edge",
        (tester) async {
      final p = withLayer();
      spreadOpacity(p);
      await mountGraph(tester, p);
      await selectEnds(tester, p);

      List<int> frames() => [
            for (final k in opacityKeys(p.layer))
              p.comp.frameAtTime(time: k.time)
          ];
      final before = frames();
      final values = [for (final k in opacityKeys(p.layer)) k.value];

      await _drag(tester, find.byKey(const ValueKey('graph-box-right')),
          const Offset(-80, 0));

      final after = frames();
      expect(after[0], before[0], reason: 'the edge not in hand is the anchor');
      expect(after[2], lessThan(before[2]),
          reason: 'and the edge in hand went where the pointer put it');
      expect(after[1], before[1],
          reason: 'a key the selection does not hold does not move');
      expect([for (final k in opacityKeys(p.layer)) k.value], values,
          reason: 'a time edge changes nothing about value');

      p.state.project!.undo();
      expect(frames(), before, reason: 'the whole scale is one undo step');
    });

    testWidgets('the box flips, skews and scales about its pivot',
        (tester) async {
      final p = withLayer();
      spreadOpacity(p);
      await mountGraph(tester, p);
      await selectEnds(tester, p);

      List<double> values() =>
          [for (final k in opacityKeys(p.layer)) k.value];
      List<int> frames() => [
            for (final k in opacityKeys(p.layer))
              p.comp.frameAtTime(time: k.time)
          ];
      Finder part(String name) => find.byKey(ValueKey<String>('graph-box-$name'));
      final was = values(), stood = frames();

      await tester.tap(part('right'), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(part('menu-flip'));
      await tester.pumpAndSettle();
      expect(values(), [was[2], was[1], was[0]]);
      expect(frames(), stood);
      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      expect(values(), was, reason: 'the flip is one undo step');

      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await _drag(tester, part('right'), const Offset(0, 30));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
      expect(values()[0], closeTo(was[0], 1e-6));
      expect(values()[1], was[1]);
      expect(values()[2], lessThan(was[2]));
      expect(frames(), stood);
      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();

      final middle = tester.getCenter(part('pivot'));
      await _drag(tester, part('pivot'),
          tester.getCenter(part('left')) - middle,
          at: const Offset(0, -10));
      final left = tester.getCenter(part('left')).dx;
      expect(tester.getCenter(part('pivot')).dx, closeTo(left, 0.5));
      expect(values(), was);

      await _drag(tester, part('top-right'), const Offset(-60, 20));
      expect(frames()[0], stood[0]);
      expect(frames()[2], lessThan(stood[2]));
      expect(values()[0] + values()[2], closeTo(was[0] + was[2], 0.5),
          reason: 'the pivot stands half way up the box');
      expect((values()[2] - values()[0]).abs(),
          lessThan((was[2] - was[0]).abs()));
      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      expect(values(), was);
      expect(frames(), stood);

      await tester.tap(part('right'), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(part('menu-reverse'));
      await tester.pumpAndSettle();
      expect(frames(), hasLength(3),
          reason: 'keys turned about the first frame do not pile up on it');
    });

    testWidgets('Escape abandons a box scale and writes nothing',
        (tester) async {
      final p = withLayer();
      spreadOpacity(p);
      await mountGraph(tester, p);
      await selectEnds(tester, p);

      List<int> frames() => [
            for (final k in opacityKeys(p.layer))
              p.comp.frameAtTime(time: k.time)
          ];
      final before = frames();
      final hint = find.byKey(const ValueKey('graph-box-hint'));
      expect(hint, findsNothing, reason: 'nothing at rest');

      final gesture = await tester.startGesture(
          tester.getCenter(find.byKey(const ValueKey('graph-box-right'))));
      await tester.pump();
      await gesture.moveBy(const Offset(-60, 0));
      await tester.pump();
      expect(hint, findsOneWidget, reason: 'the readout rides under the hand');

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(hint, findsNothing, reason: 'and goes with the abandoned gesture');

      // The pointer carries on moving, as a real one does: an abandoned drag
      // must not follow it.
      await gesture.moveBy(const Offset(-60, 0));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();

      expect(frames(), before, reason: 'Escape wrote nothing at all');
    });

    testWidgets('double-clicking a key opens its exact fields', (tester) async {
      final p = withLayer();
      spreadOpacity(p);
      await mountGraph(tester, p);

      final key = find.byKey(ValueKey<String>(opacityKey(p.layer, 1)));
      await tester.tap(key);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(key);
      await tester.pumpAndSettle();

      for (final field in const ['frame', 'value', 'in', 'out']) {
        expect(
            find.byKey(ValueKey<String>('graph-fields-$field')), findsOneWidget,
            reason: 'the exact $field field');
      }

      final was = p.comp.frameAtTime(time: opacityKeys(p.layer)[1].time);
      await _type(tester, 'graph-fields-value', '80');

      final keys = opacityKeys(p.layer);
      expect(keys, hasLength(3), reason: 'typing a value plants nothing');
      expect(keys[1].value, 80, reason: 'the key holds exactly what was typed');
      expect(p.comp.frameAtTime(time: keys[1].time), was,
          reason: 'and nothing else about it changed');
    });

    /// A typed frame moves the key, and cannot be typed past its neighbours —
    /// the fields are bounded by them, because the box is holding an index
    /// into a list a re-sort would shuffle.
    testWidgets('a typed frame moves the key, inside its neighbours',
        (tester) async {
      final p = withLayer();
      spreadOpacity(p);
      await mountGraph(tester, p);

      final key = find.byKey(ValueKey<String>(opacityKey(p.layer, 1)));
      await tester.tap(key);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(key);
      await tester.pumpAndSettle();

      final last = p.comp.durationFrames() - 1;
      await _type(tester, 'graph-fields-frame', '${last + 500}');

      final keys = opacityKeys(p.layer);
      expect(keys, hasLength(3));
      expect(p.comp.frameAtTime(time: keys[1].time), last - 1,
          reason: 'held one frame short of the key after it, never past it');
      expect(p.comp.frameAtTime(time: keys[2].time), last,
          reason: 'which is still where it was');
    });

    testWidgets('the key menu\'s Keyframe speed writes the typed speed',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: [0, 50, 100]);
      await mountGraph(tester, p);

      await tester.tapAt(
        tester.getCenter(find.byKey(ValueKey<String>(opacityKey(p.layer, 1)))),
        buttons: kSecondaryButton,
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Keyframe speed…'));
      await tester.pumpAndSettle();

      for (final well in const [
        'speed-in',
        'influence-in',
        'speed-out',
        'influence-out'
      ]) {
        expect(find.byKey(ValueKey<String>('key-$well')), findsOneWidget,
            reason: 'the $well well');
      }
      // A straight key on a straight ramp arrives and leaves at one speed, so
      // Continuous opens ticked, so untick it to type one side alone.
      tester
          .widget<HouseCheckbox>(find.byKey(const ValueKey('key-continuous')))
          .onChanged!(false);
      await tester.pump();
      await _type(tester, 'key-speed-out', '30');
      await tester.tap(find.byKey(const ValueKey('keyframe-confirm')));
      await tester.pumpAndSettle();

      final key = opacityKeys(p.layer)[1];
      expect(key.interpOut, isA<BridgeSideInterp_Bezier>());
      expect((key.interpOut as BridgeSideInterp_Bezier).field0.speed, 30,
          reason: 'the typed speed, in units per second');
      expect(sideInfluence(key.interpOut), closeTo(1 / 3, 1e-9),
          reason: 'the reach it already showed');
      expect(key.interpIn, isA<BridgeSideInterp_Linear>(),
          reason: 'the side not typed into is untouched');
    });


    /// With a layer selected and nothing picked the graph shows the layer's
    /// curves; clicking a key on one of them used to pick its property, which
    /// ended that and took the layer's other curves off the graph.
    testWidgets('a key clicked on a layer\'s curves keeps the other curves',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer);
      p.layer.setTransform(
        prop: BridgeTransformProp.rotation,
        value: BridgeScalar.keyframed([
          for (final (f, v) in const [(10, 0.0), (60, 90.0)])
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: f),
              value: v,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      p.uiState.model.refresh();
      await mountGraph(tester, p, selectOpacity: false);
      final keys = find.byWidgetPredicate((w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>)
              .value
              .startsWith('graph-key-${p.layer.internallayerId}/'));
      expect(keys, findsNWidgets(4), reason: 'both curves, two keys each');

      await tester.tap(find.byKey(ValueKey<String>(opacityKey(p.layer, 0))));
      await tester.pumpAndSettle();
      expect(keys, findsNWidgets(4),
          reason: 'the rotation curve is still there beside the picked key');
    });

    testWidgets('Ctrl-clicking a dashed curve picks it and plants nothing',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer);
      p.layer.setTransform(
        prop: BridgeTransformProp.rotation,
        value: BridgeScalar.keyframed([
          for (final f in const [0, 100])
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: f),
              value: 40,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      p.uiState.model.refresh();
      await mountGraph(tester, p);
      await tester.tap(find.byKey(const ValueKey('graph-scope')));
      await tester.pumpAndSettle();
      final first = opacityKey(p.layer, 0)
          .replaceFirst('opacity@opacity', 'rotation@rotation');
      final a = tester.getCenter(find.byKey(ValueKey<String>(first)));
      final b = tester.getCenter(
          find.byKey(ValueKey<String>(first.replaceFirst('#0', '#1'))));
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.tapAt(Offset(a.dx + (b.dx - a.dx) / 4, a.dy));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      final rotation = p.layer.getTransform().rotation as BridgeScalar_Keyframed;
      expect(rotation.field0, hasLength(2));
    });

    testWidgets('Reset takes an expression off with the keys under it',
        (tester) async {
      final p = withLayer();
      spreadOpacity(p);
      p.layer.setTransform(
          prop: BridgeTransformProp.opacity,
          value: const BridgeScalar.expression(
              '40', BridgeExpressionLanguage.javaScript));
      p.uiState.model.refresh();
      await mountGraph(tester, p);
      final row = find
          .byWidgetPredicate((w) =>
              w.key is ValueKey<String> &&
              (w.key! as ValueKey<String>).value.startsWith('graph-curve-') &&
              (w.key! as ValueKey<String>).value.contains('opacity'))
          .first;
      await tester.tapAt(tester.getCenter(row), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text(l10n.reset));
      await tester.pumpAndSettle();
      expect(p.layer.getTransform().opacity, isA<BridgeScalar_Static>());
    });

    testWidgets('the list of curves folds away on its arrow', (tester) async {
      addTearDown(() => curveListFolded.value = false);
      final p = withLayer();
      animateOpacity(p.comp, p.layer);
      p.layer.setTransform(
        prop: BridgeTransformProp.rotation,
        value: BridgeScalar.keyframed([
          for (final (f, v) in const [(10, 0.0), (60, 90.0)])
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: f),
              value: v,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      p.uiState.model.refresh();
      await mountGraph(tester, p, selectOpacity: false);
      final rows = find.byWidgetPredicate((w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('graph-curve-') &&
          (w.key! as ValueKey<String>).value != 'graph-curve-list-fold');
      expect(rows, findsNWidgets(2));

      final fold = find.byKey(const ValueKey<String>('graph-curve-list-fold'));
      await tester.tap(fold);
      await tester.pumpAndSettle();
      expect(rows, findsNothing, reason: 'folded, the names go');
      expect(fold, findsOneWidget, reason: 'and the arrow stays to bring them back');

      await tester.tap(fold);
      await tester.pumpAndSettle();
      expect(rows, findsNWidgets(2));
    });

    /// In the acceleration graph the readout and the list of curves stand one
    /// above the other: both sit in the top left corner, and the readout was
    /// drawn over the list.
    testWidgets('the acceleration readout stands above the list of curves',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: const [0, 40, 100]);
      p.layer.setTransform(
        prop: BridgeTransformProp.rotation,
        value: BridgeScalar.keyframed([
          for (final (f, v) in const [(10, 0.0), (60, 90.0)])
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: f),
              value: v,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      p.uiState.model.refresh();
      p.uiState.scrubTo(20);
      await mountGraph(tester, p, selectOpacity: false);
      await tester.tap(find.byKey(const ValueKey('graph-lens-acceleration')));
      await tester.pumpAndSettle();
      final readout =
          tester.getRect(find.byKey(const ValueKey('graph-lens-readout')));
      final list = tester.getRect(find.byType(GraphCurveList));
      expect(readout.bottom, lessThanOrEqualTo(list.top),
          reason: 'the list starts below the readout');
    });
    /// **The middle button navigates the graph as in Blender**: a drag moves
    /// the view with the pointer, `Shift` or not, and `Ctrl` with it zooms,
    /// right and up zooming in.
    testWidgets('a middle-button drag pans the graph, and Ctrl zooms it',
        (tester) async {
      final p = withLayer();
      animateOpacity(p.comp, p.layer, frames: const [0, 40, 100]);
      await mountGraph(tester, p);
      Offset at(int i) =>
          tester.getCenter(find.byKey(ValueKey<String>(opacityKey(p.layer, i))));
      Future<void> middleDrag(Offset by) async {
        final pointer =
            TestPointer(7, PointerDeviceKind.mouse, null, kMiddleMouseButton);
        final from = (at(0) + at(1)) / 2;
        await tester.sendEventToBinding(pointer.down(from));
        await tester.pump();
        for (var i = 1; i <= 8; i++) {
          await tester.sendEventToBinding(pointer.move(from + by * (i / 8)));
          await tester.pump();
        }
        await tester.sendEventToBinding(pointer.up());
        await tester.pumpAndSettle();
      }

      final before = at(1);
      await middleDrag(const Offset(0, 40));
      expect(at(1).dy - before.dy, closeTo(40, 1.5),
          reason: 'the curve follows the pointer down');

      final spread = at(1) - at(0);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await middleDrag(const Offset(30, -30));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      final now = at(1) - at(0);
      expect(now.dx.abs(), greaterThan(spread.dx.abs() * 1.2),
          reason: 'dragging right zooms time in');
      expect(now.dy.abs(), greaterThan(spread.dy.abs() * 1.2),
          reason: 'dragging up zooms the values in');
    });

  }, skip: !engineAvailable);
}

/// Click a value well open and type [text] into it, then commit with Enter.
///
/// The field is found *inside* the well rather than as the first
/// [EditableText] on screen: the Timeline panel has fields of its own, and the
/// popover is a route over the top of them.
Future<void> _type(WidgetTester tester, String key, String text) async {
  final well = find.byKey(ValueKey<String>(key));
  await tester.tap(well);
  await tester.pump();
  await tester.enterText(
      find.descendant(of: well, matching: find.byType(EditableText)), text);
  await tester.testTextInput.receiveAction(TextInputAction.done);
  await tester.pumpAndSettle();
}

Future<void> _drag(WidgetTester tester, Finder from, Offset by,
    {Offset at = Offset.zero}) async {
  final gesture = await tester.startGesture(tester.getCenter(from) + at);
  await tester.pump();
  const steps = 10;
  for (var i = 0; i < steps; i++) {
    await gesture.moveBy(by / steps.toDouble());
    await tester.pump();
  }
  await gesture.up();
  await tester.pumpAndSettle();
}
