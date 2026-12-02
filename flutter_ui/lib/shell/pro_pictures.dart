import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../theme/brand.dart';
import '../theme/style_sheet.dart';
import '../theme/theme.dart';
import '../widgets/controls/base.dart' show ThemeScope;
import '../widgets/wave.dart';
import 'pro_window.dart' show ProFeature;

const Size _stage = Size(160, 84);

class ProPicture extends StatelessWidget {
  final ProFeature feature;
  final Animation<double> loop, arrive;

  const ProPicture(this.feature,
      {super.key, required this.loop, required this.arrive});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ratio = MediaQuery.devicePixelRatioOf(context);
    return RepaintBoundary(
      child: Builder(
        builder: (context) => CustomPaint(
          painter: _PicturePainter(feature, t, loop, arrive, StyleSheet.solid,
              ratio, () {
            final box = context.findRenderObject();
            return box is RenderBox && box.attached
                ? box.getTransformTo(null)
                : Matrix4.identity();
          }),
          child: const SizedBox.expand(),
        ),
      ),
    );
  }
}

class _PicturePainter extends CustomPainter {
  final ProFeature feature;
  final LumitTheme t;
  final Animation<double> loop, arrive;
  final bool solid;
  final double ratio;
  final Matrix4 Function() placed;
  double _scale = 1, _top = 0;

  _PicturePainter(this.feature, this.t, this.loop, this.arrive, this.solid,
      this.ratio, this.placed)
      : super(repaint: Listenable.merge([loop, arrive]));

  Color get _ink => t.textPrimary;
  Color _inkAt(double a) => t.textPrimary.withValues(alpha: a);

  Paint _stroke(Color colour, [double width = 1.2]) => Paint()
    ..style = PaintingStyle.stroke
    ..strokeWidth = width
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round
    ..color = colour;

  Paint _sweep(Rect over, {double width = 1.4, double alpha = 1}) => Paint()
    ..style = PaintingStyle.stroke
    ..strokeWidth = width
    ..strokeCap = StrokeCap.round
    ..shader = ui.Gradient.linear(over.topLeft, over.bottomRight, [
      for (final stop in brandProSweep) stop.withValues(alpha: alpha),
    ]);

  Paint _sweepFill(Rect over, [double alpha = 1]) => Paint()
    ..shader = ui.Gradient.linear(over.topLeft, over.bottomRight, [
      for (final stop in brandProSweep) stop.withValues(alpha: alpha),
    ]);

  void _halo(Canvas canvas, Offset at, double radius, double alpha) {
    if (solid || alpha <= 0) return;
    canvas.drawCircle(
        at,
        radius,
        Paint()
          ..shader = ui.Gradient.radial(at, radius, [
            brandProSweep.first.withValues(alpha: alpha),
            brandProSweep.last.withValues(alpha: 0),
          ]));
  }

  void _computer(Canvas canvas, Rect screen, double lit, {bool lap = false}) {
    final edge = _stroke(Color.lerp(_inkAt(0.28), _inkAt(0.85), lit)!);
    canvas.drawRRect(RRect.fromRectAndRadius(screen, const Radius.circular(3)),
        Paint()..color = _inkAt(0.03 + 0.05 * lit));
    canvas.drawRRect(
        RRect.fromRectAndRadius(screen, const Radius.circular(3)), edge);
    if (lap) {
      canvas.drawLine(screen.bottomLeft + const Offset(-5, 4),
          screen.bottomRight + const Offset(5, 4), edge);
    } else {
      canvas.drawLine(
          screen.bottomCenter, screen.bottomCenter + const Offset(0, 4), edge);
      canvas.drawLine(screen.bottomCenter + const Offset(-6, 4.5),
          screen.bottomCenter + const Offset(6, 4.5), edge);
    }
  }

  static double _ease(double v) =>
      Curves.easeOutCubic.transform(v.clamp(0.0, 1.0));
  static double _span(double v, double a, double b) =>
      ((v - a) / (b - a)).clamp(0.0, 1.0);
  static double _wave(double v) => 0.5 - 0.5 * math.cos(v * math.pi * 2);

  @override
  void paint(Canvas canvas, Size size) {
    final scale =
        math.min(size.width / _stage.width, size.height / _stage.height);
    _scale = scale;
    _top = (size.height - _stage.height * scale) / 2;
    canvas
      ..save()
      ..translate((size.width - _stage.width * scale) / 2, _top)
      ..scale(scale);
    switch (feature) {
      case ProFeature.relay:
        _relay(canvas);
      case ProFeature.online:
        _online(canvas);
      case ProFeature.previews:
        _previews(canvas);
      case ProFeature.phone:
        _phone(canvas);
      default:
        break;
    }
    canvas.restore();
  }

