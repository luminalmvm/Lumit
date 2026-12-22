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

class _TwirlSweepState extends State<TwirlSweep> {
  static final Set<_TwirlSweepState> _all = {};

  final Set<_TwirlSweepState> _asked = {};
  bool _to = false;
  bool _turning = false;
  bool _dragging = false;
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
    _to = !widget.open;
    _from = _rect ?? Rect.zero;
    _dragging = true;
    _asked.clear();
    _turn(this);
  }

  void _turn(_TwirlSweepState twirl) {
    _asked.add(twirl);
    _turning = true;
    twirl.widget.onToggle();
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        _turning = false;
        _sweep();
      })
      ..ensureVisualUpdate();
  }

  void _move(PointerEvent event) {
    _at = event.position;
    if (_dragging) _sweep();
  }

  void _sweep() {
    final at = _at;
    if (at == null || _turning || !mounted) return;
    final from = _from = _rect ?? _from;
    final top = math.min(from.center.dy, at.dy);
    final bottom = math.max(from.center.dy, at.dy);
    final list = context.findAncestorStateOfType<ScrollableState>();
    _TwirlSweepState? next;
    var near = double.infinity;
    for (final other in _all) {
      if (_asked.contains(other) || other.widget.open == _to) continue;
      if (other.context.findAncestorStateOfType<ScrollableState>() != list) {
        continue;
      }
      final rect = other._rect;
      if (rect == null || rect.bottom <= top || rect.top >= bottom) continue;
      if ((rect.left - from.left).abs() > 2 && !rect.contains(at)) continue;
      final away = (rect.center.dy - from.center.dy).abs();
      if (away < near) (next, near) = (other, away);
    }
    if (next != null) _turn(next);
  }

  @override
  Widget build(BuildContext context) => Listener(
        onPointerDown: _move,
        onPointerMove: _move,
        child: Draggable<_Sweep>(
          data: const _Sweep(),
          feedback: const SizedBox.shrink(),
          onDragStarted: _start,
          onDragEnd: (_) => _dragging = false,
          child: widget.child,
        ),
      );
}
