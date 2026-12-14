import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../theme/theme.dart';
import 'dynamic_ease.dart';
import 'easing_curve.dart';

Color handleColour(LumitTheme theme, int handle) =>
    theme.curve[(handle == 1 ? 3 : 2) % theme.curve.length];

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

  Offset _at(double x, double y) =>
      Offset(box.left + x * box.width, box.bottom - y * box.height);

  @override
  void paint(Canvas canvas, Size size) {
    final t = theme;
    canvas.drawRRect(
      RRect.fromRectAndRadius(
          Offset.zero & size, Radius.circular(t.tokens.rSm)),
      Paint()..color = t.surface0,
    );

    final faint = Paint()
      ..color = t.hairline.withValues(alpha: t.hairline.a * 0.5)
      ..strokeWidth = 1;
    for (final q in const [0.25, 0.5, 0.75]) {
      canvas.drawLine(
          _at(q, -easingHandleReach), _at(q, 1 + easingHandleReach), faint);
      canvas.drawLine(_at(0, q), _at(1, q), faint);
    }
    final line = Paint()
      ..color = t.hairline
      ..strokeWidth = 1;
    canvas.drawLine(box.bottomLeft, box.bottomRight, line);
    canvas.drawLine(box.topLeft, box.topRight, line);
    canvas.drawLine(
        _at(0, -easingHandleReach), _at(0, 1 + easingHandleReach), line);
    canvas.drawLine(
        _at(1, -easingHandleReach), _at(1, 1 + easingHandleReach), line);

    final handles = curve is! DynamicEasingCurve;
    if (handles) _dashed(canvas, box.bottomLeft, box.topRight, line);
    final steps = handles ? 64 : box.width.ceil();
    _speed(canvas, steps);

    final p1 = _at(curve.x1, curve.y1);
    final p2 = _at(curve.x2, curve.y2);
    final stem = Paint()
      ..color = t.textMuted
      ..strokeWidth = 1;
    if (handles) {
      canvas.drawLine(_at(0, 0), p1, stem);
      canvas.drawLine(_at(1, 1), p2, stem);
    }

    final values = [for (var i = 0; i <= steps; i++) curve.yAt(i / steps)];
    var plot = box;
    if (!handles) {
      final low = math.min(-easingHandleReach, values.reduce(math.min) - 0.06);
      final high = math.max(1 + easingHandleReach, values.reduce(math.max) + 0.06);
      final bounds = dynamicHandleBounds(box);
      final height = bounds.height / (high - low);
      plot = Rect.fromLTWH(box.left, bounds.top + (high - 1) * height, box.width, height);
    }
    Offset point(double x, double y) =>
        Offset(plot.left + x * plot.width, plot.bottom - y * plot.height);
    final path = Path()..moveTo(plot.left, plot.bottom);
    for (var i = 1; i <= steps; i++) {
      final p = point(curve.xAt(i / steps), values[i]);
      path.lineTo(p.dx, p.dy);
    }
    canvas.drawPath(
      path,
      Paint()
        ..color = t.curve.first
        ..strokeWidth = 2
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round,
    );

    final time = playhead;
    if (time != null) {
      canvas.drawLine(_at(time, -easingHandleReach),
          _at(time, 1 + easingHandleReach), faint);
      canvas.drawCircle(
          point(time, curve.valueAt(time)), 3.5, Paint()..color = t.textPrimary);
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

  void _speed(Canvas canvas, int steps) {
    final speeds = [for (var i = 0; i <= steps; i++) _speedAt(i / steps)];
    final top = speeds
        .fold(2.0,
            (m, s) => math.max(m, math.max(s.dy, -s.dy / easingHandleReach)))
        .clamp(2.0, curve is DynamicEasingCurve ? double.infinity : 16.0);
    final points = [
      for (final s in speeds)
        _at(s.dx, (s.dy / top).clamp(-easingHandleReach, 1.0))
    ];
    final outline = Path()..addPolygon(points, false);
    final area = Path()..addPolygon([_at(0, 0), ...points, _at(1, 0)], true);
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
    double at(double v) => box.left + v * box.width;
    final line = Paint()
      ..color = theme.hairline
      ..strokeWidth = 1;
    canvas.drawLine(Offset(at(0), y), Offset(at(1), y), line);
    final tick = Paint()
      ..color = theme.textMuted
      ..strokeWidth = 1;
    for (var i = 0; i <= _spacingSteps; i++) {
      final x = at(curve.valueAt(i / _spacingSteps)).clamp(1.0, size.width - 1);
      canvas.drawLine(Offset(x, y - 4), Offset(x, y + 4), tick);
    }
    if (time > 0 && time < 1) {
      canvas.drawCircle(
          Offset(at(time), y), 3, Paint()..color = theme.textDisabled);
    }
    final x = at(curve.valueAt(time)).clamp(3.0, size.width - 3).toDouble();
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
    final pad = size.height * 0.2;
    final h = size.height - 2 * pad;
    final w = (size.width * 0.76).clamp(0.0, h * 2.2).toDouble();
    final box = Rect.fromLTWH((size.width - w) / 2, pad, w, h);
    final c = curve;
    final steps = c is DynamicEasingCurve ? w.ceil().clamp(32, 400) : 32;
    double yAt(double u) =>
        c is DynamicEasingCurve ? dynamicShape(c.side, u) : c.yAt(u);
    var lo = 0.0, hi = 1.0;
    for (var i = 1; i < steps; i++) {
      final y = yAt(i / steps);
      if (y < lo) lo = y;
      if (y > hi) hi = y;
    }
    Offset at(double x, double y) => Offset(box.left + x * box.width,
        box.bottom - (y - lo) / (hi - lo) * box.height);

    canvas.drawLine(
      at(0, 0),
      at(1, 1),
      Paint()
        ..color = theme.hairline
        ..strokeWidth = 1,
    );
    final path = Path()..moveTo(at(0, 0).dx, at(0, 0).dy);
    for (var i = 1; i <= steps; i++) {
      final u = i / steps;
      final p = at(curve.xAt(u), yAt(u));
      path.lineTo(p.dx, p.dy);
    }
    canvas.drawPath(
      path,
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
