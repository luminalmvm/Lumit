import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../theme/materials.dart';
import '../theme/style_sheet.dart' show PartStyle;
import '../widgets/controls.dart' show ThemeScope;
import 'timeline_bar_frb.dart' show BarMarksPainter;

const double clipStripHeight = 14;
const double clipNameSize = 10;
const double linkedClipMarkWidth = 14;
const double clipChevronMinWidth = 42;

bool showClipLink(double width, double height) =>
    width >= 104 && height >= linkedClipMarkWidth;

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
        radius: _style(selected, muted).radius ?? m.timeline.barRadius,
        edgeWidth: squareLeft ? 0 : m.timeline.barEdge,
        edge: selected ? null : label.withValues(alpha: muted ? 0.45 : 0.85),
        ringWidth: selected ? m.timeline.barRing : m.edge,
        ring: selected || muted ? m.barRing(selected: selected) : null,
        squareLeft: squareLeft,
        squareRight: squareRight,
        seam: squareLeft ? seam : null,
      );

  BorderRadius fill(
    Canvas canvas,
    Rect box,
    Color label, {
    bool selected = false,
    bool muted = false,
    bool squareLeft = false,
    bool squareRight = false,
    double strip = 0,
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
    if (strip <= 0) return corners;
    canvas.save();
    canvas.clipRRect(corners.toRRect(box));
    canvas.drawRect(
      Rect.fromLTWH(box.left, box.top, box.width, strip),
      Paint()..color = header(label, selected: selected, muted: muted),
    );
    canvas.restore();
    return corners;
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
