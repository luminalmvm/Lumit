import 'dart:math' as math;

import 'package:flutter/widgets.dart';

class _Sweep {
  const _Sweep();
}

class TwirlSweep extends StatefulWidget {
  final bool open;
  final VoidCallback onToggle;
  final Widget child;

  const TwirlSweep({
    super.key,
    required this.open,
    required this.onToggle,
    required this.child,
  });

  @override
  State<TwirlSweep> createState() => _TwirlSweepState();
}

typedef _Twirl = ({
  _TwirlSweepState state,
  Rect rect,
  bool open,
  VoidCallback toggle,
});

class _TwirlSweepState extends State<TwirlSweep> {
  static final Set<_TwirlSweepState> _all = {};

  final List<_Twirl> _atPress = [];
  bool _to = false;
  bool _turning = false;
  Rect _from = Rect.zero;
  Offset? _at;

  @override
  void initState() {
    super.initState();
    _all.add(this);
  }

  @override
  void dispose() {
    _all.remove(this);
    super.dispose();
  }

  Rect? get _rect {
    final box = context.findRenderObject();
    return box is RenderBox && box.attached && box.hasSize
        ? box.localToGlobal(Offset.zero) & box.size
        : null;
  }

  void _start() {
    final list = context.findAncestorStateOfType<ScrollableState>();
    _to = !widget.open;
    _from = _rect ?? Rect.zero;
    _atPress.clear();
    for (final twirl in _all) {
      final rect = twirl._rect;
      if (rect == null ||
          twirl.context.findAncestorStateOfType<ScrollableState>() != list) {
        continue;
      }
      _atPress.add((
        state: twirl,
        rect: rect,
        open: twirl.widget.open,
        toggle: twirl.widget.onToggle,
      ));
    }
    _sweep();
  }

  void _move(PointerEvent event) {
    _at = event.position;
    _sweep();
  }

  void _sweep() {
    final at = _at;
    if (at == null || _turning || !mounted) return;
    final top = math.min(_from.center.dy, at.dy);
    final bottom = math.max(_from.center.dy, at.dy);
    double away(_Twirl t) => (t.rect.center.dy - _from.center.dy).abs();
    final passed = [
      for (final t in _atPress)
        if (t.rect.bottom > top &&
            t.rect.top < bottom &&
            ((t.rect.left - _from.left).abs() <= 2 || t.rect.contains(at)))
          t,
    ]..sort((a, b) => away(a).compareTo(away(b)));
    for (final t in passed) {
      _atPress.remove(t);
      final live = t.state.mounted ? t.state.widget : null;
      if ((live?.open ?? t.open) == _to) continue;
      _turning = true;
      (live?.onToggle ?? t.toggle)();
      WidgetsBinding.instance
        ..addPostFrameCallback((_) {
          _turning = false;
          _sweep();
        })
        ..ensureVisualUpdate();
      return;
    }
  }

  @override
  Widget build(BuildContext context) => Listener(
        onPointerDown: _move,
        onPointerMove: _move,
        child: Draggable<_Sweep>(
          data: const _Sweep(),
          feedback: const SizedBox.shrink(),
          onDragStarted: _start,
          onDragEnd: (_) => _atPress.clear(),
          child: widget.child,
        ),
      );
}
