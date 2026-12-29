import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../src/rust/api/palettes.dart' show BridgeBoardRow;
import '../state/palettes.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart' show PickedColour, formatHex, inkOn;
import '../widgets/controls.dart';

class BoardDrag {
  final KeptPalette from;
  final int index;
  const BoardDrag(this.from, this.index);
}

enum BoardSide { left, top, right, bottom }

typedef _Row = ({double height, List<(int, double)> blocks});

typedef _Seam = ({int? row, int? column, int? seam});

const double _least = 24, _grip = 8;

List<double> _shares(Iterable<double> sizes) {
  final held = [for (final s in sizes) s.isFinite && s > 0 ? s : 0.01];
  final all = held.fold(0.0, (sum, s) => sum + s);
  return [for (final s in held) s / all];
}

List<_Row> _rowsOf(int count, List<BridgeBoardRow> board, Size size) {
  final kept = [
    for (final row in board)
      if (row.widths.isNotEmpty) row
  ];
  final held = kept.fold(0, (sum, row) => sum + row.widths.length);
  final heights = <double>[];
  final widths = <List<double>>[];
  if (held == count) {
    heights.addAll(_shares(kept.map((row) => row.height)));
    widths.addAll([for (final row in kept) _shares(row.widths)]);
  } else {
    final tall = size.width <= 0 ? 1.0 : size.height / size.width;
    final rows = math.sqrt(count * tall).round().clamp(1, count);
    for (var i = 0; i < rows; i++) {
      final across = count ~/ rows + (i < count % rows ? 1 : 0);
      heights.add(across / count);
      widths.add(List.filled(across, 1 / across));
    }
  }
  var next = 0;
  return [
    for (var i = 0; i < widths.length; i++)
      (
        height: heights[i],
        blocks: [for (final width in widths[i]) (next++, width)]
      )
  ];
}

List<BridgeBoardRow> _boardOf(List<_Row> rows) => [
      for (final row in rows)
        BridgeBoardRow(
            height: row.height,
            widths: Float64List.fromList([for (final b in row.blocks) b.$2]))
    ];

(List<int>, List<BridgeBoardRow>) boardMoved(int count,
    List<BridgeBoardRow> board, Size size, int from, int onto, BoardSide side) {
  final rows = [
    for (final row in _rowsOf(count, board, size))
      (height: row.height, blocks: [...row.blocks])
  ];
  if (from != onto) {
    for (final row in rows) {
      row.blocks.removeWhere((b) => b.$1 == from);
    }
    rows.removeWhere((row) => row.blocks.isEmpty);
    final r = rows.indexWhere((row) => row.blocks.any((b) => b.$1 == onto));
    final row = rows[r];
    if (side == BoardSide.left || side == BoardSide.right) {
      final i = row.blocks.indexWhere((b) => b.$1 == onto);
      final half = row.blocks[i].$2 / 2;
      row.blocks[i] = (onto, half);
      row.blocks.insert(side == BoardSide.left ? i : i + 1, (from, half));
    } else {
      final half = row.height / 2;
      rows[r] = (height: half, blocks: row.blocks);
      rows.insert(side == BoardSide.top ? r : r + 1,
          (height: half, blocks: [(from, 1.0)]));
    }
  }
  return (
    [
      for (final row in rows)
        for (final block in row.blocks) block.$1
    ],
    _boardOf(rows)
  );
}

class PaletteBoard extends StatefulWidget {
  final KeptPalette palette;
  final int? linked;
  final ValueChanged<int> onUse;
  final ValueChanged<int> onLink;
  final void Function(int index, Offset at) onMenu;
  final void Function(BoardDrag drag, int onto, BoardSide side, Size size)
      onDrop;
  final ValueChanged<List<BridgeBoardRow>> onLayout;

  const PaletteBoard({
    super.key,
    required this.palette,
    required this.linked,
    required this.onUse,
    required this.onLink,
    required this.onMenu,
    required this.onDrop,
    required this.onLayout,
  });

  @override
  State<PaletteBoard> createState() => _PaletteBoardState();
}

class _PaletteBoardState extends State<PaletteBoard> {
  List<BridgeBoardRow>? _live;
  (int, DateTime)? _tapped;
  (int, BoardSide)? _over;
  _Seam? _hot;
  bool _held = false;

  @override
  void didUpdateWidget(PaletteBoard old) {
    super.didUpdateWidget(old);
    if (old.palette.palette != widget.palette.palette) _live = null;
  }

  void _tap(int index) {
    final now = DateTime.now();
    final again = switch (_tapped) {
      (final at, final last) =>
        at == index && now.difference(last) < const Duration(milliseconds: 300),
      null => false,
    };
    _tapped = again ? null : (index, now);
    again ? widget.onLink(index) : widget.onUse(index);
  }

