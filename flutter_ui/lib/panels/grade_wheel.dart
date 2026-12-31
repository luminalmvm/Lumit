// A colour wheel for the Grade panel: a hue disc with a dot on it and a
// master bar under it, over one of Colour balance's three colours.
//
// In plain terms: the three channels of a Lift, Gamma or Gain colour are one
// number for how bright (the master, on the bar) and a direction and distance
// for which way the picture leans (the dot on the disc). Dragging the dot
// toward orange adds red and takes away blue and green by the same amount, so
// the brightness does not move; the bar moves all three together. The two
// readings are exact: the three channel angles sit 120 degrees apart, so the
// lean is a plain linear map of the colour and back.

import '../state/os_keys.dart';
import 'dart:math' as math;

import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter/widgets.dart';

import '../widgets/controls.dart';
import '../theme/theme.dart' show ShapeTokens;
import '../widgets/colour_picker.dart' show hsvToRgb;
import '../widgets/drag_escape.dart';

/// Where red, green and blue point on the disc, in degrees anticlockwise from
/// the right: the vectorscope's red, with the other two spaced evenly so the
/// three cancel and the disc reads as pure colour.
const List<double> _angles = [103, 223, 343];

/// The chroma a colour carries: how far from grey, and which way, as an (x, y)
/// in the plane of the disc with y up. The mean of the three is the master,
/// and this is what is left once it is taken out.
Offset wheelChroma(List<double> rgb) {
  final m = (rgb[0] + rgb[1] + rgb[2]) / 3;
  var x = 0.0, y = 0.0;
  for (var i = 0; i < 3; i++) {
    final a = _angles[i] * math.pi / 180;
    x += (rgb[i] - m) * math.cos(a);
    y += (rgb[i] - m) * math.sin(a);
  }
  return Offset(x * 2 / 3, y * 2 / 3);
}

/// The three channels a master and a chroma make, before the parameter's
/// own range clamps them.
List<double> wheelRgb(double master, Offset chroma) => [
      for (final deg in _angles)
        master +
            chroma.dx * math.cos(deg * math.pi / 180) +
            chroma.dy * math.sin(deg * math.pi / 180),
    ];

double wheelMaster(List<double> rgb) => (rgb[0] + rgb[1] + rgb[2]) / 3;

/// The soft middle: the dot [u] of the way to the rim leans this much of the
/// rim's reach. A quarter as strong as a straight line at the middle, where
/// most leans are made, and still the whole reach at the rim.
double _soft(double u) => u * (0.25 + 0.75 * u);

/// Where the dot sits for a lean [v] of the rim's reach: [_soft] backwards.
double _unsoft(double v) => (math.sqrt(0.0625 + 3 * v) - 0.25) / 1.5;

/// The pixels of drag that cross one radius at full rate, whatever the
/// wheel's size, so a small wheel is no stronger than a large one.
const double _dragRadius = 48;

/// One wheel: the disc, its dot, and the master bar under it.
///
/// A drag on the disc is relative and free in both directions. The dot moves
/// a fifth of the pointer's travel on a wheel 96 across, a twentieth with
/// Shift or Ctrl, and a pixel moves the colour as far at every size. The
/// lean grows gently near the middle and faster towards the rim, so a precise
/// lean is a matter of moving slowly, not of hitting a pixel. A double-click
/// puts the dot back in the middle. The bar works the same way left and right.
class GradeWheel extends StatefulWidget {
  final List<double> rgb;

  /// What the colour is at rest: the master every channel sits at.
  final double neutral;

  /// How much chroma the disc's rim stands for, and the master's run each way.
  final double reach;

  /// The disc's diameter in logical pixels.
  final double size;

  /// Whether the master bar is drawn. A colour whose brightness is kept
  /// whatever its channels do has no master to move.
  final bool bar;
  final bool enabled;

  final bool keyed;

  final VoidCallback onStart;

  final ValueChanged<List<double>> onLive;

  final ValueChanged<List<double>> onCommit;

  /// A gesture that began and wrote nothing.
  final VoidCallback onCancel;

  static const double barHeight = 14;

  const GradeWheel({
    super.key,
    required this.rgb,
    required this.neutral,
    required this.reach,
    required this.size,
    this.bar = true,
    required this.enabled,
    required this.keyed,
    required this.onStart,
    required this.onLive,
    required this.onCommit,
    required this.onCancel,
  });

  @override
  State<GradeWheel> createState() => _GradeWheelState();
}

class _GradeWheelState extends State<GradeWheel> {
  double? _master;
  double _from = 0;
  Offset? _dot;
  bool _onBar = false;

  Offset _at = Offset.zero;

  final DragEscape _escape = DragEscape();

  @override
  void dispose() {
    _escape.dispose();
    super.dispose();
  }

  double get _liveMaster => _master ?? wheelMaster(widget.rgb);
  Offset get _liveDot => _dot ?? _dotFor(wheelChroma(widget.rgb));
  Offset get _liveChroma => _chromaFor(_liveDot);

