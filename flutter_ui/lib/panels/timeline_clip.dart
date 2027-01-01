import 'package:flutter/widgets.dart';

import '../src/rust/api/layer.dart' show BridgeClip;
import '../theme/materials.dart';
import '../theme/style_sheet.dart' show PartStyle;
import '../widgets/controls.dart' show ThemeScope;

import 'timeline_extras_frb.dart' show clipEdgeHoverLift, clipEdgeWidth;

const clipDetailWidth = clipEdgeWidth * 2;

class ClipEdgeRuns {
  ClipEdgeRuns(this.canvas, this.height, {this.inset = 0});

  final Canvas canvas;
  final double height, inset;
  final _paint = Paint();
  Color? _colour;
  double _left = 0, _right = 0;

  void add(double x, double width, Color colour) {
    if (_colour != colour || x > _right || x < _left) {
      flush();
      _colour = colour;
      _left = x;
      _right = x + width;
    } else if (x + width > _right) {
      _right = x + width;
    }
  }

  void flush() {
    final colour = _colour;
    if (colour == null) return;
    canvas.drawRect(Rect.fromLTRB(_left, inset, _right, height - inset),
        _paint..color = colour);
    _colour = null;
  }
}

class ClipPlacementMotion {
  final Listenable clock;
  final (num, num) Function(BridgeClip) span;
  final int Function() dragShift;

  const ClipPlacementMotion(this.clock, this.span, this.dragShift);

  double offset(BridgeClip clip) => (span(clip).$1 - clip.startFrame).toDouble();
}

const timelineFontFallback = ['Segoe UI Emoji', 'Apple Color Emoji', 'Noto Color Emoji'];

const double clipStripHeight = 14;

double clipKeyHeader(double height, double header) =>
    header > 0 && header < height ? header : (height - 8).clamp(0.0, clipStripHeight);

const double clipNameSize = 10;
const double linkedClipMarkWidth = 14;
const double clipChevronMinWidth = 42;

bool showClipLink(double width, double height) =>
    width >= 104 && height >= linkedClipMarkWidth;

const double clipCutWidth = 1;
Color clipWaveInk(Materials m, Color label) => Color.lerp(label, m.ink, 0.78)!;
Color clipCutInk(Materials m) => m.t.scrim.withValues(alpha: .42);

class TimelineLabels {
  TimelineLabels({this.lines = 1});

  final int lines;
  final _cache = <(String, Color?, bool), TextPainter>{};
  TextStyle? _style;
  TextDirection _direction = TextDirection.ltr;

  void update(TextStyle style, TextDirection direction) {
    if (_style == style && _direction == direction) return;
    clear();
    _style = style;
    _direction = direction;
  }

  TextPainter call(String text, [Color? ink, double? room]) {
    final full = _layout(text, ink, null);
    if (room == null || full.width <= room) return full;
    return _layout(text, ink, room.floor());
  }

  TextPainter _layout(String text, Color? ink, int? width) {
    final key = (text, ink, width != null);
    final painter = _cache.remove(key) ??
        TextPainter(
          text: TextSpan(text: text, style: _style?.copyWith(
              color: ink, fontFamilyFallback: timelineFontFallback)),
          textDirection: _direction,
          maxLines: lines,
          ellipsis: '…',
        );
    if (_cache.length >= 512) _cache.remove(_cache.keys.first)?.dispose();
    painter.layout(maxWidth: width?.toDouble() ?? double.infinity);
    return _cache[key] = painter;
  }

  void clear() {
    for (final painter in _cache.values) {
      painter.dispose();
    }
    _cache.clear();
  }
}

class ClipLook {
  final Materials m;
  final double strength;
  final PartStyle _rest, _on, _quiet;

  final Duration _duration;
  ClipLook(BuildContext context, this.m, {bool sound = false})
      : _duration = ThemeScope.of(context).motion.mark.duration,
        strength = sound ? 0.7 : 1,
        _rest = m.barPart(context),
        _on = m.barPart(context, selected: true),
        _quiet = m.barPart(context, muted: true);

