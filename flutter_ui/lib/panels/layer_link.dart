import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../shell/menu_layer_frb.dart' show selectedEntries;
import '../state/point_tracking.dart' show canPin;
import '../state/timeline_columns.dart' show layerLinkWidth;
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import 'layer_fold_frb.dart' show asOneUndoStep;
import 'timeline_outline_row_frb.dart' show LayerRowAt, layerRowAt;

enum RowLink { parent, matte }

typedef PointSpot = ({
  LayerReference layer,
  List<UuidValue> points,
  Rect box,
  bool row,
});

final Set<PointSpot? Function(Offset at)> pointSpots = {};

const double _glyphSize = 14;

Set<UuidValue> withAncestors(List<BridgeLayerEntry> layers, UuidValue layer) {
  final parents = {
    for (final e in layers) e.layer.internallayerId: e.info.parent,
  };
  final out = {layer};
  for (var at = parents[layer]; at != null && out.add(at); at = parents[at]) {}
  return out;
}

List<BridgeLayerEntry> linkable(RowLink kind, List<BridgeLayerEntry> from,
    LayerRowAt to, List<BridgeLayerEntry> layers) {
  final target = to.entry.layer.internallayerId;
  if (kind == RowLink.matte && !to.hasPicture) return const [];
  final barred =
      kind == RowLink.parent ? withAncestors(layers, target) : {target};
  return [
    for (final e in from)
      if (!barred.contains(e.layer.internallayerId)) e,
  ];
}

class LayerLinkMark extends StatelessWidget {
  final RowLink kind;
  final UuidValue layer;
  final void Function(LumitUiState ui, List<BridgeLayerEntry> from, UuidValue to)
      onLinked;

  const LayerLinkMark({
    super.key,
    required this.kind,
    required this.layer,
    required this.onLinked,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return HoverMark(
      cursor: SystemMouseCursors.grab,
      builder: (context, lit) => GestureDetector(
        behavior: HitTestBehavior.opaque,
        supportedDevices: dragDevices,
        dragStartBehavior: DragStartBehavior.down,
        onPanStart: (d) => _LinkDrag(context, this, d.globalPosition),
        child: SizedBox(
          width: layerLinkWidth,
          height: t.density.laneRow,
          child: Align(
            alignment: Alignment.centerLeft,
            child: glyph.LumitIcon(LumitIcons.pickWhip,
                size: _glyphSize,
                colour: Color.lerp(t.textMuted, t.textPrimary, lit)!),
          ),
        ),
      ),
    );
  }
}

class _LinkDrag extends ChangeNotifier {
  final LayerLinkMark mark;
  final LumitState app;
  final LumitUiState ui;
  final LumitTheme theme;
  final RenderBox overlay;
  final ScrollableState? rows;
  final DragEscape _escape = DragEscape();
  late final Offset _start;
  late final double _scrolledFrom;
  late final OverlayEntry _entry;
  EdgeDraggingAutoScroller? _edge;
  Offset at;
  LayerRowAt? over;
  PointSpot? _spot;
  (UuidValue?, UuidValue?)? _aimed;
  bool _takes = false;

  _LinkDrag(BuildContext context, this.mark, this.at)
      : app = Provider.of<LumitState>(context, listen: false),
        ui = Provider.of<LumitUiState>(context, listen: false),
        theme = ThemeScope.of(context).theme,
        overlay =
            Overlay.of(context).context.findRenderObject()! as RenderBox,
        rows = Scrollable.maybeOf(context, axis: Axis.vertical) {
    final box = context.findRenderObject()! as RenderBox;
    _start = box.localToGlobal(Offset(_glyphSize / 2, box.size.height / 2));
    _scrolledFrom = rows?.position.pixels ?? 0;
    rows?.position.addListener(_scrolled);
    if (rows case final rows?) {
      _edge = EdgeDraggingAutoScroller(rows,
          velocityScalar: 50, onScrollViewScrolled: _nearEdge);
    }
    _entry = OverlayEntry(
      builder: (_) => MouseRegion(
        cursor: SystemMouseCursors.grabbing,
        hitTestBehavior: HitTestBehavior.translucent,
        child: IgnorePointer(
          child: CustomPaint(
            key: const ValueKey('tl-layer-link'),
            size: Size.infinite,
            painter: _LinkPainter(this),
          ),
        ),
      ),
    );
    Overlay.of(context).insert(_entry);
    GestureBinding.instance.pointerRouter.addGlobalRoute(_onPointer);
    _escape.begin(_end);
  }

  Rect? get _view {
    final box = rows?.context.findRenderObject();
    return box is RenderBox && box.attached
        ? MatrixUtils.transformRect(
            box.getTransformTo(null), Offset.zero & box.size)
        : null;
  }

