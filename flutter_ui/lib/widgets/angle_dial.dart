// The angle dial — the round control an angle parameter draws beneath its
// number (docs/07-UI-SPEC.md §6, which has named "angle dials" among the
// parameter widgets since the spec was written).
//
// **In plain terms.** Some numbers are directions: which way the iris is
// turned, which way a shake leans. Typing "90" for that works, but you cannot
// *see* 90 — so the dial draws it as a hand on a clock face and lets you grab
// the hand and swing it. The number underneath is the same value; the two are
// one control shown twice, and either can be used.
//
// **Why it winds rather than stops.** An angle is unbounded on purpose: an
// animated rotation goes 350° → 370°, not 350° → 10°, because a keyframe pair
// interpolating the second way spins backwards through the whole circle. So
// dragging past the top keeps counting, and the dial shows the remainder while
// the value keeps the turns. This mirrors how the value is stored — degrees,
// no wrapping — and is why the field beside it can read "0x+90.0°".

import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'controls.dart';
import 'drag_escape.dart';

/// A circular angle control, `size` px across.
///
/// Reports degrees measured clockwise from twelve o'clock, matching the way the
/// number beside it reads and the way the engine's rotations are authored.
class AngleDial extends StatefulWidget {
  /// The current angle in degrees. May be any magnitude — 720 is two turns, and
  /// the dial draws the remainder while the value keeps the count.
  final double degrees;

  /// Snapping increment in degrees while Shift is held.
  final double step;

  final bool enabled;

  final ValueChanged<double> onChanged;

  /// Once, at the end of a drag — the commit. Falls back to [onChanged].
  final ValueChanged<double>? onChangeEnd;

  final VoidCallback? onCancel;

  final double size;

  const AngleDial({
    super.key,
    required this.degrees,
    required this.onChanged,
    this.onChangeEnd,
    this.onCancel,
    this.step = 15,
    this.enabled = true,
    this.size = 34,
  });

  @override
  State<AngleDial> createState() => _AngleDialState();
}

class _AngleDialState extends State<AngleDial> {
  /// The value as the drag has wound it so far, and the pointer angle of the
  /// last move. Each move adds the short way round from the last one, so the
  /// hand follows the pointer rather than jumping to wherever it went down,
  /// and a drag that keeps going round keeps counting turns in either
  /// direction. Measuring against the start instead folded every move to
  /// within half a turn, so one drag could never add a whole one.
  double _value = 0;
  double _lastPointer = 0;
  bool _shift = false;
  final DragEscape _escape = DragEscape();

  @override
  void dispose() {
    _escape.dispose();
    super.dispose();
  }

  /// Degrees clockwise from twelve o'clock for a point in the dial's box.
  double _pointerDegrees(Offset local) {
    final c = widget.size / 2;
    final v = local - Offset(c, c);
    // atan2 measures anticlockwise from three o'clock; this is clockwise from
    // twelve, which is what the number beside the dial means.
    return (math.atan2(v.dx, -v.dy) * 180 / math.pi);
  }

  void _begin(Offset local) {
    _value = widget.degrees;
    _lastPointer = _pointerDegrees(local);
  }

