import 'dart:math' as math;
import 'dart:ui' show Offset, Rect;

double _cross(Offset a, Offset b) => a.dx * b.dy - a.dy * b.dx;

List<Offset> cornersOf(Rect box) =>
    [box.topLeft, box.topRight, box.bottomRight, box.bottomLeft];

List<Offset> withCorner(List<Offset> quad, int corner, Offset to, double gap) {
  final next = quad[(corner + 1) % 4];
  final facing = quad[(corner + 2) % 4];
  final last = quad[(corner + 3) % 4];
  final way = _cross(facing - next, last - facing).sign;
  final sides = [
    (next, facing - next),
    (last, last - facing),
    (last, last - next),
  ];
  double room(Offset at, (Offset, Offset) side) =>
      way * _cross(side.$2, at - side.$1) / math.max(side.$2.distance, 1e-9);
  var at = to;
  for (var pass = 0; pass < 24; pass++) {
    for (final side in sides) {
      final short = gap - room(at, side);
      if (short <= 0) continue;
      final along = side.$2 / math.max(side.$2.distance, 1e-9);
      at += Offset(-along.dy, along.dx) * (way * short);
    }
  }
  if (sides.any((side) => room(at, side) < gap / 2)) at = quad[corner];
  return [for (var i = 0; i < 4; i++) i == corner ? at : quad[i]];
}

Offset Function(double u, double v) across(List<Offset> quad) {
  final [a, b, c, d] = quad;
  final (right, down) = (b - c, d - c);
  final bent = a - b + c - d;
  final all = _cross(right, down);
  final g = _cross(bent, down) / all;
  final h = _cross(right, bent) / all;
  return (u, v) =>
      (a + (b - a + b * g) * u + (d - a + d * h) * v) / (1 + g * u + h * v);
}
