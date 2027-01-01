
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/gradient_ramp.dart';
import 'package:lumit_flutter/panels/viewer_layer_map.dart';
import 'package:lumit_flutter/panels/viewer_ramp_points.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

void expectOffset(Offset a, Offset b, {double eps = 1e-9}) {
  expect((a.dx - b.dx).abs() < eps, isTrue, reason: 'dx: ${a.dx} vs ${b.dx}');
  expect((a.dy - b.dy).abs() < eps, isTrue, reason: 'dy: ${a.dy} vs ${b.dy}');
}

void main() {
  group('ViewerLayerMap.toScreen / layerOf', () {
    test('rotation by 90 degrees rotates the offset', () {
      final m = ViewerLayerMap.of(
        positionX: 0,
        positionY: 0,
        anchorX: 0,
        anchorY: 0,
        scaleXPercent: 100,
        scaleYPercent: 100,
        rotationDegrees: 90,
        origin: Offset.zero,
        viewScale: 1,
      );
      expectOffset(m.toScreen(10, 0), const Offset(0, 10), eps: 1e-9);
      expectOffset(m.layerOf(const Offset(0, 10)), const Offset(10, 0),
          eps: 1e-9);
    });

    test('full round trip under scale + rotation + anchor + view', () {
      final m = ViewerLayerMap.of(
        positionX: 300,
        positionY: 220,
        anchorX: 40,
        anchorY: 30,
        scaleXPercent: 150,
        scaleYPercent: 80,
        rotationDegrees: 33,
        origin: const Offset(12, 7),
        viewScale: 1.7,
      );
      for (final p in const [
        Offset(0, 0),
        Offset(120, 60),
        Offset(-30, 200),
      ]) {
        final back = m.layerOf(m.toScreen(p.dx, p.dy));
        expectOffset(back, p, eps: 1e-6);
      }
    });
  });

  group('A flat layer pinned to a leaning surface', () {
    const wall = (
      a: 0.9,
      b: 0.1,
      c: -0.2,
      d: 1.1,
      e: 140.0,
      f: 60.0,
      g: 0.0008,
      h: -0.0005,
      i: 1.0,
    );
    ViewerLayerMap map({
      double x = 200,
      double y = 150,
      double scaleX = 120,
      double scaleY = 90,
      ParentPlacement parent = wall,
    }) =>
        ViewerLayerMap.of(
          positionX: x,
          positionY: y,
          anchorX: 50,
          anchorY: 30,
          scaleXPercent: scaleX,
          scaleYPercent: scaleY,
          rotationDegrees: 20,
          origin: const Offset(12, 7),
          viewScale: 0.5,
          parent: parent,
        );

    test('goes through the surface and back, without being a 3D layer', () {
      final m = map();
      expect((m.leans, m.projected), (true, false));
      const w = 0.0008 * 200 - 0.0005 * 150 + 1;
      expectOffset(
          m.toScreen(50, 30),
          const Offset(12, 7) +
              const Offset((0.9 * 200 - 0.2 * 150 + 140) / w,
                      (0.1 * 200 + 1.1 * 150 + 60) / w) *
                  0.5);
      for (final p in const [Offset.zero, Offset(100, 60), Offset(-40, 90)]) {
        expectOffset(m.layerOf(m.toScreen(p.dx, p.dy)), p, eps: 1e-6);
      }
    });

    test('a dragged handle and a dragged layer stay under the pointer', () {
      const to = Offset(210, 190);
      final m = map();
      final (sx, sy) =
          m.scaleForHandle(dxFromAnchor: 50, dyFromAnchor: 30, pointer: to);
      expectOffset(map(scaleX: sx, scaleY: sy).toScreen(100, 60), to,
          eps: 1e-6);
      final from = m.toScreen(50, 30);
      final step = m.positionStep((to - from) / 0.5);
      expectOffset(map(x: 200 + step.dx, y: 150 + step.dy).toScreen(50, 30), to,
          eps: 1e-6);
    });

    test('carries what is inside it, seen from nearer or not', () {
      for (final parent in [
        wall,
        (a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 9.0, f: 4.0, g: 0.0, h: 0.0, i: 2.0)
      ]) {
        final outer = map(parent: parent);
        final inner = ViewerLayerMap.of(
          positionX: 0,
          positionY: 0,
          anchorX: 0,
          anchorY: 0,
          scaleXPercent: 100,
          scaleYPercent: 100,
          rotationDegrees: 0,
          origin: outer.origin,
          viewScale: outer.viewScale,
          parent: outer.carry(unmoved),
        );
        expectOffset(inner.toScreen(70, 20), outer.toScreen(70, 20), eps: 1e-6);
      }
    });
  });

  group('A 3D layer seen through a camera', () {
    const rows = <double>[1, 0, 0.96, 0, 0, 1, 0.54, 0, 0, 0, 0.001, 1];
    ViewerLayerMap map({double z = 0, double tilt = 0}) => ViewerLayerMap.of(
          positionX: 700,
          positionY: 400,
          anchorX: 50,
          anchorY: 30,
          scaleXPercent: 120,
          scaleYPercent: 90,
          rotationDegrees: 20,
          origin: const Offset(12, 7),
          viewScale: 0.5,
          depth: ViewerDepth(
              view: () => rows, z: z, rotationX: tilt, rotationY: tilt / 2),
        );

    test('lands where the flat map does on the plane the camera sees 1:1', () {
      final flat = ViewerLayerMap.of(
        positionX: 700,
        positionY: 400,
        anchorX: 50,
        anchorY: 30,
        scaleXPercent: 120,
        scaleYPercent: 90,
        rotationDegrees: 20,
        origin: const Offset(12, 7),
        viewScale: 0.5,
      );
      for (final p in const [Offset(0, 0), Offset(100, 60), Offset(-20, 80)]) {
        expectOffset(map().toScreen(p.dx, p.dy), flat.toScreen(p.dx, p.dy),
            eps: 1e-9);
      }
    });

    test('a tilted layer pushed back comes back from the screen', () {
      final m = map(z: 800, tilt: 35);
      for (final p in const [Offset(0, 0), Offset(100, 60), Offset(-20, 80)]) {
        final screen = m.toScreen(p.dx, p.dy);
        expectOffset(m.layerOf(screen), p, eps: 1e-6);
        expect(m.depthAt(screen)! - m.depthOf(p.dx, p.dy), closeTo(0, 1e-9));
      }
      expect(m.depthOf(50, 30), greaterThan(1));
    });

    test('a gradient has no place past the layer\'s horizon', () {
      final id = UuidValue.fromString(const Uuid().v4());
      final m = ViewerLayerMap.of(
        positionX: 960,
        positionY: 800,
        anchorX: 0,
        anchorY: 0,
        scaleXPercent: 100,
        scaleYPercent: 100,
        rotationDegrees: 0,
        origin: Offset.zero,
        viewScale: 0.5,
        depth: ViewerDepth(
            view: () => rows, z: 0, rotationX: -75, rotationY: 0),
      );
      const stop = RampStop(
          position: 0, colour: BridgeColourRgba(r: 1, g: 0, b: 0, a: 1));
      final line = RampLine(
        id: '',
        layer: LayerReference(
            internalprojectId: id, internalcompId: id, internallayerId: id),
        item: id,
        outline: false,
        locked: false,
        ramp: const GradientRamp(start: stop, end: stop),
        lit: null,
        map: m,
        from: Offset.zero,
        to: const Offset(0, -700),
      );
      final from = line.at(0), to = line.at(100);
      expect(line.placeOf(to), closeTo(100, 1e-6));
      expect(line.placeOf(to + (to - from) * 20), isNull);
    });
  });

  group('panBehindPosition', () {
    test('90 degrees rotates the anchor delta before adding', () {
      final p = panBehindPosition(
        oldAnchor: const Offset(0, 0),
        newAnchor: const Offset(10, 0),
        position: const Offset(0, 0),
        scaleXPercent: 100,
        scaleYPercent: 100,
        rotationDegrees: 90,
      );
      expectOffset(p, const Offset(0, 10), eps: 1e-9);
    });
  });

  group('scaleForHandle', () {
    test('scale-handle solve is consistent with toScreen under rotation', () {
      final m = ViewerLayerMap.of(
        positionX: 200,
        positionY: 100,
        anchorX: 25,
        anchorY: 15,
        scaleXPercent: 100,
        scaleYPercent: 100,
        rotationDegrees: 40,
        origin: const Offset(3, 9),
        viewScale: 1.3,
      );
      const cornerX = 90.0, cornerY = 70.0;
      const wantSx = 175.0, wantSy = 60.0;
      final scaled = ViewerLayerMap.of(
        positionX: 200,
        positionY: 100,
        anchorX: 25,
        anchorY: 15,
        scaleXPercent: wantSx,
        scaleYPercent: wantSy,
        rotationDegrees: 40,
        origin: const Offset(3, 9),
        viewScale: 1.3,
      );
      final pointer = scaled.toScreen(cornerX, cornerY);
      final (sx, sy) = m.scaleForHandle(
        dxFromAnchor: cornerX - 25,
        dyFromAnchor: cornerY - 15,
        pointer: pointer,
      );
      expect(sx, closeTo(wantSx, 1e-6));
      expect(sy, closeTo(wantSy, 1e-6));
    });
  });
}