  void _relay(Canvas canvas) {
    final v = (loop.value / 6) % 1, a = arrive.value;
    const hub = Offset(80, 42);
    const guests = [
      Rect.fromLTWH(14, 13.5, 28, 19),
      Rect.fromLTWH(14, 51.5, 28, 19),
      Rect.fromLTWH(118, 32.5, 28, 19),
    ];
    final over = Offset.zero & _stage;
    final place = placed();
    final sy = place.entry(1, 1), ty = place.entry(1, 3);
    final k = _scale * sy * ratio;
    final lineWidth = math.max(1.0, (1.4 * k).roundToDouble());
    final atRow = (ty + (_top + hub.dy * _scale) * sy) * ratio;
    final row = lineWidth.toInt().isOdd
        ? atRow.floorToDouble() + 0.5
        : atRow.roundToDouble();
    final level = ((row / ratio - ty) / sy - _top) / _scale;
    for (final (i, guest) in guests.indexed) {
      final joined = _ease(_span(a, 0.15 + 0.22 * i, 0.5 + 0.22 * i));
      final flat = guest.center.dx > hub.dx;
      final from = Offset(
          flat ? guest.left - 3 : guest.right + 3,
          flat ? level : guest.center.dy);
      final to = flat ? Offset(hub.dx, level) : hub;
      final end = Offset.lerp(from, to, joined)!;
      final path = Path()
        ..moveTo(from.dx, from.dy)
        ..lineTo(end.dx, end.dy);
      final width = flat ? lineWidth / k : null;
      canvas.drawPath(path, _stroke(_inkAt(0.16), width ?? 1.2));
      if (joined > 0) {
        canvas.drawPath(
            path, _sweep(over, width: width ?? 1.4, alpha: 0.75 * joined));
      }
      _computer(canvas, guest, joined);
      if (joined >= 1) {
        final along = (v * 2 + i / 3) % 1;
        final out = i.isEven;
        final at = Offset.lerp(from, to, out ? along : 1 - along)!;
        final fade = math.sin(along * math.pi);
        _halo(canvas, at, 6, 0.5 * fade);
        canvas.drawCircle(at, 1.7, _sweepFill(over, fade));
      }
    }
    final on = _ease(_span(a, 0, 0.3));
    _halo(canvas, hub, 20 + 3 * _wave(v), 0.28 * on);
    canvas.drawCircle(hub, 9, Paint()..color = t.m.overlay);
    canvas.drawCircle(hub, 9, _sweep(Rect.fromCircle(center: hub, radius: 9)));
    canvas.drawCircle(hub, 2.6 + 0.7 * _wave(v * 2),
        _sweepFill(Rect.fromCircle(center: hub, radius: 4)));
  }

  void _online(Canvas canvas) {
    final v = (loop.value / 6) % 1, a = _ease(arrive.value);
    final asleep = _span(_wave(v), 0.25, 0.75);
    const lap = Rect.fromLTWH(16, 28, 34, 23);
    _computer(canvas, lap, 1 - 0.85 * asleep, lap: true);
    final moon = Path()
      ..addOval(Rect.fromCircle(center: lap.center, radius: 5.5));
    final bite = Path()
      ..addOval(Rect.fromCircle(
          center: lap.center + const Offset(3, -2.4), radius: 4.8));
    canvas.drawPath(Path.combine(PathOperation.difference, moon, bite),
        Paint()..color = _inkAt(0.55 * asleep));

    const card = Rect.fromLTWH(74, 12, 72, 60);
    final shape = RRect.fromRectAndRadius(card, const Radius.circular(6));
    _halo(canvas, card.center, 52, 0.16 * a);
    canvas.drawRRect(shape, Paint()..color = t.m.overlay);
    canvas.drawRRect(shape, _sweep(card, alpha: 0.4 + 0.6 * a));
    final edit = _wave((v * 2) % 1);
    const lanes = [(0.0, 0.62), (0.18, 0.5), (0.36, 0.44)];
    for (final (i, (start, length)) in lanes.indexed) {
      final top = card.top + 15 + i * 13.0;
      final left = card.left + 9 + start * 54;
      final width = (length + (i == 1 ? 0.2 * edit : 0)) * 54;
      canvas.drawRRect(
          RRect.fromRectAndRadius(
              Rect.fromLTWH(left, top, width, 7), const Radius.circular(2)),
          Paint()..color = _inkAt(i == 1 ? 0.5 : 0.2));
    }
    final pointer = Offset(
        card.left + 9 + (0.18 + 0.5 + 0.2 * edit) * 54, card.top + 15 + 13 + 5);
    final arrow = Path()
      ..moveTo(pointer.dx, pointer.dy)
      ..lineTo(pointer.dx + 7.5, pointer.dy + 3.4)
      ..lineTo(pointer.dx + 3.6, pointer.dy + 4.4)
      ..lineTo(pointer.dx + 2.4, pointer.dy + 8.2)
      ..close();
    canvas.drawPath(arrow, _sweepFill(arrow.getBounds().inflate(3)));
    final dot = card.topRight + const Offset(-9, 8);
    _halo(canvas, dot, 6 + 2 * _wave(v * 3), 0.5);
    canvas.drawCircle(
        dot, 2, _sweepFill(Rect.fromCircle(center: dot, radius: 3)));
  }

