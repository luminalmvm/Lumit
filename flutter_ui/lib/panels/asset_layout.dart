part of 'project_panel_frb.dart';

typedef _Band = ({
  int first,
  int end,
  double top,
  double height,
  double width,
  double under
});

const double _gap = 8, _lineGap = 10;

/// The name under a picture or a filmstrip.
const double _captionHeight = 22;

double _stripHeight(double size) => 30 + size * .5;

class _BrowserLayout extends SliverGridDelegate implements SliverGridLayout {
  final _bands = <_Band>[];
  final _rows = <int>[];
  final double width;
  final bool rtl;
  final _View view;
  late final double bottom;
  _BrowserLayout(_Browse b, this.width, int count,
      {int folders = 0, this.rtl = false})
      : view = b.view {
    var top = view == _View.list ? 0.0 : _gap;
    final available = math.max(1.0, width - 2 * _edge);
    void band(int from, int to, double least, double Function(double) tall,
        double under) {
      final cols = least.isInfinite
          ? 1
          : math.max(1, ((available + _gap) / (least + _gap)).floor());
      final cell = (available + _gap) / cols - _gap;
      for (var i = from; i < to; i += cols) {
        final end = math.min(to, i + cols);
        for (var j = i; j < end; j++) {
          _rows.add(_bands.length);
        }
        final height = tall(cell);
        _bands.add((
          first: i,
          end: end,
          top: top,
          height: height,
          width: cell,
          under: under
        ));
        top += height + under;
      }
    }

    switch (view) {
      case _View.list:
        band(0, count, double.infinity, (_) => projectRowHeight, 0);
      case _View.pictures:
        final least = width < 260 ? 76 + b.size * .4 : 96 + b.size * 1.05;
        band(0, count, least, (cell) => cell * 9 / 16 + _captionHeight,
            _lineGap);
      case _View.strips:
        band(0, folders, 118, (_) => 26, 4);
        if (folders > 0) top += 4;
        band(folders, count, double.infinity,
            (_) => _stripHeight(b.size) + _captionHeight, _lineGap);
    }
    bottom = top;
  }

  double get _edge => view == _View.list ? 0 : _gap;

  @override
  SliverGridLayout getLayout(SliverConstraints constraints) => this;
  @override
  bool shouldRelayout(_BrowserLayout oldDelegate) => true;
  @override
  double computeMaxScrollOffset(int childCount) => bottom;

  int _bandAt(double offset) {
    var lo = 0, hi = _bands.length - 1;
    while (lo < hi) {
      final mid = (lo + hi) ~/ 2;
      if (_bands[mid + 1].top > offset) {
        hi = mid;
      } else {
        lo = mid + 1;
      }
    }
    return lo;
  }

  @override
  int getMinChildIndexForScrollOffset(double scrollOffset) =>
      _bands.isEmpty ? 0 : _bands[_bandAt(scrollOffset)].first;
  @override
  int getMaxChildIndexForScrollOffset(double scrollOffset) =>
      _bands.isEmpty ? 0 : _bands[_bandAt(scrollOffset)].end - 1;

  @override
  SliverGridGeometry getGeometryForChildIndex(int index) {
    if (index >= _rows.length) {
      return SliverGridGeometry(
          scrollOffset: bottom,
          crossAxisOffset: 0,
          mainAxisExtent: 0,
          crossAxisExtent: width);
    }
    final row = _bands[_rows[index]];
    final left = _edge + (index - row.first) * (row.width + _gap);
    return SliverGridGeometry(
      scrollOffset: row.top,
      crossAxisOffset: rtl ? width - left - row.width : left,
      mainAxisExtent: row.height,
      crossAxisExtent: row.width,
    );
  }

  Iterable<int> intersecting(Rect box) sync* {
    if (_bands.isEmpty) return;
    final start = getMinChildIndexForScrollOffset(box.top);
    final end = getMaxChildIndexForScrollOffset(box.bottom);
    for (var i = start; i <= end; i++) {
      final item = getGeometryForChildIndex(i);
      if (item.scrollOffset >= box.bottom ||
          item.scrollOffset + item.mainAxisExtent <= box.top) {
        continue;
      }
      if (view == _View.pictures &&
          (item.crossAxisOffset >= box.right ||
              item.crossAxisOffset + item.crossAxisExtent <= box.left)) {
        continue;
      }
      yield i;
    }
  }

  int step(int from, LogicalKeyboardKey key) {
    if (key == LogicalKeyboardKey.arrowRight) return rtl ? -1 : 1;
    if (key == LogicalKeyboardKey.arrowLeft) return rtl ? 1 : -1;
    final delta = key == LogicalKeyboardKey.arrowUp
        ? -1
        : key == LogicalKeyboardKey.arrowDown
            ? 1
            : 0;
    if (delta == 0 || from < 0 || from >= _rows.length) return delta;
    final at = _rows[from], next = at + delta;
    if (next < 0 || next >= _bands.length) return 0;
    final row = _bands[next];
    return math.min(row.first + from - _bands[at].first, row.end - 1) - from;
  }

  void resize(_Browse b, double size, ScrollController scroll, int cursor,
      _BrowserLayout Function() latest) {
    if (scroll.hasClients && _rows.isNotEmpty) {
      final pos = scroll.position;
      final picked =
          cursor < 0 || cursor >= _rows.length ? null : _bands[_rows[cursor]];
      final visible = picked != null &&
          picked.top >= pos.pixels &&
          picked.top < pos.pixels + pos.viewportDimension;
      final index =
          visible ? cursor : getMinChildIndexForScrollOffset(pos.pixels);
      final focus = b.focus ??=
          (index: index, offset: _bands[_rows[index]].top - pos.pixels);
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!scroll.hasClients || size != b.size) return;
        final layout = latest();
        if (focus.index >= layout._rows.length) return;
        final y = layout._bands[layout._rows[focus.index]].top - focus.offset;
        final at = y.clamp(0.0, scroll.position.maxScrollExtent);
        if (scroll.offset != at) scroll.jumpTo(at);
      });
    }
    b.zoom.value = size;
  }

  void reveal(ScrollController scroll, int at) {
    if (!scroll.hasClients || at < 0 || at >= _rows.length) return;
    final pos = scroll.position;
    final band = _bands[_rows[at]];
    final end = band.top + band.height + band.under;
    if (band.top < pos.pixels || end > pos.pixels + pos.viewportDimension) {
      scroll.jumpTo(
          (band.top < pos.pixels ? band.top : end - pos.viewportDimension)
              .clamp(0, pos.maxScrollExtent));
    }
  }

  Widget content(
          ScrollController scroll, int length, IndexedWidgetBuilder item) =>
      EdgeFade(
          axis: Axis.vertical,
          reach: 14,
          child: GridView.builder(
            controller: scroll,
            padding: const EdgeInsets.only(bottom: 26),
            hitTestBehavior: HitTestBehavior.deferToChild,
            scrollCacheExtent: const ScrollCacheExtent.pixels(120),
            gridDelegate: this,
            itemCount: length,
            itemBuilder: item,
          ));
}
