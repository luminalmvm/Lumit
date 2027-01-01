
import 'dart:math' as math;
import 'dart:ui' show ImageFilter;

import 'package:flutter/material.dart';

import '../../theme/brand.dart';
import '../../theme/materials.dart';
import '../../theme/style_sheet.dart';
import '../../theme/theme.dart';
import 'base.dart';
import 'motion.dart';

class DoneMark extends StatefulWidget {
  final bool done;
  final bool arrives;
  final bool plain;
  final double size;

  const DoneMark({
    super.key,
    this.done = true,
    this.arrives = false,
    this.plain = false,
    this.size = 12,
  });

  @override
  State<DoneMark> createState() => _DoneMarkState();
}

class _DoneMarkState extends State<DoneMark> with TickerProviderStateMixin {
  AnimationController? _turn;
  AnimationController? _land;
  bool _met = false;

  void _play() {
    final motion = ThemeScope.of(context).motion;
    if (motion.check.isStill) return;
    (_land ??= AnimationController(vsync: this))
      ..duration = motion.pop.duration + motion.check.duration
      ..forward(from: 0);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_met) return;
    _met = true;
    if (widget.done && widget.arrives) _play();
  }

  @override
  void didUpdateWidget(DoneMark old) {
    super.didUpdateWidget(old);
    if (widget.done && !old.done) _play();
  }

  @override
  void dispose() {
    _turn?.dispose();
    _land?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final motion = scope.motion;
    if (widget.done || !loops(context)) {
      _turn?.stop();
    } else {
      final turn = _turn ??= AnimationController(vsync: this);
      if (!turn.isAnimating) {
        turn
          ..duration = motion.loop.duration * 0.5
          ..repeat();
      }
    }
    final pop = motion.pop.duration.inMicroseconds;
    final all = pop + motion.check.duration.inMicroseconds;
    return SizedBox.square(
      dimension: widget.size,
      child: RepaintBoundary(
        child: CustomPaint(
          painter: _DonePainter(
            done: widget.done,
            turn: _turn,
            land: _land,
            popShare: all == 0 ? 0 : pop / all,
            popCurve: motion.pop.curve,
            popScale: motion.popScale,
            checkCurve: motion.check.curve,
            disc: widget.plain ? null : t.success,
            tick: widget.plain ? t.success : t.m.panel,
            track: t.m.inkAt(0.16),
            arc: t.textMuted,
          ),
        ),
      ),
    );
  }
}

class _DonePainter extends CustomPainter {
  final bool done;
  final Animation<double>? turn;
  final Animation<double>? land;
  final double popShare;
  final Curve popCurve;
  final double popScale;
  final Curve checkCurve;
  final Color? disc;
  final Color tick;
  final Color track;
  final Color arc;

  _DonePainter({
    required this.done,
    required this.turn,
    required this.land,
    required this.popShare,
    required this.popCurve,
    required this.popScale,
    required this.checkCurve,
    required this.disc,
    required this.tick,
    required this.track,
    required this.arc,
  }) : super(repaint: Listenable.merge([turn, land]));

  @override
  void paint(Canvas canvas, Size size) {
    final centre = size.center(Offset.zero);
    final r = size.shortestSide / 2;
    if (!done) {
      final pen = Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.5
        ..strokeCap = StrokeCap.round;
      final ring = Rect.fromCircle(center: centre, radius: r - 0.75);
      canvas.drawOval(ring, pen..color = track);
      canvas.drawArc(
          ring,
          -math.pi / 2 + (turn?.value ?? 0) * math.pi * 2,
          math.pi * 0.6,
          false,
          pen..color = arc);
      return;
    }
    final p = land?.value ?? 1;
    final popped = popShare <= 0 ? 1.0 : (p / popShare).clamp(0.0, 1.0);
    final grown = popScale + (1 - popScale) * popCurve.transform(popped);
    final disc = this.disc;
    if (disc != null) {
      canvas.drawCircle(
          centre,
          r * grown,
          Paint()
            ..color = disc.withValues(
                alpha: disc.a * Curves.easeOut.transform(popped)));
    }
    final from = disc == null ? 0.0 : popShare * 0.6;
    final drawn = from >= 1
        ? 1.0
        : checkCurve.transform(((p - from) / (1 - from)).clamp(0.0, 1.0));
    CheckPainter(tick, drawn: drawn, weight: math.max(1.5, size.width / 8))
        .paint(canvas, size);
  }

  @override
  bool shouldRepaint(_DonePainter old) =>
      old.done != done ||
      old.turn != turn ||
      old.land != land ||
      old.disc != disc ||
      old.tick != tick ||
      old.track != track ||
      old.arc != arc;
}

class HouseProgressBar extends StatelessWidget {
  final double fraction;
  final double height;

  /// Whether the fill runs to each new reading instead of jumping to it. Off
  /// for a bar that something else is already moving every frame, the
  /// indeterminate sweep, which would only be smeared by a second easing.
  final bool eased;

  /// Whether the job is Lumit Pro's, whose fill is the brand's light and ends
  /// in a bright tip.
  final bool pro;

