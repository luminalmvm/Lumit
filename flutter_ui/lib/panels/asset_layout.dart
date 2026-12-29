part of 'project_panel_frb.dart';

typedef _BrowseAnchor = ({String id, int index, double offset, double clipped});

typedef _Band = ({
  int first,
  int end,
  double top,
  double height,
  double width,
  double under
});

const double _gap = 8, _lineGap = 10;
const double _pictureStart = 30;

/// The name under a picture or a filmstrip.
const double _captionHeight = 22;

double _stripHeight(double size) => 30 + size * .5;

class _BrowserLayout extends SliverGridDelegate implements SliverGridLayout {
  final _bands = <_Band>[];
  final _rows = <int>[];
  final double width;
  final bool rtl;
  final _View view;
  final double listHeight;
  late final double bottom;
  _BrowserLayout(_Browse b, this.width, int count,
      {int folders = 0, this.rtl = false})
      : view = b.view,
        listHeight = projectRowHeight + math.min(b.size, _pictureStart) * .5 {
    var top = view == _View.list ? 0.0 : _gap;
    final available = math.max(1.0, width - 2 * _edge);
    void band(int from, int to, double least, double Function(double) tall,
        double under) {
      final cols = least.isInfinite
          ? 1
          : math.max(1, ((available + _gap) / (least + _gap)).floor());
      final cell = view == _View.pictures
          ? math.min(available, least)
          : (available + _gap) / cols - _gap;
      final height = tall(cell);
      for (var i = from; i < to; i += cols) {
        final end = math.min(to, i + cols);
        for (var j = i; j < end; j++) {
          _rows.add(_bands.length);
        }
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
        band(0, count, double.infinity, (_) => listHeight, 0);
      case _View.pictures:
        final small = (available * .4).clamp(72.0, 100.0);
        final large = math.min(available, 320.0);
        final fraction = (b.size - _pictureStart) / (100 - _pictureStart);
        final width = small + (large - small) * fraction;
        band(0, count, width, (cell) => cell * 9 / 16 + _captionHeight,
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
      String Function(int) idAt) {
    if (size == b.size) return;
    hold(b, scroll, cursor, idAt);
    b.zoom.value = size;
  }

  void hold(_Browse b, ScrollController scroll, int cursor,
      String Function(int) idAt) {
    if (scroll.hasClients && _rows.isNotEmpty) {
      final pos = scroll.position;
      final picked =
          cursor < 0 || cursor >= _rows.length ? null : _bands[_rows[cursor]];
      final visible = picked != null &&
          picked.top >= pos.pixels &&
          picked.top < pos.pixels + pos.viewportDimension;
      final index = visible ? cursor : getMinChildIndexForScrollOffset(pos.pixels);
      final row = _bands[_rows[index]];
      final offset = row.top - pos.pixels;
      b.pending = b.focus ??= (
        id: idAt(index),
        index: index,
        offset: math.max(0.0, offset),
        clipped: math.max(0.0, -offset) / (row.height + row.under),
      );
    }
  }

  void anchor(_Browse b, ZoomAnchoredScrollController scroll,
      String Function(int) idAt) {
    final focus = b.pending;
    if (focus == null) return;
    b.pending = null;
    if (_rows.isEmpty) return;
    var index = focus.index;
    if (index >= _rows.length || idAt(index) != focus.id) {
      index = -1;
      for (var i = 0; i < _rows.length; i++) {
        if (idAt(i) == focus.id) {
          index = i;
          break;
        }
      }
      if (index < 0) return;
    }
    final row = _bands[_rows[index]];
    scroll.holdPixels(row.top - focus.offset +
        focus.clipped * (row.height + row.under));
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
