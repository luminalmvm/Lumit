import 'dart:ui' show Offset, Rect, Size;

import 'package:lumit_flutter/main.dart' show LumitUiState;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:uuid/uuid.dart';

import '../state/comp_time.dart' show sampledScalar, timeOfFrame;
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'layer_fold_frb.dart' show ShapeValue, shapeScalarOf, shapeWithScalar;
import 'shape_entries.dart';
import 'viewer_gizmo.dart' show LayerBox;
import 'viewer_overlays.dart' show ViewerOverlayPainter;
import 'viewer_snap.dart';

typedef RampPoint = ({UuidValue item, ShapeValue x, ShapeValue y});

const _along = 3;

List<(BridgeShapeItem, RampPoint, RampPoint)> pickedRamps(
    List<BridgeShapeEntry> contents, String layer, List<String> picks) {
  final fills = <String>{}, strokes = <String>{};
  for (final path in picks) {
    if (path.split('/') case [final owner, 'contents', final item, final row]
        when owner == layer) {
      if (row.startsWith('stroke')) strokes.add(item);
      if (row.startsWith('gradient') || row == ShapeValue.fillColour.name) {
        fills.add(item);
      }
    }
  }
  if (fills.isEmpty && strokes.isEmpty) return const [];
  final out = <(BridgeShapeItem, RampPoint, RampPoint)>[];
  int? shut;
  for (final entry in contents) {
    if (shut != null && entry.depth > shut) continue;
    shut = null;
    switch (entry.kind) {
      case BridgeShapeEntryKind_Group(:final field0) when field0.hidden:
        shut = entry.depth;
      case BridgeShapeEntryKind_Item(field0: final item)
          when !item.hidden && item.combine == 0:
        final id = item.id;
        if (fills.contains('$id') &&
            item.fill != null &&
            !item.fillHidden &&
            item.gradient != 0) {
          out.add((
            item,
            (
              item: id,
              x: ShapeValue.gradientStartX,
              y: ShapeValue.gradientStartY
            ),
            (item: id, x: ShapeValue.gradientEndX, y: ShapeValue.gradientEndY),
          ));
        }
        final outline = item.strokeGradient?.kind ?? 0;
        if (strokes.contains('$id') &&
            item.stroke != null &&
            !item.strokeHidden &&
            outline != 0 &&
            outline != _along) {
          out.add((
            item,
            (
              item: id,
              x: ShapeValue.strokeGradientStartX,
              y: ShapeValue.strokeGradientStartY
            ),
            (
              item: id,
              x: ShapeValue.strokeGradientEndX,
              y: ShapeValue.strokeGradientEndY
            ),
          ));
        }
      default:
    }
  }
  return out;
}

double rampValueAt(BridgeScalar scalar, LayerReference layer,
        CompositionReference comp, int frame) =>
    scalar is BridgeScalar_Static
        ? scalar.field0
        : sampledScalar(scalar, timeOfFrame(comp, frame), on: layer);

void writeRampPoint(LayerReference layer, RampPoint point, Offset to,
    CompositionReference comp, int frame) {
  BridgeShapeItem held(BridgeShapeItem item, ShapeValue value, double v) =>
      shapeWithScalar(item, value,
          scalarWithValueAt(shapeScalarOf(item, value), v, comp, frame));
  layer.setShapeContents(
    contents: layer.getShapeContents().withItem(
        point.item, (item) => held(held(item, point.x, to.dx), point.y, to.dy)),
    at: null,
  );
}

({Offset delta, double? x, double? y}) snapRampPoint({
  required LumitUiState ui,
  required List<LayerBox> boxes,
  required Rect picture,
  required Size compSize,
  required Offset at,
  required Offset delta,
  required bool locked,
  Offset? other,
}) {
  final tools = ui.tools;
  final still = [
    if (tools.snapToLayers)
      for (final box in boxes)
        if (!box.marker && box.shown)
          if (box.corners case final c when c.every((p) => p.isFinite))
            c.fold(c.first & Size.zero,
                (r, p) => r.expandToInclude(p & Size.zero)),
    if (other != null) other & Size.zero,
  ];
  List<double> targets(bool vertical) => viewerSnapTargets(
        guides: ui.visibleGuides,
        vertical: vertical,
        picture: picture,
        compSize: compSize,
        grid: tools.snapToGrid,
        divisions: ViewerOverlayPainter.divisions,
        boxes: still,
      );
  return snapViewerDrag(
    box: Rect.zero,
    points: [at],
    delta: delta,
    verticals: locked && delta.dx == 0 ? const [] : targets(true),
    horizontals: locked && delta.dy == 0 ? const [] : targets(false),
  );
}