  void _resize(List<_Row> rows, Size size, Offset by, {int? row, int? column,
      int? seam}) {
    final heights = [for (final r in rows) r.height];
    final widths = [
      for (final r in rows) [for (final b in r.blocks) b.$2]
    ];
    void shift(List<double> shares, int at, double by, double extent) {
      final both = shares[at] + shares[at + 1];
      final least = math.min(_least / extent, both / 2);
      shares[at] = (shares[at] + by / extent).clamp(least, both - least);
      shares[at + 1] = both - shares[at];
    }

    if (row != null && column != null) {
      shift(widths[row], column, by.dx, size.width);
    }
    if (seam != null) shift(heights, seam, by.dy, size.height);
    setState(() => _live = [
          for (var i = 0; i < rows.length; i++)
            BridgeBoardRow(
                height: heights[i], widths: Float64List.fromList(widths[i]))
        ]);
  }

  Map<int, double> _resized(List<_Row> rows, Size size) {
    if (_live == null || !_held) return const {};
    Map<int, double> shares(List<_Row> rows) => {
          for (final row in rows)
            for (final (index, width) in row.blocks) index: row.height * width
        };
    final was = shares(_rowsOf(widget.palette.colours.length,
        widget.palette.palette.board, size));
    return shares(rows)
      ..removeWhere((index, share) => (share - was[index]!).abs() < 1e-4);
  }

  void _light(_Seam? on) {
    if (!_held && _hot != on) setState(() => _hot = on);
  }

