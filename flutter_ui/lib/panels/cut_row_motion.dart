import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../theme/motion.dart';
import '../widgets/controls/reveal.dart';

typedef CutRowSize = ({double bar, double details});

class CutRowMotion {
  CutRowMotion(TickerProvider vsync)
      : clock = AnimationController(vsync: vsync, value: 1);

  final AnimationController clock;
  Map<String, CutRowSize> _target = {};
  final _arriving = <String>{};
  final _from = <String, CutRowSize>{};
  Map<String, double> _shift = {}, _landing = {};
  (int, int)? _preview;
  Set<String> _open = {};
  Map<String, double> _angles = {};
  double _width = 0, _oldWidth = 0;
  Curve _curve = Curves.linear;
  Object? _owner;

  bool get turning => clock.isAnimating && _angles.isNotEmpty;

  double _sample = -1;
  double _remaining = 0;
  double get _left {
    if (_sample != clock.value) {
      _sample = clock.value;
      _remaining = 1 - _curve.transform(_sample);
    }
    return _remaining;
  }
  double get width => _width + (_oldWidth - _width) * _left;
  double offset(String id) => (_landing[id] ?? 0) + (_shift[id] ?? 0) * _left;
  double angle(String id) {
    final end = _open.contains(id) ? 1.0 : 0.0;
    final start = _angles[id];
    return start == null ? end : end + (start - end) * _left;
  }

  CutRowSize size(String id) {
    final end = _target[id]!;
    final start = _from[id];
    if (start == null || clock.isCompleted) return end;
    final left = _left;
    return (
      bar: end.bar + (start.bar - end.bar) * left,
      details: end.details + (start.details - end.details) * left
    );
  }

  void update(Object owner, MotionSpec spec, Map<String, CutRowSize> next,
      Set<String> open, double width, int split, (int, int)? preview) {
    final same = owner == _owner;
    final order = listEquals(_target.keys.toList(), next.keys.toList());
    if (same &&
        order &&
        preview == _preview &&
        _split == split &&
        mapEquals(next, _target) &&
        setEquals(open, _open) &&
        width == _width) {
      if (spec.isStill && clock.isAnimating) clock.value = 1;
      return;
    }
    final animate = same && !spec.isStill;
    final current = <String, CutRowSize>{
      if (animate)
        for (final id in _target.keys) id: size(id),
    };
    final angles = <String, double>{
      if (animate)
        for (final id in {..._open, ...open, ..._angles.keys})
          if (angle(id) != (open.contains(id) ? 1.0 : 0.0)) id: angle(id),
    };
    final shifts = <String, double>{};
    final landing = <String, double>{};
    if (animate && preview != null) {
      final (from, to) = preview;
      final rows = next.entries.toList();
      if (from < rows.length && to < rows.length) {
        final held = rows[from].value;
        var dy = 0.0;
        final direction = from < to ? 1 : -1;
        for (var i = from; i != to;) {
          i += direction;
          final row = rows[i];
          landing[row.key] = -direction * (held.bar + held.details);
          dy += direction * (row.value.bar + row.value.details);
        }
        landing[rows[from].key] = dy;
      }
    }
    _preview = preview;
    if (animate &&
        (!order ||
            landing.isNotEmpty ||
            _landing.isNotEmpty ||
            clock.isAnimating && _shift.isNotEmpty)) {
      final oldY = _positions(current, _split);
      final newY = _positions(next, split);
      for (final id in next.keys) {
        if (!oldY.containsKey(id)) continue;
        final delta = oldY[id]! + offset(id) - newY[id]! - (landing[id] ?? 0);
        if (delta != 0) shifts[id] = delta;
      }
    }
    _split = split;
    _owner = owner;
    _oldWidth = animate ? this.width : width;
    _width = width;
    _angles = angles;
    _open = open.toSet();
    _shift = shifts;
    _landing = landing;
    _from.clear();
    for (final entry in current.entries) {
      if (next.containsKey(entry.key) && next[entry.key] != entry.value) {
        _from[entry.key] = entry.value;
      }
    }
    _arriving.clear();
    if (animate && current.isNotEmpty) {
      _arriving.addAll(next.keys.where((id) => !current.containsKey(id)));
    }
    _target = next;
    if (!animate ||
        _arriving.isEmpty &&
            _from.isEmpty &&
            _shift.isEmpty &&
            _angles.isEmpty &&
            _oldWidth == width) {
      if (clock.isAnimating) clock.value = 1;
      return;
    }
    _curve = spec.curve;
    _sample = -1;
    clock.duration = spec.duration;
    clock.forward(from: 0);
  }

  int _split = 0;

  Map<String, double> _positions(Map<String, CutRowSize> rows, int split) {
    final positions = <String, double>{};
    var y = 0.0;
    for (final (i, entry) in rows.entries.indexed) {
      if (i == split) y = 0;
      positions[entry.key] = y;
      y += entry.value.bar + entry.value.details;
      if (i + 1 == split) {
        for (final key in rows.keys.take(split)) {
          positions[key] = positions[key]! - y;
        }
      }
    }
    return positions;
  }

  Widget place(String id, Widget child, {Color? surface}) {
    final dy = offset(id);
    if (_arriving.contains(id) && clock.isAnimating) {
      child = EdgeReveal(progress: 1 - _left,
          edge: _target.keys.take(_split).contains(id) ? Alignment.bottomCenter : Alignment.topCenter,
          child: child);
    }
    return Transform.translate(
      offset: Offset(0, dy),
      child: surface == null
          ? child
          : DecoratedBox(
              decoration: BoxDecoration(color: dy == 0 ? null : surface),
              child: child),
    );
  }
}

class CutFoldBody extends StatefulWidget {
  final double height;
  final Widget? child;
  const CutFoldBody({super.key, required this.height, required this.child});

  @override
  State<CutFoldBody> createState() => _CutFoldBodyState();
}

class _CutFoldBodyState extends State<CutFoldBody> {
  Widget? _content;

  @override
  Widget build(BuildContext context) {
    if (widget.child != null || widget.height == 0) _content = widget.child;
    if (_content == null) return SizedBox(height: widget.height);
    return SizedBox(
      height: widget.height,
      child: ClipRect(
          child: IgnorePointer(
        ignoring: widget.child == null,
        child: OverflowBox(
          alignment: Alignment.topLeft,
          minHeight: 0,
          maxHeight: double.infinity,
          child: _content,
        ),
      )),
    );
  }
}
