
import 'package:flutter/widgets.dart' show Matrix4;
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/gradient_ramp.dart';
import 'package:lumit_flutter/panels/viewer_layer_map.dart';
import 'package:lumit_flutter/panels/viewer_ramp_points.dart';
import 'package:lumit_flutter/panels/viewer_stage.dart' show parentMatrix;
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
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

  test('a 2D parent\'s hidden tilt and depth never reach a 3D child', () {
    BridgeLayerEntry entry(
        {required bool threeD, UuidValue? parent, double tilt = 0}) {
      final id = UuidValue.fromString(const Uuid().v4());
      BridgeScalar v(double x) => BridgeScalar.static_(x);
      return BridgeLayerEntry(
        layer: LayerReference(
            internalprojectId: id, internalcompId: id, internallayerId: id),
        info: BridgeLayerInfo(
          pitchFollowsSpeed: false,
          sends: const [],
          audioGainDb: 0,
          automationMode: BridgeAutomationMode.read,
          soloSafe: false,
          name: 'Layer',
          kind: BridgeLayerKind.nullLayer,
          switches: BridgeLayerSwitches(
            visible: true,
            audible: true,
            locked: false,
            solo: false,
            threeD: threeD,
            fx: true,
            motionBlur: false,
            collapse: false,
            shy: false,
            acceptsLights: true,
          ),
          blend: 0,
          span: const BridgeSpan(
            inPoint: BridgeRational(num: 0, den: 1),
            outPoint: BridgeRational(num: 1, den: 1),
            startOffset: BridgeRational(num: 0, den: 1),
          ),
          inFrame: 0,
          outFrame: 10,
          clipFrames: const [],
          clips: const [],
          parent: parent,
          transform: BridgeTransform(
            orient: BridgeOrient.off,
            anchorX: v(50),
            anchorY: v(50),
            positionX: v(400),
            positionY: v(300),
            positionZ: v(tilt == 0 ? 0 : 250),
            scaleX: v(100),
            scaleY: v(100),
            rotation: v(15),
            rotationX: v(tilt),
            rotationY: v(0),
            opacity: v(100),
          ),
          axisModes: const BridgeAxisModes(
            anchor: BridgeAxisMode.combined,
            position: BridgeAxisMode.combined,
            scale: BridgeAxisMode.linked,
          ),
          effects: const [],
          styles: const [],
          drivers: const [],
          collapseForced: false,
          label: 0,
          masks: const [],
          paint: const [],
          shapeContents: const [],
          markers: const [],
          flow: false,
          flowInputRate: v(0),
          trackCorrected: false,
          textAnimators: const [],
          volumeDb: v(0),
          pan: v(0),
          wired: false,
        ),
      );
    }

    Matrix4? under(BridgeLayerEntry up) {
      final child = entry(threeD: true, parent: up.layer.internallayerId);
      return parentMatrix(
        child,
        {up.layer.internallayerId: up},
        (e) => e.info.transform,
        (s, _, __) => (s as BridgeScalar_Static).field0,
      );
    }

    expect(under(entry(threeD: false, tilt: 60))!.storage,
        under(entry(threeD: false))!.storage);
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
