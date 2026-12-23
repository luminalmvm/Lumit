import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../../theme/motion.dart';
import 'base.dart';

class PopDigits extends StatefulWidget {
  final String text;
  final num value;
  final TextStyle style;
  final bool live;

  const PopDigits(
    this.text, {
    super.key,
    required this.value,
    required this.style,
    required this.live,
  });

  @override
  State<PopDigits> createState() => _PopDigitsState();
}

class _Slot {
  final int? was;
  final Duration at;
  final bool up;
  const _Slot(this.was, this.at, this.up);
}

bool _isDigit(int unit) => unit >= 0x30 && unit <= 0x39;

class _PopDigitsState extends State<PopDigits>
    with SingleTickerProviderStateMixin {
  Ticker? _ticker;
  final ValueNotifier<Duration> _now = ValueNotifier<Duration>(Duration.zero);
  final Map<int, _Slot> _slots = {};
  final Map<int, Duration> _changed = {};
  final Map<int, TextPainter> _glyphs = {};
  MotionSpec _spec = MotionSpec.still;

  @override
  void didUpdateWidget(PopDigits old) {
    super.didUpdateWidget(old);
    if (old.style != widget.style) _dropGlyphs();
    final now = widget.text;
    final was = old.text;
    if (now == was) return;
    final motion = ThemeScope.of(context).motion;
    _spec = motion.digit;
    if (!widget.live || _spec.isStill) {
      _rest();
      return;
    }
    final stamp = SchedulerBinding.instance.currentSystemFrameTimeStamp;
    final quiet = _spec.duration * 0.6;
    final up = widget.value >= old.value;
    final at = _ticker?.isActive ?? false ? _now.value : Duration.zero;
    for (var end = 0; end < now.length; end++) {
      final unit = now.codeUnitAt(now.length - 1 - end);
      final before =
          end < was.length ? was.codeUnitAt(was.length - 1 - end) : null;
      if (unit == before) continue;
      final last = _changed[end];
      _changed[end] = stamp;
      if (!_isDigit(unit) || (last != null && stamp - last < quiet)) {
        _slots.remove(end);
        continue;
      }
      _slots[end] =
          _Slot(before != null && _isDigit(before) ? before : null, at, up);
    }
    _slots.removeWhere((end, _) => end >= now.length);
    if (_slots.isEmpty) {
      _rest();
    } else if (!(_ticker?.isActive ?? false)) {
      _now.value = Duration.zero;
      (_ticker ??= createTicker(_tick)).start();
    }
  }

  void _tick(Duration elapsed) {
    _now.value = elapsed;
    final before = _slots.length;
    _slots.removeWhere((_, slot) => elapsed - slot.at >= _spec.duration);
    if (_slots.length == before) return;
    if (_slots.isEmpty) _ticker?.stop();
    setState(() {});
  }

  void _rest() {
    _slots.clear();
    _ticker?.stop();
  }

  void _dropGlyphs() {
    for (final glyph in _glyphs.values) {
      glyph.dispose();
    }
    _glyphs.clear();
  }

  TextPainter _glyph(int unit) => _glyphs[unit] ??= TextPainter(
        text: TextSpan(text: String.fromCharCode(unit), style: widget.style),
        textDirection: TextDirection.ltr,
        maxLines: 1,
      )..layout();

  @override
  void dispose() {
    _ticker?.dispose();
    _now.dispose();
    _dropGlyphs();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final text = widget.text;
    InlineSpan span = TextSpan(text: text);
    if (_slots.isNotEmpty) {
      const clear = TextStyle(color: Color(0x00000000));
      final runs = <InlineSpan>[];
      var from = 0;
      for (var i = 0; i <= text.length; i++) {
        final moving = i < text.length && _slots.containsKey(text.length - 1 - i);
        if (i < text.length && !moving) continue;
        if (i > from) runs.add(TextSpan(text: text.substring(from, i)));
        if (moving) runs.add(TextSpan(text: text[i], style: clear));
        from = i + 1;
      }
      span = TextSpan(children: runs);
    }
    final motion = ThemeScope.of(context).motion;
    final body = CustomPaint(
      foregroundPainter: _slots.isEmpty
          ? null
          : _DigitsPainter(this, text, motion.digitRise, motion.digitScale),
      child: Text.rich(
        span,
        textAlign: TextAlign.right,
        textDirection: TextDirection.ltr,
        maxLines: 1,
        softWrap: false,
        style: widget.style,
      ),
    );
    return widget.live ? RepaintBoundary(child: body) : body;
  }
}

class _DigitsPainter extends CustomPainter {
  final _PopDigitsState state;
  final String text;
  final double rise;
  final double scale;

  _DigitsPainter(this.state, this.text, this.rise, this.scale)
      : super(repaint: state._now);

  @override
  void paint(Canvas canvas, Size size) {
    if (text.isEmpty) return;
    final spec = state._spec;
    final total = spec.duration.inMicroseconds;
    if (total == 0) return;
    final slot = size.width / text.length;
    final em = state.widget.style.fontSize ?? 11;
    final now = state._now.value;
    for (final MapEntry(key: end, value: moving) in state._slots.entries) {
      final at = text.length - 1 - end;
      if (at < 0) continue;
      final t = ((now - moving.at).inMicroseconds / total).clamp(0.0, 1.0);
      final way = moving.up ? 1.0 : -1.0;
      final box = Rect.fromLTWH(at * slot, 0, slot, size.height);
      final was = moving.was;
      if (was != null && t < 0.6) {
        final out = Curves.easeIn.transform(t / 0.6);
        _draw(canvas, state._glyph(was), box,
            dy: -way * rise * em * out,
            scale: 1 - (1 - scale) * out,
            alpha: 1 - out);
      }
      final arrived = spec.curve.transform(t);
      _draw(canvas, state._glyph(text.codeUnitAt(at)), box,
          dy: way * rise * em * (1 - arrived),
          scale: scale + (1 - scale) * arrived,
          alpha: 0.4 + 0.6 * Curves.easeOut.transform((t / 0.4).clamp(0, 1)));
    }
  }

  void _draw(Canvas canvas, TextPainter glyph, Rect box,
      {required double dy, required double scale, required double alpha}) {
    final centre = box.center + Offset(0, dy);
    canvas.save();
    canvas.translate(centre.dx, centre.dy);
    canvas.scale(scale);
    final faded = alpha < 0.995;
    if (faded) {
      canvas.saveLayer(
        Rect.fromCenter(
            center: Offset.zero,
            width: glyph.width + 2,
            height: glyph.height + 2),
        Paint()
          ..color = const Color(0x00000000)
              .withValues(alpha: alpha.clamp(0.0, 1.0)),
      );
    }
    glyph.paint(canvas, Offset(-glyph.width / 2, -glyph.height / 2));
    if (faded) canvas.restore();
    canvas.restore();
  }

  @override
  bool shouldRepaint(_DigitsPainter old) =>
      old.text != text || old.rise != rise || old.scale != scale;
}
