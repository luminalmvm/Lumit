import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_film_draw.dart';
import 'package:lumit_flutter/panels/viewer_layer_map.dart';

const _comp = Size(1920, 1080);
const _zoom = 2000.0;

ViewerLayerMap _map({List<double>? view, Matrix4? parent}) => ViewerLayerMap.of(
      positionX: 300,
      positionY: 200,
      anchorX: 0,
      anchorY: 0,
      scaleXPercent: 100,
      scaleYPercent: 100,
      rotationDegrees: 0,
      origin: const Offset(40, 30),
      viewScale: 0.5,
      depth: ViewerDepth(
        view: () => view ?? _straight,
        z: -400,
        rotationX: 0,
        rotationY: 0,
        parent: parent,
      ),
    );

const _straight = [
  1.0, 0.0, 960 / _zoom, 0.0,
  0.0, 1.0, 540 / _zoom, 0.0,
  0.0, 0.0, 1 / _zoom, 1.0,
];

void main() {
  test('a point goes under the pointer, as deep as the middle', () {
    const at = Offset(700, 120);
    final point = pathPointAt(_map(), _comp, at)!;
    expect(point.$1, closeTo((700 - 40) / 0.5, 1e-6));
    expect(point.$2, closeTo((120 - 30) / 0.5, 1e-6));
    expect(point.$3, closeTo(0, 1e-6));
  });

  test('a parented layer has its points in its parent\'s space', () {
    final parent = Matrix4.translationValues(500, -100, 250)
      ..rotateY(0.6)
      ..scaleByDouble(2, 2, 2, 1);
    final map = _map(parent: parent);
    const at = Offset(260, 410);
    final point = pathPointAt(map, _comp, at)!;
    final back = map.parentToScreen(point.$1, point.$2, point.$3);
    expect((back - at).distance, lessThan(1e-6));
    final m = parent.storage;
    final z = m[2] * point.$1 + m[6] * point.$2 + m[10] * point.$3 + m[14];
    expect(z, closeTo(0, 1e-6));
  });

  test('nowhere is under the pointer on a flat layer', () {
    final flat = ViewerLayerMap.of(
      positionX: 0,
      positionY: 0,
      anchorX: 0,
      anchorY: 0,
      scaleXPercent: 100,
      scaleYPercent: 100,
      rotationDegrees: 0,
      origin: Offset.zero,
      viewScale: 1,
    );
    expect(pathPointAt(flat, _comp, const Offset(5, 5)), isNull);
  });
}
