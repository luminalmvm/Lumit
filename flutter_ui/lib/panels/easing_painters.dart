import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../src/rust/api/effect/dynamic_side.dart';
import '../theme/theme.dart';
import 'dynamic_ease.dart';
import 'easing_curve.dart';

Color handleColour(LumitTheme theme, int handle) =>
    theme.curve[handle - 1];

const double easingRailWidth = 22;

Rect dynamicHandleBounds(Rect box) => Rect.fromLTRB(box.left,
    box.top - box.height * easingHandleReach,
    box.right, box.bottom + box.height * easingHandleReach);

Offset? dynamicHandle(DynamicEasingCurve curve, Rect box, int handle) {
  final bounds = dynamicHandleBounds(box);
  if (handle == 1) {
    final x = curve.side.horizontal;
    return x == null ? null : Offset(bounds.left + x * bounds.width, bounds.bottom + easingRailWidth / 2);
  }
  return Offset(bounds.left - easingRailWidth / 2, bounds.bottom - curve.side.vertical * bounds.height);
}

({double low, double high}) _travelRange(EasingCurve curve) {
  if (curve is! DynamicEasingCurve) {
    return (
      low: math.min(0.0, math.min(curve.y1, curve.y2)),
      high: math.max(1.0, math.max(curve.y1, curve.y2)),
    );
  }
  final side = curve.side;
  final a = math.max(1.0, side.amplitude);
  final both = side.direction == BridgeEaseDirection.inOut;
  final (before, after) = switch (side.kind) {
    BridgeDynamicKind.bounce => (0.0, 0.0),
    BridgeDynamicKind.back => both ? (2.0, 2.0) : (0.0, 2.5),
    BridgeDynamicKind.elastic => both
        ? (a / 2, a / 2)
        : (math.max(0.0, a - 1), a),
  };
  return side.direction == BridgeEaseDirection.in_
      ? (low: -after, high: 1 + before)
      : (low: -before, high: 1 + after);
}

Rect _keyframeBox(EasingCurve curve, Rect bounds) {
  final range = _travelRange(curve);
  final low = math.min(-easingHandleReach, range.low);
  final high = math.max(1 + easingHandleReach, range.high);
  final height = bounds.height / (high - low);
  return Rect.fromLTWH(bounds.left, bounds.top + (high - 1) * height,
      bounds.width, height);
}

extension on Rect {
  Offset point(double x, double y) => Offset(left + x * width, bottom - y * height);
}

int _curveSteps(EasingCurve curve, int steps) {
  if (curve is! DynamicEasingCurve ||
      curve.side.kind != BridgeDynamicKind.elastic) {
    return steps;
  }
  return math.max(steps, (16 / curve.side.period.clamp(0.02, 2.0)).ceil());
}

Path _curvePath(EasingCurve curve, Rect box, int steps) {
  final path = Path()..moveTo(box.left, box.bottom);
  for (var i = 1; i <= steps; i++) {
    final u = i / steps;
    final p = box.point(curve.xAt(u), curve.yAt(u));
    path.lineTo(p.dx, p.dy);
  }
  return path;
}

class EasingBoxPainter extends CustomPainter {
  final EasingCurve curve;
  final Rect box;
  final LumitTheme theme;

  final int? lit;

  final double? playhead;

