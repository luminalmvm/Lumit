
import 'package:flutter/material.dart';

import '../../theme/theme.dart' show ShapeTokens;
import '../drag_escape.dart';
import 'base.dart';
import 'motion.dart';
import 'value_arithmetic.dart';

/// A thin themed slider. `commitOnRelease` reproduces the UI-scale rule: the
/// dragged value shows live but `onChanged` fires on release.
class HouseSlider extends StatefulWidget {
  final double value;
  final double min;
  final double max;
  final double? step;
  final int decimals;
  final String? suffix;
  final bool commitOnRelease;

  final double width;

  /// Whether the number is drawn beside the track.
  ///
  /// Off for a slider whose value is already said elsewhere — the Timeline's
  /// zoom says it in a tooltip, and a readout repeating it would cost the
  /// bottom bar room it does not have.
  final bool showValue;
  final ValueChanged<double> onChanged;

  /// Called instead of [onChanged] while the handle is being **dragged**, for
  /// a control whose live value costs something the committed one does not —
  /// the Timeline's zoom applies a drag at once and only flies for a tap.
  /// Unset, a drag reports through [onChanged] as it always did.
  final ValueChanged<double>? onChangeLive;

  /// Fired once when a drag begins, before the first [onChangeLive] — for a
  /// caller that fixes something at the start of the gesture and holds it to
  /// the end (the Timeline's zoom anchors on the playhead *once* per drag).
  /// Omitted by callers with nothing to fix.
  final VoidCallback? onChangeStart;

  final VoidCallback? onChangeEnd;
  final VoidCallback? onChangeCancel;

  final VoidCallback? onCancel;

  const HouseSlider({
    super.key,
    required this.value,
    required this.min,
    required this.max,
    required this.onChanged,
    this.step,
    this.decimals = 2,
    this.suffix,
    this.commitOnRelease = false,
    this.width = 140,
    this.showValue = true,
    this.onChangeLive,
    this.onChangeStart,
    this.onChangeEnd,
    this.onChangeCancel,
    this.onCancel,
  });

  @override
  State<HouseSlider> createState() => _HouseSliderState();
}

class _HouseSliderState extends State<HouseSlider>
    with TickerProviderStateMixin {
  double? _pending;

  late final HoverGlow _glow = HoverGlow(this, () => setState(() {}));

  final DragEscape _escape = DragEscape();

  @override
  void dispose() {
    _escape.dispose();
    _glow.dispose();
    super.dispose();
  }

  void _cancel(double from) {
    _glow.mark(ThemeScope.of(context).motion, held: false);
    setState(() => _pending = null);
    if (widget.onCancel case final cancel?) {
      cancel();
    } else {
      (widget.onChangeLive ?? (widget.commitOnRelease ? null : widget.onChanged))
          ?.call(from);
    }
    widget.onChangeEnd?.call();
  }

  double get _shown => _pending ?? widget.value;

  static const double _knob = HouseSliderPainter.inset;

  double _fromDx(double dx, double width) {
    final frac = ((dx - _knob) / (width - 2 * _knob)).clamp(0.0, 1.0);
    var v = widget.min + frac * (widget.max - widget.min);
    final s = widget.step;
    if (s != null && s > 0) v = (v / s).round() * s;
    return v.clamp(widget.min, widget.max).toDouble();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final motion = scope.motion;
    final width = widget.width;
    final frac =
        ((_shown - widget.min) / (widget.max - widget.min)).clamp(0.0, 1.0);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        MouseRegion(
          cursor: SystemMouseCursors.click,
          onEnter: (_) => _glow.mark(motion, over: true),
          onExit: (_) => _glow.mark(motion, over: false),
          child: GestureDetector(
          supportedDevices: dragDevices,
          behavior: HitTestBehavior.opaque,
          onTapUp: (d) => widget.onChanged(_fromDx(d.localPosition.dx, width)),
          onHorizontalDragStart: (_) {
            _glow.mark(motion, held: true);
            widget.onChangeStart?.call();
            final from = widget.value;
            _escape.begin(() => _cancel(from));
          },
          onHorizontalDragUpdate: (d) {
            if (!_escape.running) return;
            final v = _fromDx(d.localPosition.dx, width);
            if (widget.commitOnRelease) {
              setState(() => _pending = v);
              // Held back from the *document*, not from the picture: a caller
              // with a live channel (an effect parameter's preview render)
              // still sees every tick, and only the release commits. Without
              // this the two options were exclusive, and a slider could either
              // preview or commit once, never both.
              widget.onChangeLive?.call(v);
            } else {
              (widget.onChangeLive ?? widget.onChanged)(v);
            }
          },
          onHorizontalDragEnd: (_) {
            if (!_escape.end()) return;
            _glow.mark(motion, held: false);
            if (_pending != null) {
              widget.onChanged(_pending!);
              setState(() => _pending = null);
            }
            widget.onChangeEnd?.call();
          },
          onHorizontalDragCancel: () {
            _glow.mark(motion, held: false);
            if (_pending != null) setState(() => _pending = null);
            (widget.onChangeCancel ?? widget.onChangeEnd)?.call();
          },
          child: SizedBox(
            width: width,
            height: 16,
            child: CustomPaint(
              painter: HouseSliderPainter.of(
                context,
                lit: _glow.light,
                swell: _glow.swell(motion),
                frac: frac,
              ),
            ),
          ),
          ),
        ),
        if (widget.showValue) ...[
          const SizedBox(width: 8),
          Text(
            '${fixedText(_shown, widget.decimals)}${widget.suffix ?? ''}',
            textDirection: TextDirection.ltr,
            style: t.bodyPrimary,
          ),
        ],
      ],
    );
  }
}

