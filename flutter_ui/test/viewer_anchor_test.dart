
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_anchor.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/panels/viewer_layer_map.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

void main() {
  LayerBox box({double scale = 100,
          double rotation = 0,
          ViewerDepth? depth,
          List<double>? cube}) =>
      LayerBox(
        layer: LayerReference(
          internalprojectId: UuidValue.fromString(const Uuid().v4()),
          internalcompId: UuidValue.fromString(const Uuid().v4()),
          internallayerId: UuidValue.fromString(const Uuid().v4()),
        ),
        id: UuidValue.fromString(const Uuid().v4()),
        map: ViewerLayerMap.of(
          positionX: 300,
          positionY: 200,
          anchorX: 100,
          anchorY: 50,
          scaleXPercent: scale,
          scaleYPercent: scale,
          rotationDegrees: rotation,
          origin: Offset.zero,
          viewScale: 1,
          depth: depth,
        ),
        cube: cube,
        bounds: const Size(200, 100),
        draggable: true,
        scalable: true,
        rotationDegrees: rotation,
      );

  group('Snapping the pivot', () {
    test('a pivot near a corner lands exactly on it', () {
      final snapped = snapAnchor(const Offset(6, 5), box());
      expect(snapped, Offset.zero);
    });

    test('the distance is measured on screen, not in layer pixels', () {
      expect(snapAnchor(const Offset(6, 5), box(scale: 10)), Offset.zero,
          reason: 'shrunk right down, everything is near everything');
      expect(snapAnchor(const Offset(6, 5), box(scale: 1000)),
          const Offset(6, 5),
          reason: 'blown right up, six layer pixels is half the screen');
    });
  });

  group('The axis lock', () {
    test('a mostly-sideways drag loses its vertical', () {
      expect(constrainToAxis(const Offset(40, 6)), const Offset(40, 0));
    });
  });

  test('a model takes its anchor from its whole box, depth and all', () {
    final model = box(
      rotation: 20,
      depth: ViewerDepth(
        view: () => const [1, 0, 0.3, 0, 0, 1, 0.2, 0, 0, 0, 0.001, 1],
        z: 40,
        rotationX: 30,
        rotationY: -50,
        anchorZ: 5,
      ),
      cube: [
        for (var i = 0; i < 8; i++) ...[
          i & 1 == 0 ? -300.0 : 500.0,
          i & 2 == 0 ? 20.0 : 60.0,
          i & 4 == 0 ? -10.0 : 90.0,
        ],
      ],
    );
    final (anchor, depth) = anchorIn(model, const Offset(0.5, 0.5));
    expect(anchor, const Offset(100, 40));
    expect(depth, 40);

    final (:position, :z) = panBehindFor(model, anchor, depth: depth);
    final (x, y, deep) = model.map.inParent(100, 40, 40);
    expect(position, Offset(x, y));
    expect(z, deep);

    final kept = panBehindFor(model, const Offset(100, 50));
    expect(kept.position.dx, closeTo(300, 1e-9));
    expect(kept.position.dy, closeTo(200, 1e-9));
    expect(kept.z, closeTo(40, 1e-9),
        reason: 'the same anchor leaves Position alone, whatever its depth');
  });
}
