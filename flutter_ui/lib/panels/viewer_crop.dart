part of 'viewer_effect_points.dart';

const _cropRows = ['left', 'top', 'right', 'bottom', 'radius'];

class _CropGuide extends StatefulWidget {
  final ViewerEffectPoints owner;
  final EffectTarget target;
  final UuidValue effect;
  final Size size;
  final ViewerLayerMap map;
  final bool locked;
  final bool creating;
  final Map<String, BridgeScalar?> held;
  final Map<String, double> values;
  final List<bool> corners;

  const _CropGuide(
      {required super.key,
      required this.owner,
      required this.target,
      required this.effect,
      required this.size,
      required this.map,
      required this.locked,
      required this.creating,
      required this.held,
      required this.values,
      required this.corners});

  Rect get rect => cropRect(size, (id) => values[id]!);

  double get radius => values['radius']!.clamp(0.0, rect.shortestSide / 2);
  Offset screen(Offset point) => map.toScreen(point.dx, point.dy);

  @override
  State<_CropGuide> createState() => _CropGuideState();
}

class _CropGuideState extends State<_CropGuide> {
  final _editor = EffectStackEditor();
  _CropGuide? _start;
  Offset _down = Offset.zero;
  int _frame = 0;
  Map<String, BridgeEffectValue> _pending = {};

  @override
  void dispose() {
    _editor.clear();
    super.dispose();
  }

  void _cancel() {
    _start = null;
    _pending = {};
    _editor.clear();
  }

  void _begin(List<String> rows, Offset at) {
    final t = widget.target;
    final wired =
        drivenParamsOf(t.clip == null ? t.layer : t.layer.forGraph(t.clip));
    if (rows.any((id) => wired.containsKey('${widget.effect}/$id'))) return;
    _editor.creatingCrop = widget.creating;
    _start = widget;
    _frame = widget.owner.uiState.playheadFrame.value;
    _down = at;
  }

  void _move(List<String> rows, Offset at) {
    final g = _start;
    if (g == null) return;
    final local = (context.findRenderObject() as RenderBox).globalToLocal;
    final d = g.map.layerOf(local(at)) - g.map.layerOf(local(_down));
    final ui = g.owner.uiState;
    final t = g.target;
    if (ui.playheadFrame.value != _frame || widget.locked) return _cancel();
    final rect = g.rect;
    for (final id in rows) {
      final corner = g.corners.indexOf(true);
      final v = switch (id) {
        'left' =>
          (rect.left + d.dx).clamp(0.0, rect.right) * 100 / g.size.width,
        'right' => (g.size.width - rect.right - d.dx)
                .clamp(0.0, g.size.width - rect.left) *
            100 /
            g.size.width,
        'top' =>
          (rect.top + d.dy).clamp(0.0, rect.bottom) * 100 / g.size.height,
        'bottom' => (g.size.height - rect.bottom - d.dy)
                .clamp(0.0, g.size.height - rect.top) *
            100 /
            g.size.height,
        _ => (g.radius +
                (corner.isOdd ? -d.dx : d.dx) +
                (corner > 1 ? -d.dy : d.dy))
            .clamp(0.0, rect.shortestSide / 2),
      };
      final was = g.held[id] ?? BridgeScalar.static_(g.values[id]!);
      final value = BridgeEffectValue.float(
          viewerValue(ui, effectPath(t.path, '${g.effect}'), was, v.toDouble(),
              onClock(g.owner.comp, t.layer), _frame));
      _pending[id] = value;
      _editor.live(g.owner.comp, t.layer, g.effect, id, value,
          frame: _frame, scale: ui.viewerScale, clip: t.clip);
    }
  }

  void _end() {
    final g = _start;
    if (g == null ||
        _pending.isEmpty ||
        g.owner.uiState.playheadFrame.value != _frame) {
      return _cancel();
    }
    _editor.writeAll(g.target.layer, g.effect, _pending, clip: g.target.clip);
    _start = null;
    _pending = {};
    g.owner.onChanged();
  }

