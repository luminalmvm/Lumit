// The shape tools' preview: what a drag shows before it commits.
//
// The regression these guard is a plain one. The preview asked the *selected
// layer* to place every point, so with nothing selected — which is exactly the
// case that makes a shape layer, and most of the reason to pick up a shape tool
// — it drew nothing at all. You dragged, saw nothing, let go, and a shape
// appeared. The painter takes a coordinate space now rather than a layer, and
// there is always a space: the composition's when there is no layer.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_shape_layer.dart';
import 'package:lumit_flutter/panels/viewer_shapes.dart';
import 'package:lumit_flutter/state/tools.dart';

/// A canvas that remembers what it was asked to draw.
///
/// The question these tests ask is "did anything get drawn, and in what?" — not
/// "which pixels changed" — so recording the calls answers it exactly, with no
/// rasteriser and no golden file to keep up to date.
class _RecordingCanvas implements Canvas {
  final List<({Path path, Paint paint})> paths = [];

  @override
  void drawPath(Path path, Paint paint) => paths.add((path: path, paint: paint));

  @override
  void noSuchMethod(Invocation invocation) {}
}

void main() {
  group('the shape preview', () {
    test('places the shape where the drag was, in composition pixels', () {
      final canvas = _RecordingCanvas();
      ShapePreviewPainter(
        tool: ToolMode.shapeRectangle,
        space: ShapeSpace(
          toScreen: (x, y) => Offset(100 + x * 0.5, 50 + y * 0.5),
          ofScreen: (at) => ((at.dx - 100) / 0.5, (at.dy - 50) / 0.5),
        ),
        fill: const Color(0xFF3366CC),
        stroke: null,
        strokeWidth: 0,
        from: const Offset(120, 70),
        to: const Offset(200, 150),
        square: false,
        draft: const PathDraft(),
        penPointer: null,
        handleFrom: null,
        handleTo: null,
        closing: false,
        accent: const Color(0xFF00FF88),
      ).paint(canvas, const Size(400, 300));

      final box = canvas.paths.first.path.getBounds();
      expect(box.left, closeTo(120, 1));
      expect(box.top, closeTo(70, 1));
      expect(box.right, closeTo(200, 1));
      expect(box.bottom, closeTo(150, 1));
    });
  });
}