  Widget _bar(LumitTheme t, Rect line) => Positioned.fromRect(
        rect: line.inflate(2.5),
        child: IgnorePointer(
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: t.accent,
              border: Border.all(color: t.surface0),
            ),
          ),
        ),
      );

  void _settle() {
    if (_live case final board?) widget.onLayout(board);
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
        builder: (context, box) => _board(context, box.biggest),
      );

  Widget _board(BuildContext context, Size size) {
    final t = ThemeScope.of(context).theme;
    final colours = widget.palette.colours;
    if (colours.isEmpty) return const SizedBox.shrink();
    final rows =
        _rowsOf(colours.length, _live ?? widget.palette.palette.board, size);
    final resized = _resized(rows, size);
    final blocks = <Widget>[], edges = <Widget>[], corners = <Widget>[];
    final lit = <Widget>[];
    Widget grip(String id, Rect rect, MouseCursor cursor,
            {int? row, int? column, int? seam}) =>
        Positioned.fromRect(
          key: ValueKey('board-$id'),
          rect: rect,
          child: MouseRegion(
            cursor: cursor,
            onEnter: (_) => _light((row: row, column: column, seam: seam)),
            onExit: (_) => _light(null),
            child: GestureDetector(
              supportedDevices: dragDevices,
              behavior: HitTestBehavior.opaque,
              onPanDown: (_) {
                _light((row: row, column: column, seam: seam));
                _held = true;
              },
              onPanUpdate: (d) => _resize(
                  _rowsOf(colours.length,
                      _live ?? widget.palette.palette.board, size),
                  size,
                  d.delta,
                  row: row,
                  column: column,
                  seam: seam),
              onPanEnd: (_) {
                _held = false;
                _light(null);
                _settle();
              },
              onPanCancel: () {
                _held = false;
                setState(() => _live = null);
              },
            ),
          ),
        );

    var top = 0.0;
    for (var r = 0; r < rows.length; r++) {
      final row = rows[r];
      final bottom =
          r == rows.length - 1 ? size.height : top + row.height * size.height;
      if (r > 0) {
        if (_hot?.seam == r - 1) {
          lit.add(_bar(t, Rect.fromLTWH(0, top, size.width, 0)));
        }
        edges.add(grip('row-${r - 1}',
            Rect.fromLTWH(0, top - _grip / 2, size.width, _grip),
            SystemMouseCursors.resizeUpDown,
            seam: r - 1));
      }
      var left = 0.0;
      for (var c = 0; c < row.blocks.length; c++) {
        final (index, share) = row.blocks[c];
        final right =
            c == row.blocks.length - 1 ? size.width : left + share * size.width;
        blocks.add(Positioned.fromRect(
          key: ValueKey('board-block-$index'),
          rect: Rect.fromLTRB(left, top, right, bottom),
          child: _block(t, index, Size(right - left, bottom - top), size,
              resized[index]),
        ));
        if (c > 0) {
          if (_hot case (row: final row?, column: final column?, seam: _)
              when row == r && column == c - 1) {
            lit.add(_bar(t, Rect.fromLTRB(left, top, left, bottom)));
          }
          edges.add(grip('column-$r-${c - 1}',
              Rect.fromLTWH(left - _grip / 2, top, _grip, bottom - top),
              SystemMouseCursors.resizeLeftRight,
              row: r, column: c - 1));
          for (final (seam, y) in [
            if (r > 0) (r - 1, top),
            if (r < rows.length - 1) (r, bottom)
          ]) {
            corners.add(grip(
                'corner-$r-${c - 1}-$seam',
                Rect.fromCenter(
                    center: Offset(left, y), width: _grip * 2, height: _grip * 2),
                SystemMouseCursors.move,
                row: r,
                column: c - 1,
                seam: seam));
          }
        }
        left = right;
      }
      top = bottom;
    }
    return ClipRRect(
        borderRadius: BorderRadius.circular(t.tokens.cardRadius),
        child: Stack(children: [...blocks, ...lit, ...edges, ...corners]));
  }

  BoardSide _sideAt(BuildContext context, Offset at) {
    final box = context.findRenderObject()! as RenderBox;
    final here = box.globalToLocal(at);
    final x = here.dx / box.size.width - 0.5, y = here.dy / box.size.height - 0.5;
    if (x.abs() >= y.abs()) return x < 0 ? BoardSide.left : BoardSide.right;
    return y < 0 ? BoardSide.top : BoardSide.bottom;
  }

  Widget _block(
      LumitTheme t, int index, Size block, Size board, double? share) {
    final palette = widget.palette;
    final kept = palette.colours[index];
    final colour = PickedColour(kept.r, kept.g, kept.b).clipped;
    final ink = inkOn(t, colour);
    final hex = '#${formatHex(colour)}';
    void clear() {
      if (_over != null) setState(() => _over = null);
    }

    final face = GestureDetector(
      key: ValueKey('palette-use-${palette.key}-$index'),
      behavior: HitTestBehavior.opaque,
      onTap: () => _tap(index),
      onSecondaryTapUp: (d) => widget.onMenu(index, d.globalPosition),
      child: ColoredBox(
        color: colour,
        child: Stack(children: [
          if (widget.linked == index)
            Positioned(
              right: 6,
              top: 6,
              child: LumitIcon(LumitIcons.link, size: 14, colour: ink),
            ),
          if (share != null)
            Center(
              child: Text('${(share * 100).round()}%',
                  style: t.kickerOn.copyWith(color: ink)),
            ),
          if (block.width >= 58 && block.height >= 22)
            Positioned(
              right: 6,
              bottom: 4,
              child: Text(hex, style: t.small.copyWith(color: ink)),
            ),
        ]),
      ),
    );
    return Builder(
      builder: (context) => DragTarget<BoardDrag>(
        onMove: (d) {
          final side = _sideAt(context, d.offset);
          if (_over != (index, side)) setState(() => _over = (index, side));
        },
        onLeave: (_) => clear(),
        onWillAcceptWithDetails: (d) =>
            d.data.from.key != palette.key || d.data.index != index,
        onAcceptWithDetails: (d) {
          final side = _sideAt(context, d.offset);
          clear();
          widget.onDrop(d.data, index, side, board);
        },
        builder: (context, over, _) => Stack(fit: StackFit.expand, children: [
          LiftDraggable<BoardDrag>(
            data: BoardDrag(palette, index),
            feedback: Container(
              width: 44,
              height: 44,
              decoration: BoxDecoration(
                color: colour,
                borderRadius: BorderRadius.circular(t.tokens.rSm),
              ),
            ),
            child: kept.name.isEmpty
                ? face
                : LumitTooltip(message: '${kept.name} $hex', child: face),
          ),
          if (over.isNotEmpty)
            if (_over case (final at, final side) when at == index)
              IgnorePointer(
                child: Align(
                  alignment: switch (side) {
                    BoardSide.left => Alignment.centerLeft,
                    BoardSide.right => Alignment.centerRight,
                    BoardSide.top => Alignment.topCenter,
                    BoardSide.bottom => Alignment.bottomCenter,
                  },
                  child: FractionallySizedBox(
                    widthFactor:
                        side == BoardSide.left || side == BoardSide.right
                            ? 0.5
                            : 1,
                    heightFactor:
                        side == BoardSide.top || side == BoardSide.bottom
                            ? 0.5
                            : 1,
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        color: ink.withValues(alpha: 0.2),
                        border: Border.all(color: ink, width: 1.5),
                      ),
                    ),
                  ),
                ),
              ),
        ]),
      ),
    );
  }
}