class HouseSliderPainter extends CustomPainter {
  final Color track, fill, knob, ring;
  final List<BoxShadow> shadows;
  final double knobRadius;
  final double corner;
  final double frac;
  final double from;
  final List<Color>? tint;
  const HouseSliderPainter({
    required this.track,
    required this.fill,
    required this.knob,
    required this.ring,
    required this.shadows,
    required this.knobRadius,
    this.corner = ShapeTokens.stadium,
    required this.frac,
    this.from = 0,
    this.tint,
  });

  static const double inset = 5;

  factory HouseSliderPainter.of(
    BuildContext context, {
    required double frac,
    double from = 0,
    double lit = 0,
    double swell = 0,
    bool enabled = true,
    List<Color>? tint,
  }) {
    final m = ThemeScope.of(context).theme.m;
    final dressed = m.part(context, 'slider');
    return HouseSliderPainter(
      track: m.inkAt(enabled ? 0.13 : 0.07),
      fill: enabled ? dressed.colour ?? m.inkAt(0.55) : m.inkAt(0.2),
      knob: enabled
          ? dressed.background ?? m.knob
          : Color.alphaBlend(m.inkAt(0.3), m.panel),
      ring: m.lineStrong.withValues(alpha: m.lineStrong.a * lit),
      shadows: enabled ? m.knobShadow : const [],
      knobRadius: inset + swell,
      corner: dressed.radius ?? ShapeTokens.stadium,
      frac: frac,
      from: from,
      tint: enabled ? tint : null,
    );
  }

  @override
  void paint(Canvas canvas, Size size) {
    final y = size.height / 2;
    final round = Radius.circular(corner);
    final rail = Rect.fromLTWH(0, y - 2, size.width, 4);
    final ground = Paint()..color = track;
    if (tint case final tint?) {
      ground
        ..color = track.withValues(alpha: 1)
        ..shader = LinearGradient(colors: tint).createShader(rail);
    }
    canvas.drawRRect(RRect.fromRectAndRadius(rail, round), ground);
    final run = size.width - 2 * inset;
    final x = inset + run * frac;
    final x0 = from <= 0 ? 0.0 : inset + run * from;
    if ((x - x0).abs() > 0.5) {
      canvas.drawRRect(
        RRect.fromRectAndRadius(
            Rect.fromLTRB(x < x0 ? x : x0, y - 2, x < x0 ? x0 : x, y + 2),
            round),
        Paint()..color = fill,
      );
    }
    final centre = Offset(x, y);
    RRect knobAt(Offset c, double r) =>
        RRect.fromRectAndRadius(Rect.fromCircle(center: c, radius: r), round);
    for (final shadow in shadows) {
      canvas.drawRRect(
          knobAt(centre + shadow.offset, knobRadius + shadow.spreadRadius),
          shadow.toPaint());
    }
    canvas.drawRRect(knobAt(centre, knobRadius), Paint()..color = knob);
    if (ring.a > 0) {
      canvas.drawRRect(
          knobAt(centre, knobRadius + 0.5),
          Paint()
            ..color = ring
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1);
    }
  }

  @override
  bool shouldRepaint(HouseSliderPainter old) =>
      old.frac != frac ||
      old.from != from ||
      old.fill != fill ||
      old.track != track ||
      old.knob != knob ||
      old.ring != ring ||
      old.knobRadius != knobRadius ||
      old.corner != corner ||
      old.tint != tint;
}
