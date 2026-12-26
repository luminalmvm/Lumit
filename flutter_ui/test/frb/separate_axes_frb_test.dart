// Separate axes: a Position that comes apart into a row per axis, and
// goes back together without moving the picture.
//
// What is pinned here is the wiring, because the storage needed none — the axes
// were always separate scalar properties. So: the fold-out grows a row per axis
// and shrinks back; the graph editor aims one curve at a separated axis rather
// than the pair's two; Scale starts linked; and the whole
// thing survives the trip through the engine as the read model reports it.

import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/services.dart' show LogicalKeyboardKey, SystemChannels, TextInputAction;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/dynamic_ease.dart';
import 'package:lumit_flutter/panels/easing_curve.dart';
import 'package:lumit_flutter/panels/expression_editor.dart';
import 'package:lumit_flutter/panels/graph_editor_frb.dart';
import 'package:lumit_flutter/panels/graph_maths.dart' show envelopeToKeys, evaluateScalar, rationalSeconds;
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/transform_rows_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/widgets/controls.dart' show DragValueField;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Separate axes (frb)', () {
    ({LumitState state, LumitUiState uiState, CompositionReference comp})
        withComp() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      return (state: p.state, uiState: p.uiState, comp: comp);
    }

    LayerReference solid(dynamic p) {
      (p.comp as CompositionReference).addSolidLayer();
      return (p.comp as CompositionReference).getLayers().single;
    }

    BridgeLayerEntry entryOf(dynamic p) =>
        (p.comp as CompositionReference).getModel().layers.single;

    List<String> transformRowLabels(dynamic p) => layerFoldRows(
          entry: entryOf(p),
          open: {transformPath((entryOf(p).layer.internallayerId).toString())},
          hasAudio: false,
        ).whereType<FoldTransformRow>().map((r) => r.group.label).toList();

    testWidgets('separating Position gives it a row per axis, and combining takes '
        'them back', (tester) async {
      final p = withComp();
      final layer = solid(p);

      expect(transformRowLabels(p), contains('Position'));
      expect(transformRowLabels(p), isNot(contains('Position x')));

      layer.setAxisMode(
          pair: BridgeTransformPair.position, mode: BridgeAxisMode.separated);
      final separated = transformRowLabels(p);
      expect(separated, isNot(contains('Position')));
      expect(separated, containsAll(<String>['Position x', 'Position y']));
      expect(separated, isNot(contains('Position z')),
          reason: 'a 2D layer draws no z row, separated or not');
      expect(separated, contains('Anchor point'));
      expect(separated, contains('Scale'));

      layer.setAxisMode(
          pair: BridgeTransformPair.position, mode: BridgeAxisMode.combined);
      expect(transformRowLabels(p), contains('Position'));
      expect(transformRowLabels(p), isNot(contains('Position x')));
    });

    /// A linked Scale is one curve: the graph draws the lead
    /// axis, and an edit to it reaches the other at the ratio the pair holds.
    /// Two curves eased one at a time was the reported bug: easing x left y
    /// linear, and the picture stretched on the way.
    testWidgets(
        'a linked Scale is one curve, and an ease on it reaches both axes',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      final id = layer.internallayerId.toString();
      BridgeKeyframe key(int seconds, double value) => BridgeKeyframe(
            time: BridgeRational(num: seconds, den: 1),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      layer.setTransforms(props: [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: [
        BridgeScalar.keyframed([key(0, 100), key(1, 200)]),
        BridgeScalar.keyframed([key(0, 50), key(1, 100)]),
      ]);
      final scalePath = transformGroupPath(
        id,
        transformGroups(threeD: false, modes: entryOf(p).info.axisModes)
            .firstWhere((g) => g.label == 'Scale'),
      );

      final channels =
          graphChannels(layers: [entryOf(p)], selected: [scalePath]);
      expect(channels.length, 1,
          reason: 'linked axes share one curve on the graph');
      expect(channels.single.prop, BridgeTransformProp.scaleX);
      expect(channels.single.linkedPartner, BridgeTransformProp.scaleY);
      expect(channels.single.label, endsWith('Scale'),
          reason: 'no axis letter on a row that shows none');

      const eased =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 0.5));
      applyInterpToSelection(
        channels: channels,
        selectedKeys: {'${channels.single.id}#0', '${channels.single.id}#1'},
        side: eased,
      );

      final tf = layer.getTransform();
      final x = (tf.scaleX as BridgeScalar_Keyframed).field0;
      final y = (tf.scaleY as BridgeScalar_Keyframed).field0;
      expect(x.first.interpOut, eased);
      expect(y.first.interpOut, eased,
          reason: 'the ease reached the axis the graph does not draw');
      expect([for (final k in y) k.value], [50.0, 100.0],
          reason: 'the ratio held');
      expect([for (final k in y) k.time], [for (final k in x) k.time]);

      p.state.project!.undo();
      expect(
          (layer.getTransform().scaleY as BridgeScalar_Keyframed)
              .field0
              .first
              .interpOut,
          const BridgeSideInterp.linear());

      layer.setAxisMode(
          pair: BridgeTransformPair.scale, mode: BridgeAxisMode.combined);
      expect(
          graphChannels(layers: [entryOf(p)], selected: [scalePath]).length, 2);
    });

    testWidgets('easing, turning and clearing a linked squash keeps its motion',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      BridgeKeyframe key(int seconds, double value) => BridgeKeyframe(
            time: BridgeRational(num: seconds, den: 1),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      layer.setTransforms(props: [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: [
        BridgeScalar.keyframed([key(0, 100), key(1, 100)]),
        BridgeScalar.keyframed([key(0, 100), key(1, 60)]),
      ]);
      final path = transformGroupPath(
        layer.internallayerId.toString(),
        transformGroups(threeD: false, modes: entryOf(p).info.axisModes)
            .firstWhere((g) => g.label == 'Scale'),
      );
      List<GraphChannel> channels() =>
          graphChannels(layers: [entryOf(p)], selected: [path]);
      Set<String> picked() =>
          {'${channels().single.id}#0', '${channels().single.id}#1'};
      List<BridgeKeyframe> y() =>
          (layer.getTransform().scaleY as BridgeScalar_Keyframed).field0;

      applyEasingToSelection(
          channels: channels(),
          selectedKeys: picked(),
          curve: EasingCurve(0.5, 1.5, 0.5, 1));
      expect([for (final k in y()) k.value], [100.0, 60.0]);
      final out = y().first.interpOut as BridgeSideInterp_Bezier;
      expect(out.field0.speed, closeTo(-120, 1e-6),
          reason: 'an overshoot is sized by the axis that moves');

      reverseSelection(
          channels: channels(),
          selectedKeys: picked(),
          fps: 30,
          fpsNum: 30,
          fpsDen: 1);
      expect([for (final k in y()) k.value], [60.0, 100.0]);

      deleteKeysFromChannels(channels: channels(), selectedKeys: picked());
      expect(layer.getTransform().scaleY, const BridgeScalar.static_(100));

      final bounce = BridgeSideInterp.dynamic_(defaultDynamicSide(
          BridgeDynamicKind.bounce, BridgeEaseDirection.out));
      BridgeKeyframe eased(double value) => BridgeKeyframe(
            time: const BridgeRational(num: 0, den: 1),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: bounce,
          );
      layer.setTransforms(props: [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: [
        BridgeScalar.keyframed([eased(80), key(1, 100)]),
        BridgeScalar.keyframed([eased(60), key(1, 100)]),
      ]);
      reverseSelection(
          channels: channels(),
          selectedKeys: picked(),
          fps: 30,
          fpsNum: 30,
          fpsDen: 1);
      final x = (layer.getTransform().scaleX as BridgeScalar_Keyframed).field0;
      for (final keys in [x, y()]) {
        expect(keys.first.value, 100);
        expect(keys.first.interpOut, isA<BridgeSideInterp_Dynamic>());
      }

      layer.setTransforms(props: [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: [
        const BridgeScalar.static_(100),
        BridgeScalar.keyframed([key(0, 100), key(1, 60)]),
      ]);
      Set<String> all() => {
            for (final c in channels())
              for (final i in [0, 1]) '${c.id}#$i'
          };
      applyEasingToSelection(
          channels: channels(),
          selectedKeys: all(),
          curve: EasingCurve(0.5, 0, 0.5, 1));
      expect(layer.getTransform().scaleX, const BridgeScalar.static_(100));
      expect(y().first.interpOut, isA<BridgeSideInterp_Bezier>());
      expect([for (final k in y()) k.value], [100.0, 60.0]);
      deleteKeysFromChannels(channels: channels(), selectedKeys: all());
      expect(layer.getTransform().scaleY, const BridgeScalar.static_(60));
    });

    testWidgets('a linked Scale keyed unevenly keeps each axis through an edit',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      layer.setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
      const soft =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 0.6));
      BridgeScalar keyed(Map<int, double> values,
              [BridgeSideInterp side = const BridgeSideInterp.linear()]) =>
          BridgeScalar.keyframed([
            for (final MapEntry(:key, :value) in values.entries)
              BridgeKeyframe(
                time: BridgeRational(num: key, den: 1),
                value: value,
                interpIn: side,
                interpOut: side,
              ),
          ]);
      final path = transformGroupPath(
        layer.internallayerId.toString(),
        transformGroups(threeD: true, modes: entryOf(p).info.axisModes)
            .firstWhere((g) => g.label == 'Scale'),
      );
      List<GraphChannel> channels() =>
          graphChannels(layers: [entryOf(p)], selected: [path]);
      Set<String> picked(Iterable<int> keys) =>
          {for (final i in keys) '${channels().single.id}#$i'};
      List<BridgeScalar> scale() {
        final tf = layer.getTransform();
        return [tf.scaleX, tf.scaleY, read(tf, BridgeTransformProp.scaleZ)];
      }

      Map<double, double> held(BridgeScalar s) => {
            for (final k in (s as BridgeScalar_Keyframed).field0)
              rationalSeconds(k.time): k.value
          };
      final uneven = [
        keyed({0: 100, 2: 200}, soft),
        keyed({0: 100, 1: 60, 2: 100}, soft),
        keyed({0: 10, 1: 90, 2: 30}),
      ];
      void reset() => layer.setTransforms(props: const [
            BridgeTransformProp.scaleX,
            BridgeTransformProp.scaleY,
            BridgeTransformProp.scaleZ,
          ], values: uneven);
      void move(double frame) => moveSelectedKeys(
          channels: channels(),
          selectedKeys: picked([1]),
          fps: 30,
          fpsNum: 30,
          fpsDen: 1,
          frameOf: (channel, was) => frame);

      reset();
      expect(channels().single.keys.length, 3);
      deleteKeysFromChannels(channels: channels(), selectedKeys: picked([1]));
      expect(scale()[0], uneven[0]);
      expect(held(scale()[1]), {0: 100, 2: 100});
      expect(held(scale()[2]), {0: 10, 2: 30});

      reset();
      deleteKeysFromChannels(
          channels: channels(), selectedKeys: picked([0, 2]));
      expect(scale()[0], isA<BridgeScalar_Static>());
      expect(held(scale()[1]), {1: 60});
      expect(held(scale()[2]), {1: 90});

      reset();
      move(45);
      expect(held(scale()[1]), {0: 100, 1.5: 60, 2: 100});
      expect(held(scale()[2]), {0: 10, 1.5: 90, 2: 30});
      expect(held(scale()[0]).keys, [0, 1.5, 2]);

      reset();
      move(60);
      expect(scale(), uneven, reason: 'a refused move changes no axis');

      reset();
      applyEasingToSelection(
          channels: channels(),
          selectedKeys: picked([0, 1, 2]),
          curve: EasingCurve(0.5, 0, 0.5, 1));
      expect(held(scale()[1]), {0: 100, 1: 60, 2: 100});
      expect(held(scale()[2]), {0: 10, 1: 90, 2: 30});

      final alike = keyed({0: 100, 2: 200});
      layer.setTransforms(props: const [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: [
        alike,
        alike
      ]);
      for (final keys in [
        [0, 1, 2],
        [0, 2],
      ]) {
        applyEasingToSelection(
            channels: channels(),
            selectedKeys: picked(keys),
            curve: EasingCurve(0.5, 0, 0.5, 1));
        for (final t in [0.25, 0.5, 1.3, 1.8]) {
          expect(evaluateScalar(scale()[1], t),
              closeTo(evaluateScalar(scale()[0], t), 1e-6),
              reason: 'x and y stay equal');
        }
      }

      reset();
      reverseSelection(
          channels: channels(),
          selectedKeys: picked([0, 1, 2]),
          fps: 30,
          fpsNum: 30,
          fpsDen: 1);
      expect(held(scale()[0])[0], 200);
      expect(held(scale()[1]), {0: 100, 1: 60, 2: 100});
      expect(held(scale()[2]), {0: 30, 1: 90, 2: 10});

      reset();
      applyInterpToSelection(
          channels: channels(), selectedKeys: picked([0]), side: soft);
      expect(held(scale()[1]), {0: 100, 1: 60, 2: 100});
      expect(held(scale()[2]), {0: 10, 1: 90, 2: 30});
    });

    testWidgets('an axis without a middle key is still eased across it',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      BridgeScalar keyed(Map<int, double> values) => BridgeScalar.keyframed([
            for (final MapEntry(:key, :value) in values.entries)
              BridgeKeyframe(
                time: BridgeRational(num: key, den: 1),
                value: value,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear(),
              ),
          ]);
      layer.setTransforms(props: const [
        BridgeTransformProp.positionX,
        BridgeTransformProp.positionY,
      ], values: [
        keyed({0: 0, 2: 400}),
        keyed({0: 50, 1: 90, 2: 10}),
      ]);
      final channels = graphChannels(layers: [
        entryOf(p)
      ], selected: [
        '${transformPath(layer.internallayerId.toString())}/positionX'
      ]);
      applyEasingToSelection(
          channels: channels,
          selectedKeys: {
            for (final c in channels)
              for (final i in [0, 1, 2]) '${c.id}#$i'
          },
          curve: EasingCurve(0.5, 0, 0.5, 1));
      final x =
          (layer.getTransform().positionX as BridgeScalar_Keyframed).field0;
      expect([for (final k in x) k.value], [0.0, 400.0]);
      expect(x.first.interpOut, isA<BridgeSideInterp_Bezier>());
      expect(x.last.interpIn, isA<BridgeSideInterp_Bezier>());
    });

    testWidgets(
        'a chained effect Scale is one curve, and an ease on it reaches both rows',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      final id = layer.internallayerId.toString();
      BridgeKeyframe key(int seconds, double value) => BridgeKeyframe(
            time: BridgeRational(num: seconds, den: 1),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      layer.addEffect(name: 'transform');
      final staged = layer.getEffects();
      final fxId = staged.single.id();
      staged.single.setPairLinked(stem: 'scale', linked: true);
      staged.single.setValue(
          id: 'scale_x',
          value: BridgeEffectValue.float(
              BridgeScalar.keyframed([key(0, 100), key(1, 200)])));
      staged.single.setValue(
          id: 'scale_y',
          value: BridgeEffectValue.float(
              BridgeScalar.keyframed([key(0, 50), key(1, 100)])));
      layer.setEffects(effects: staged);

      final x = '$id/effects/$fxId/scale_x';
      final y = '$id/effects/$fxId/scale_y';
      final channels = graphChannels(layers: [entryOf(p)], selected: [x, y]);
      expect(channels.length, 1, reason: 'both rows are the one curve');
      expect(channels.single.param?.id, 'scale_x');
      expect(channels.single.linkedParam?.id, 'scale_y');
      expect(
          graphChannels(layers: [entryOf(p)], selected: [y]).single.param?.id,
          'scale_x',
          reason: 'the y row alone still opens the pair');

      const eased =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 0.5));
      applyInterpToSelection(
        channels: channels,
        selectedKeys: {'${channels.single.id}#0', '${channels.single.id}#1'},
        side: eased,
      );

      List<BridgeKeyframe> keysOfRow(String row) {
        for (final v in entryOf(p).info.effects.single.values) {
          if (v.id == row) {
            final scalar = (v.value as BridgeEffectValue_Float).field0;
            return (scalar as BridgeScalar_Keyframed).field0;
          }
        }
        return const [];
      }

      expect(keysOfRow('scale_x').first.interpOut, eased);
      expect(keysOfRow('scale_y').first.interpOut, eased,
          reason: 'the ease reached the row the graph does not draw');
      expect([for (final k in keysOfRow('scale_y')) k.value], [50.0, 100.0],
          reason: 'the ratio held');

      final row = layerFoldRows(
        entry: entryOf(p),
        open: {effectsPath(id), effectPath(id, fxId.toString())},
        hasAudio: false,
      ).whereType<FoldEffectParamRow>().firstWhere(
          (r) => r.param.id == 'scale_x');
      expect(
          moveLaneKeys(writeClips: (_) => fail("unexpected clip write"),
              entry: entryOf(p),
              row: row,
              times: {1: const BridgeRational(num: 3, den: 1)}),
          isTrue);
      expect([for (final k in keysOfRow('scale_y')) rationalSeconds(k.time)],
          [0.0, 3.0],
          reason: 'a key dragged on one row takes the other row\'s along');

      final uneven = layer.getEffects();
      uneven.single.setValue(
          id: 'scale_y',
          value: BridgeEffectValue.float(
              BridgeScalar.keyframed([key(0, 50), key(2, 80)])));
      layer.setEffects(effects: uneven);
      final pair = graphChannels(layers: [entryOf(p)], selected: [y]);
      expect(pair.single.ownKeyIndex(1), isNull,
          reason: 'the first row has no key where the second\'s last one is');
      deleteKeysFromChannels(
          channels: pair, selectedKeys: {'${pair.single.id}#1'});
      expect([for (final k in keysOfRow('scale_y')) k.value], [50.0],
          reason: 'the key picked on the second row goes with the first\'s');

      final again = layer.getEffects();
      again.single.setPairLinked(stem: 'scale', linked: false);
      layer.setEffects(effects: again);
      expect(graphChannels(layers: [entryOf(p)], selected: [x, y]).length, 2);
    });

    testWidgets('a key deleted on one axis of Position goes from every axis',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      final row = '${transformPath(layer.internallayerId.toString())}/positionX';
      BridgeScalar keyed(List<double> values) => BridgeScalar.keyframed([
            for (var i = 0; i < values.length; i++)
              BridgeKeyframe(
                time: BridgeRational(num: i, den: 1),
                value: values[i],
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear(),
              ),
          ]);
      List<int> frames(BridgeScalar s) => [
            for (final k in (s as BridgeScalar_Keyframed).field0)
              p.comp.frameAtTime(time: k.time)
          ];
      void keyBoth() => layer.setTransforms(props: const [
            BridgeTransformProp.positionX,
            BridgeTransformProp.positionY,
          ], values: [
            keyed([0, 100, 200]),
            keyed([50, 50, 50]),
          ]);

      keyBoth();
      final both = graphChannels(layers: [entryOf(p)], selected: [row]);
      expect(both.length, 2);
      expect(
          deleteKeysFromChannels(
              channels: both, selectedKeys: {'${both.first.id}#1'}),
          isTrue);
      var tf = layer.getTransform();
      expect([for (final k in (tf.positionX as BridgeScalar_Keyframed).field0) k.value],
          [0.0, 200.0]);
      expect(frames(tf.positionY), frames(tf.positionX));

      keyBoth();
      layer.setAxisMode(
          pair: BridgeTransformPair.position, mode: BridgeAxisMode.separated);
      final alone = graphChannels(layers: [entryOf(p)], selected: [row]);
      expect(alone.length, 1);
      deleteKeysFromChannels(
          channels: alone, selectedKeys: {'${alone.single.id}#1'});
      tf = layer.getTransform();
      expect(frames(tf.positionX).length, 2);
      expect(frames(tf.positionY).length, 3);
    });

    testWidgets('one key of a mismatched row leaves the other axis its values',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      final row = transformPath(layer.internallayerId.toString());
      const eased = BridgeSideInterp.bezier(
          BridgeBezierSide(speed: 40, influence: 0.6));
      final keys = BridgeScalar.keyframed([
        for (final (i, value) in const [50.0, 200.0, 100.0].indexed)
          BridgeKeyframe(
            time: BridgeRational(num: i, den: 1),
            value: value,
            interpIn: eased,
            interpOut: eased,
          ),
      ]);
      List<double> valuesOf(BridgeScalar s) => [
            for (final k in (s as BridgeScalar_Keyframed).field0) k.value
          ];
      Set<String> keyed(List<GraphChannel> channels, int i) =>
          {for (final c in channels) '${c.id}#$i'};

      layer.setTransform(prop: BridgeTransformProp.scaleY, value: keys);
      final scale =
          graphChannels(layers: [entryOf(p)], selected: ['$row/scaleX']);
      deleteKeysFromChannels(channels: scale, selectedKeys: keyed(scale, 1));
      var tf = layer.getTransform();
      expect(valuesOf(tf.scaleY), [50.0, 100.0]);
      expect(tf.scaleX, isA<BridgeScalar_Static>());

      layer.setTransform(prop: BridgeTransformProp.positionY, value: keys);
      final position =
          graphChannels(layers: [entryOf(p)], selected: ['$row/positionX']);
      final still = layer.getTransform().positionX;
      copySelectedEase(channels: position, selectedKeys: keyed(position, 1));
      expect(easeClipboard.single.$1, eased);
      pasteEaseOnSelection(
          project: p.state.project,
          channels: position,
          selectedKeys: keyed(position, 0));
      tf = layer.getTransform();
      expect(tf.positionX, still);
      expect((tf.positionY as BridgeScalar_Keyframed).field0.first.interpOut,
          eased);
    });

    testWidgets('an ease reaches a driver keyed in the Node graph',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      final id = layer.internallayerId.toString();
      BridgeKeyframe key(int seconds, double value) => BridgeKeyframe(
            time: BridgeRational(num: seconds, den: 1),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      layer.addEffect(name: 'stagger');
      final drivers = layer.getGraphDrivers();
      final driverId = drivers.single.id();
      drivers.single.setValue(
          id: 'ease_out',
          value: BridgeEffectValue.float(
              BridgeScalar.keyframed([key(0, 0), key(1, 80)])));
      layer.setEffects(effects: drivers);

      final row = '${driverPath(id, driverId.toString())}/ease_out';
      final channels = graphChannels(layers: [entryOf(p)], selected: [row]);
      expect(channels.length, 1, reason: 'the driver row is a curve');

      const eased =
          BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 0.5));
      applyInterpToSelection(
        channels: channels,
        selectedKeys: {'${channels.single.id}#0', '${channels.single.id}#1'},
        side: eased,
      );

      final info = layer.getGraphDrivers().single.getInfo();
      final scalar = (info.values.firstWhere((v) => v.id == 'ease_out').value
              as BridgeEffectValue_Float)
          .field0;
      final keys = (scalar as BridgeScalar_Keyframed).field0;
      expect(keys.first.interpOut, eased);
      expect(keys.last.interpIn, eased);
      expect(layer.getEffects(), isEmpty,
          reason: 'the driver stayed in the graph');
    });

    Future<void> mountRows(WidgetTester tester, dynamic p) async {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform, (call) async => null);
      addTearDown(() => tester.binding.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, null));
      (p.uiState as LumitUiState).model.refresh();
      final entry = entryOf(p);
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(hostPanel(
        child: SingleChildScrollView(
          child: TransformRowsFrb(
            comp: p.comp as CompositionReference,
            layer: entry.layer,
            transform: entry.layer.getTransform(),
            threeD: entry.info.switches.threeD,
            kind: entry.info.kind,
            material: entry.info.material,
            axisModes: entry.info.axisModes,
            playheadFrame: 0,
            onSeek: (_) {},
            onChanged: () {},
          ),
        ),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: const Size(480, 1400),
      ));
      await tester.pump();
    }

    Future<void> chooseOn(WidgetTester tester, String row, String item) async {
      await tester.tap(find.text(row), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text(item));
      await tester.pumpAndSettle();
    }

    testWidgets('an expression on a linked Scale goes on and off both axes',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      layer.setTransforms(props: [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: const [
        BridgeScalar.static_(100),
        BridgeScalar.static_(50),
      ]);
      List<Object?> held() => [
            for (final s in [
              layer.getTransform().scaleX,
              layer.getTransform().scaleY,
            ])
              switch (s) {
                BridgeScalar_Expression(:final field0) => field0,
                BridgeScalar_Static(:final field0) => field0,
                _ => null,
              },
          ];

      await mountRows(tester, p);
      expect(find.byWidgetPredicate((w) =>
          w is DragValueField && w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.endsWith('-scaleY')), findsOneWidget);
      await chooseOn(tester, 'Scale', 'Add expression');
      expect(held(), ['100.0', '50.0'],
          reason: 'each axis starts from its own number');
      await mountRows(tester, p);
      await tester.pumpAndSettle();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.control);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.control);
      await tester.pumpAndSettle();
      expect(held(), ['100.0', '50.0']);
      await mountRows(tester, p);
      await chooseOn(tester, 'Scale', 'Remove expression');
      expect(held(), [100, 50]);

      p.uiState.model.refresh();
      final path = '${layer.internallayerId}/transform/scaleX';
      List<GraphChannel> lead() =>
          graphChannels(layers: [entryOf(p)], selected: [path]);
      commitChannelEdits({
        lead().single: const BridgeScalar.expression(
            'value / 2', BridgeExpressionLanguage.javaScript),
      }, replace: true);
      expect(held(), ['value / 2', 'value / 2']);
      commitChannelEdits(
          rowWithoutExpression(p.uiState, p.comp, lead().single),
          replace: true);
      expect(held(), [50, 25]);
    });

    testWidgets('a linked Scale with one axis keyed keeps the other curve',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      BridgeScalar keyed(List<double> values) => BridgeScalar.keyframed([
            for (final (i, value) in values.indexed)
              BridgeKeyframe(
                time: BridgeRational(num: i, den: 1),
                value: value,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear(),
              ),
          ]);
      layer.setTransforms(props: [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: [
        const BridgeScalar.static_(100),
        keyed([100, 200]),
      ]);
      await mountRows(tester, p);
      await tester.tap(find.byWidgetPredicate((w) =>
          w is DragValueField &&
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.endsWith('-scaleX')));
      await tester.pump();
      await tester.enterText(find.byType(EditableText).first, '50');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(layer.getTransform().scaleX, const BridgeScalar.static_(50));
      expect(layer.getTransform().scaleY, keyed([50, 100]));
    });

    testWidgets('a speed point deleted evens out the speed', (tester) async {
      final p = withComp();
      p.comp.addPrecompLayer(
          comp: p.state.project!.newComposition(name: 'Inner'));
      final layer = p.comp.getLayers().single;
      layer.toggleRetimeProperty();
      BridgeKeyframe key(int at, double value) => BridgeKeyframe(
            time: BridgeRational(num: at, den: 1),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      layer.setRetimeProperty(
          value: BridgeScalar.keyframed(envelopeToKeys(
              [key(0, 0), key(4, 0), key(8, 0)], [100, 40, 100])));
      final channel = graphChannels(
          layers: [entryOf(p)],
          selected: ['${layer.internallayerId}/retime']).single;
      deleteKeysFromChannels(
          channels: [channel],
          selectedKeys: {'${channel.id}#1'},
          isEnvelope: (_) => true);
      final keys =
          (layer.getRetimeProperty()! as BridgeScalar_Keyframed).field0;
      expect(keys, hasLength(2));
      expect(keys.last.value - keys.first.value, closeTo(8, 1e-6));
    });

    testWidgets('a flipped Scale pastes flipped', (tester) async {
      final p = withComp();
      final from = solid(p);
      final to = p.comp.addSolidLayer();
      from.setTransforms(props: [
        BridgeTransformProp.scaleX,
        BridgeTransformProp.scaleY,
      ], values: const [
        BridgeScalar.static_(-100),
        BridgeScalar.static_(100),
      ]);
      List<GraphChannel> scaleOf(LayerReference layer) => graphChannels(layers: [
            for (final e in p.comp.getModel().layers)
              if (e.layer.internallayerId == layer.internallayerId) e,
          ], selected: [
            '${layer.internallayerId}/transform/scaleX'
          ]);
      copyChannels(comp: p.comp, channels: scaleOf(from), fps: 30);
      await pasteKeysAtPlayhead(
          channels: scaleOf(to),
          playheadFrame: 0,
          fps: 30,
          fpsNum: 30,
          fpsDen: 1);
      expect(to.getTransform().scaleX, const BridgeScalar.static_(-100));
      expect(to.getTransform().scaleY, const BridgeScalar.static_(100));
    });

    testWidgets('Reset puts a material row back to what a new layer has',
        (tester) async {
      final p = withComp();
      final layer = solid(p);
      layer.setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
      const props = [
        BridgeTransformProp.ambient,
        BridgeTransformProp.diffuse,
        BridgeTransformProp.specular,
        BridgeTransformProp.shininess,
        BridgeTransformProp.metal,
        BridgeTransformProp.reflection,
        BridgeTransformProp.grazing,
      ];
      List<BridgeScalar> held() => [
            for (final prop in props) read(layer.getTransform(), prop),
          ];
      final fresh = held();
      layer.setTransforms(
          props: props,
          values: [for (final _ in props) const BridgeScalar.static_(33)]);
      await mountRows(tester, p);
      for (final row in [
        'Ambient',
        'Diffuse',
        'Specular intensity',
        'Specular shininess',
        'Metal',
        'Reflection',
        'Grazing',
      ]) {
        await chooseOn(tester, row, 'Reset');
        await mountRows(tester, p);
      }
      expect(held(), fresh);
    });
  });
}