  const EasingBoxPainter({
    required this.curve,
    required this.box,
    required this.theme,
    required this.lit,
    required this.playhead,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final t = theme;
    final bounds = dynamicHandleBounds(box);
    final plot = curve is DynamicEasingCurve ? _keyframeBox(curve, bounds) : box;
    void vertical(double x, Paint ink) => canvas.drawLine(
        Offset(x, bounds.top), Offset(x, bounds.bottom), ink);

    canvas.drawRRect(
      RRect.fromRectAndRadius(
          Offset.zero & size, Radius.circular(t.tokens.rSm)),
      Paint()..color = t.surface0,
    );

    final faint = Paint()
      ..color = t.hairline.withValues(alpha: t.hairline.a * 0.5)
      ..strokeWidth = 1;
    for (final q in const [0.25, 0.5, 0.75]) {
      vertical(plot.point(q, 0).dx, faint);
    }
    final interval = switch (plot.height) {
      >= 60 => 0.25,
      >= 30 => 0.5,
      >= 15 => 1.0,
      _ => (15 / plot.height).ceilToDouble(),
    };
    final first = ((plot.bottom - bounds.bottom) / plot.height / interval).ceil();
    final last = ((plot.bottom - bounds.top) / plot.height / interval).floor();
    for (var i = first; i <= last; i++) {
      final v = i * interval;
      if (v != 0 && v != 1) canvas.drawLine(plot.point(0, v), plot.point(1, v), faint);
    }
    final line = Paint()
      ..color = t.hairline
      ..strokeWidth = 1;
    canvas.drawLine(plot.bottomLeft, plot.bottomRight, line);
    canvas.drawLine(plot.topLeft, plot.topRight, line);
    vertical(plot.left, line);
    vertical(plot.right, line);

    final handles = curve is! DynamicEasingCurve;
    if (handles) _dashed(canvas, plot.bottomLeft, plot.topRight, line);
    final steps = _curveSteps(curve, handles ? 64 : box.width.ceil());
    _speed(canvas, steps, plot, bounds);

    final p1 = plot.point(curve.x1, curve.y1);
    final p2 = plot.point(curve.x2, curve.y2);
    final stem = Paint()
      ..color = t.textMuted
      ..strokeWidth = 1;
    if (handles) {
      canvas.drawLine(plot.bottomLeft, p1, stem);
      canvas.drawLine(plot.topRight, p2, stem);
    }

    canvas.drawPath(
      _curvePath(curve, plot, steps),
      Paint()
        ..color = t.curve.first
        ..strokeWidth = 2
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round,
    );

    final time = playhead;
    if (time != null) {
      vertical(plot.point(time, 0).dx, faint);
      canvas.drawCircle(plot.point(time, curve.valueAt(time)), 3.5,
          Paint()..color = t.textPrimary);
    }

    final end = Paint()..color = t.textSecondary;
    for (final p in [plot.bottomLeft, plot.topRight]) {
      canvas.drawPath(
          Path()
            ..moveTo(p.dx, p.dy - 4)
            ..lineTo(p.dx + 4, p.dy)
            ..lineTo(p.dx, p.dy + 4)
            ..lineTo(p.dx - 4, p.dy)
            ..close(),
          end);
    }

    if (curve case final DynamicEasingCurve shape) {
      for (final handle in [1, 2]) {
        final knob = dynamicHandle(shape, box, handle);
        if (knob != null) _rail(canvas, knob, handle);
      }
    } else {
      for (final (handle, p) in [(1, p1), (2, p2)]) {
        final r = lit == handle ? 6.0 : 4.5;
        canvas.drawCircle(p, r + 1.5, Paint()..color = t.surface0);
        canvas.drawCircle(p, r, Paint()..color = t.textPrimary);
      }
    }
  }

  void _rail(Canvas canvas, Offset knob, int handle) {
    final bounds = dynamicHandleBounds(box);
    final horizontal = handle == 1;
    final ink = handleColour(theme, handle);
    final active = lit == handle;
    final paint = Paint()
      ..color = theme.hairline
      ..strokeCap = StrokeCap.round;
    canvas.drawLine(
      horizontal ? Offset(bounds.left, knob.dy) : Offset(knob.dx, bounds.top),
      horizontal ? Offset(bounds.right, knob.dy) : Offset(knob.dx, bounds.bottom),
      paint,
    );
    if (active) {
      _dashed(canvas, knob, horizontal ? Offset(knob.dx, bounds.top) : Offset(bounds.right, knob.dy),
          paint..color = ink.withValues(alpha: 0.6));
    }
    final length = active ? 18.0 : 14.0;
    final thickness = active ? 6.0 : 4.0;
    final grip = Rect.fromCenter(center: knob,
        width: horizontal ? length : thickness, height: horizontal ? thickness : length);
    canvas.drawRRect(RRect.fromRectAndRadius(grip, Radius.circular(thickness / 2)),
        paint..color = ink);
  }

  Offset _speedAt(double u) {
    final a = math.max(0.0, u - 1e-4), b = math.min(1.0, u + 1e-4);
    return Offset(curve.xAt(u),
        (curve.yAt(b) - curve.yAt(a)) / (curve.xAt(b) - curve.xAt(a)));
  }

  void _speed(Canvas canvas, int steps, Rect plot, Rect bounds) {
    final below = (bounds.bottom - plot.bottom) / plot.height;
    final above = curve is DynamicEasingCurve
        ? (plot.bottom - bounds.top) / plot.height
        : 1.0;
    final speeds = [for (var i = 0; i <= steps; i++) _speedAt(i / steps)];
    final top = speeds
        .fold(2.0,
            (m, s) => math.max(m, math.max(s.dy / above, -s.dy / below)))
        .clamp(2.0, curve is DynamicEasingCurve ? double.infinity : 16.0);
    final points = [
      for (final s in speeds)
        plot.point(s.dx, (s.dy / top).clamp(-below, above))
    ];
    final outline = Path()..addPolygon(points, false);
    final area = Path()..addPolygon([plot.bottomLeft, ...points, plot.bottomRight], true);
    final colour = theme.curve[1];
    final dynamicCurve = curve is DynamicEasingCurve;
    canvas.drawPath(area, Paint()..color = colour.withValues(alpha: dynamicCurve ? 0.08 : 0.16));
    canvas.drawPath(
      outline,
      Paint()
        ..color = colour.withValues(alpha: dynamicCurve ? 0.36 : 0.65)
        ..strokeWidth = 1
        ..style = PaintingStyle.stroke,
    );
  }

  static void _dashed(Canvas canvas, Offset a, Offset b, Paint paint) {
    final d = b - a;
    final n = (d.distance / 6).floor();
    for (var i = 0; i < n; i += 2) {
      canvas.drawLine(a + d * (i / n), a + d * ((i + 1) / n), paint);
    }
  }

  @override
  bool shouldRepaint(EasingBoxPainter old) =>
      old.curve != curve ||
      old.box != box ||
      old.theme != theme ||
      old.lit != lit ||
      old.playhead != playhead;
}

const int _spacingSteps = 20;

class EasingPreviewPainter extends CustomPainter {
  final EasingCurve curve;
  final Rect box;
  final LumitTheme theme;
  final double time;