  Offset get start {
    final from =
        _start.translate(0, _scrolledFrom - (rows?.position.pixels ?? 0));
    final view = _view;
    return view == null
        ? from
        : Offset(from.dx, from.dy.clamp(view.top, view.bottom));
  }

  Rect? get overBox {
    final box = over?.box;
    if (_spot != null && !_spot!.row) return box;
    return box == null ? null : _view?.intersect(box) ?? box;
  }

  List<BridgeLayerEntry> get _from {
    final picked = selectedEntries(ui);
    if (picked.any((e) => e.layer.internallayerId == mark.layer)) {
      return [
        for (final e in picked)
          if (!e.info.switches.locked || e.layer.internallayerId == mark.layer)
            e,
      ];
    }
    return [
      for (final e in ui.model.layers)
        if (e.layer.internallayerId == mark.layer) e,
    ];
  }

  List<BridgeLayerEntry> _linkable(LayerRowAt to) {
    final from = linkable(mark.kind, _from, to, ui.model.layers);
    final on = _spot;
    final surface = on != null &&
        ui.pointTracking
            .pointsOf(on.layer)
            .any((p) => p.surface && on.points.contains(p.id));
    return surface ? [...from.where(canPin)] : from;
  }

  void _aim() {
    final view = _view;
    final inRows = view == null || view.contains(at);
    final spot = mark.kind != RowLink.parent
        ? null
        : pointSpots
            .map((find) => find(at))
            .nonNulls
            .where((s) => !s.row || inRows)
            .firstOrNull;
    final entry =
        spot == null ? null : ui.model.byId(spot.layer.internallayerId);
    final row = entry != null
        ? (entry: entry, hasPicture: true, box: spot!.box)
        : inRows
            ? layerRowAt(at)
            : null;
    _spot = entry == null ? null : spot;
    final aimed =
        (row?.entry.layer.internallayerId, _spot?.points.firstOrNull);
    if (aimed != _aimed) {
      _aimed = aimed;
      _takes = row != null && _linkable(row).isNotEmpty;
    }
    over = _takes ? row : null;
    notifyListeners();
  }

  void _scrolled() => WidgetsBinding.instance.addPostFrameCallback((_) {
        if (_escape.running) _aim();
      });

  void _nearEdge() => _edge?.startAutoScrollIfNecessary(
      Rect.fromCenter(center: at, width: 1, height: theme.density.laneRow));

  void _onPointer(PointerEvent event) {
    if (event is PointerMoveEvent) {
      at = event.position;
      _aim();
      _nearEdge();
    } else if (event is PointerUpEvent) {
      at = event.position;
      _aim();
      final to = over;
      final spot = _spot;
      final commit = _escape.running;
      _end();
      if (!commit || to == null) return;
      final from = _linkable(to);
      if (from.isEmpty) return;
      if (spot != null) {
        ui.pointTracking.follow(
            [for (final e in from) e.layer], spot.layer, spot.points);
        return;
      }
      asOneUndoStep(app.project,
          () => mark.onLinked(ui, from, to.entry.layer.internallayerId));
    } else if (event is PointerCancelEvent) {
      _end();
    }
  }

  void _end() {
    GestureBinding.instance.pointerRouter.removeGlobalRoute(_onPointer);
    rows?.position.removeListener(_scrolled);
    _edge?.stopAutoScroll();
    _edge = null;
    _entry.remove();
    _escape.dispose();
  }
}

class _LinkPainter extends CustomPainter {
  final _LinkDrag drag;
  _LinkPainter(this.drag) : super(repaint: drag);

  @override
  void paint(Canvas canvas, Size size) {
    final colour = drag.theme.m.drop;
    if (drag.overBox case final box?) {
      final row = RRect.fromRectAndRadius(
        Rect.fromPoints(drag.overlay.globalToLocal(box.topLeft),
                drag.overlay.globalToLocal(box.bottomRight))
            .deflate(0.5),
        Radius.circular(drag.theme.m.timeline.rowRadius),
      );
      canvas
        ..drawRRect(row, Paint()..color = colour.withValues(alpha: 0.1))
        ..drawRRect(
            row,
            Paint()
              ..color = colour
              ..style = PaintingStyle.stroke);
    }
    final from = drag.overlay.globalToLocal(drag.start);
    final to = drag.overlay.globalToLocal(drag.at);
    canvas
      ..drawLine(
          from,
          to,
          Paint()
            ..color = colour
            ..strokeWidth = 1.5
            ..strokeCap = StrokeCap.round)
      ..drawCircle(from, 2.5, Paint()..color = colour)
      ..drawCircle(to, 2.5, Paint()..color = colour);
  }

  @override
  bool shouldRepaint(_LinkPainter old) => old.drag != drag;
}
