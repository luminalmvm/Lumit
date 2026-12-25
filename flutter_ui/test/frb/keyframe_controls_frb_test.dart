// The stopwatch and keyframe navigator, against the real engine.
//
// These drive the controls through the Effect controls panel rather than in
// isolation, because what is being asserted is that a click reaches the
// *document* — a keyframe list nothing committed is not a keyframe.
//
// New coverage: v0's equivalents keyed through granular add/remove/shift ops
// that the frb API deliberately does not have (a whole `BridgeScalar` goes
// across instead), so there is nothing here to translate.

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/fx_key_strip.dart';
import 'package:lumit_flutter/panels/keyframe_controls_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/dock.dart';

import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/widgets/controls/motion.dart' show ToggleGlyph;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Keyframe controls (frb)', () {
    ({
      LumitState state,
      LumitUiState uiState,
      LayerReference layer,
      CompositionReference comp,
    }) withLayer() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final footage = p.state.project!.importFootage(path: 'C:/clips/shot.mov');
      comp.addFootageLayer(footage: footage, asSequence: false);
      final layer = comp.getLayers().single;
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      return (state: p.state, uiState: p.uiState, layer: layer, comp: comp);
    }

    Future<void> mount(WidgetTester tester, dynamic p) async {
      // These exercise the Transform rows' keyframe controls, and the
      // Transform card is off by default — so the tests ask for it,
      // exactly as a user would from Settings → Interface.
      (p.uiState as LumitUiState)
          .workspace
          .interface
          .transformInEffectControls = true;
      await tester.pumpWidget(hostPanel(
        child: const EffectControlsPanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
      ));
      await tester.pump();
    }

    testWidgets('Delete takes the key picked, though one before it has gone',
        (tester) async {
      final p = withLayer();
      p.uiState.activePane.value = Panel.effectControls.pane();
      BridgeKeyframe key(int second) => BridgeKeyframe(
            time: BridgeRational(num: second, den: 1),
            value: second * 10,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      final keys = ValueNotifier([for (var i = 0; i < 4; i++) key(i)]);
      final fps = p.uiState.model.fps.round();
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: 400,
            height: 20,
            child: FxKeyStripHost(
              spanStart: 0,
              spanFrames: fps * 4,
              width: 400,
              child: ValueListenableBuilder(
                valueListenable: keys,
                builder: (context, held, _) => FxKeyLane(
                  rowKey: 'row',
                  scalars: [BridgeScalar.keyframed(held)],
                  onWrite: (next) => keys.value =
                      (next.single as BridgeScalar_Keyframed).field0,
                ),
              ),
            ),
          ),
        ),
      ));
      await tester.pump();
      await tester.tapAt(
          tester.getTopLeft(find.byType(FxKeyLane)) + const Offset(200, 10));
      await tester.pump();
      keys.value = keys.value.sublist(1);
      await tester.pump();
      expect(p.uiState.deleteClaim?.call(), isTrue);
      expect([for (final k in keys.value) k.value], [10, 30]);
    });

    testWidgets('a key dragged near the playhead catches on it',
        (tester) async {
      final p = withLayer();
      p.uiState.playheadFrame.value = 160;
      final fps = p.uiState.model.fps;
      List<BridgeKeyframe>? written;
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: 412,
            height: 20,
            child: FxKeyStripHost(
              spanStart: 100,
              spanFrames: 100,
              width: 412,
              child: FxKeyLane(
                rowKey: 'row',
                scalars: [
                  BridgeScalar.keyframed([
                    BridgeKeyframe(
                      time: p.comp.timeOfFrame(frame: 120),
                      value: 1,
                      interpIn: const BridgeSideInterp.linear(),
                      interpOut: const BridgeSideInterp.linear(),
                    ),
                  ]),
                ],
                onWrite: (next) =>
                    written = (next.single as BridgeScalar_Keyframed).field0,
              ),
            ),
          ),
        ),
      ));
      await tester.pump();
      final hand = await tester.startGesture(
          tester.getTopLeft(find.byType(FxKeyLane)) + const Offset(86, 10),
          kind: PointerDeviceKind.mouse);
      await hand.moveBy(const Offset(3, 0));
      await hand.moveBy(const Offset(151, 0));
      await hand.up();
      await tester.pump();
      final landed = written!.single.time;
      expect(landed.num / landed.den * fps, closeTo(160, 0.01));
    });

    BridgeScalar opacityOf(LayerReference layer) =>
        layer.getTransform().opacity;

    testWidgets(
        'the stopwatch plants one key at the playhead without moving it',
        (tester) async {
      final p = withLayer();
      p.uiState.playheadFrame.value = 24;
      await mount(tester, p);

      final before = opacityOf(p.layer);
      expect(before, isA<BridgeScalar_Static>());
      final value = (before as BridgeScalar_Static).field0;

      await tester.tap(find.byKey(const ValueKey('kf-stopwatch-tf-opacity')));
      await tester.pump();

      final after = opacityOf(p.layer);
      expect(after, isA<BridgeScalar_Keyframed>());
      final keys = (after as BridgeScalar_Keyframed).field0;
      expect(keys, hasLength(1), reason: 'one key, not a curve out of nowhere');
      expect(keys.single.value, value,
          reason: 'turning animation on must not move the picture');
      expect(p.comp.frameAtTime(time: keys.single.time), 24,
          reason: 'the key landed on the playhead');
    });

    testWidgets('a key on a layer in a slowed group is under the playhead',
        (tester) async {
      final p = withLayer();
      final group = p.comp.groupLayers(
          layerIds: [p.layer.internallayerId], name: 'Slow');
      BridgeKeyframe source(int at, double seconds) => BridgeKeyframe(
            time: BridgeRational(num: at, den: 1),
            value: seconds,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      p.comp.setGroupRetime(
          group: group,
          enabled: true,
          value: BridgeScalar.keyframed([source(0, 0), source(4, 2)]));
      p.uiState.model.refresh();
      p.uiState.playheadFrame.value = 48;
      await mount(tester, p);

      await tester.tap(find.byKey(const ValueKey('kf-stopwatch-tf-opacity')));
      await tester.pump();
      p.uiState.playheadFrame.value = 72;
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('kf-toggle-tf-opacity')));
      await tester.pump();

      final on = onClock(p.comp, p.layer) as ClockedComp;
      final keys = (opacityOf(p.layer) as BridgeScalar_Keyframed).field0;
      expect([for (final k in keys) on.framesShowing(k.time).single], [48, 72]);

      await tester.tap(find.byKey(const ValueKey('kf-prev-tf-opacity')));
      await tester.pump();
      expect(p.uiState.playheadFrame.value, 48);
    });

    testWidgets('a key on a held moment is lit and stepped past all through it',
        (tester) async {
      final p = withLayer();
      final group = p.comp
          .groupLayers(layerIds: [p.layer.internallayerId], name: 'Held');
      BridgeKeyframe key(int at, double value) => BridgeKeyframe(
            time: BridgeRational(num: at, den: 1),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      p.comp.setGroupRetime(
          group: group,
          enabled: true,
          value: BridgeScalar.keyframed(
              [key(0, 0), key(2, 2), key(4, 2), key(6, 4)]));
      p.layer.setTransform(
          prop: BridgeTransformProp.opacity,
          value: BridgeScalar.keyframed([key(1, 10), key(2, 20), key(3, 30)]));
      p.uiState.model.refresh();
      await mount(tester, p);
      final second = p.uiState.model.fps.round();
      final button = find.byKey(const ValueKey('kf-toggle-tf-opacity'));
      Future<void> at(int frame) async {
        p.uiState.playheadFrame.value = frame;
        await tester.pump();
      }

      for (final (frame, lit) in [
        (2 * second - 1, false),
        (2 * second, true),
        (3 * second, true),
        (4 * second, true),
        (4 * second + 1, false),
      ]) {
        await at(frame);
        expect(
            tester
                .widget<ToggleGlyph>(find.descendant(
                    of: button, matching: find.byType(ToggleGlyph)))
                .on,
            lit,
            reason: '$frame');
      }
      for (final (step, to) in [('prev', 1), ('next', 5)]) {
        await at(3 * second);
        await tester.tap(find.byKey(ValueKey('kf-$step-tf-opacity')));
        await tester.pump();
        expect(p.uiState.playheadFrame.value, to * second);
      }
    });

    testWidgets('a key picked on one layer is not picked on the next',
        (tester) async {
      final p = withLayer();
      final other = p.comp.addSolidLayer();
      final info = p.layer.getInfo();
      final middle = (info.inFrame + info.outFrame) ~/ 2;
      for (final layer in [p.layer, other]) {
        layer.setTransform(
          prop: BridgeTransformProp.opacity,
          value: BridgeScalar.keyframed([
            for (final frame in [info.inFrame, middle])
              BridgeKeyframe(
                time: p.comp.timeOfFrame(frame: frame),
                value: 50,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear(),
              ),
          ]),
        );
      }
      p.uiState.activePane.value = Panel.effectControls.pane();
      await mount(tester, p);
      await tester.tap(find.byKey(const ValueKey('fx-lane-tf-opacity')),
          warnIfMissed: false);
      await tester.pump();
      p.uiState.selectedLayer.value = other;
      await tester.pump();
      p.uiState.deleteClaim?.call();
      int keys(LayerReference layer) =>
          (opacityOf(layer) as BridgeScalar_Keyframed).field0.length;
      expect(keys(other), 2);

      p.uiState.selectedLayer.value = p.layer;
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('fx-lane-tf-opacity')),
          warnIfMissed: false);
      await tester.pump();
      p.uiState.deleteClaim?.call();
      expect(keys(p.layer), 1);
    });

    testWidgets('the stopwatch off keeps the value the curve reads there',
        (tester) async {
      final p = withLayer();

      p.layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          BridgeKeyframe(
            time: p.comp.timeOfFrame(frame: 0),
            value: 0,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
          BridgeKeyframe(
            time: p.comp.timeOfFrame(frame: 100),
            value: 100,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
        ]),
      );
      p.uiState.playheadFrame.value = 50;
      await mount(tester, p);

      await tester.tap(find.byKey(const ValueKey('kf-stopwatch-tf-opacity')));
      await tester.pump();

      final after = opacityOf(p.layer);
      expect(after, isA<BridgeScalar_Static>());
      expect((after as BridgeScalar_Static).field0, closeTo(50, 0.001),
          reason: 'the value at the playhead, not the first key');
    });

    testWidgets('Escape on a value drag leaves no key behind', (tester) async {
      final p = withLayer();
      p.uiState.playheadFrame.value = 0;
      await mount(tester, p);
      await tester.tap(find.byKey(const ValueKey('kf-stopwatch-tf-opacity')));
      await tester.pump();
      p.uiState.playheadFrame.value = 60;
      await tester.pump();

      final value = find.ancestor(
          of: find.byKey(const ValueKey('kf-stopwatch-tf-opacity')),
          matching: find.byWidgetPredicate((w) => w is Row));
      final field = find
          .descendant(of: value.last, matching: find.byType(KeyedValueField))
          .first;
      final drag = await tester.startGesture(tester.getCenter(field),
          kind: PointerDeviceKind.mouse);
      await drag.moveBy(const Offset(-30, 0));
      await tester.pump();
      await drag.moveBy(const Offset(-30, 0));
      await tester.pump();
      expect((opacityOf(p.layer) as BridgeScalar_Keyframed).field0,
          hasLength(2));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await drag.up();
      await tester.pumpAndSettle();

      expect((opacityOf(p.layer) as BridgeScalar_Keyframed).field0,
          hasLength(1));
    });

    testWidgets('the diamond adds a key, then removes it', (tester) async {
      final p = withLayer();
      p.uiState.playheadFrame.value = 0;
      await mount(tester, p);

      await tester.tap(find.byKey(const ValueKey('kf-stopwatch-tf-opacity')));
      await tester.pump();
      p.uiState.playheadFrame.value = 60;
      await tester.pump();

      await tester.tap(find.byKey(const ValueKey('kf-toggle-tf-opacity')));
      await tester.pump();
      var keys = (opacityOf(p.layer) as BridgeScalar_Keyframed).field0;
      expect(keys, hasLength(2));
      expect(
        keys.map((k) => p.comp.frameAtTime(time: k.time)).toList(),
        [0, 60],
        reason: 'keys stay strictly ascending in time',
      );

      await tester.tap(find.byKey(const ValueKey('kf-toggle-tf-opacity')));
      await tester.pump();
      keys = (opacityOf(p.layer) as BridgeScalar_Keyframed).field0;
      expect(keys, hasLength(1));
      expect(p.comp.frameAtTime(time: keys.single.time), 0);
    });

    testWidgets(
        'keys under an expression: the diamond takes one away and keeps the '
        'expression', (tester) async {
      final p = withLayer();
      p.uiState.playheadFrame.value = 0;
      await mount(tester, p);
      await tester.tap(find.byKey(const ValueKey('kf-stopwatch-tf-opacity')));
      await tester.pump();
      p.uiState.playheadFrame.value = 60;
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('kf-toggle-tf-opacity')));
      await tester.pump();

      p.layer.setTransform(
          prop: BridgeTransformProp.opacity,
          value: BridgeScalar.expression(
              'loopOut("cycle")', BridgeExpressionLanguage.javaScript));
      p.uiState.model.refresh();
      await tester.pump();
      var held = opacityOf(p.layer);
      expect(held, isA<BridgeScalar_Expression>());
      expect((held as BridgeScalar_Expression).field2, hasLength(2),
          reason: 'the keys stay under the expression');

      // The diamond on the key at 60 takes it away, and the expression stays.
      await tester.tap(find.byKey(const ValueKey('kf-toggle-tf-opacity')));
      await tester.pump();
      held = opacityOf(p.layer);
      expect(held, isA<BridgeScalar_Expression>());
      expect((held as BridgeScalar_Expression).field2, hasLength(1));

      const bare = BridgeScalar.expression('5', BridgeExpressionLanguage.rhai);
      expect(scalarWithValueAt(bare, 3, p.comp, 0), bare);
    });

    testWidgets('the arrows jump the playhead to the neighbouring keys',
        (tester) async {
      final p = withLayer();
      p.layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          for (final frame in [10, 40, 90])
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: frame),
              value: frame.toDouble(),
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      p.uiState.playheadFrame.value = 40;
      await mount(tester, p);

      await tester.tap(find.byKey(const ValueKey('kf-prev-tf-opacity')));
      await tester.pump();
      expect(p.uiState.playheadFrame.value, 10);

      await tester.tap(find.byKey(const ValueKey('kf-next-tf-opacity')));
      await tester.pump();
      expect(p.uiState.playheadFrame.value, 40);

      await tester.tap(find.byKey(const ValueKey('kf-next-tf-opacity')));
      await tester.pump();
      expect(p.uiState.playheadFrame.value, 90);

      await tester.tap(find.byKey(const ValueKey('kf-next-tf-opacity')));
      await tester.pump();
      expect(p.uiState.playheadFrame.value, 90,
          reason: 'a disabled arrow does nothing rather than wrapping around');
    });

    /// One stopwatch on a multi-axis row keys every axis it covers, and does
    /// it in one undo step — two ops for one click is what the whole-value
    /// shape exists to avoid.
    testWidgets('a multi-axis row keys all its axes as one step',
        (tester) async {
      final p = withLayer();
      p.uiState.playheadFrame.value = 12;
      await mount(tester, p);

      final before = p.layer.getTransform();
      expect(before.positionX, isA<BridgeScalar_Static>());
      expect(before.positionY, isA<BridgeScalar_Static>());

      await tester.tap(find.byKey(const ValueKey('kf-stopwatch-tf-positionX')));
      await tester.pump();

      final after = p.layer.getTransform();
      expect(after.positionX, isA<BridgeScalar_Keyframed>(),
          reason: 'x was keyed');
      expect(after.positionY, isA<BridgeScalar_Keyframed>(),
          reason: 'and so was y — the row is one control');
      expect(
        p.comp.frameAtTime(
            time:
                (after.positionY as BridgeScalar_Keyframed).field0.single.time),
        12,
        reason: 'both landed on the playhead',
      );

      p.state.project!.undo();
      final undone = p.layer.getTransform();
      expect(undone.positionX, isA<BridgeScalar_Static>());
      expect(undone.positionY, isA<BridgeScalar_Static>(),
          reason: 'one undo put both back — a batch, not two ops');
    });

    // -------------------------------------------------------------------
    // **A colour keyframes like anything else** (owner desk test: "for
    // effects that have a color value property, I can't animate them, the
    // stopwatch is just gone").
    //
    // The engine could always do it — a colour is four independent properties
    // and `colour_at` samples them one by one. What was missing was in the
    // row: the helper that decides what a stopwatch would cover answered with
    // a single scalar, so a colour row asked for no controls and drew none.
    // -------------------------------------------------------------------

    BridgeColour colourOf(LayerReference layer) {
      final info = layer.getEffects().single.getInfo();
      for (final p in info.values) {
        if (p.value case BridgeEffectValue_Colour(:final field0)) return field0;
      }
      throw StateError('no colour parameter on the effect');
    }

    List<BridgeKeyframe> keysOf(BridgeScalar s) =>
        s is BridgeScalar_Keyframed ? s.field0 : const [];

    testWidgets('keyframing a colour: one key, then a second, then a ramp',
        (tester) async {
      final p = withLayer();
      p.layer.addEffect(name: 'colour_control');
      p.uiState
        ..model.refresh()
        ..playheadFrame.value = 0;
      await mount(tester, p);
      final id = p.layer.getEffects().single.id();

      final was = colourOf(p.layer);
      expect(keysOf(was.r), isEmpty, reason: 'still to begin with');
      final wasRed = (was.r as BridgeScalar_Static).field0;

      await tester.tap(find.byKey(ValueKey<String>('kf-stopwatch-$id-colour')));
      await tester.pump();

      final keyed = colourOf(p.layer);
      for (final channel in [keyed.r, keyed.g, keyed.b, keyed.a]) {
        expect(keysOf(channel), hasLength(1),
            reason: 'every channel keys together under one stopwatch');
        expect(p.comp.frameAtTime(time: keysOf(channel).single.time), 0);
      }
      expect(keysOf(keyed.r).single.value, closeTo(wasRed, 1e-6),
          reason: 'turning animation on must not move the picture');

      p.uiState.playheadFrame.value = 48;
      await tester.pump();
      await tester.tap(find.byKey(ValueKey<String>('fx-colour-$id-colour')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('colour-picker-R')));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(EditableText).first, '0');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();

      final ramped = colourOf(p.layer);
      final red = keysOf(ramped.r);
      expect(red, hasLength(2),
          reason: 'the edit at frame 48 planted a key rather than flattening '
              'the one at frame 0');
      expect(
          red.map((k) => p.comp.frameAtTime(time: k.time)).toList(), [0, 48]);
      expect(red.first.value, closeTo(wasRed, 1e-6));
      expect(red.last.value, closeTo(0, 1e-6));

      final middle =
          sampleScalar(scalar: ramped.r, time: p.comp.timeOfFrame(frame: 24));
      expect(middle, lessThan(red.first.value));
      expect(middle, greaterThan(red.last.value));
    });

  }, skip: !engineAvailable);
}
