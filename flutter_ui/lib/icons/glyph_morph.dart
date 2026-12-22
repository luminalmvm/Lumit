import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' show lerpDouble;

import 'package:flutter/widgets.dart';

const _root =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="';
final _element = RegExp(r'<(path|rect|circle|ellipse)\b([^>]*?)/?>');
final _attribute = RegExp(r'([a-z-]+)="([^"]*)"');
final _number = RegExp(r'-?(?:\d+\.?\d*|\.\d+)');
final _token = RegExp(r'[MmLlHhVvCcSsQqAaZz]|-?(?:\d+\.?\d*|\.\d+)');

const _arity = {
  'M': 2, 'L': 2, 'H': 1, 'V': 1, 'C': 6, 'S': 4, 'Q': 4, 'A': 7, 'Z': 0,
};

class _Part {
  final String shape;
  final List<double> numbers;
  final double opacity;
  final double fill;
  final bool stroked;
  final List<double>? dash;

  const _Part(this.shape, this.numbers, this.opacity, this.fill, this.stroked,
      this.dash);

  String get kind => '$shape|$stroked|${dash == null}';

  bool same(_Part o) =>
      kind == o.kind &&
      opacity == o.opacity &&
      fill == o.fill &&
      _equal(numbers, o.numbers) &&
      _equal(dash ?? const [], o.dash ?? const []);

  static bool _equal(List<double> a, List<double> b) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }

  static _Part? read(String tag, String attributes) {
    final a = {
      for (final m in _attribute.allMatches(attributes)) m[1]!: m[2]!,
    };
    double at(String name) => double.tryParse(a[name] ?? '') ?? 0;
    final String shape;
    final List<double> numbers;
    switch (tag) {
      case 'rect':
        shape = 'rect';
        numbers = [at('x'), at('y'), at('width'), at('height'), at('rx')];
      case 'circle':
        shape = 'oval';
        numbers = [at('cx'), at('cy'), at('r'), at('r')];
      case 'ellipse':
        shape = 'oval';
        numbers = [at('cx'), at('cy'), at('rx'), at('ry')];
      default:
        final letters = StringBuffer();
        numbers = [];
        var command = '';
        var wanted = 0;
        var held = 0;
        var fresh = false;
        for (final m in _token.allMatches(a['d'] ?? '')) {
          final text = m[0]!;
          final value = double.tryParse(text);
          if (value == null) {
            if (held != 0) return null;
            command = text;
            wanted = _arity[text.toUpperCase()]!;
            letters.write(text);
            fresh = true;
            continue;
          }
          if (wanted == 0) return null;
          if (held == 0 && !fresh) {
            command = switch (command) { 'M' => 'L', 'm' => 'l', _ => command };
            letters.write(command);
          }
          fresh = false;
          if (wanted == 7 && (held == 3 || held == 4)) {
            letters.write(value == 0 ? '0' : '1');
          }
          numbers.add(value);
          held = (held + 1) % wanted;
        }
        if (held != 0) return null;
        shape = letters.toString();
    }
    final dash = a['stroke-dasharray'];
    return _Part(
      shape,
      numbers,
      double.tryParse(a['opacity'] ?? '') ?? 1,
      a['fill'] == 'currentColor' ? 1 : 0,
      a['stroke'] != 'none',
      dash == null
          ? null
          : [for (final m in _number.allMatches(dash)) double.parse(m[0]!)],
    );
  }

  Path path(List<double> n) {
    final path = Path();
    if (shape == 'rect') {
      final r = math.max(0.0, n[4]);
      return path
        ..addRRect(RRect.fromRectAndRadius(
            Rect.fromLTWH(n[0], n[1], n[2], n[3]), Radius.circular(r)));
    }
    if (shape == 'oval') {
      return path
        ..addOval(Rect.fromCenter(
            center: Offset(n[0], n[1]),
            width: 2 * math.max(0.0, n[2]),
            height: 2 * math.max(0.0, n[3])));
    }
    var i = 0;
    var x = 0.0, y = 0.0, startX = 0.0, startY = 0.0;
    var lastX = 0.0, lastY = 0.0;
    var after = '';
    for (var c = 0; c < shape.length; c++) {
      final letter = shape[c];
      if (letter == '0' || letter == '1') continue;
      final upper = letter.toUpperCase();
      final rel = letter != upper;
      final ox = rel ? x : 0.0, oy = rel ? y : 0.0;
      switch (upper) {
        case 'M':
          x = ox + n[i];
          y = oy + n[i + 1];
          i += 2;
          startX = x;
          startY = y;
          path.moveTo(x, y);
        case 'L':
          x = ox + n[i];
          y = oy + n[i + 1];
          i += 2;
          path.lineTo(x, y);
        case 'H':
          x = ox + n[i++];
          path.lineTo(x, y);
        case 'V':
          y = oy + n[i++];
          path.lineTo(x, y);
        case 'C':
          path.cubicTo(ox + n[i], oy + n[i + 1], ox + n[i + 2], oy + n[i + 3],
              ox + n[i + 4], oy + n[i + 5]);
          lastX = ox + n[i + 2];
          lastY = oy + n[i + 3];
          x = ox + n[i + 4];
          y = oy + n[i + 5];
          i += 6;
        case 'S':
          final smooth = after == 'C' || after == 'S';
          final x1 = smooth ? 2 * x - lastX : x;
          final y1 = smooth ? 2 * y - lastY : y;
          path.cubicTo(x1, y1, ox + n[i], oy + n[i + 1], ox + n[i + 2],
              oy + n[i + 3]);
          lastX = ox + n[i];
          lastY = oy + n[i + 1];
          x = ox + n[i + 2];
          y = oy + n[i + 3];
          i += 4;
        case 'Q':
          path.quadraticBezierTo(
              ox + n[i], oy + n[i + 1], ox + n[i + 2], oy + n[i + 3]);
          x = ox + n[i + 2];
          y = oy + n[i + 3];
          i += 4;
        case 'A':
          x = ox + n[i + 5];
          y = oy + n[i + 6];
          path.arcToPoint(
            Offset(x, y),
            radius: Radius.elliptical(n[i].abs(), n[i + 1].abs()),
            rotation: n[i + 2],
            largeArc: n[i + 3] != 0,
            clockwise: n[i + 4] != 0,
          );
          i += 7;
        case 'Z':
          path.close();
          x = startX;
          y = startY;
      }
      after = upper;
    }
    return path;
  }
}

