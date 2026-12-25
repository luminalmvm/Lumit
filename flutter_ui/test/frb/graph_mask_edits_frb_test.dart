import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_channels.dart';
import 'package:lumit_flutter/panels/graph_edits.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show MaskValue;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  BridgeScalar keyed(double a, double b) => BridgeScalar.keyframed([
        for (final (s, v) in [(0, a), (1, b)])
          BridgeKeyframe(
            time: BridgeRational(num: s, den: 1),
            value: v,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
      ]);

  test('curves on a mask and its layer land as one undo step', () {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    comp.addSolidLayer();
    final layer = comp.getLayers().single;
    final maskId = UuidValue.fromString(const Uuid().v4());
    layer.addMask(
      mask: BridgeMask(
        id: maskId,
        name: 'Mask',
        vertices: const [
          BridgeVertex(
              x: 0, y: 0, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
          BridgeVertex(
              x: 100, y: 0, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
          BridgeVertex(
              x: 100, y: 80, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
        ],
        closed: true,
        inverted: false,
        opacity: keyed(100, 50),
        mode: BridgeMaskMode.add,
        feather: keyed(0, 10),
        vertexFeather: const [],
        expansion: const BridgeScalar.static_(0),
        pathKeys: const [],
      ),
    );

    layer.setTransform(
        prop: BridgeTransformProp.opacity, value: keyed(100, 0));
    final masks = '${layer.internallayerId}/masks/$maskId';
    final channels = graphChannels(
        layers: [comp.getModel().layers.single],
        selected: [
          '$masks/opacity',
          '$masks/feather',
          '${layer.internallayerId}/transform/opacity',
        ]);
    expect(channels, hasLength(3));
    commitChannelEdits({
      for (final c in channels)
        c: switch (c.maskValue) {
          MaskValue.opacity => keyed(20, 30),
          null => keyed(60, 40),
          _ => keyed(4, 6),
        },
    });

    double first(BridgeScalar s) =>
        (s as BridgeScalar_Keyframed).field0.first.value;
    final mask = layer.getMasks().single;
    expect(first(mask.opacity), 20);
    expect(first(mask.feather), 4);
    expect(first(layer.getTransform().opacity), 60);
    p.state.project!.undo();
    expect(first(layer.getMasks().single.opacity), 100);
    expect(first(layer.getTransform().opacity), 100);
  });
}