  double _valueFor(Offset local) {
    // The shortest way round from the last move, so crossing twelve o'clock
    // counts as a small move rather than a 360° jump.
    final pointer = _pointerDegrees(local);
    var delta = pointer - _lastPointer;
    if (delta > 180) delta -= 360;
    if (delta < -180) delta += 360;
    _lastPointer = pointer;
    _value += delta;
    if (!_shift || widget.step <= 0) return _value;
    return (_value / widget.step).roundToDouble() * widget.step;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final dial = CustomPaint(
      size: Size.square(widget.size),
      painter: _DialPainter(
        degrees: widget.degrees,
        rim: widget.enabled ? t.hairlineStrong : t.hairline,
        hand: widget.enabled ? t.textPrimary : t.textDisabled,
        face: t.surface2,
      ),
    );

    if (!widget.enabled) {
      return SizedBox.square(dimension: widget.size, child: dial);
    }

    return Focus(
      // Shift snaps to `step`; tracked here because a raw pointer event does
      // not carry the modifier state on every platform.
      onKeyEvent: (_, event) {
        _shift = HardwareKeyboard.instance.isShiftPressed;
        return KeyEventResult.ignored;
      },
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          supportedDevices: dragDevices,
          behavior: HitTestBehavior.opaque,
          onPanDown: (d) {
            _shift = HardwareKeyboard.instance.isShiftPressed;
            _begin(d.localPosition);
          },
          onPanStart: (_) {
            final from = widget.degrees;
            _escape.begin(() => widget.onCancel == null
                ? widget.onChanged(from)
                : widget.onCancel!());
          },
          onPanUpdate: (d) {
            if (!_escape.running) return;
            _shift = HardwareKeyboard.instance.isShiftPressed;
            widget.onChanged(_valueFor(d.localPosition));
          },
          onPanCancel: _escape.revert,
          onPanEnd: (d) {
            if (!_escape.end()) return;
            final end = widget.onChangeEnd ?? widget.onChanged;
            end(_valueFor(d.localPosition));
          },
          child: SizedBox.square(dimension: widget.size, child: dial),
        ),
      ),
    );
  }
}

class _DialPainter extends CustomPainter {
  final double degrees;
  final Color rim;
  final Color hand;
  final Color face;

  const _DialPainter({
    required this.degrees,
    required this.rim,
    required this.hand,
    required this.face,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final c = Offset(size.width / 2, size.height / 2);
    final r = size.width / 2 - 1;

    canvas.drawCircle(c, r, Paint()..color = face);
    canvas.drawCircle(
      c,
      r,
      Paint()
        ..color = rim
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );

    // Clockwise from twelve. The value may be any magnitude; only where the
    // hand points is drawn, which is the remainder.
    final a = (degrees - 90) * math.pi / 180;
    final tip = c + Offset(math.cos(a), math.sin(a)) * r;
    canvas.drawLine(
      c,
      tip,
      Paint()
        ..color = hand
        ..strokeWidth = 1.5
        ..strokeCap = StrokeCap.round,
    );
    canvas.drawCircle(c, 1.5, Paint()..color = hand);
  }

  @override
  bool shouldRepaint(_DialPainter old) =>
      old.degrees != degrees ||
      old.hand != hand ||
      old.rim != rim ||
      old.face != face;
}

/// An angle as **turns and degrees** — the `2x +30°` pair every editor shows for
/// a rotation, drawn as two fields side by side.
///
/// **Why a rotation needs two boxes.** 30° and 390° are the same picture but not
/// the same *animation*: a key at 30 and a key at 390 travels a full turn
/// between them, and one at 30 followed by one at 30 does not move at all. A
/// single field showing "30" cannot tell you which you have, and typing 390 into
/// a box labelled degrees reads as a mistake. Splitting the turns out makes the
/// stored number legible without changing it.
///
/// **The value is still one number.** `turns · 360 + degrees` is what is written,
/// which is exactly why the split is a display concern: the property animates,
/// serialises and interpolates as the single angle it always was, and two
/// independently keyed halves could disagree about where the rotation is.
/// Typing 400 into the degrees box therefore rolls over of its own accord — the
/// value becomes 400 and redraws as `1x +40°`.
class TurnsAndDegreesField extends StatefulWidget {
  final double degrees;

  /// Mid-drag preview, and the committed value. `onChanged` is null on an
  /// animated property, where previewing a static value would lie about the
  /// curve.
  final ValueChanged<double>? onChanged;
  final ValueChanged<double> onCommit;

  final ValueChanged<double>? onStage;

  final VoidCallback? onCancel;

  final bool enabled;

  /// Key stem for the two fields, so a rebuild keeps the caret.
  final String keyName;

  /// Turn the angle into an expression, offered in both boxes' menus. Null
  /// where the property cannot hold one.
  final VoidCallback? setExpression;

