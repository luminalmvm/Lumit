import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../theme/motion.dart';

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

class MeasuredList extends ListView {
  MeasuredList({
    super.key,
    super.controller,
    super.padding,
    required super.itemBuilder,
    required int itemCount,
    required this.top,
  }) : super.builder(itemCount: itemCount);

  final double Function(int) top;

  @override
  Widget buildChildLayout(BuildContext context) =>
      _MeasuredRows(delegate: childrenDelegate, top: top);
}

class _MeasuredRows extends SliverMultiBoxAdaptorWidget {
  const _MeasuredRows({required super.delegate, required this.top});

  final double Function(int) top;

  @override
  _RenderRows createRenderObject(BuildContext context) =>
      _RenderRows(context as SliverMultiBoxAdaptorElement, top);

  @override
  void updateRenderObject(BuildContext context, _RenderRows renderObject) {
    renderObject.setTop(top);
  }
}

class _RenderRows extends RenderSliverFixedExtentBoxAdaptor {
  _RenderRows(RenderSliverBoxChildManager manager, this._top)
      : super(childManager: manager);

  @override
  double? get itemExtent => null;

  @override
  ItemExtentBuilder get itemExtentBuilder => _height;

  double Function(int) _top;

  void setTop(double Function(int) top) {
    _top = top;
    _known = 0;
    markNeedsLayout();
  }

  int get _count => childManager.childCount;

  double? _height(int i, SliverLayoutDimensions _) =>
      i < _count ? _top(i + 1) - _top(i) : null;

  @override
  double indexToLayoutOffset(double itemExtent, int index) =>
      _top(index.clamp(0, _count));

  int _known = 0;

  int _indexAt(double offset) {
    final count = _count;
    if (count == 0 || offset <= 0) return 0;
    var lo = 0;
    var hi = _known.clamp(1, count);
    while (hi < count && _top(hi) < offset) {
      lo = hi++;
    }
    _known = hi;
    while (lo + 1 < hi) {
      final mid = (lo + hi) ~/ 2;
      if (_top(mid) < offset) {
        lo = mid;
      } else {
        hi = mid;
      }
    }
    return lo;
  }

  @override
  int getMinChildIndexForScrollOffset(double scrollOffset, double itemExtent) =>
      _indexAt(scrollOffset);

  @override
  int getMaxChildIndexForScrollOffset(double scrollOffset, double itemExtent) =>
      _indexAt(scrollOffset);
}