  /// Not held to the rim: a colour typed past it keeps its lean while the
  /// bar is dragged, and a drag on the disc brings the dot back to the rim.
  Offset _dotFor(Offset chroma) {
    final v = chroma.distance / widget.reach;
    return v < 1e-9 ? Offset.zero : chroma / chroma.distance * _unsoft(v);
  }

  Offset _chromaFor(Offset dot) {
    final u = dot.distance;
    return u < 1e-9 ? Offset.zero : dot / u * _soft(u) * widget.reach;
  }

  /// A fifth of the pointer's speed, a twentieth with Shift or Ctrl: the disc
  /// is a control, not a target.
  double get _rate {
    final keys = HardwareKeyboard.instance;
    return keys.isShiftPressed || ctrlHeld() ? 0.05 : 0.2;
  }

  void _start(bool bar, Offset at) {
    _onBar = bar;
    _at = at;
    _master = _from = wheelMaster(widget.rgb);
    _dot = _dotFor(wheelChroma(widget.rgb));
    widget.onStart();
    _escape.begin(_drop);
  }

  void _move(Offset at) {
    if (!_escape.running) return;
    final delta = at - _at;
    _at = at;
    if (_onBar) {
      final per = widget.reach / _dragRadius;
      _master = (_liveMaster + delta.dx * per * _rate).clamp(
          math.min(_from, widget.neutral - widget.reach),
          math.max(_from, widget.neutral + widget.reach));
    } else {
      var next = _liveDot + Offset(delta.dx, -delta.dy) / _dragRadius * _rate;
      if (next.distance > 1) next = next / next.distance;
      _dot = next;
    }
    setState(() {});
    widget.onLive(wheelRgb(_liveMaster, _liveChroma));
  }

  void _end() {
    if (!_escape.end()) return;
    final rgb = wheelRgb(_liveMaster, _liveChroma);
    setState(() {
      _master = null;
      _dot = null;
    });
    widget.onCommit(rgb);
  }

  /// A recogniser that lost the arena: the other axis, or the panel's
  /// scroll, has the pointer. Nothing is written, so one drag stays one step.
  /// The loser rarely got as far as [_start]; when it did, the gesture it
  /// opened is closed with nothing in it.
  void _drop() {
    setState(() {
      _master = null;
      _dot = null;
    });
    widget.onCancel();
  }

  /// Double-clicks. Already there is nothing to write, so no step is taken
  /// and no effect is added for it.
  void _resetChroma() {
    if (wheelChroma(widget.rgb).distance < 1e-6) return;
    widget.onStart();
    widget.onCommit(wheelRgb(wheelMaster(widget.rgb), Offset.zero));
  }

  void _resetMaster() {
    if ((wheelMaster(widget.rgb) - widget.neutral).abs() < 1e-6) return;
    widget.onStart();
    widget.onCommit(wheelRgb(widget.neutral, wheelChroma(widget.rgb)));
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final size = widget.size;
    final chroma = _liveChroma;
    final master = _liveMaster;
    final leaning = chroma.distance > 1e-6;
    final at = _liveDot;
    final lifted = (master - widget.neutral).abs() > 1e-6;
    final dot =
        widget.keyed ? t.animated : (leaning ? t.textPrimary : t.textMuted);
    final knob =
        widget.keyed ? t.animated : (lifted ? t.textPrimary : t.textMuted);
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        _drag(
          bar: false,
          onDouble: _resetChroma,
          child: CustomPaint(
            size: Size(size, size),
            painter: _WheelPainter(
              chroma: at,
              dot: dot,
              ring: t.hairlineStrong,
              cross: t.hairline,
              centre: t.m.panel,
              ground: t.m.sunk,
              enabled: widget.enabled,
            ),
          ),
        ),
        if (widget.bar) const SizedBox(height: 4),
        if (widget.bar)
          _drag(
            bar: true,
            onDouble: _resetMaster,
            child: CustomPaint(
              size: Size(size, GradeWheel.barHeight),
              painter: _BarPainter(
                at: ((master - widget.neutral) / widget.reach)
                    .clamp(-1.0, 1.0),
                knob: knob,
                track: t.hairlineStrong,
                mark: t.hairline,
              ),
            ),
          ),
      ],
    );
  }

  /// The disc and the bar take the same gesture: a relative drag, a
  /// double-click to reset. Vertical and horizontal recognisers rather than a
  /// pan, so the panel's scroll does not win every upward drag (the curve
  /// editor's reasoning). Each reports only its own axis in `delta`, so the
  /// drag follows the pointer's position instead, and the disc moves both
  /// ways at once.
  Widget _drag(
      {required bool bar,
      required VoidCallback onDouble,
      required Widget child}) {
    if (!widget.enabled) return child;
    return GestureDetector(
      supportedDevices: dragDevices,
      behavior: HitTestBehavior.opaque,
      dragStartBehavior: DragStartBehavior.down,
      onDoubleTap: onDouble,
      onVerticalDragStart: bar ? null : (d) => _start(bar, d.localPosition),
      onVerticalDragUpdate: bar ? null : (d) => _move(d.localPosition),
      onVerticalDragEnd: bar ? null : (_) => _end(),
      onVerticalDragCancel: bar ? null : _escape.revert,
      onHorizontalDragStart: (d) => _start(bar, d.localPosition),
      onHorizontalDragUpdate: (d) => _move(d.localPosition),
      onHorizontalDragEnd: (_) => _end(),
      onHorizontalDragCancel: _escape.revert,
      child: MouseRegion(
          cursor: bar
              ? SystemMouseCursors.resizeLeftRight
              : SystemMouseCursors.precise,
          child: child),
    );
  }
}