Path _about(Path path, double scale) {
  final c = path.getBounds().center;
  return path.transform(Float64List.fromList([
    scale, 0, 0, 0,
    0, scale, 0, 0,
    0, 0, 1, 0,
    c.dx * (1 - scale), c.dy * (1 - scale), 0, 1,
  ]));
}

class GlyphMorph {
  final double weight;
  final List<_Part> _from;
  final List<_Part> _to;

  const GlyphMorph._(this.weight, this._from, this._to);

  static final Map<String, (double, List<_Part>)?> _read = {};

  static (double, List<_Part>)? _parse(String svg) =>
      _read.putIfAbsent(svg, () {
        if (!svg.startsWith(_root)) return null;
        final weight = double.tryParse(
            svg.substring(_root.length, svg.indexOf('"', _root.length)));
        if (weight == null) return null;
        final parts = <_Part>[];
        for (final m in _element.allMatches(svg)) {
          final part = _Part.read(m[1]!, m[2]!);
          if (part == null) return null;
          parts.add(part);
        }
        return (weight, parts);
      });

  static GlyphMorph? between(String from, String to) {
    final a = _parse(from), b = _parse(to);
    if (a == null || b == null) return null;
    return GlyphMorph._(b.$1, a.$2, b.$2);
  }

  GlyphMorph get back => GlyphMorph._(weight, _to, _from);

  void paint(Canvas canvas, double size, Color colour, double t, Curve curve) {
    final leave = Curves.easeOut.transform((t / 0.5).clamp(0.0, 1.0));
    final arrive = curve.transform(((t - 0.25) / 0.75).clamp(0.0, 1.0));
    final move = curve.transform(t);
    final ink = colour.withValues(alpha: 1);
    canvas.saveLayer(
        Offset.zero & Size.square(size),
        Paint()..color = colour);
    canvas.scale(size / 16);
    for (var i = 0; i < math.max(_from.length, _to.length); i++) {
      final a = i < _from.length ? _from[i] : null;
      final b = i < _to.length ? _to[i] : null;
      if (a != null && b != null && a.kind == b.kind) {
        if (a.same(b)) {
          _draw(canvas, b, b.numbers, ink, b.opacity, b.fill, 1, 1);
          continue;
        }
        _draw(
          canvas,
          b,
          [
            for (var k = 0; k < b.numbers.length; k++)
              lerpDouble(a.numbers[k], b.numbers[k], move)!,
          ],
          ink,
          lerpDouble(a.opacity, b.opacity, move)!.clamp(0.0, 1.0),
          lerpDouble(a.fill, b.fill, move)!.clamp(0.0, 1.0),
          1,
          1,
        );
        continue;
      }
      if (a != null && leave < 1) {
        _draw(canvas, a, a.numbers, ink, a.opacity, a.fill, 1 - leave,
            1 - leave);
      }
      if (b != null && arrive > 0) {
        _draw(canvas, b, b.numbers, ink, b.opacity, b.fill,
            arrive.clamp(0.0, 1.0), arrive);
      }
    }
    canvas.restore();
  }

  void _draw(Canvas canvas, _Part part, List<double> numbers, Color ink,
      double opacity, double fill, double shown, double grown) {
    var path = part.path(numbers);
    final solid = !part.stroked || part.shape == 'oval' && part.fill > 0;
    final faded = !part.stroked && part.opacity < 1;
    if (solid && !faded && grown != 1) path = _about(path, grown);
    final strength = opacity * (solid || part.dash != null ? shown : 1);
    final flood = fill * (solid ? 1 : shown);
    if (flood > 0) {
      canvas.drawPath(
          flood < 1 && !solid ? _about(path, 0.4 + 0.6 * flood) : path,
          Paint()..color = ink.withValues(alpha: strength * flood));
    }
    if (!part.stroked) return;
    if (!solid && shown < 1) {
      final cut = Path();
      for (final m in path.computeMetrics()) {
        cut.addPath(m.extractPath(0, m.length * shown), Offset.zero);
      }
      path = cut;
    }
    if (part.dash case final dash? when dash.isNotEmpty) {
      final cut = Path();
      for (final m in path.computeMetrics()) {
        var at = 0.0;
        var k = 0;
        while (at < m.length) {
          final step = math.max(0.01, dash[k % dash.length]);
          if (k.isEven) cut.addPath(m.extractPath(at, at + step), Offset.zero);
          at += step;
          k++;
        }
      }
      path = cut;
    }
    canvas.drawPath(
      path,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = weight
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round
        ..color = ink.withValues(alpha: strength),
    );
  }
}
