// The overflow mark, and the row of buttons that folds into it.
//
// A bar too narrow for its buttons gives the least important ones up into one
// mark at its end, the Viewer bar's ⋯, rather than scrolling them out of sight.

import 'dart:math';

import 'package:flutter/foundation.dart' show setEquals;
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../../icons/icons.dart' show iconSize;
import '../../icons/lumit_icon.dart';
import '../../icons/lumit_icons.dart';
import '../../l10n/strings.dart';
import 'base.dart';
import 'buttons.dart';
import 'menus.dart';
import 'popups.dart';

class OverflowMark extends StatelessWidget {
  final double width;
  final double height;
  final Key? buttonKey;
  final void Function(BuildContext context) onOpen;

  final String? tooltip;

  const OverflowMark({
    super.key,
    required this.width,
    required this.height,
    required this.onOpen,
    this.buttonKey,
    this.tooltip,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return LumitTooltip(
      message: tooltip ?? l10n.tipViewerMoreControls,
      child: Builder(
        builder: (markContext) => HouseButton(
          key: buttonKey,
          frameless: true,
          padding: EdgeInsets.zero,
          onPressed: () => onOpen(markContext),
          child: SizedBox(
            width: width,
            height: height,
            child: Center(
                child: LumitIcon(LumitIcons.more, colour: t.textSecondary)),
          ),
        ),
      ),
    );
  }
}

class FoldItem {
  final Widget child;
  final String label;
  final Widget? icon;
  final VoidCallback? onPressed;
  final bool selected;

  final bool keep;

  const FoldItem({
    required this.child,
    required this.label,
    this.icon,
    this.onPressed,
    this.selected = false,
    this.keep = false,
  });
}

/// A row of [items] that folds the ones it has no room for into an
/// [OverflowMark], from the end of the row back. Items marked [FoldItem.keep]
/// stay; if they alone are too wide the row is cut at its end.
///
/// A folded item keeps working through its shortcut, which never went through
/// the button.
class FoldingRow extends StatefulWidget {
  final List<FoldItem> items;

  final double markWidth;
  final double markHeight;
  final Key? markKey;

  final Axis axis;

  const FoldingRow({
    super.key,
    required this.items,
    required this.markWidth,
    required this.markHeight,
    this.markKey,
    this.axis = Axis.horizontal,
  });

  @override
  State<FoldingRow> createState() => _FoldingRowState();
}

class _FoldingRowState extends State<FoldingRow> {
  // Which items the last layout folded, written by the render object and read
  // when the mark is pressed.
  final _folded = <int>[];

  void _open(BuildContext context) {
    final box = context.findRenderObject();
    if (box is! RenderBox) return;
    final t = ThemeScope.of(context).theme;
    final items = [for (final i in _folded) widget.items[i]];
    // A folded switch says it is on as an unfolded one does, and a list with
    // no switch on it has no column to keep for the tick.
    final ticks = items.any((item) => item.selected);
    showLumitPopup<void>(
      context: context,
      position: box.localToGlobal(widget.axis == Axis.vertical
          ? Offset(box.size.width, 0)
          : Offset(0, box.size.height)),
      builder: (close) => IntrinsicWidth(
          child: FloatSurface(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final item in items)
              MenuRow(
                enabled: item.onPressed != null,
                onPressed: () {
                  close(null);
                  item.onPressed?.call();
                },
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    if (ticks) MenuTick(item.selected),
                    SizedBox(width: iconSize, child: item.icon),
                    const SizedBox(width: 8),
                    Text(
                      item.label,
                      style: item.onPressed == null
                          ? TextStyle(color: t.textDisabled)
                          : null,
                    ),
                  ],
                ),
              ),
          ],
        ),
      )),
    );
  }

  @override
  Widget build(BuildContext context) => _Fold(
        keep: [for (final item in widget.items) item.keep],
        folded: _folded,
        axis: widget.axis,
        children: [
          for (final item in widget.items) item.child,
          OverflowMark(
            buttonKey: widget.markKey,
            width: widget.markWidth,
            height: widget.markHeight,
            onOpen: _open,
          ),
        ],
      );
}