  (Color, bool, Color)? _lastEdge;

  Color edge(Color label, {required bool muted}) {
    final last = _lastEdge;
    if (last != null && last.$1 == label && last.$2 == muted) return last.$3;
    final body = m.barColour(label, muted: muted, strength: strength);
    final colour = Color.alphaBlend(header(label, selected: false, muted: muted),
        Color.alphaBlend(body, m.timeline.ground));
    _lastEdge = (label, muted, colour);
    return colour;
  }

  Color ink(Color label, bool muted) =>
      muted ? m.t.textDisabled : m.barLabel(label);

  Color wave(Color label) => clipWaveInk(m, label);

  late final Color guide = m.inkAt(0.6);

  PartStyle _style(bool selected, bool muted) =>
      muted ? _quiet : (selected ? _on : _rest);

  (Color, bool, bool, BoxDecoration)? _lastFace;

  BoxDecoration decoration(
    Color label, {
    required bool selected,
    required bool muted,
  }) {
    final last = _lastFace;
    if (last != null && last.$1 == label && last.$2 == selected && last.$3 == muted) {
      return last.$4;
    }
    final face = m.barFace(label, _style(selected, muted),
        selected: selected, muted: muted, strength: strength);
    _lastFace = (label, selected, muted, face);
    return face;
  }

  Color header(Color label, {required bool selected, required bool muted}) =>
      m.barStrip(label, selected: selected, muted: muted, strength: strength);

  BarMarksPainter outline(Color label,
          {required bool selected, required bool muted, bool? trimEnd, double? amount}) =>
      BarMarksPainter(
        m,
        label,
        radius: _style(selected, muted).radius,
        selected: selected,
        muted: muted,
        trimEnd: trimEnd,
        amount: amount,
      );

  Widget frame({
    required Key key,
    required Color label,
    required bool selected,
    required bool muted,
    bool? trimEnd,
    required Widget child,
  }) =>
      TweenAnimationBuilder<double>(
        tween: Tween(end: selected ? 1.0 : 0.0),
        duration: _duration,
        curve: Curves.easeOut,
        child: AnimatedContainer(
          duration: _duration,
          decoration: decoration(label, selected: selected, muted: muted),
          clipBehavior: Clip.antiAlias,
          child: child,
        ),
        builder: (_, amount, body) => CustomPaint(
          key: key,
          foregroundPainter: outline(label, selected: selected,
              muted: muted, trimEnd: trimEnd, amount: amount),
          child: body,
        ),
      );

  RRect fill(
    Canvas canvas,
    Rect box,
    Color label, {
    bool selected = false,
    bool muted = false,
    double? amount,
  }) {
    final face = amount == null || amount == 0 || amount == 1
        ? decoration(label, selected: amount == null ? selected : amount == 1, muted: muted)
        : BoxDecoration.lerp(decoration(label, selected: false, muted: muted),
            decoration(label, selected: true, muted: muted), amount)!;
    final corners =
        face.borderRadius?.resolve(TextDirection.ltr) ?? BorderRadius.zero;
    final shape = corners.toRRect(box);
    if (face.color != null && face.border == null && face.gradient == null &&
        face.image == null && face.boxShadow == null &&
        face.backgroundBlendMode == null && face.shape == BoxShape.rectangle) {
      canvas.drawRRect(shape, Paint()..color = face.color!);
    } else {
      final painter = face.createBoxPainter();
      painter.paint(canvas, box.topLeft, ImageConfiguration(size: box.size));
      painter.dispose();
    }
    return shape;
  }

  void marks(
    Canvas canvas,
    Rect box,
    Color label, {
    bool selected = false,
    bool muted = false,
    bool? trimEnd,
    double? amount,
  }) {
    canvas.save();
    canvas.translate(box.left, box.top);
    outline(label, selected: selected, muted: muted, trimEnd: trimEnd, amount: amount)
        .paint(canvas, box.size);
    canvas.restore();
  }

