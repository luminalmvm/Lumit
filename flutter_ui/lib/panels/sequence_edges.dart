import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../main.dart' show LumitState, LumitUiState;
import '../src/rust/api/composition.dart';
import '../src/rust/api/layer.dart';
import '../state/effect_target.dart';
import '../widgets/controls.dart' show ThemeScope, dragDevices;
import '../widgets/controls/selection.dart';
import 'template_place.dart';
import 'timeline_bar_frb.dart' show BarGrab, barGrabAt;
import 'timeline_clip.dart';
import 'timeline_source_wave.dart';

typedef SequenceEdge = ({
  BridgeClip clip,
  double left,
  double width,
  Color label,
  SourceWavePainter? wave,
});

class SequenceEdges extends StatefulWidget {
  const SequenceEdges({
    super.key,
    required this.entry,
    required this.edges,
    required this.look,
    required this.muted,
    required this.picked,
    this.waves,
    required this.razor,
    required this.onSelect,
    required this.onMenu,
    required this.onStart,
    required this.onShift,
    required this.onEnd,
    required this.onCancel,
  });

  final BridgeLayerEntry entry;
  final List<SequenceEdge> edges;
  final ClipLook look;
  final bool muted;
  final Set<String> picked;
  final Listenable? waves;
  final bool razor;
  final ValueChanged<BridgeClip> onSelect;
  final void Function(BridgeClip, Offset, double) onMenu;
  final void Function(BridgeClip, BarGrab) onStart;
  final ValueChanged<double> onShift;
  final GestureDragEndCallback onEnd;
  final VoidCallback onCancel;

  @override
  State<SequenceEdges> createState() => _SequenceEdgesState();
}

class _SequenceEdgesState extends State<SequenceEdges>
    with SingleTickerProviderStateMixin {
  late final _motion = SelectionMotion<String>(this);

  @override
  void didUpdateWidget(SequenceEdges oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (identical(widget.picked, oldWidget.picked)) return;
    final changed = <String>{};
    for (final edge in widget.edges) {
      final id = edge.clip.id.toString();
      if (widget.picked.contains(id) != oldWidget.picked.contains(id)) {
        changed.add(id);
      }
    }
    if (changed.isNotEmpty) {
      _motion.change(oldWidget.picked, changed, ThemeScope.of(context).motion.mark);
    }
  }

  @override
  void dispose() {
    _motion.dispose();
    super.dispose();
  }

  BridgeClip? _over;
  BarGrab? _grab;

  SequenceEdge? _hit(double x) {
    final edges = widget.edges;
    for (var i = edges.length - 1; i >= 0; i--) {
      final edge = edges[i];
      if (x >= edge.left && x < edge.left + edge.width) return edge;
    }
    return null;
  }

  void _point(double? x) {
    final edge = x == null ? null : _hit(x);
    final grab = edge == null ? null : barGrabAt(x! - edge.left, edge.width);
    if (_over != edge?.clip || grab != _grab) {
      setState(() {
        _over = edge?.clip;
        _grab = grab;
      });
    }
  }

  double _local(Offset global) =>
      (context.findRenderObject()! as RenderBox).globalToLocal(global).dx;

  EffectTarget? _target(Offset global) {
    final edge = _hit(_local(global));
    return edge == null
        ? null
        : (layer: widget.entry.layer, clip: edge.clip.id);
  }

  @override
  Widget build(BuildContext context) {
    final enabled = !widget.entry.info.switches.locked && !widget.razor;
    final ui = context.read<LumitUiState>();
    return DragTarget<Object>(
      hitTestBehavior: HitTestBehavior.deferToChild,
      onWillAcceptWithDetails: (d) =>
          graphEffectDrop(d.data) &&
          _target(d.offset)?.acceptsGraph(ui) == true,
      onMove: (d) => _point(_local(d.offset)),
      onLeave: (_) => _point(null),
      onAcceptWithDetails: (d) {
        final target = _target(d.offset);
        _point(null);
        if (target != null && target.acceptsGraph(ui)) {
          applyGraphDrop(context.read<LumitState>(), ui, target, d.data);
        }
      },
      builder: (context, incoming, _) => MouseRegion(
        hitTestBehavior: HitTestBehavior.deferToChild,
        cursor: !enabled
            ? MouseCursor.defer
            : _grab == BarGrab.move
                ? SystemMouseCursors.grab
                : SystemMouseCursors.resizeLeftRight,
        onEnter: (e) => _point(e.localPosition.dx),
        onHover: (e) => _point(e.localPosition.dx),
        onExit: (_) => _point(null),
        child: GestureDetector(
          supportedDevices: dragDevices,
          dragStartBehavior: DragStartBehavior.down,
          onTapUp: widget.razor
              ? null
              : (d) {
                  final hit = _hit(d.localPosition.dx);
                  if (hit != null) widget.onSelect(hit.clip);
                },
          onSecondaryTapDown: (d) {
            final hit = _hit(d.localPosition.dx);
            if (hit != null) {
              widget.onMenu(
                  hit.clip, d.globalPosition, d.localPosition.dx - hit.left);
            }
          },
          onHorizontalDragStart: !enabled
              ? null
              : (d) {
                  final hit = _hit(d.localPosition.dx);
                  if (hit != null) {
                    widget.onStart(hit.clip,
                        barGrabAt(d.localPosition.dx - hit.left, hit.width));
                  }
                },
          onHorizontalDragUpdate:
              !enabled ? null : (d) => widget.onShift(d.delta.dx),
          onHorizontalDragEnd: !enabled ? null : widget.onEnd,
          onHorizontalDragCancel: !enabled ? null : widget.onCancel,
          child: CustomPaint(
              painter: _Marks(widget, _motion, _hit, enabled ? _over : null,
                _grab, incoming.isNotEmpty)),
        ),
      ),
    );
  }
}

