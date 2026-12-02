import 'package:flutter/widgets.dart';

import '../theme/materials.dart';
import '../theme/style_sheet.dart' show PartStyle;
import '../widgets/controls.dart' show ThemeScope;
import 'timeline_bar_frb.dart' show BarMarksPainter;

const double clipStripHeight = 14;
const double clipRingWidth = 1.5;

class ClipLook {
  final Materials m;
  final double strength;
  final PartStyle _rest, _on, _quiet;

  ClipLook(BuildContext context, this.m, {this.strength = 1})
      : _rest = m.barPart(context),
        _on = m.barPart(context, selected: true),
        _quiet = m.barPart(context, muted: true);

  void fill(
    Canvas canvas,
    Rect box,
    Color label, {
    bool selected = false,
    bool muted = false,
    bool squareLeft = false,
    bool squareRight = false,
    double strip = 0,
  }) {
    final face = m.barFace(
      label,
      muted
          ? _quiet
          : selected
              ? _on
              : _rest,
      selected: selected,
      muted: muted,
      strength: strength,
    );
    final round = (face.borderRadius as BorderRadius?)?.topLeft ?? Radius.zero;
    final corners = BorderRadius.horizontal(
      left: squareLeft ? Radius.zero : round,
      right: squareRight ? Radius.zero : round,
    );
    final painter = face.copyWith(borderRadius: corners).createBoxPainter();
    painter.paint(canvas, box.topLeft, ImageConfiguration(size: box.size));
    painter.dispose();
    if (strip <= 0) return;
    canvas.save();
    canvas.clipRRect(corners.toRRect(box));
    canvas.drawRect(
      Rect.fromLTWH(box.left, box.top, box.width, strip),
      Paint()
        ..color = m.barStrip(label,
            selected: selected, muted: muted, strength: strength),
    );
    canvas.restore();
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
    clipMarks(m, label,
            selected: selected,
            muted: muted,
            radius: (muted
                    ? _quiet
                    : selected
                        ? _on
                        : _rest)
                .radius,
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

BarMarksPainter clipMarks(
  Materials m,
  Color label, {
  bool selected = false,
  bool muted = false,
  bool squareLeft = false,
  bool squareRight = false,
  double? radius,
}) =>
    BarMarksPainter(
      radius: radius ?? m.timeline.barRadius,
      edgeWidth: squareLeft ? 0 : m.timeline.barEdge,
      edge: selected ? null : label.withValues(alpha: muted ? 0.45 : 0.85),
      ringWidth: selected ? clipRingWidth : m.edge,
      ring: selected || muted ? m.barRing(selected: selected) : null,
      squareLeft: squareLeft,
      squareRight: squareRight,
    );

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