class FoldingRows extends StatefulWidget {
  final List<Widget> children;
  final List<Widget> keep;
  final Widget? extra;
  final double gap;
  final double markWidth;
  final double markHeight;
  final Key? markKey;

  const FoldingRows({
    super.key,
    required this.children,
    required this.gap,
    required this.markWidth,
    required this.markHeight,
    this.keep = const [],
    this.extra,
    this.markKey,
  });

  @override
  State<FoldingRows> createState() => _FoldingRowsState();
}

class _FoldingRowsState extends State<FoldingRows> {
  final _folded = <int>[];
  final _builds = ValueNotifier<int>(0);

  @override
  void didUpdateWidget(FoldingRows old) {
    super.didUpdateWidget(old);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _builds.value++;
    });
  }

  @override
  void dispose() {
    _builds.dispose();
    super.dispose();
  }

  void _open(BuildContext context) {
    final box = context.findRenderObject();
    if (box is! RenderBox) return;
    showLumitPopup<void>(
      context: context,
      position: box.localToGlobal(Offset(0, box.size.height)),
      builder: (_) => FloatSurface(
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 300),
            child: ValueListenableBuilder<int>(
              valueListenable: _builds,
              builder: (_, __, ___) => Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Wrap(
                    spacing: widget.gap,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [for (final i in _folded) widget.children[i]],
                  ),
                  if (widget.extra != null) widget.extra!,
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) => _Fold(
        keep: [for (final child in widget.children) widget.keep.contains(child)],
        folded: _folded,
        axis: Axis.horizontal,
        rows: (
          gap: widget.gap,
          marked: widget.extra != null,
          last: [
            for (final child in widget.keep.skip(1).toList().reversed)
              widget.children.indexOf(child)
          ],
          rtl: Directionality.of(context) == TextDirection.rtl,
        ),
        children: [
          ...widget.children,
          OverflowMark(
            buttonKey: widget.markKey,
            width: widget.markWidth,
            height: widget.markHeight,
            onOpen: _open,
          ),
        ],
      );
}

typedef _Rows = ({double gap, bool marked, List<int> last, bool rtl});

class _Fold extends StatefulWidget {
  final List<bool> keep;
  final List<int> folded;
  final Axis axis;
  final _Rows? rows;
  final List<Widget> children;

  const _Fold({
    required this.keep,
    required this.folded,
    required this.axis,
    this.rows,
    required this.children,
  });

  @override
  State<_Fold> createState() => _FoldState();
}

class _FoldState extends State<_Fold> {
  var _hidden = <int>{};
  var _latest = <int>{};

  void _laidOut(Set<int> hidden) {
    _latest = hidden;
    if (setEquals(hidden, _hidden)) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || setEquals(_latest, _hidden)) return;
      setState(() => _hidden = _latest);
    });
  }

  @override
  Widget build(BuildContext context) => _FoldLayout(
        keep: widget.keep,
        folded: widget.folded,
        axis: widget.axis,
        rows: widget.rows,
        laidOut: _laidOut,
        children: [
          for (final (i, child) in widget.children.indexed)
            ExcludeFocus(excluding: _hidden.contains(i), child: child),
        ],
      );
}

class _FoldLayout extends MultiChildRenderObjectWidget {
  final List<bool> keep;
  final List<int> folded;
  final Axis axis;
  final _Rows? rows;
  final ValueChanged<Set<int>> laidOut;

  const _FoldLayout({
    required this.keep,
    required this.folded,
    required this.axis,
    required this.rows,
    required this.laidOut,
    required super.children,
  });

  @override
  _RenderFold createRenderObject(BuildContext context) =>
      _RenderFold(keep, folded, axis, laidOut)..rows = rows;

  @override
  void updateRenderObject(BuildContext context, _RenderFold renderObject) {
    renderObject
      ..keep = keep
      ..folded = folded
      ..laidOut = laidOut
      ..rows = rows
      ..axis = axis;
  }
}

