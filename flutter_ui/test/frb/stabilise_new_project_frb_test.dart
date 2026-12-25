import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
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
    CompositionReference small(String name) {
      final comp = project.newComposition(name: name);
      final was = comp.getSettings();
      comp.setSettings(
          settings: BridgeCompSettings(
              name: name,
              width: 320,
              height: 180,
              fpsNum: was.fpsNum,
              fpsDen: was.fpsDen,
              duration: const BridgeRational(num: 1, den: 1),
              background: was.background,
              shutterAngle: was.shutterAngle,
              motionBlurSamples: was.motionBlurSamples,
              motionBlurLimit: was.motionBlurLimit));
      return comp;
    }

    final shot = small('Shot');
    shot.addTextLayer().setTransforms(props: [
      BridgeTransformProp.rotation
    ], values: [
      BridgeScalar.keyframed([key(0, 0), key(1, 90)])
    ]);
    final comp = small('Comp');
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