  const TurnsAndDegreesField({
    super.key,
    required this.degrees,
    required this.onCommit,
    required this.keyName,
    this.onChanged,
    this.onStage,
    this.onCancel,
    this.enabled = true,
    this.setExpression,
  });

  static const double width = valueCellWidth;
  static const double _turns = 27;
  static const double _gap = 3;

  /// The whole turns in an angle, toward zero — so −370° reads as −1 turn and
  /// −10°, which is how it is spoken.
  static double turnsOf(double value) => (value / 360).truncateToDouble();

  static double degreesOf(double value) => value - turnsOf(value) * 360;

  @override
  State<TurnsAndDegreesField> createState() => _TurnsAndDegreesFieldState();
}

class _TurnsAndDegreesFieldState extends State<TurnsAndDegreesField> {
  /// The turns when a drag on the degrees box began. The box runs on from its
  /// own last tick, so past 360 it reports 361, 362 and so on, and adding the
  /// turns of the moment put the turn it had just gained on top again every
  /// tick. Null when the box is not being dragged.
  double? _dragTurns;
  double? _dragRest;
  double _dragFrom = 0;

  @override
  Widget build(BuildContext context) {
    final degrees = widget.degrees;
    final onChanged = widget.onChanged;
    final onCommit = widget.onCommit;
    final onStage = widget.onStage;
    final turns = TurnsAndDegreesField.turnsOf(degrees);
    final rest = TurnsAndDegreesField.degreesOf(degrees);

    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        SizedBox(
          width: TurnsAndDegreesField._turns,
          child: DragValueField(
            key: ValueKey<String>('angle-turns-${widget.keyName}'),
            value: turns,
            min: -10000,
            max: 10000,
            speed: 1,
            decimals: 0,
            suffix: 'x',
            onChanged: (v) => onCommit(v.toDouble() * 360 + rest),
            onChangeStart: () {
              _dragRest = rest;
              _dragFrom = degrees;
            },
            onChangeLive: onChanged == null
                ? null
                : (v) => onChanged(v.toDouble() * 360 + (_dragRest ?? rest)),
            onChangeEnd: (v) {
              onCommit(v.toDouble() * 360 + (_dragRest ?? rest));
              _dragRest = null;
            },
            onStage: onStage == null
                ? null
                : (v) => onStage(v.toDouble() * 360 + (_dragRest ?? rest)),
            onDragCancel: () {
              final moved = _dragRest != null;
              _dragRest = null;
              if (widget.onCancel case final cancel?) {
                cancel();
              } else if (moved) {
                onChanged?.call(_dragFrom);
              }
            },
            setExpression: widget.setExpression,
          ),
        ),
        const SizedBox(width: TurnsAndDegreesField._gap),
        Flexible(child: SizedBox(
          width: TurnsAndDegreesField.width -
              TurnsAndDegreesField._turns -
              TurnsAndDegreesField._gap,
          child: DragValueField(
            key: ValueKey<String>('angle-degrees-${widget.keyName}'),
            value: rest,
            // Open, not clamped to ±360: typing 400 here is a legitimate way to
            // say "one turn and forty", and it redraws as that.
            min: -1000000,
            max: 1000000,
            speed: 1,
            decimals: 1,
            suffix: '°',
            onChanged: (v) => onCommit(turns * 360 + v.toDouble()),
            onChangeStart: () {
              _dragTurns = turns;
              _dragFrom = degrees;
            },
            onChangeLive: onChanged == null
                ? null
                : (v) => onChanged((_dragTurns ?? turns) * 360 + v.toDouble()),
            onChangeEnd: (v) {
              onCommit((_dragTurns ?? turns) * 360 + v.toDouble());
              _dragTurns = null;
            },
            onDragCancel: () {
              final moved = _dragTurns != null;
              _dragTurns = null;
              if (widget.onCancel case final cancel?) {
                cancel();
              } else if (moved) {
                onChanged?.call(_dragFrom);
              }
            },
            onStage: onStage == null
                ? null
                : (v) => onStage((_dragTurns ?? turns) * 360 + v.toDouble()),
            setExpression: widget.setExpression,
          ),
        )),
      ],
    );
  }
}
