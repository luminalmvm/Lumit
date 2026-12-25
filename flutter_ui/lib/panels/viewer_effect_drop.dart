import 'package:flutter/widgets.dart';

import '../state/drag_payloads.dart' show EffectDragData;
import '../state/ui_state.dart' show LumitUiState;
import 'viewer_gizmo.dart' show LayerBox, layerAtPoint;

class ViewerEffectDrop extends StatefulWidget {
  final LumitUiState uiState;
  final bool enabled;
  final List<LayerBox> Function() boxes;
  final Color colour;
  final VoidCallback onChanged;

  const ViewerEffectDrop({
    super.key,
    required this.uiState,
    required this.enabled,
    required this.boxes,
    required this.colour,
    required this.onChanged,
  });

  @override
  State<ViewerEffectDrop> createState() => _ViewerEffectDropState();
}

class _ViewerEffectDropState extends State<ViewerEffectDrop> {
  final ValueNotifier<LayerBox?> _under = ValueNotifier<LayerBox?>(null);

  @override
  void dispose() {
    _under.dispose();
    super.dispose();
  }

  LayerBox? _at(Offset global) {
    final ground = context.findRenderObject();
    return ground is RenderBox
        ? layerAtPoint(widget.boxes(), ground.globalToLocal(global),
            exact: true)
        : null;
  }

  Future<void> _drop(DragTargetDetails<EffectDragData> details) async {
    final box = _at(details.offset);
    _under.value = null;
    if (box == null) return;
    await details.data
        .landOn(box.layer, atFrame: widget.uiState.playheadFrame.value);
    if (!mounted) return;
    widget.uiState.setSelection([box.layer]);
    widget.onChanged();
  }

  @override
  Widget build(BuildContext context) => Positioned.fill(
        child: DragTarget<EffectDragData>(
          onWillAcceptWithDetails: (_) => widget.enabled,
          onMove: (details) =>
              _under.value = widget.enabled ? _at(details.offset) : null,
          onLeave: (_) => _under.value = null,
          onAcceptWithDetails: _drop,
          builder: (context, _, __) => IgnorePointer(
            child: CustomPaint(
              size: Size.infinite,
              painter: _DropOutline(_under, widget.colour),
            ),
          ),
        ),
      );
}

class _DropOutline extends CustomPainter {
  final ValueNotifier<LayerBox?> under;
  final Color colour;

  _DropOutline(this.under, this.colour) : super(repaint: under);

  @override
  void paint(Canvas canvas, Size size) {
    final box = under.value;
    if (box == null || box.outline.length < 2) return;
    final path = Path()..addPolygon(box.outline, true);
    canvas
      ..clipRect(Offset.zero & size)
      ..drawPath(path, Paint()..color = colour.withValues(alpha: 0.06))
      ..drawPath(
        path,
        Paint()
          ..color = colour
          ..strokeWidth = 1.5
          ..style = PaintingStyle.stroke,
      );
  }

  @override
  bool shouldRepaint(_DropOutline old) =>
      old.under != under || old.colour != colour;
}