  Widget _grip(Offset point, List<String> rows, MouseCursor cursor) {
    const side = gizmoAnchorSlop;
    final center = widget.screen(point);
    final locked = widget.locked ||
        rows.any((id) => widget.held[id] is BridgeScalar_Expression);
    final t = ThemeScope.of(context).theme;
    final round = rows.first == 'radius';
    return Positioned(
      key: ValueKey('viewer-crop-${widget.effect}-${rows.join("-")}'),
      left: center.dx - side / 2,
      top: center.dy - side / 2,
      width: side,
      height: side,
      child: MouseRegion(
        cursor: locked ? SystemMouseCursors.forbidden : cursor,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onPanDown:
              locked ? null : (event) => _begin(rows, event.globalPosition),
          onPanUpdate:
              locked ? null : (event) => _move(rows, event.globalPosition),
          onPanEnd: locked ? null : (_) => _end(),
          onPanCancel: _cancel,
          child: Center(
              child: Container(
            width: round ? 9 : 7,
            height: round ? 9 : 7,
            decoration: BoxDecoration(
              color: round ? widget.owner.colour : t.surface0,
              border: Border.all(
                  color: locked
                      ? t.port.number
                      : round
                          ? t.surface0
                          : widget.owner.colour),
              shape: round ? BoxShape.circle : BoxShape.rectangle,
            ),
          )),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final r = widget.rect;
    final corners = [r.topLeft, r.topRight, r.bottomLeft, r.bottomRight];
    if (r.width < 0 || r.height < 0) return const SizedBox.shrink();
    if (corners.any((c) => !widget.map.inFront(c.dx, c.dy))) {
      return const SizedBox.shrink();
    }
    final index = widget.corners.indexOf(true);
    final a = widget.screen(r.topLeft);
    final scale = math.min(
        (widget.screen(r.topLeft + const Offset(1, 0)) - a).distance,
        (widget.screen(r.topLeft + const Offset(0, 1)) - a).distance);
    final pad = 15 / scale;
    final inset = pad + widget.radius / 2;
    return Positioned.fill(
        child: Stack(clipBehavior: Clip.none, children: [
      if (!r.isEmpty)
        Positioned.fill(
            child: IgnorePointer(
                child: CustomPaint(painter: _CropOutline(widget)))),
      _grip(r.topLeft, const ['left', 'top'],
          SystemMouseCursors.resizeUpLeftDownRight),
      _grip(r.topRight, const ['right', 'top'],
          SystemMouseCursors.resizeUpRightDownLeft),
      _grip(r.bottomLeft, const ['left', 'bottom'],
          SystemMouseCursors.resizeUpRightDownLeft),
      _grip(r.bottomRight, const ['right', 'bottom'],
          SystemMouseCursors.resizeUpLeftDownRight),
      _grip(r.centerLeft, const ['left'], SystemMouseCursors.resizeLeftRight),
      _grip(r.centerRight, const ['right'], SystemMouseCursors.resizeLeftRight),
      _grip(r.topCenter, const ['top'], SystemMouseCursors.resizeUpDown),
      _grip(r.bottomCenter, const ['bottom'], SystemMouseCursors.resizeUpDown),
      if (index >= 0 && !r.isEmpty && r.shortestSide > 2 * pad)
        _grip(
            corners[index] +
                Offset(
                    index.isOdd ? -inset : inset, index > 1 ? -inset : inset),
            const ['radius'],
            SystemMouseCursors.move),
    ]));
  }
}

class _CropOutline extends CustomPainter {
  final _CropGuide guide;
  const _CropOutline(this.guide);

  @override
  void paint(Canvas canvas, Size size) {
    final r = guide.rect;
    final path = Path();
    void corner(int i, Offset center, Offset incoming, Offset outgoing) {
      final radius = guide.corners[i] ? guide.radius : 0.0;
      final a = guide.screen(center + incoming * radius);
      final b = guide.screen(center);
      final c = guide.screen(center + outgoing * radius);
      if (i == 0) {
        path.moveTo(a.dx, a.dy);
      } else {
        path.lineTo(a.dx, a.dy);
      }
      if (radius > 0) path.conicTo(b.dx, b.dy, c.dx, c.dy, math.sqrt1_2);
    }

    const right = Offset(1, 0), down = Offset(0, 1);
    corner(0, r.topLeft, down, right);
    corner(1, r.topRight, -right, down);
    corner(3, r.bottomRight, -down, -right);
    corner(2, r.bottomLeft, right, -down);
    path.close();
    canvas.drawPath(
        path,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.25
          ..color = guide.owner.colour);
  }

  @override
  bool shouldRepaint(_CropOutline old) => guide != old.guide;
}
