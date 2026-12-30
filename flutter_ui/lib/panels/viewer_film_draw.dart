import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';

import '../l10n/strings.dart';
import '../state/film_draw.dart';
import '../widgets/controls.dart';
import 'viewer_gizmo.dart' show LayerBox;
import 'viewer_gizmo_3d.dart' show Gizmo3d;
import 'viewer_layer_map.dart';

PathPoint? pathPointAt(ViewerLayerMap map, Size comp, Offset at) {
  if (!map.projected) return null;
  final middle = _middleOf(map, comp);
  if (middle == null) return null;
  final view = Gizmo3d.screenAxes(map.parentRows, middle);
  if (view == null) return null;
  final (right, down, _, perScreen) = view;
  final step = (at - map.parentToScreen(middle.$1, middle.$2, middle.$3)) /
      (map.viewScale * perScreen);
  if (!step.isFinite) return null;
  return (
    middle.$1 + right.$1 * step.dx + down.$1 * step.dy,
    middle.$2 + right.$2 * step.dx + down.$2 * step.dy,
    middle.$3 + right.$3 * step.dx + down.$3 * step.dy,
  );
}

PathPoint? _middleOf(ViewerLayerMap map, Size comp) {
  final (x, y) = (comp.width / 2, comp.height / 2);
  final parent = map.depth?.parent;
  if (parent == null) return (x, y, 0);
  final m = Matrix4.tryInvert(parent)?.storage;
  if (m == null) return null;
  return (
    m[0] * x + m[4] * y + m[12],
    m[1] * x + m[5] * y + m[13],
    m[2] * x + m[6] * y + m[14],
  );
}

class ViewerFilmDraw extends StatelessWidget {
  final LumitUiState uiState;
  final Size compSize;
  final List<LayerBox> Function() boxes;
  final double top;

  const ViewerFilmDraw({
    super.key,
    required this.uiState,
    required this.compSize,
    required this.boxes,
    this.top = 0,
  });

  @override
  Widget build(BuildContext context) => Positioned.fill(
        child: ValueListenableBuilder(
          valueListenable: uiState.filmDraw,
          builder: (context, draw, _) => draw == null
              ? const SizedBox.shrink()
              : ListenableBuilder(
                  listenable: draw,
                  builder: (context, _) => _drawing(context, draw),
                ),
        ),
      );

  Widget _drawing(BuildContext context, FilmDraw draw) {
    final t = ThemeScope.of(context).theme;
    final map = boxes()
        .where((box) => box.id == draw.layer.internallayerId && !box.isClip)
        .firstOrNull
        ?.map;
    if (map == null) return const SizedBox.shrink();
    Offset? see(PathPoint p) => map.projected && map.parentInFront(p.$1, p.$2, p.$3)
        ? map.parentToScreen(p.$1, p.$2, p.$3)
        : null;
    void press(Offset at, bool touch) {
      bool on(PathPoint p, double reach) {
        final spot = see(p);
        return spot != null && (spot - at).distance < reach;
      }

      if (draw.canClose && on(draw.points.first, touch ? 22 : 11)) {
        return draw.close();
      }
      if (draw.points.isNotEmpty && on(draw.points.last, touch ? 18 : 7)) {
        if (draw.canFinish) draw.finish();
        return;
      }
      final point = pathPointAt(map, compSize, at);
      if (point != null) draw.add(point);
    }

    return Stack(children: [
      Positioned.fill(
        child: MouseRegion(
          cursor: SystemMouseCursors.precise,
          child: GestureDetector(
            supportedDevices: const {PointerDeviceKind.touch},
            onTapUp: (d) => press(d.localPosition, true),
            child: Listener(
              key: const ValueKey('viewer-film-draw'),
              behavior: HitTestBehavior.opaque,
              onPointerDown: (e) {
                if (e.kind != PointerDeviceKind.touch &&
                    e.buttons == kPrimaryButton) {
                  press(e.localPosition, false);
                }
              },
              child: CustomPaint(
                painter: _PointsPainter(
                  [for (final p in draw.points) see(p)],
                  closes: draw.canClose,
                  accent: t.accent,
                  surface: t.surface0,
                ),
                child: const SizedBox.expand(),
              ),
            ),
          ),
        ),
      ),
      Align(
        alignment: Alignment.topCenter,
        child: Padding(
          padding: EdgeInsets.only(top: 8 + top),
          child: GlassChip(
            key: const ValueKey('viewer-film-draw-tag'),
            padding: const EdgeInsets.fromLTRB(8, 3, 3, 3),
            child: Row(mainAxisSize: MainAxisSize.min, children: [
              Text(l10n.filmPathDrawing,
                  style: t.small.copyWith(color: t.textPrimary)),
              const SizedBox(width: 8),
              HouseButton(
                key: const ValueKey('viewer-film-draw-done'),
                small: true,
                onPressed: draw.canFinish ? draw.finish : null,
                child: Text(l10n.done),
              ),
            ]),
          ),
        ),
      ),
    ]);
  }
}

class _PointsPainter extends CustomPainter {
  final List<Offset?> points;
  final bool closes;
  final Color accent;
  final Color surface;

  _PointsPainter(this.points,
      {required this.closes, required this.accent, required this.surface});

  @override
  void paint(Canvas canvas, Size size) {
    final line = Paint()
      ..color = accent
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.4;
    for (final (i, at) in points.indexed) {
      if (at == null) continue;
      final box = Rect.fromCenter(center: at, width: 8, height: 8);
      canvas.drawRect(
          box, Paint()..color = i == points.length - 1 ? accent : surface);
      canvas.drawRect(box, line);
      if (i == 0 && closes) canvas.drawCircle(at, 9, line);
    }
  }

  @override
  bool shouldRepaint(_PointsPainter old) => true;
}