  void _previews(Canvas canvas) {
    final v = (loop.value / 6) % 1, a = arrive.value;
    const frame = Rect.fromLTWH(26, 8, 108, 61);
    final shape = RRect.fromRectAndRadius(frame, const Radius.circular(5));
    canvas.drawRRect(shape, Paint()..color = _inkAt(0.05));
    canvas
      ..save()
      ..clipRRect(shape);
    final hills = Path()
      ..moveTo(frame.left, frame.bottom - 12)
      ..quadraticBezierTo(frame.left + 30, frame.bottom - 34, frame.left + 58,
          frame.bottom - 16)
      ..quadraticBezierTo(
          frame.left + 84, frame.bottom - 2, frame.right, frame.bottom - 26)
      ..lineTo(frame.right, frame.bottom)
      ..lineTo(frame.left, frame.bottom)
      ..close();
    canvas.drawPath(hills, Paint()..color = _inkAt(0.1));
    canvas.drawCircle(
        frame.topLeft + const Offset(24, 18), 7, Paint()..color = _inkAt(0.14));
    canvas.restore();
    canvas.drawRRect(shape, _stroke(_inkAt(0.3)));

    final line = Rect.fromLTWH(frame.left, frame.bottom + 7, frame.width, 2);
    canvas.drawRRect(RRect.fromRectAndRadius(line, const Radius.circular(1)),
        Paint()..color = _inkAt(0.14));
    final head = Offset(line.left + line.width * 0.58, line.center.dy);
    canvas.drawRRect(
        RRect.fromRectAndRadius(
            Rect.fromLTRB(line.left, line.top, head.dx, line.bottom),
            const Radius.circular(1)),
        Paint()..color = _inkAt(0.5));

    final pin = frame.topLeft + const Offset(66, 26);
    final pop = Curves.easeOutBack.transform(_span(a, 0.25, 0.7));
    final ripple = (v * 2) % 1;
    if (pop > 0) {
      canvas.drawCircle(
          pin,
          6 + 12 * ripple,
          _sweep(Rect.fromCircle(center: pin, radius: 18),
              width: 1, alpha: (1 - ripple) * 0.7));
      _halo(canvas, pin, 16, 0.35);
      canvas.drawCircle(
          pin, 6 * pop, _sweepFill(Rect.fromCircle(center: pin, radius: 6)));
      canvas.drawCircle(pin, 2 * pop, Paint()..color = t.m.overlay);
      canvas.drawCircle(
          head, 3 * pop, _sweepFill(Rect.fromCircle(center: head, radius: 3)));
    }
    final said = _ease(_span(a, 0.55, 1)) * (1 - 0.0 * v);
    if (said > 0) {
      final bubble = Rect.fromLTWH(pin.dx + 9, pin.dy - 4, 44 * said, 22);
      final box = RRect.fromRectAndRadius(bubble, const Radius.circular(5));
      canvas.drawRRect(box, Paint()..color = t.m.overlay);
      canvas.drawRRect(box, _stroke(_inkAt(0.3), 1));
      final typed = _span(_wave(v), 0.1, 0.7);
      for (final (i, length) in const [30.0, 20.0].indexed) {
        final width =
            math.min(bubble.width - 12, length * (i == 0 ? 1 : typed));
        if (width <= 0) continue;
        canvas.drawRRect(
            RRect.fromRectAndRadius(
                Rect.fromLTWH(
                    bubble.left + 6, bubble.top + 6 + i * 7.0, width, 2.6),
                const Radius.circular(1.3)),
            Paint()..color = _inkAt(i == 0 ? 0.6 : 0.32));
      }
    }
  }