  @override
  bool operator ==(Object other) =>
      other is ClipLook &&
      identical(other.m, m) &&
      other.strength == strength &&
      identical(other._rest, _rest) &&
      identical(other._on, _on) &&
      identical(other._quiet, _quiet);

  @override
  int get hashCode => Object.hash(m, strength);
}

class TrackEdge extends StatelessWidget {
  const TrackEdge({super.key, required this.colour});

  final Color colour;

  @override
  Widget build(BuildContext context) {
    final inset = ThemeScope.of(context).theme.m.timeline.trayInset;
    return Container(
      width: 3,
      margin: EdgeInsets.symmetric(vertical: inset),
      decoration: BoxDecoration(
        color: colour,
        borderRadius: BorderRadius.circular(inset > 0 ? 1.5 : 0),
      ),
    );
  }
}

class BarMarksPainter extends CustomPainter {
  final double radius;
  final Color? edge;
  final double edgeWidth;
  final Color? ring;
  final double ringWidth;
  final double shown;
  final Color? baseRing;
  final double baseWidth;
  final bool? trimEnd;
  final Color? trimColour;

  BarMarksPainter(
    Materials m,
    Color label, {
    double? radius,
    required bool selected,
    required bool muted,
    this.trimEnd,
    double? amount,
  })  : shown = amount ?? (selected ? 1 : 0),
        radius = radius ?? m.timeline.barRadius,
        trimColour = trimEnd == null ? null : Color.lerp(label, m.ink, clipEdgeHoverLift),
        edgeWidth = m.timeline.barEdge,
        edge = m.timeline.barEdge == 0 ? null : label.withValues(alpha: muted ? 0.45 : 0.85),
        baseRing = muted ? m.barRing(selected: false) : null,
        baseWidth = m.edge,
        ringWidth = m.timeline.barRing,
        ring = m.barRing(selected: true);

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) return;
    final shape = RRect.fromRectAndRadius(Offset.zero & size, Radius.circular(radius));
    if (shown < 1) {
      if (edge case final colour?) {
        paintBarEdge(canvas, shape, colour.withValues(alpha: colour.a * (1 - shown)), edgeWidth);
      }
      if (baseRing case final colour?) {
        paintBarRing(canvas, shape, colour.withValues(alpha: colour.a * (1 - shown)), baseWidth);
      }
    }
    if (ring case final colour? when shown > 0) {
      paintBarRing(canvas, shape, colour.withValues(alpha: colour.a * shown), ringWidth);
    }
    if (trimEnd case final trailing?) {
      paintBarEdge(canvas, shape, trimColour!, clipEdgeWidth + 1, trailing: trailing);
    }
  }

  @override
  bool shouldRepaint(BarMarksPainter old) =>
      old.radius != radius ||
      old.edge != edge ||
      old.edgeWidth != edgeWidth ||
      old.baseRing != baseRing || old.baseWidth != baseWidth ||
      old.ring != ring ||
      old.ringWidth != ringWidth ||
      old.shown != shown ||
      old.trimEnd != trimEnd ||
      (trimEnd != null && old.trimColour != trimColour);
}

void paintBarEdge(Canvas canvas, RRect shape, Color colour, double width,
    {bool trailing = false}) {
  if (width <= 0 || shape.isEmpty) return;
  canvas.save();
  canvas.clipRRect(shape);
  canvas.drawRect(
      Rect.fromLTWH(trailing ? shape.right - width : shape.left,
          shape.top, width, shape.height),
      Paint()..color = colour);
  canvas.restore();
}

void paintBarRing(Canvas canvas, RRect shape, Color colour, double width) {
  if (shape.width <= width || shape.height <= width || width <= 0) return;
  canvas.drawRRect(
    shape.deflate(width / 2),
    Paint()
      ..color = colour
      ..style = PaintingStyle.stroke
      ..strokeWidth = width,
  );
}
