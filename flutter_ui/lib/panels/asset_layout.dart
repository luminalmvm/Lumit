part of 'project_panel_frb.dart';

typedef _BrowseAnchor = ({String id, int index, double offset, double clipped});

typedef _Band = ({
  int first,
  int end,
  int columns,
  double top,
  double height,
  double width,
  double under
});

extension on _Band {
  double get stride => height + under;

  int get rowCount => (end - first + columns - 1) ~/ columns;

  int startOf(int index) => first + (index - first) ~/ columns * columns;

  double topOf(int index) => top + (index - first) ~/ columns * stride;

  int firstAt(double offset) {
    var row = ((offset - top) / stride).clamp(0, rowCount - 1).round();
    if (row > 0 && offset < top + row * stride) row--;
    return first + row * columns;
  }
}

const double _gap = 8, _lineGap = 10;
const double _pictureStart = 30;

/// The name under a picture or a filmstrip.
const double _captionHeight = 22;

double _stripHeight(double size) => 30 + size * .5;

class _BrowserLayout extends SliverGridDelegate implements SliverGridLayout {
  final _bands = <_Band>[];
  final int _count;
  final double width;
  final bool rtl;
  final _View view;
  final double listHeight;
  late final double bottom;
  _BrowserLayout(_Browse b, this.width, int count,
      {int folders = 0, this.rtl = false})
      : _count = count,
        view = b.view,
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
      if (from >= to) return;
      final section = (
        first: from,
        end: to,
        columns: cols,
        top: top,
        height: tall(cell),
        width: cell,
        under: under,
      );
      _bands.add(section);
      top += section.stride * section.rowCount;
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

  _Band _at(double offset) =>
      offset < _bands.last.top ? _bands.first : _bands.last;

  _Band _of(int index) =>
      index < _bands.last.first ? _bands.first : _bands.last;

  @override
  int getMinChildIndexForScrollOffset(double scrollOffset) =>
      _bands.isEmpty ? 0 : _at(scrollOffset).firstAt(scrollOffset);

  @override
  int getMaxChildIndexForScrollOffset(double scrollOffset) {
    if (_bands.isEmpty) return 0;
    final band = _at(scrollOffset);
    return math.min(band.firstAt(scrollOffset) + band.columns, band.end) - 1;
  }

  @override
  SliverGridGeometry getGeometryForChildIndex(int index) {
    if (index >= _count) {
      return SliverGridGeometry(
          scrollOffset: bottom,
          crossAxisOffset: 0,
          mainAxisExtent: 0,
          crossAxisExtent: width);
    }
    final row = _of(index);
    final left = _edge + (index - row.startOf(index)) * (row.width + _gap);
    return SliverGridGeometry(
      scrollOffset: row.topOf(index),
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
    if (delta == 0 || from < 0 || from >= _count) return delta;
    final at = _of(from);
    final first = at.startOf(from);
    final into = delta < 0 ? first - 1 : math.min(at.end, first + at.columns);
    if (into < 0 || into >= _count) return 0;
    final next = _of(into);
    final column = math.min(from - first, next.columns - 1);
    return math.min(next.startOf(into) + column, next.end - 1) - from;
  }

  void resize(_Browse b, double size, ScrollController scroll, int cursor,
      String Function(int) idAt) {
    if (size == b.size) return;
    hold(b, scroll, cursor, idAt);
    b.zoom.value = size;
  }

  void hold(_Browse b, ScrollController scroll, int cursor,
      String Function(int) idAt) {
    if (scroll.hasClients && _count > 0) {
      final pos = scroll.position;
      final top = cursor < 0 || cursor >= _count
          ? null
          : _of(cursor).topOf(cursor);
      final visible = top != null &&
          top >= pos.pixels &&
          top < pos.pixels + pos.viewportDimension;
      final index = visible ? cursor : getMinChildIndexForScrollOffset(pos.pixels);
      final row = _of(index);
      final offset = row.topOf(index) - pos.pixels;
      b.pending = b.focus ??= (
        id: idAt(index),
        index: index,
        offset: math.max(0.0, offset),
        clipped: math.max(0.0, -offset) / row.stride,
      );
    }
  }

  void anchor(_Browse b, ZoomAnchoredScrollController scroll,
      String Function(int) idAt) {
    final focus = b.pending;
    if (focus == null) return;
    b.pending = null;
    if (_count == 0) return;
    var index = focus.index;
    if (index >= _count || idAt(index) != focus.id) {
      index = -1;
      for (var i = 0; i < _count; i++) {
        if (idAt(i) == focus.id) {
          index = i;
          break;
        }
      }
      if (index < 0) return;
    }
    final row = _of(index);
    scroll.holdPixels(row.topOf(index) - focus.offset +
        focus.clipped * row.stride);
  }

  void reveal(ScrollController scroll, int at) {
    if (!scroll.hasClients || at < 0 || at >= _count) return;
    final pos = scroll.position;
    final band = _of(at);
    final top = band.topOf(at);
    final end = top + band.stride;
    if (top < pos.pixels || end > pos.pixels + pos.viewportDimension) {
      scroll.jumpTo((top < pos.pixels ? top : end - pos.viewportDimension)
          .clamp(0, pos.maxScrollExtent));
    }
  }

  Widget content(
          ScrollController scroll, int length, IndexedWidgetBuilder item) =>
      EdgeFade(
          axis: Axis.vertical,
          reach: 14,
          child: GridView.custom(
            controller: scroll,
            padding: const EdgeInsets.only(bottom: 26),
            hitTestBehavior: HitTestBehavior.deferToChild,
            scrollCacheExtent: const ScrollCacheExtent.pixels(120),
            gridDelegate: this,
            childrenDelegate: ViewportItems(item, length),
            semanticChildCount: length,
          ));
}