  void _phone(Canvas canvas) {
    final v = (loop.value / 6) % 1, a = _ease(arrive.value);
    final filled = Curves.easeInOut.transform(_span(v, 0.04, 0.66));
    final done = _span(v, 0.68, 0.76);
    final leave = 1 - _span(v, 0.94, 1);
    const screen = Rect.fromLTWH(20, 20, 56, 37);
    _computer(canvas, screen, 0.8);
    final bar = Rect.fromLTWH(screen.left + 8, screen.center.dy - 2, 40, 4);
    canvas.drawRRect(RRect.fromRectAndRadius(bar, const Radius.circular(2)),
        Paint()..color = _inkAt(0.16));
    canvas.drawRRect(
        RRect.fromRectAndRadius(
            Rect.fromLTWH(bar.left, bar.top, bar.width * filled * leave, 4),
            const Radius.circular(2)),
        Paint()..color = _inkAt(0.7));

    const phone = Rect.fromLTWH(104, 7, 36, 70);
    final body = RRect.fromRectAndRadius(phone, const Radius.circular(7));
    _halo(canvas, phone.center, 40, 0.14 * a);
    canvas.drawRRect(body, Paint()..color = t.m.overlay);
    canvas.drawRRect(body, _stroke(_inkAt(0.75), 1.3));
    canvas.drawLine(phone.topCenter + const Offset(-5, 5),
        phone.topCenter + const Offset(5, 5), _stroke(_inkAt(0.35), 1.6));

    for (var i = 0; i < 3; i++) {
      final along = (v * 3 + i / 3) % 1;
      final at = Offset.lerp(screen.centerRight + const Offset(8, 0),
          phone.centerLeft + const Offset(-5, 0), along)!;
      canvas.drawCircle(
          at,
          1.3,
          _sweepFill(Rect.fromCircle(center: at, radius: 3),
              math.sin(along * math.pi) * (1 - done)));
    }

    final centre = phone.center + const Offset(0, -3);
    final ring = Rect.fromCircle(center: centre, radius: 10);
    canvas.drawCircle(centre, 10, _stroke(_inkAt(0.16), 2.4));
    final sweep = filled * leave;
    if (sweep > 0) {
      canvas.drawArc(ring, -math.pi / 2, math.pi * 2 * sweep, false,
          _sweep(ring, width: 2.4));
    }
    if (done > 0) {
      final tick = Path()
        ..moveTo(centre.dx - 4.2, centre.dy + 0.2)
        ..lineTo(centre.dx - 1.2, centre.dy + 3.2)
        ..lineTo(centre.dx + 4.4, centre.dy - 3);
      final metric = tick.computeMetrics().first;
      canvas.drawPath(metric.extractPath(0, metric.length * done * leave),
          _stroke(_ink.withValues(alpha: leave), 1.8));
    }
    for (final (i, width) in const [18.0, 12.0].indexed) {
      canvas.drawRRect(
          RRect.fromRectAndRadius(
              Rect.fromCenter(
                  center: centre + Offset(0, 19 + i * 6.0),
                  width: width,
                  height: 2.4),
              const Radius.circular(1.2)),
          Paint()..color = _inkAt(i == 0 ? 0.4 : 0.2));
    }
  }

  @override
  bool shouldRepaint(_PicturePainter old) =>
      old.feature != feature ||
      old.t != t ||
      old.solid != solid ||
      old.ratio != ratio;
}

class ProBand extends StatefulWidget {
  final Animation<double> run;
  final double strength;
  const ProBand({super.key, required this.run, this.strength = 1});

  @override
  State<ProBand> createState() => _ProBandState();
}

class _ProBandState extends State<ProBand> {
  late final ui.FragmentShader? _shader = Wave.band();

  @override
  void dispose() {
    _shader?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final shader = _shader;
    if (shader == null) return const SizedBox.expand();
    return RepaintBoundary(
      child: CustomPaint(
        painter: BandPainter(
          shader: shader,
          run: widget.run,
          ground: t.m.overlay,
          inks: StyleSheet.solid
              ? [t.accent, t.accent, t.accent]
              : const [brandKeyJade, brandKeyBlueLight, brandKeyBlue],
          strength: widget.strength,
          solid: StyleSheet.solid,
        ),
        child: const SizedBox.expand(),
      ),
    );
  }
}
