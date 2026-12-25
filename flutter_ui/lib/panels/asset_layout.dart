part of 'project_panel_frb.dart';

typedef _Band = ({
  int first,
  int end,
  double top,
  double height,
  double left,
  double width
});

class _BrowserLayout extends SliverGridDelegate implements SliverGridLayout {
  final _bands = <_Band>[];
  final _rows = <int>[];
  final double width;
  final bool rtl;
  final _View view;
  late final double bottom;
  _BrowserLayout(_Browse b, this.width, int count,
      {int folders = 0,
      List<_TreeRow>? tree,
      int rootDepth = 0,
      this.rtl = false})
      : view = b.view {
    var top = 0.0;
    final grid = view == _View.grid;
    final compact = view == _View.list;
    final available = width - 12;
    final desired = 104 + (b.size - 40) / 60 * (math.min(available, 350) - 104);
    final line = compact ? projectRowHeight : 24 + b.size * 1.1;
    int depth(int i) =>
        tree == null ? 0 : (tree[i].depth - rootDepth).clamp(0, 5);
    bool folder(int i) =>
        tree == null ? i < folders : tree[i].item is ItemReference_Folder;
    for (var i = 0; i < count;) {
      final bin = folder(i);
      final level = depth(i);
      final indent = compact
          ? 0.0
          : math.min(level * projectIndentPerDepth, available * .18);
      final room = available - indent;
      final cols = grid && bin
          ? math.max(1, ((room + 6) / 158).floor())
          : grid
              ? math.max(
                  1,
                  math.min(((room + 6) / 117).floor(),
                      ((available + 6) / (desired + 6)).round()))
              : 1;
      final cell = (room + 6) / cols - 6;
      final height = bin
          ? grid
              ? 43.0
              : math.min(line, 32.0)
          : grid
              ? (cell * .8 + desired * .2 - 8) * .5625 + 38
              : line;
      var end = i + 1;
      while (end < count &&
          end - i < cols &&
          folder(end) == bin &&
          depth(end) == level) {
        end++;
      }
      for (var j = i; j < end; j++) {
        _rows.add(_bands.length);
      }
      _bands.add((
        first: i,
        end: end,
        top: top,
        height: height,
        left: 6 + indent,
        width: cell
      ));
      top += height;
      i = end;
    }
    bottom = top;
  }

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
    final left = row.left + (index - row.first) * (row.width + 6);
    return SliverGridGeometry(
      scrollOffset: row.top,
      crossAxisOffset: rtl ? width - left - row.width : left,
      mainAxisExtent: row.height -
          (view == _View.grid && row.height > projectRowHeight ? 6 : 0),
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
      if (view == _View.grid &&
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
    final end = band.top + band.height;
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
            itemBuilder: (context, index) {
              final row = _bands[_rows[index]];
              final child = item(context, index);
              if (row.left <= 6 || index != row.first) return child;
              final t = ThemeScope.of(context).theme;
              return Stack(
                  clipBehavior: Clip.none,
                  fit: StackFit.expand,
                  children: [
                    PositionedDirectional(
                        start: -6,
                        top: 0,
                        bottom: 0,
                        width: t.m.edge,
                        child: ColoredBox(color: t.m.line)),
                    child,
                  ]);
            },
          ));
}
