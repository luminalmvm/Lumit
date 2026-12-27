import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart' show LumitUiState;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:uuid/uuid.dart';

import '../state/comp_time.dart' show sampledScalar, timeOfFrame;
import '../theme/theme.dart' show documentColour;
import '../widgets/screen_dropper.dart' show paintLitLine;
import 'gradient_ramp.dart';
import 'gradient_stops_popover.dart' show paintRampRing;
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'layer_fold_frb.dart' show ShapeValue, shapeScalarOf, shapeWithScalar;
import 'shape_entries.dart';
import 'viewer_gizmo.dart' show LayerBox;
import 'viewer_layer_map.dart' show ViewerLayerMap;
import 'viewer_overlays.dart' show ViewerOverlayPainter;
import 'viewer_snap.dart';

typedef RampPoint = ({UuidValue item, ShapeValue x, ShapeValue y});

const _along = 3;
const _angle = 4;

typedef PickedRamp = ({
  BridgeShapeItem item,
  RampPoint start,
  RampPoint end,
  bool outline,
  bool stops,
});

List<PickedRamp> pickedRamps(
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
  final out = <PickedRamp>[];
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
            item: item,
            start: (
              item: id,
              x: ShapeValue.gradientStartX,
              y: ShapeValue.gradientStartY
            ),
            end: (
              item: id,
              x: ShapeValue.gradientEndX,
              y: ShapeValue.gradientEndY
            ),
            outline: false,
            stops: item.gradient != _angle,
          ));
        }
        final outline = item.strokeGradient?.kind ?? 0;
        if (strokes.contains('$id') &&
            item.stroke != null &&
            !item.strokeHidden &&
            outline != 0 &&
            outline != _along) {
          out.add((
            item: item,
            start: (
              item: id,
              x: ShapeValue.strokeGradientStartX,
              y: ShapeValue.strokeGradientStartY
            ),
            end: (
              item: id,
              x: ShapeValue.strokeGradientEndX,
              y: ShapeValue.strokeGradientEndY
            ),
            outline: true,
            stops: outline != _angle,
          ));
        }
      default:
    }
  }
  return out;
}

class RampLine {
  final String id;
  final LayerReference layer;
  final UuidValue item;
  final bool outline;
  final bool locked;
  final GradientRamp ramp;
  final int? lit;
  final ViewerLayerMap map;
  final Offset from, to;

  const RampLine({
    required this.id,
    required this.layer,
    required this.item,
    required this.outline,
    required this.locked,
    required this.ramp,
    required this.lit,
    required this.map,
    required this.from,
    required this.to,
  });

  Offset at(double place) {
    final p = Offset.lerp(from, to, place / 100)!;
    return map.toScreen(p.dx, p.dy);
  }

  double? placeOf(Offset screen) {
    final run = to - from;
    if (run.distanceSquared < 1e-6 || map.depthAt(screen) == null) return null;
    final p = map.layerOf(screen) - from;
    return (p.dx * run.dx + p.dy * run.dy) / run.distanceSquared * 100;
  }

  Offset get _way {
    final run = at(100) - at(0);
    return run.distance < 1 ? const Offset(1, 0) : run / run.distance;
  }

  Rect cup({required bool end}) => Rect.fromCircle(
      center: at(end ? 100 : 0) + _way * (end ? 8 : -8), radius: 17);

  Rect ring(int stop) => Rect.fromCircle(
      center: at(ramp.stops[stop].place), radius: 11);
}

class RampLinesPainter extends CustomPainter {
  final List<RampLine> lines;
  final List<(bool, bool)> held;

  const RampLinesPainter(this.lines, this.held);

  @override
  void paint(Canvas canvas, Size size) {
    final white = documentColour(0xff, 0xff, 0xff, 0xff);
    final black = documentColour(0, 0, 0, 0xff);
    for (final (i, line) in lines.indexed) {
      final from = line.at(0), to = line.at(100);
      paintLitLine(canvas, from, to);
      final way = line._way;
      for (final (end, out, lit) in [
        (from, -way, held[i].$1),
        (to, way, held[i].$2),
      ]) {
        canvas.drawCircle(end, 3.5, Paint()..color = black);
        canvas.drawCircle(end, 2.5, Paint()..color = white);
        final cup = Rect.fromCircle(center: end, radius: 15);
        for (final (colour, width) in [
          (black, lit ? 5.5 : 4.5),
          (white, lit ? 3.5 : 2.5),
        ]) {
          canvas.drawArc(
              cup,
              math.atan2(out.dy, out.dx) - 1,
              2,
              false,
              Paint()
                ..color = colour
                ..style = PaintingStyle.stroke
                ..strokeCap = StrokeCap.round
                ..strokeWidth = width);
        }
      }
      final stops = line.ramp.stops, lit = line.lit;
      for (final k in [
        for (var k = 0; k < stops.length; k++)
          if (k != lit) k,
        if (lit != null) lit,
      ]) {
        paintRampRing(canvas, line.at(stops[k].place), stops[k].solid,
            lit: k == lit);
      }
    }
  }

  @override
  bool shouldRepaint(RampLinesPainter old) => true;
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
