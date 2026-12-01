
import 'dart:ui' show ImageFilter;

import 'package:flutter/material.dart';

import '../../theme/materials.dart';
import '../../theme/theme.dart';
import 'base.dart';
import 'motion.dart';

class HouseProgressBar extends StatelessWidget {
  final double fraction;
  final double height;

  /// Whether the fill runs to each new reading instead of jumping to it. Off
  /// for a bar that something else is already moving every frame, the
  /// indeterminate sweep, which would only be smeared by a second easing.
  final bool eased;

  /// What the fill is drawn in when it is not the accent: the sweep, for a
  /// job that is Lumit Pro's.
  final Gradient? fill;

  const HouseProgressBar({
    super.key,
    required this.fraction,
    this.height = 4,
    this.eased = true,
    this.fill,
  });

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final radius = BorderRadius.circular(height / 2);
    return Container(
      height: height,
      // The hairline, not a surface: the light schemes draw surface3 in the
      // panel's own white, and the track vanished with it.
      decoration: BoxDecoration(color: t.hairline, borderRadius: radius),
      // A job reports its progress in steps, and a bar that jumped from one
      // to the next read as a stutter in the job. The fill runs to each new
      // reading instead (docs/15 §8). It is paint inside a fixed track, so
      // nothing around the bar is laid out again.
      child: TweenAnimationBuilder<double>(
        tween: Tween<double>(end: fraction.clamp(0.0, 1.0)),
        duration: eased ? scope.motion.mark.duration : Duration.zero,
        curve: Curves.easeOut,
        builder: (context, shown, child) => FractionallySizedBox(
          alignment: AlignmentDirectional.centerStart,
          widthFactor: shown.clamp(0.0, 1.0),
          child: child,
        ),
        child: Container(
          decoration: BoxDecoration(
              color: fill == null ? t.accent : null,
              gradient: fill,
              borderRadius: radius),
        ),
      ),
    );
  }
}

/// The live readout a gesture carries with it: a small `surface4` pill of 9px
/// mono, the floor every word is set at, drawn beside the thing being moved and gone the moment it is let go
/// (docs/impl/timeline-interaction.md P1, §4.2/§6.2).
///
/// In plain terms: while you drag a keyframe, a tiny label rides next to the
/// pointer saying what frame and value it has reached, so you do not have to
/// look away at a readout somewhere else. It never appears at rest.
///
/// The same shape as the key block's badge — one pill, one size, wherever the
/// Timeline says a number under the hand.
///
/// A pill answers the pointer only when given [onTap]: the graph's selected-key
/// readout opens that key's ease fields from it. Every other pill rides under
/// a gesture and lets the pointer through, as it always has.
class HintPill extends StatelessWidget {
  final String text;

  /// Called with the tap's window position, so what opens can sit beside it.
  final void Function(Offset globalPosition)? onTap;

  const HintPill({super.key, required this.text, this.onTap});

  @override
  Widget build(BuildContext context) {
    final tap = onTap;
    if (tap == null) return IgnorePointer(child: face(context, text));
    return HoverMark(
      swells: true,
      builder: (context, lit) => GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTapUp: (d) => tap(d.globalPosition),
        child: face(context, text, lit: lit),
      ),
    );
  }

  /// The pill itself, [lit] by as much as the pointer is on one that can be
  /// pressed: a brighter fill inside an edge. [radius] is the shape's action
  /// corner unless a drawing states its own.
  static Widget face(BuildContext context, String text,
      {double lit = 0, double? radius}) {
    final t = ThemeScope.of(context).theme;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 1),
      decoration: t.m.raisedBox(context,
          {if (lit > 0.5) WidgetState.hovered},
          radius: radius ?? t.m.rSm),
      child: Text(
        text,
        style:
            t.mono.copyWith(fontSize: t.caption.fontSize, color: t.textPrimary),
      ),
    );
  }
}

class GlassChip extends StatelessWidget {
  final Widget child;
  final EdgeInsetsGeometry padding;
  final BoxConstraints? constraints;
  final Color? ring;

  const GlassChip({
    super.key,
    required this.child,
    this.padding = const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
    this.constraints,
    this.ring,
  });

  @override
  Widget build(BuildContext context) {
    final m = ThemeScope.of(context).theme.m;
    final radius = BorderRadius.circular(m.rSm);
    final box = Container(
      constraints: constraints,
      padding: padding,
      decoration: BoxDecoration(color: m.glass, borderRadius: radius),
      foregroundDecoration: BoxDecoration(
        borderRadius: radius,
        border: Border.all(color: ring ?? m.line, width: m.edge),
      ),
      child: child,
    );
    if (!m.glassy) return box;
    return ClipRRect(
      borderRadius: radius,
      child: BackdropFilter(
        filter: ImageFilter.blur(
            sigmaX: Materials.glassBlur, sigmaY: Materials.glassBlur),
        child: box,
      ),
    );
  }
}

class HouseBadge extends StatelessWidget {
  final String label;
  final Color? hue;
  final bool dot;

  const HouseBadge({super.key, required this.label, this.hue, this.dot = true});

  static const double height = 15;
  static const double _pad = 6;
  static const double _dot = 4;

  static TextStyle _style(LumitTheme t, Color colour) => t.body.copyWith(
      fontSize: 9.5, fontWeight: FontWeight.w500, height: 1, color: colour);

  static double widthOf(LumitTheme t, String label, TextScaler scale,
      {bool dot = true}) {
    final line = TextPainter(
      text: TextSpan(text: label, style: _style(t, t.textSecondary)),
      textDirection: TextDirection.ltr,
      textScaler: scale,
      maxLines: 1,
    )..layout();
    final width = line.width;
    line.dispose();
    return width + 2 * _pad + (dot ? _dot + 4 : 0);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ink = hue ?? t.textSecondary;
    return Container(
      height: height,
      padding: const EdgeInsets.symmetric(horizontal: _pad),
      decoration: t.m.badgeBox(context, hue: hue),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (dot) ...[
            Container(
              width: _dot,
              height: _dot,
              decoration: BoxDecoration(color: ink, shape: BoxShape.circle),
            ),
            const SizedBox(width: 4),
          ],
          Text(label, maxLines: 1, style: _style(t, ink)),
        ],
      ),
    );
  }
}
