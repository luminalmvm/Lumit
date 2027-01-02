import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/layer_fit.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  test('a pinned layer is drawn over its surface, and let go where it was', () {
    final p = freshProject();
    final ui = p.uiState;
    final comp = p.state.project!.newComposition(name: 'Wall');
    final clip = comp.addPrecompLayer(
        comp: p.state.project!.newComposition(name: 'Shot'));
    ui.setSelectedComp(comp);
    final sign = comp.addSolidLayer();
    ui.model.refresh();

    const wall = [
      (420.0, 210.0),
      (900.0, 260.0),
      (880.0, 560.0),
      (400.0, 640.0)
    ];
    final surface = clip.addTrackSurface(
        frame: 0, name: 'Surface 1', colour: 1, corners: wall, reach: 80);
    ui.model.refresh();
    ui.pointTracking.pin([sign], clip, surface);
    ui.model.refresh();

    BridgeLayerEntry entry() => ui.model.byId(sign.internallayerId)!;
    expect(entry().info.follows?.pinned, isTrue);
    final box = shownFrame(entry(), ui, comp);
    final map = mapInComp(entry(), ui, comp);
    for (final (i, at) in [
      box.topLeft,
      box.topRight,
      box.bottomRight,
      box.bottomLeft
    ].indexed) {
      final (x, y) = wall[i];
      expect((map.toScreen(at.dx, at.dy) - Offset(x, y)).distance,
          lessThan(0.01));
    }

    final middle = map.toScreen(box.center.dx, box.center.dy);
    ui.pointTracking.detach(sign);
    ui.model.refresh();
    expect(entry().info.follows, isNull);
    final freed = mapInComp(entry(), ui, comp);
    expect(
        (freed.toScreen(box.center.dx, box.center.dy) - middle).distance,
        lessThan(0.01));
  });
}
