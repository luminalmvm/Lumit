import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a frame of a new project asks for its own Stabilise analysis',
      (tester) async {
    final project = freshProject().state.project!;
    BridgeKeyframe key(int at, double value) => BridgeKeyframe(
        time: BridgeRational(num: at, den: 1),
        value: value,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear());
    final shot = project.newComposition(name: 'Shot');
    shot.addTextLayer().setTransforms(props: [
      BridgeTransformProp.rotation
    ], values: [
      BridgeScalar.keyframed([key(0, 0), key(1, 90)])
    ]);
    final comp = project.newComposition(name: 'Comp');
    comp.addPrecompLayer(comp: shot).addEffect(name: 'stabilise');

    Future<List<int>> frame() async => (await tester
            .runAsync(() => comp.thumbnail(frame: 12, maxEdge: 160)))!
        .rgba;
    final asShot = await frame();
    var steadied = false;
    for (var i = 0; i < 100 && !steadied; i++) {
      await tester
          .runAsync(() => Future<void>.delayed(const Duration(milliseconds: 100)));
      steadied = !listEquals(await frame(), asShot);
    }
    expect(steadied, isTrue);
  });
}