class _FoldParent extends ContainerBoxParentData<RenderBox> {
  bool shown = true;
}

/// Lays every child out at its own width, then shows as many as fit, left to
/// right, folding from the end and skipping the kept ones. The last child is
/// the mark, shown only when something folded.
class _RenderFold extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, _FoldParent>,
        RenderBoxContainerDefaultsMixin<RenderBox, _FoldParent> {
  _RenderFold(this._keep, this.folded, this._axis, this.laidOut);

  ValueChanged<Set<int>> laidOut;

  List<bool> _keep;
  set keep(List<bool> v) {
    _keep = v;
    markNeedsLayout();
  }

  Axis _axis;
  set axis(Axis v) {
    if (v == _axis) return;
    _axis = v;
    markNeedsLayout();
  }

  _Rows? _rows;
  set rows(_Rows? v) {
    _rows = v;
    markNeedsLayout();
  }

  bool get _down => _axis == Axis.vertical;

  List<int> folded;
  bool _cut = false;
  double _clip = 0;

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! _FoldParent) child.parentData = _FoldParent();
  }

  List<RenderBox> get _kids {
    final out = <RenderBox>[];
    var child = firstChild;
    while (child != null) {
      out.add(child);
      child = childAfter(child);
    }
    return out;
  }

  @override
  double computeMinIntrinsicWidth(double height) =>
      _down ? computeMaxIntrinsicWidth(height) : 0;

  @override
  double computeMaxIntrinsicWidth(double height) {
    final kids = _kids;
    if (_down) {
      return kids.fold(
          0.0, (w, k) => max(w, k.getMaxIntrinsicWidth(double.infinity)));
    }
    var w = 0.0;
    for (var i = 0; i < kids.length - 1; i++) {
      w += kids[i].getMaxIntrinsicWidth(height);
    }
    return w;
  }

  @override
  double computeMaxIntrinsicHeight(double width) {
    final kids = _kids;
    if (!_down) {
      return kids.fold(
          0.0, (h, k) => max(h, k.getMaxIntrinsicHeight(double.infinity)));
    }
    var h = 0.0;
    for (var i = 0; i < kids.length - 1; i++) {
      h += kids[i].getMaxIntrinsicHeight(width);
    }
    return h;
  }

  @override
  double computeMinIntrinsicHeight(double width) =>
      _down ? 0 : computeMaxIntrinsicHeight(width);

  void _layoutRows(_Rows rows) {
    final kids = _kids;
    final mark = kids.removeLast();
    final width = constraints.maxWidth;
    for (final k in [...kids, mark]) {
      k.layout(BoxConstraints(maxWidth: width), parentUsesSize: true);
      (k.parentData! as _FoldParent).shown = true;
    }
    _FoldParent at(RenderBox k) => k.parentData! as _FoldParent;
    double wide(List<RenderBox> row) =>
        row.fold(0.0, (w, k) => w + k.size.width) + rows.gap * (row.length - 1);
    double high(List<RenderBox> row) =>
        row.fold(0.0, (h, k) => max(h, k.size.height));
    List<List<RenderBox>> placed() {
      at(mark).shown = rows.marked || folded.isNotEmpty;
      final out = <List<RenderBox>>[];
      for (final k in [...kids, mark].where((k) => at(k).shown)) {
        if (out.isEmpty || wide([...out.last, k]) > width) out.add([]);
        out.last.add(k);
      }
      return out;
    }

    double tall(List<List<RenderBox>> out) =>
        out.fold(0.0, (h, row) => h + high(row));
    folded.clear();
    var out = placed();
    for (final i in [
      for (var i = kids.length - 1; i >= 0; i--)
        if (!_keep[i]) i,
      ...rows.last,
    ]) {
      if (out.length < 2 || tall(out) <= constraints.maxHeight) break;
      at(kids[i]).shown = false;
      folded
        ..add(i)
        ..sort();
      out = placed();
    }
    var y = 0.0;
    for (final row in out) {
      var x = (width - wide(row)) / 2;
      for (final k in row) {
        at(k).offset = Offset(rows.rtl ? width - x - k.size.width : x,
            y + (high(row) - k.size.height) / 2);
        x += k.size.width + rows.gap;
      }
      y += high(row);
    }
    _cut = false;
    size = constraints.constrain(Size(width, y));
  }

  @override
  void performLayout() {
    if (_rows case final rows?) {
      _layoutRows(rows);
    } else {
      _layoutLine();
    }
    laidOut({
      for (final (i, k) in _kids.indexed)
        if (!(k.parentData! as _FoldParent).shown) i,
    });
  }

  @override
  void visitChildrenForSemantics(RenderObjectVisitor visitor) {
    for (final k in _kids) {
      if ((k.parentData! as _FoldParent).shown) visitor(k);
    }
  }

  void _layoutLine() {
    final kids = _kids;
    final down = _down;
    double along(RenderBox k) => down ? k.size.height : k.size.width;
    double across(RenderBox k) => down ? k.size.width : k.size.height;
    final room = down ? constraints.maxHeight : constraints.maxWidth;
    final loose = down
        ? BoxConstraints(maxWidth: constraints.maxWidth)
        : BoxConstraints(maxHeight: constraints.maxHeight);
    var thick = 0.0;
    for (final k in kids) {
      k.layout(loose, parentUsesSize: true);
      if (across(k) > thick) thick = across(k);
    }
    final items = kids.length - 1;
    final mark = kids.last;
    final shown = List<bool>.filled(items, true);
    var used = 0.0;
    for (var i = 0; i < items; i++) {
      used += along(kids[i]);
    }
    folded.clear();
    if (used > room) {
      used += along(mark);
      for (var i = items - 1; i >= 0 && used > room; i--) {
        if (i < _keep.length && _keep[i]) continue;
        shown[i] = false;
        used -= along(kids[i]);
        folded.insert(0, i);
      }
    }
    // The mark only when something folded. Kept items too wide even so are
    // cut short of the mark, which stays in reach at the end.
    final markShown = folded.isNotEmpty;
    thick = down
        ? constraints.constrainWidth(thick)
        : constraints.constrainHeight(thick);
    Offset at(RenderBox k, double x) => down
        ? Offset((thick - k.size.width) / 2, x)
        : Offset(x, (thick - k.size.height) / 2);
    var x = 0.0;
    for (var i = 0; i < items; i++) {
      final data = kids[i].parentData! as _FoldParent;
      data.shown = shown[i];
      if (!data.shown) continue;
      data.offset = at(kids[i], x);
      x += along(kids[i]);
    }
    final markData = mark.parentData! as _FoldParent;
    markData.shown = markShown;
    _clip = min(x, room);
    if (markShown) {
      _clip = min(x, max(0.0, room - along(mark)));
      markData.offset = at(mark, _clip);
    }
    _cut = _clip < x;
    final length = _clip + (markShown ? along(mark) : 0);
    size = constraints
        .constrain(down ? Size(thick, length) : Size(length, thick));
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    final kids = _kids;
    void items(PaintingContext context, Offset offset) {
      for (final k in kids.take(kids.length - 1)) {
        final data = k.parentData! as _FoldParent;
        if (data.shown) context.paintChild(k, offset + data.offset);
      }
    }

    if (_cut) {
      context.pushClipRect(
          needsCompositing,
          offset,
          Offset.zero &
              (_down ? Size(size.width, _clip) : Size(_clip, size.height)),
          items);
    } else {
      items(context, offset);
    }
    final mark = kids.last;
    final data = mark.parentData! as _FoldParent;
    if (data.shown) context.paintChild(mark, offset + data.offset);
  }

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) {
    for (final k in _kids.reversed) {
      final data = k.parentData! as _FoldParent;
      if (!data.shown) continue;
      final hit = result.addWithPaintOffset(
        offset: data.offset,
        position: position,
        hitTest: (result, transformed) => k.hitTest(result, position: transformed),
      );
      if (hit) return true;
    }
    return false;
  }
}
