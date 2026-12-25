import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/motion_paths.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('the line drawn during a drag is the line the release leaves',
      (tester) async {
    const linear = BridgeSideInterp.linear();
    const eased =
        BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 1 / 3));
    const bent =
        BridgeSideInterp.bezier(BridgeBezierSide(speed: 500, influence: .6));
    const auto = BridgeSideInterp.auto(
        BridgeAutoSide(speed: 0, influence: 1 / 3, clamped: false));
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    comp.addSolidLayer();
    final layer = comp.getLayers().single;
    const props = [
      BridgeTransformProp.positionX,
      BridgeTransformProp.positionY,
      BridgeTransformProp.positionZ,
    ];

    BridgeScalar keyed(List<double> values, BridgeSideInterp side) =>
        BridgeScalar.keyframed([
          for (var i = 0; i < values.length; i++)
            BridgeKeyframe(
                time: comp.timeOfFrame(frame: const [0, 20, 60, 75][i]),
                value: values[i],
                interpIn: side,
                interpOut: side),
        ]);

    var drags = 0;
    void check(String name, BridgeTransform Function(BridgeTransform) edit,
        BridgeMotionPath was) {
      final before = layer.getTransform();
      final after = edit(before);
      final live = motionPathWith(was, after, p.uiState.model.heldFps);
      layer.setTransforms(props: props, values: [
        after.positionX,
        after.positionY,
        after.positionZ,
      ]);
      final kept = layer.motionPath()!;
      List<double> flat(BridgeMotionPath path) => [
            ...path.samples,
            ...path.depths,
            for (final k in path.keys) ...[
              k.x,
              k.y,
              ...?k.handleIn,
              ...?k.handleOut,
            ],
          ];
      final (a, b) = (flat(live), flat(kept));
      expect(a.length, b.length, reason: name);
      for (var i = 0; i < a.length; i++) {
        expect(a[i], closeTo(b[i], 1e-6), reason: '$name, value $i');
      }
      expect(flat(kept), isNot(flat(was)), reason: '$name changed the path');
      p.state.project!.undo();
      drags++;
    }

    p.uiState.setSelectedComp(comp);
    for (final curved in [false, true]) {
      layer.setCurvedPath(curved: curved);
      for (final deep in [false, true]) {
        layer.setSwitch(switch_: BridgeLayerSwitch.threeD, on_: deep);
        for (final (say, x, y) in [
          ('linear', linear, linear),
          ('eased', eased, eased),
          ('bent', bent, bent),
          ('auto', auto, auto),
          ('mixed', bent, linear),
        ]) {
          layer.setTransforms(props: props, values: [
            keyed([300, 900, 1500, 300], x),
            keyed([700, 200, 600, 700], y),
            deep
                ? keyed([0, 250, -100, 0], linear)
                : const BridgeScalar.static_(0),
          ]);
          final path = layer.motionPath()!;
          for (final key in path.keys) {
            final name = '$say, curved $curved, 3D $deep, key ${key.frame}';
            check(
                '$name moved',
                (tf) => transformWithMotionKey(
                    tf, key, Offset(key.x + 90, key.y - 60)),
                path);
            for (final side in HandleSide.values) {
              final h = motionHandleOf(key, side);
              if (h == null) continue;
              for (final link in HandleLink.values) {
                check(
                    '$name ${side.name} ${link.name}',
                    (tf) => transformWithMotionHandle(
                        tf, key, side, Offset(h[0] + 40, h[1] + 130), link),
                    path);
              }
            }
          }
        }
      }
    }
    expect(drags, greaterThan(150));
  });
}
