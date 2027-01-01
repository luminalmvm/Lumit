import 'package:flutter/foundation.dart' show precisionErrorTolerance;
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../theme/motion.dart';
import 'viewport_items.dart';

class ReadingScrollController extends ScrollController {
  double? _target;
  bool get following => _target != null;

  void reveal(double top, double bottom, {MotionSpec? motion}) {
    if (!hasClients || !position.hasContentDimensions) return;
    final view = position.viewportDimension;
    final height = (bottom - top).clamp(0.0, view);
    final room = view - height;
    final anchor = _target ?? offset;
    final margin = motion == null ? 0.0 : room * .10;
    if (top >= anchor + margin && top <= anchor + room - margin) return;
    final inset = motion != null
        ? room / 2
        : top < anchor
            ? 0.0
            : room;
    final to =
        (top - inset).clamp(position.minScrollExtent, position.maxScrollExtent);
    if ((to - anchor).abs() < .5) return;
    _target = to;
    if (motion == null || motion.isStill || (to - offset).abs() >= view) {
      jumpTo(to);
      _target = null;
    } else {
      animateTo(to, duration: motion.duration, curve: motion.curve)
          .whenComplete(() {
        if (_target == to) _target = null;
      });
    }
  }
}

class MeasuredHeights {
  MeasuredHeights(int count, double Function(int) estimate, this._measure)
      : _heights = List<double>.filled(count, 0),
        _tops = List<double>.filled(count + 1, 0) {
    for (var i = 0; i < count; i++) {
      _tops[i + 1] = _tops[i] + estimate(i);
    }
  }

  final double Function(int) _measure;
  final List<double> _heights;
  final List<double> _tops;
  int? _target;

  int get length => _heights.length;
  double get extent => _tops.last;
  double top(int i) => _tops[i];

  double targetTop(int i) {
    _target = i;
    return top(i);
  }

  int indexAt(double offset) {
    var lo = 0, hi = length;
    while (lo + 1 < hi) {
      final mid = (lo + hi) ~/ 2;
      if (_tops[mid] <= offset) {
        lo = mid;
      } else {
        hi = mid;
      }
    }
    return lo;
  }

  double _resolve(int i) {
    if (_heights[i] == 0) _heights[i] = _measure(i);
    return _heights[i];
  }

  double _prepare(double offset, double start, double end) {
    if (length == 0) return 0;
    final target = _target;
    _target = null;
    final anchor = offset > 0 &&
            target != null &&
            top(target) <= end &&
            top(target + 1) >= start
        ? target
        : indexAt(offset);
    final origin = top(anchor);
    var first = anchor;
    var last = anchor;
    var y = origin;
    while (first > 0 && y > start) {
      y -= _resolve(--first);
    }
    y = origin;
    while (last < length && y <= end) {
      y += _resolve(last++);
    }
    final tail = top(last);
    for (var i = first; i < last; i++) {
      _tops[i + 1] = _tops[i] + _heights[i];
    }
    final change = top(last) - tail;
    if (change != 0) {
      for (var i = last + 1; i <= length; i++) {
        _tops[i] += change;
      }
    }
    return top(anchor) - origin;
  }
}

class MeasuredList extends ListView {
  MeasuredList({
    super.key,
    super.controller,
    super.padding,
    required IndexedWidgetBuilder itemBuilder,
    required this.rows,
  }) : super.custom(
          scrollCacheExtent: const ScrollCacheExtent.pixels(30),
          childrenDelegate: ViewportItems(itemBuilder, rows.length),
          semanticChildCount: rows.length,
        );

  final MeasuredHeights rows;

  @override
  Widget buildChildLayout(BuildContext context) =>
      _MeasuredRows(delegate: childrenDelegate, rows: rows);
}

class _MeasuredRows extends SliverMultiBoxAdaptorWidget {
  const _MeasuredRows({required super.delegate, required this.rows});

  final MeasuredHeights rows;

  @override
  _RenderRows createRenderObject(BuildContext context) =>
      _RenderRows(context as SliverMultiBoxAdaptorElement, rows);

  @override
  void updateRenderObject(BuildContext context, _RenderRows renderObject) {
    renderObject.setRows(rows);
  }
}

class _RenderRows extends RenderSliverFixedExtentBoxAdaptor {
  _RenderRows(RenderSliverBoxChildManager manager, this._rows)
      : super(childManager: manager);

  MeasuredHeights _rows;

  void setRows(MeasuredHeights rows) {
    if (identical(_rows, rows)) return;
    _rows = rows;
    markNeedsLayout();
  }

  @override
  void performLayout() {
    final start = constraints.scrollOffset + constraints.cacheOrigin;
    final shift = _rows._prepare(constraints.scrollOffset, start,
        start + constraints.remainingCacheExtent);
    if (shift.abs() > precisionErrorTolerance) {
      geometry = SliverGeometry(scrollOffsetCorrection: shift);
      return;
    }
    super.performLayout();
  }

  @override
  double? get itemExtent => null;

  @override
  ItemExtentBuilder get itemExtentBuilder => _height;

  double? _height(int i, SliverLayoutDimensions _) =>
      i < _rows.length ? _rows.top(i + 1) - _rows.top(i) : null;

  @override
  double indexToLayoutOffset(double itemExtent, int index) =>
      _rows.top(index.clamp(0, _rows.length));

  @override
  double estimateMaxScrollOffset(SliverConstraints constraints,
          {int? firstIndex,
          int? lastIndex,
          double? leadingScrollOffset,
          double? trailingScrollOffset}) =>
      _rows.extent;

  @override
  int getMinChildIndexForScrollOffset(double scrollOffset, double itemExtent) =>
      _rows.indexAt(scrollOffset);

  @override
  int getMaxChildIndexForScrollOffset(double scrollOffset, double itemExtent) =>
      _rows.indexAt(scrollOffset);
}