  final bool sheen;

  final Color? colour;

  const HouseProgressBar({
    super.key,
    required this.fraction,
    this.height = 4,
    this.eased = true,
    this.pro = false,
    this.sheen = true,
    this.colour,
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
      decoration: BoxDecoration(
          color: colour == null ? t.hairline : t.m.inkAt(0.1),
          borderRadius: radius),
      // A job reports its progress in steps, and a bar that jumped from one
      // to the next read as a stutter in the job. The fill runs to each new
      // reading instead (docs/15 §8). It is paint inside a fixed track, so
      // nothing around the bar is laid out again.
      child: TweenAnimationBuilder<double>(
        tween: Tween<double>(end: fraction.clamp(0.0, 1.0)),
        duration: eased ? scope.motion.mark.duration : Duration.zero,
        curve: Curves.easeOut,
        builder: (context, shown, child) => pro
            ? CustomPaint(
                painter: _ProFill(shown.clamp(0.0, 1.0),
                    dark: t.mode == ThemeMode2.dark,
                    flip: Directionality.of(context) == TextDirection.rtl),
                child: const SizedBox.expand(),
              )
            : FractionallySizedBox(
          alignment: AlignmentDirectional.centerStart,
          widthFactor: shown.clamp(0.0, 1.0),
          child: child,
        ),
        child: Container(
          clipBehavior: Clip.antiAlias,
          decoration: BoxDecoration(
              color: colour ?? t.m.inkAt(0.55), borderRadius: radius),
          child: sheen && eased && fraction > 0 && fraction < 1
              ? _Sheen(colour: t.m.inkAt(0.3))
              : null,
        ),
      ),
    );
  }
}

class _ProFill extends CustomPainter {
  final double fraction;
  final bool dark, flip;
  const _ProFill(this.fraction, {required this.dark, required this.flip});

  @override
  void paint(Canvas canvas, Size size) {
    if (fraction <= 0) return;
    if (flip) {
      canvas
        ..translate(size.width, 0)
        ..scale(-1, 1);
    }
    final box = Rect.fromLTWH(
        0, 0, math.max(size.height, size.width * fraction), size.height);
    final shape = RRect.fromRectAndRadius(box, Radius.circular(size.height / 2));
    final inks = dark
        ? const [brandKeyBlue, brandKeyJade, brandKeyBlueLight]
        : const [brandKeyJade, brandKeyBlueLight, brandKeyBlue];
    if (dark && fraction < 1 && !StyleSheet.solid) {
      canvas.drawCircle(
          box.centerRight,
          size.height / 2 + 2,
          Paint()
            ..color = brandKeyBlueLight.withValues(alpha: 0.7)
            ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 4));
    }
    canvas.drawRRect(
        shape,
        Paint()
          ..shader = LinearGradient(colors: inks, stops: const [0, 0.45, 1])
              .createShader(box));
    if (fraction >= 1) return;
    final tip = dark ? brandWordmarkPaper : brandKeyBlue;
    final head = Rect.fromLTRB(
        math.max(0, box.right - 26), box.top, box.right, box.bottom);
    canvas.drawRRect(
        shape,
        Paint()
          ..shader = LinearGradient(colors: [tip.withValues(alpha: 0), tip])
              .createShader(head));
  }

  @override
  bool shouldRepaint(_ProFill old) =>
      old.fraction != fraction || old.dark != dark || old.flip != flip;
}

class _Sheen extends StatefulWidget {
  final Color colour;
  const _Sheen({required this.colour});

  @override
  State<_Sheen> createState() => _SheenState();
}

class _SheenState extends State<_Sheen> with SingleTickerProviderStateMixin {
  AnimationController? _run;

  @override
  void dispose() {
    _run?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final spec = ThemeScope.of(context).motion.loop;
    if (!loops(context)) {
      _run?.stop();
      return const SizedBox.expand();
    }
    final run = _run ??= AnimationController(vsync: this);
    if (!run.isAnimating) {
      run
        ..duration = spec.duration
        ..repeat();
    }
    return RepaintBoundary(
      child: CustomPaint(
        size: Size.infinite,
        painter: _SheenPainter(run, widget.colour),
      ),
    );
  }
}

class _SheenPainter extends CustomPainter {
  final Animation<double> run;
  final Color colour;
  _SheenPainter(this.run, this.colour) : super(repaint: run);

  @override
  void paint(Canvas canvas, Size size) {
    final band = math.max(24.0, size.width * 0.35);
    final at = -band + (size.width + band * 2) * run.value;
    final box = Rect.fromLTWH(at, 0, band, size.height);
    canvas.drawRect(
      box,
      Paint()
        ..shader = LinearGradient(colors: [
          colour.withValues(alpha: 0),
          colour,
          colour.withValues(alpha: 0),
        ]).createShader(box),
    );
  }

  @override
  bool shouldRepaint(_SheenPainter old) => old.colour != colour;
}

/// The live readout a gesture carries with it: a small raised pill of 9px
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
