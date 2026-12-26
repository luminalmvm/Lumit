import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_channels.dart';
import 'package:lumit_flutter/panels/graph_edits.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart'
    show
        FoldFlowRow,
        FoldMaskValueRow,
        FlowRowKind,
        MaskValue,
        flowPath,
        layerFoldRows,
        masksPath,
        moveLaneKeys;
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

    final entry = comp.getModel().layers.single;
    final rows = layerFoldRows(
      entry: entry,
      open: {
        masksPath('${layer.internallayerId}'),
        masks,
      },
      hasAudio: false,
    ).whereType<FoldMaskValueRow>();
    for (final value in [MaskValue.opacity, MaskValue.feather]) {
      expect(
          moveLaneKeys(writeClips: (_) => fail("unexpected clip write"),
              entry: entry,
              row: rows.firstWhere((r) => r.value == value),
              times: {1: const BridgeRational(num: 2, den: 1)}),
          isTrue);
    }
    final dragged = layer.getMasks().single;
    for (final s in [dragged.opacity, dragged.feather]) {
      expect((s as BridgeScalar_Keyframed).field0.last.time.num, 2);
    }
    p.state.project!.undo();
    p.state.project!.undo();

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

  test('keys on the flow input rate move and draw a curve', () {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    comp.addSolidLayer();
    final layer = comp.getLayers().single;
    layer.setFlowInputRate(value: keyed(12, 24));
    final entry = comp.getModel().layers.single;
    expect(
        moveLaneKeys(writeClips: (_) => fail("unexpected clip write"),
            entry: entry,
            row: FoldFlowRow(FlowRowKind.inputRate,
                rate: entry.info.flowInputRate, params: entry.info.flow!, depth: 1),
            times: {1: const BridgeRational(num: 2, den: 1)}),
        isTrue);
    final channel = graphChannels(
        layers: [comp.getModel().layers.single],
        selected: ['${flowPath('${layer.internallayerId}')}/inputRate']).single;
    commitChannelEdits({channel: keyed(6, 8)});
    expect(
        (layer.getInfo().flowInputRate as BridgeScalar_Keyframed)
            .field0
            .last
            .value,
        8);
  });

  test('an edit over a locked layer and another keeps the other', () {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    comp.addSolidLayer();
    comp.addSolidLayer();
    for (final layer in comp.getLayers()) {
      layer.setTransform(
          prop: BridgeTransformProp.opacity, value: keyed(100, 0));
    }
    comp.getLayers().first.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
    final layers = comp.getModel().layers;
    commitChannelEdits({
      for (final c in graphChannels(layers: layers, selected: [
        for (final e in layers) '${e.layer.internallayerId}/transform/opacity',
      ]))
        c: keyed(60, 40),
    });
    expect([
      for (final e in comp.getModel().layers)
        (e.info.transform.opacity as BridgeScalar_Keyframed).field0.first.value,
    ], [
      100,
      60
    ]);
  });
}