  const EasingPreviewPainter({
    required this.curve,
    required this.box,
    required this.theme,
    required this.time,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final y = size.height / 2;
    final range = _travelRange(curve);
    final unit = box.width / (range.high - range.low);
    double at(double v) => box.left + (v - range.low) * unit;
    final line = Paint()
      ..color = theme.hairline
      ..strokeWidth = 1;
    canvas.drawLine(Offset(box.left, y), Offset(box.right, y), line);
    if (range.low < 0 || range.high > 1) {
      canvas.drawLine(Offset(at(0), y), Offset(at(1), y),
          line..color = theme.hairlineStrong);
    }
    final tick = Paint()
      ..color = theme.textMuted
      ..strokeWidth = 1;
    for (var i = 0; i <= _spacingSteps; i++) {
      final x = at(curve.valueAt(i / _spacingSteps));
      canvas.drawLine(Offset(x, y - 4), Offset(x, y + 4), tick);
    }
    if (time > 0 && time < 1) {
      canvas.drawCircle(
          Offset(at(time), y), 3, Paint()..color = theme.textDisabled);
    }
    final x = at(curve.valueAt(time));
    canvas.drawCircle(Offset(x, y), 4.5, Paint()..color = theme.textPrimary);
  }

  @override
  bool shouldRepaint(EasingPreviewPainter old) =>
      old.curve != curve ||
      old.box != box ||
      old.theme != theme ||
      old.time != time;
}

class EasingTilePainter extends CustomPainter {
  final EasingCurve curve;
  final LumitTheme theme;
  final bool current;

  const EasingTilePainter({
    required this.curve,
    required this.theme,
    required this.current,
  });

  @override
  void paint(Canvas canvas, Size size) {
    // A graph's proportions however wide the tile grows: a stretched curve
    // reads flatter than the shape it is.
    final dynamicCurve = curve is DynamicEasingCurve;
    final h = size.height * 0.6;
    final w = (size.width * 0.76).clamp(0.0, h * 2.2).toDouble();
    final box = Rect.fromCenter(
      center: size.center(Offset.zero),
      width: w,
      height: dynamicCurve ? size.height - 2 : h,
    );
    final steps = _curveSteps(curve, dynamicCurve ? w.ceil().clamp(32, 400) : 32);

    final plot = dynamicCurve ? _keyframeBox(curve, box) : box;
    canvas.drawLine(
      plot.bottomLeft,
      plot.topRight,
      Paint()
        ..color = theme.hairline
        ..strokeWidth = 1,
    );
    canvas.drawPath(
      _curvePath(curve, plot, steps),
      Paint()
        ..color = current ? theme.textPrimary : theme.curve.first
        ..strokeWidth = 1.5
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round,
    );
  }

  @override
  bool shouldRepaint(EasingTilePainter old) =>
      old.curve != curve || old.theme != theme || old.current != current;
}
