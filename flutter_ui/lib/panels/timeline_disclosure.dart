import 'dart:math' show pi;

import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/twirl_sweep.dart';

void paintTimelineChevron(
    Canvas canvas, Offset centre, bool open, Color colour, {double? progress}) {
  canvas.save();
  canvas.translate(centre.dx, centre.dy);
  canvas.rotate((progress ?? (open ? 1 : 0)) * pi / 2);
  canvas.drawPath(
    Path()
      ..moveTo(-1.5, -3)
      ..lineTo(1.5, 0)
      ..lineTo(-1.5, 3),
    Paint()
      ..color = colour
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round,
  );
  canvas.restore();
}

class _Chevron extends CustomPainter {
  final bool open;
  final Color colour;

  const _Chevron(this.open, this.colour);

  @override
  void paint(Canvas canvas, Size size) =>
      paintTimelineChevron(canvas, size.center(Offset.zero), open, colour);

  @override
  bool shouldRepaint(_Chevron oldDelegate) =>
      oldDelegate.open != open || oldDelegate.colour != colour;
}

Widget timelineLayerTwirl(
  LumitTheme theme,
  String id,
  bool open,
  VoidCallback onToggle, {
  String? tooltip,
  String? label,
  double? height,
}) {
  final message =
      tooltip ?? (open ? l10n.tipHideProperties : l10n.tipProperties);
  return LumitTooltip(
    message: message,
    child: Semantics(
      button: true,
      expanded: open,
      label: message,
      child: TwirlSweep(
        open: open,
        onToggle: onToggle,
        child: GestureDetector(
        key: ValueKey<String>('tl-twirl-$id'),
        behavior: HitTestBehavior.opaque,
        onTap: onToggle,
        child: HoverMark(snaps: true, builder: (context, hover) {
          final foreground = open
              ? theme.m.ink
              : Color.lerp(theme.textSecondary, theme.textPrimary, hover)!;
          return SizedBox(
            height: height ?? theme.density.laneRow,
            child: Align(
              alignment: Alignment.centerLeft,
              widthFactor: 1,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(theme.m.markRadius),
                  color: theme.m.inkAt(hover * 0.08),
                ),
                child: Row(mainAxisSize: MainAxisSize.min, children: [
                  SizedBox.square(
                    dimension: timelineDisclosureSize,
                    child: TwirlTurn(
                        open: open,
                        child:
                            CustomPaint(painter: _Chevron(open, foreground))),
                  ),
                  if (label != null)
                    Padding(
                      padding: const EdgeInsets.only(right: 6),
                      child: Text(label,
                          style: theme.small.copyWith(
                              color: open ? theme.textPrimary : foreground)),
                    ),
                ]),
              ),
            ),
          );
        }),
        ),
      ),
    ),
  );
}

const double timelineDisclosureSize = 16;
