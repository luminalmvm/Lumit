
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/timeline_bar_frb.dart';
import 'package:lumit_flutter/panels/timeline_metrics_frb.dart';
import 'package:lumit_flutter/panels/transform_rows_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart' show BridgePortType;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:uuid/uuid.dart';

void main() {
  group('A twirl on a selected row moves the selection with it (§6.4)', () {
    test('a selected row takes every other selected row', () {
      expect(rowsTwirledWith('layer-a', {'layer-a', 'layer-b'}),
          {'layer-a', 'layer-b'});
    });
  });

  group('Lane keys travel with a bar being moved (§6.26)', () {
    test('a move carries them, an edge trim does not', () {
      expect(keyShiftOf(barDragPreview('a', BarGrab.move, 12), 'a'), 12);
      expect(keyShiftOf(barDragPreview('a', BarGrab.trimIn, 12), 'a'), 0);
      expect(keyShiftOf(barDragPreview('a', BarGrab.trimOut, 12), 'a'), 0);
      final both = barDragPreview('a', BarGrab.trimOut, 12,
          trims: {'b': (0, 30)});
      expect(both.layers, {'a', 'b'});
      expect(keyShiftOf(both, 'b'), 0);
    });
  });

  group('The Animated filter keeps what is keyed, and its way in (6.43)', () {
    FoldRetimeRow keyed(int depth) => FoldRetimeRow(
          BridgeScalar.keyframed([
            const BridgeKeyframe(
              time: BridgeRational(num: 0, den: 1),
              value: 0,
              interpIn: BridgeSideInterp.linear(),
              interpOut: BridgeSideInterp.linear(),
            ),
          ]),
          depth: depth,
        );

    FoldVolumeRow still(int depth) => FoldVolumeRow(depth: depth);

    FoldGroupRow heading(String path, int depth) =>
        FoldGroupRow(path: path, label: path, open: true, depth: depth);

    test('an effect keeps its own name and the Effects heading above it', () {
      final rows = [
        heading('effects', 1),
        heading('effects/glow', 2),
        keyed(3),
        heading('effects/blur', 2),
        still(3),
      ];
      expect(revealFoldRows(rows, RevealFilter.keyframed),
          [rows[0], rows[1], rows[2]],
          reason: 'the effect with nothing keyed goes, headings and all');
    });

    test('a heading shut there still has its keys to draw', () {
      final rows = [
        heading('effects', 1),
        heading('effects/glow', 2),
        keyed(3),
        heading('transform', 1),
      ];
      final shut = withRevealFolds(rows, {'effects':false}, 'layer');
      expect(shut, hasLength(2));
      expect(keysOfRows((shut.first as FoldGroupRow).inside), hasLength(1));
    });

    test('keys sharing a mark keep the side they agree on', () {
      FoldVolumeRow row(BridgeSideInterp out) => FoldVolumeRow(
          depth: 2,
          scalar: BridgeScalar.keyframed([
            BridgeKeyframe(
                time: const BridgeRational(num: 1, den: 1),
                value: 0,
                interpIn: const BridgeSideInterp.hold(),
                interpOut: out),
          ]));
      const hold = BridgeSideInterp.hold();
      List<(KeyShape, KeyShape)> marks(BridgeSideInterp a, BridgeSideInterp b) =>
          [for (final k in keysOfRows([row(a), row(b)])) keyShapeOf(k)];
      expect(marks(hold, hold), [(KeyShape.square, KeyShape.square)]);
      expect(marks(hold, const BridgeSideInterp.linear()),
          [(KeyShape.square, KeyShape.diamond)]);
    });

    test('a summary marks each frame once, in order, with the shape its keys share', () {
      BridgeKeyframe key(int at, BridgeSideInterp into, BridgeSideInterp out) =>
          BridgeKeyframe(
              time: BridgeRational(num: at, den: 1),
              value: 0,
              interpIn: into,
              interpOut: out);
      const hold = BridgeSideInterp.hold();
      const ease = BridgeSideInterp.bezier(
          BridgeBezierSide(speed: 0, influence: 33));
      final marks = summaryMarks(
          [key(2, hold, hold), key(1, ease, hold), key(2, hold, ease)], 25);
      expect(marks.frames, [25, 50]);
      expect(marks.shapes, [
        (KeyShape.hourglass, KeyShape.square),
        (KeyShape.square, KeyShape.diamond),
      ]);
    });
  });

  /// **Animation ▸ Reveal properties with keyframes / with animation / all
  /// modified properties**. Three rules over one fold-out, each a
  /// superset of the one before it: the diamonds, then the rows that move
  /// without diamonds, then everything a fresh layer would not carry.
  group('The three Reveal rules widen one at a time', () {
    const centre = 960.0, middle = 540.0;
    BridgeScalar st(double v) => BridgeScalar.static_(v);

    BridgeTransform fresh({
      BridgeScalar? opacity,
      BridgeScalar? rotation,
      BridgeScalar? scale,
    }) =>
        BridgeTransform(
          orient: BridgeOrient.off,
          anchorX: st(0),
          anchorY: st(0),
          positionX: st(centre),
          positionY: st(middle),
          positionZ: st(0),
          scaleX: scale ?? st(100),
          scaleY: scale ?? st(100),
          rotation: rotation ?? st(0),
          rotationX: st(0),
          rotationY: st(0),
          opacity: opacity ?? st(100),
        );

    const oneKey = BridgeScalar.keyframed([
      BridgeKeyframe(
        time: BridgeRational(num: 0, den: 1),
        value: 0,
        interpIn: BridgeSideInterp.linear(),
        interpOut: BridgeSideInterp.linear(),
      ),
    ]);

    FoldTransformRow row(String label, BridgeTransformProp prop,
            BridgeTransform transform) =>
        FoldTransformRow(
            TransformGroup(label, [TransformAxis(prop)]), transform,
            depth: 2);

    // Position, untouched: the one row that is neither animated nor changed,
    // and the one that needs the comp's size to know it.
    final still_ = row('Position', BridgeTransformProp.positionX, fresh());
    final keyed_ =
        row('Opacity', BridgeTransformProp.opacity, fresh(opacity: oneKey));
    final expressed = row('Rotation', BridgeTransformProp.rotation,
        fresh(rotation: const BridgeScalar.expression(
            'time * 10', BridgeExpressionLanguage.rhai)));
    final changed = row('Scale', BridgeTransformProp.scaleX, fresh(scale: st(50)));

    const layerId = 'layer-a';
    final fxId = UuidValue.fromString(const Uuid().v4());
    final fxHeading = FoldGroupRow(
        path: '$layerId/effects/$fxId', label: 'Glow', open: true, depth: 2);
    const param = BridgeParamInfo(
        id: 'intensity',
        label: 'Intensity',
        kind: BridgeParamKind.float(
            default_: 1, sliderMin: 0, sliderMax: 10),
        unit: BridgeUnit.raw,
        derived: false);
    final info = BridgeEffectInstanceInfo(
      transformCrop: false,
        id: fxId,
        name: 'lumit.glow',
        enabled: true,
        audio: false,
        values: const [],
        linkedPairs: const [],
        derivedParams: const [],
        hiddenRows: const [],
        disabledRows: const [],
        hideDisabledRows: false,
        rowOptions: const [],
        rowLabels: const []);
    final driven = FoldEffectParamRow(
        info, param, const BridgeEffectValue.float(BridgeScalar.static_(1)),
        depth: 3,
        driven: (
          driver: 'Wobble',
          type: BridgePortType.number,
          noStream: false,
          reacts: false,
          adds: false
        ));

    // A mask's values: its Opacity at the 100 every mask is drawn with,
    // which is no change, and its Feather typed to 12, which is.
    final mask = BridgeMask(
        id: fxId,
        name: 'Mask 1',
        vertices: const [],
        closed: true,
        inverted: false,
        opacity: st(100),
        mode: BridgeMaskMode.add,
        feather: st(12),
        vertexFeather: const [],
        expansion: st(0),
        pathKeys: const []);
    final maskOpacity = FoldMaskValueRow(mask, MaskValue.opacity, depth: 3);
    final maskFeather = FoldMaskValueRow(mask, MaskValue.feather, depth: 3);

    final rows = [
      still_,
      keyed_,
      expressed,
      changed,
      fxHeading,
      driven,
      maskOpacity,
      maskFeather,
    ];

    List<LayerFoldRow> kept(RevealFilter filter) => revealFoldRows(rows, filter,
        compWidth: 1920, compHeight: 1080);

    test('with animation adds the expression and the wire', () {
      expect(kept(RevealFilter.animated), [keyed_, expressed, fxHeading, driven],
          reason: 'the heading leads down to the driven parameter');
    });

    test('all modified adds the value somebody typed', () {
      expect(kept(RevealFilter.modified),
          [keyed_, expressed, changed, fxHeading, driven, maskFeather]);
    });
  });
}
