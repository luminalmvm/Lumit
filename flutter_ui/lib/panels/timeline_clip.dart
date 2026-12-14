import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../theme/materials.dart';
import '../theme/style_sheet.dart' show PartStyle;
import '../widgets/controls.dart' show ThemeScope;

const double clipStripHeight = 14;
const double clipNameSize = 10;
const double linkedClipMarkWidth = 14;
const double clipChevronMinWidth = 42;

bool showClipLink(double width, double height) =>
    width >= 104 && height >= linkedClipMarkWidth;

class TimelineLabels {
  TimelineLabels({this.lines = 1});

  final int lines;
  final _cache = <(String, Color?, int?), TextPainter>{};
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
    final key = (text, ink, width);
    final hit = _cache.remove(key);
    if (_cache.length >= 512) _cache.remove(_cache.keys.first)?.dispose();
    return _cache[key] = hit ??
        (TextPainter(
          text: TextSpan(text: text, style: _style?.copyWith(color: ink)),
          textDirection: _direction,
          maxLines: lines,
          ellipsis: '…',
        )..layout(maxWidth: width?.toDouble() ?? double.infinity));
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

  ClipLook(BuildContext context, this.m, {bool sound = false})
      : strength = sound ? 0.7 : 1,
        _rest = m.barPart(context),
        _on = m.barPart(context, selected: true),
        _quiet = m.barPart(context, muted: true);

  Color ink(Color label, bool muted) =>
      muted ? m.t.textDisabled : m.barLabel(label);

  Color wave(Color label) => Color.lerp(label, m.ink, 0.78)!;

  late final Color guide = m.inkAt(0.6);

  PartStyle _style(bool selected, bool muted) =>
      muted ? _quiet : (selected ? _on : _rest);

  BoxDecoration decoration(
    Color label, {
    required bool selected,
    required bool muted,
    bool squareLeft = false,
    bool squareRight = false,
  }) {
    final face = m.barFace(label, _style(selected, muted),
        selected: selected, muted: muted, strength: strength);
    if (!squareLeft && !squareRight) return face;
    final round = (face.borderRadius as BorderRadius?)?.topLeft ?? Radius.zero;
    return face.copyWith(
      borderRadius: BorderRadius.horizontal(
        left: squareLeft ? Radius.zero : round,
        right: squareRight ? Radius.zero : round,
      ),
    );
  }

  late final Paint seam = Paint()
    ..strokeWidth = 1
    ..shader = ui.Gradient.linear(
      const Offset(0, 2),
      const Offset(0, 6),
      [guide, guide, m.inkAt(0), m.inkAt(0)],
      const [0, .5, .5, 1],
      ui.TileMode.repeated,
    );

  Color header(Color label, {required bool selected, required bool muted}) =>
      m.barStrip(label, selected: selected, muted: muted, strength: strength);

  BarMarksPainter outline(Color label,
          {required bool selected,
          required bool muted,
          bool squareLeft = false,
          bool squareRight = false}) =>
      BarMarksPainter(
        m,
        label,
        radius: _style(selected, muted).radius,
        selected: selected,
        muted: muted,
        squareLeft: squareLeft,
        squareRight: squareRight,
        seam: squareLeft ? seam : null,
      );

  Widget frame({
    required Key key,
    required Color label,
    required bool selected,
    required bool muted,
    required bool squareLeft,
    required bool squareRight,
    required Widget child,
  }) =>
      CustomPaint(
        key: key,
        foregroundPainter: outline(label,
            selected: selected,
            muted: muted,
            squareLeft: squareLeft,
            squareRight: squareRight),
        child: Container(
          decoration: decoration(label,
              selected: selected,
              muted: muted,
              squareLeft: squareLeft,
              squareRight: squareRight),
          clipBehavior: Clip.antiAlias,
          child: child,
        ),
      );

  RRect fill(
    Canvas canvas,
    Rect box,
    Color label, {
    bool selected = false,
    bool muted = false,
    bool squareLeft = false,
    bool squareRight = false,
  }) {
    final face = decoration(label,
        selected: selected,
        muted: muted,
        squareLeft: squareLeft,
        squareRight: squareRight);
    final painter = face.createBoxPainter();
    painter.paint(canvas, box.topLeft, ImageConfiguration(size: box.size));
    painter.dispose();
    final corners =
        face.borderRadius?.resolve(TextDirection.ltr) ?? BorderRadius.zero;
    return corners.toRRect(box);
  }

  void marks(
    Canvas canvas,
    Rect box,
    Color label, {
    bool selected = false,
    bool muted = false,
    bool squareLeft = false,
    bool squareRight = false,
  }) {
    canvas.save();
    canvas.translate(box.left, box.top);
    outline(label,
            selected: selected,
            muted: muted,
            squareLeft: squareLeft,
            squareRight: squareRight)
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
  final bool squareLeft;
  final bool squareRight;
  final Paint? seam;

  BarMarksPainter(
    Materials m,
    Color label, {
    double? radius,
    required bool selected,
    required bool muted,
    this.squareLeft = false,
    this.squareRight = false,
    this.seam,
  })  : radius = radius ?? m.timeline.barRadius,
        edgeWidth = squareLeft ? 0 : m.timeline.barEdge,
        edge = selected || squareLeft || m.timeline.barEdge == 0
            ? null
            : label.withValues(alpha: muted ? 0.45 : 0.85),
        ringWidth = selected ? m.timeline.barRing : m.edge,
        ring = selected || muted ? m.barRing(selected: selected) : null;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || (edge == null && seam == null && ring == null)) return;
    final shape = RRect.fromRectAndCorners(
      Offset.zero & size,
      topLeft: Radius.circular(squareLeft ? 0 : radius),
      bottomLeft: Radius.circular(squareLeft ? 0 : radius),
      topRight: Radius.circular(squareRight ? 0 : radius),
      bottomRight: Radius.circular(squareRight ? 0 : radius),
    );
    if (edge case final colour?) {
      paintBarEdge(canvas, shape, colour, edgeWidth);
    }
    if (seam case final stripe? when size.height > 3) {
      canvas.drawRect(Rect.fromLTRB(0, 2, 1, size.height - 1), stripe);
    }
    if (ring case final colour?) {
      paintBarRing(canvas, shape, colour, ringWidth);
    }
  }

  @override
  bool shouldRepaint(BarMarksPainter old) =>
      old.radius != radius ||
      old.edge != edge ||
      old.edgeWidth != edgeWidth ||
      old.ring != ring ||
      old.ringWidth != ringWidth ||
      old.squareLeft != squareLeft ||
      old.squareRight != squareRight ||
      old.seam != seam;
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