class _Marks extends CustomPainter {
  _Marks(this.row, this.motion, this.hit, this.over, this.grab, this.dropping)
      : super(repaint: Listenable.merge([motion, row.waves]));

  final SequenceEdges row;
  final SelectionMotion<String> motion;
  final SequenceEdge? Function(double) hit;
  final BridgeClip? over;
  final BarGrab? grab;
  final bool dropping;

  @override
  bool hitTest(Offset position) => hit(position.dx) != null;

  @override
  void paint(Canvas canvas, Size size) {
    final runs = ClipEdgeRuns(canvas, size.height);
    final look = row.look;
    for (final edge in row.edges) {
      final lit = identical(edge.clip, over);
      final id = edge.clip.id.toString();
      final picked = row.picked.contains(id);
      final amount = motion.amount(id, picked);
      if (edge.width <= clipDetailWidth) {
        final colour = look.edge(edge.label, muted: row.muted);
        final tint = amount == 0 ? colour : Color.lerp(colour, look.m.ink, amount)!;
        runs.add(edge.left, edge.width, !lit ? tint : dropping ? look.m.t.accent : look.m.ink);
        continue;
      }
      runs.flush();
      final box = Rect.fromLTWH(edge.left, 0, edge.width, size.height);
      final shape = look.fill(canvas, box, edge.label,
          selected: picked, muted: row.muted, amount: amount);
      if (edge.wave case final wave?) {
        canvas.save();
        canvas.clipRRect(shape);
        canvas.translate(edge.left, 0);
        wave.paint(canvas, box.size);
        canvas.restore();
      }
      final trim = lit && grab != null && grab != BarGrab.move;
      look.marks(canvas, box, edge.label, selected: picked, muted: row.muted,
          amount: amount, trimEnd: trim ? grab == BarGrab.trimOut : null);
      if (lit && dropping) {
        canvas.drawRRect(shape.deflate(.5), Paint()
          ..color = look.m.t.accent
          ..style = PaintingStyle.stroke);
      }
    }
    runs.flush();
  }

  @override
  bool shouldRepaint(_Marks old) =>
      row != old.row || over != old.over || grab != old.grab || dropping != old.dropping;
}