/// The disc: a ring of hues round a dark face, a faint cross, and the dot.
/// At rest only the ring has colour; as the dot moves away from the middle
/// the face fills with the hues, so a wheel that holds a grade shows it.
class _WheelPainter extends CustomPainter {
  /// The dot, as a fraction of the radius with y up.
  final Offset chroma;
  final Color dot, ring, cross, centre, ground;
  final bool enabled;

  const _WheelPainter({
    required this.chroma,
    required this.dot,
    required this.ring,
    required this.cross,
    required this.centre,
    required this.ground,
    required this.enabled,
  });

  static const double _rim = 5;

  /// The hues round the disc as a sweep, [s] and [v] their saturation and
  /// value, faded to [alpha]. Disabled, the same sweep in grey.
  ///
  /// The sweep runs clockwise from three o'clock and our angles anticlockwise,
  /// so the hue at each step counts down from red's angle. It starts at zero
  /// and runs the full circle: a sweep doesn't wrap below zero, so starting it
  /// at red's angle left a hard seam at three o'clock.
  Shader _sweep(Rect rect, double s, double v, [double alpha = 1]) {
    const steps = 36;
    return SweepGradient(
      colors: [
        for (var i = 0; i <= steps; i++)
          (enabled
                  ? hsvToRgb(((-i * 360 / steps - _angles[0]) % 360 + 360) % 360, s, v)
                  : hsvToRgb(0, 0, 0.42))
              .withValues(alpha: alpha),
      ],
    ).createShader(rect);
  }

  @override
  void paint(Canvas canvas, Size size) {
    final c = Offset(size.width / 2, size.height / 2);
    final r = size.shortestSide / 2;
    final rect = Rect.fromCircle(center: c, radius: r);
    final reach = chroma.distance.clamp(0.0, 1.0);
    canvas.drawCircle(c, r, Paint()..color = centre);
    if (reach > 0) {
      canvas.drawCircle(
          c, r - _rim, Paint()..shader = _sweep(rect, 0.55, 0.85, 0.15 + 0.55 * reach));
      canvas.drawCircle(
        c,
        r,
        Paint()
          ..shader = RadialGradient(
            colors: [centre, centre.withValues(alpha: 0)],
            stops: const [0.1, 0.9],
          ).createShader(rect),
      );
    }
    canvas.drawCircle(
      c,
      r - _rim / 2,
      Paint()
        ..shader = _sweep(rect, 0.6, 0.92)
        ..style = PaintingStyle.stroke
        ..strokeWidth = _rim,
    );
    final hair = Paint()
      ..color = cross
      ..strokeWidth = 1;
    canvas.drawLine(Offset(c.dx - r, c.dy), Offset(c.dx + r, c.dy), hair);
    canvas.drawLine(Offset(c.dx, c.dy - r), Offset(c.dx, c.dy + r), hair);
    canvas.drawCircle(
      c,
      r - 0.5,
      Paint()
        ..color = ring
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );
    final at = c + Offset(chroma.dx * r, -chroma.dy * r);
    canvas.drawCircle(at, 5, Paint()..color = ground);
    canvas.drawCircle(at, 3.5, Paint()..color = dot);
  }

  @override
  bool shouldRepaint(_WheelPainter old) =>
      old.chroma != chroma ||
      old.dot != dot ||
      old.ring != ring ||
      old.enabled != enabled ||
      old.centre != centre;
}

class _BarPainter extends CustomPainter {
  /// The knob, -1 at the left to 1 at the right.
  final double at;
  final Color knob, track, mark;

  const _BarPainter({
    required this.at,
    required this.knob,
    required this.track,
    required this.mark,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final y = size.height / 2;
    const left = 4.0;
    final right = size.width - 4;
    final mid = (left + right) / 2;
    final tick = Paint()
      ..color = mark
      ..strokeWidth = 1;
    for (var x = 0.0; mid + x <= right; x += 5) {
      final reach = x == 0 ? 5.0 : 3.0;
      for (final at in [mid + x, mid - x]) {
        canvas.drawLine(Offset(at, y - reach), Offset(at, y + reach), tick);
      }
    }
    canvas.drawLine(
      Offset(left, y),
      Offset(right, y),
      Paint()
        ..color = track
        ..strokeWidth = 1,
    );
    canvas.drawRRect(
      RRect.fromRectAndRadius(
          Rect.fromCenter(
              center: Offset(mid + at * (right - left) / 2, y),
              width: 4,
              height: 12),
          const Radius.circular(ShapeTokens.stadium)),
      Paint()..color = knob,
    );
  }

  @override
  bool shouldRepaint(_BarPainter old) =>
      old.at != at || old.knob != knob || old.track != track;
}
