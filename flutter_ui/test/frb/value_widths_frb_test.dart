import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/animation_lane_controls.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/widgets/angle_dial.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';
import 'timeline_panel_frb_test.dart' show openFold;

void main() {
  setUpAll(initEngineForTests);

  for (final (name, panel, size) in [
    ('Effect controls', const EffectControlsPanelFrb(), const Size(460, 1000)),
    ('Timeline', const TimelinePanelFrb(), const Size(1280, 900)),
  ]) {
    testWidgets('every value in the $name is the same width', (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addSolidLayer();
      for (final effect in ['drop_shadow', 'transform']) {
        layer.addEffect(name: effect);
      }
      p.uiState
        ..setSelectedComp(comp)
        ..setSelection([layer]);
      p.uiState.workspace.interface.transformInEffectControls = true;
      p.uiState.model.refresh();
      for (final property in ['scaleX', 'opacity']) {
        final id = UuidValue.fromString(const Uuid().v4());
        expect(
            changeLanes(
                p.uiState,
                '${layer.internallayerId}/transform/$property',
                (lanes, _) => lanes.add(BridgeAnimationLane(
                    id: id,
                    name: '',
                    enabled: true,
                    linked: false,
                    blend: BridgeLaneBlend.additive,
                    value: const BridgeScalar.static_(0),
                    weight: const BridgeScalar.static_(100)))),
            isTrue);
      }
      p.uiState.model.refresh();
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
          child: panel, state: p.state, uiState: p.uiState, size: size));
      await tester.pump();
      if (panel is TimelinePanelFrb) {
        final id = layer.internallayerId;
        await openFold(tester, id);
        for (final path in [
          'transform',
          for (final e in layer.getEffects()) 'effects/${e.id()}',
        ]) {
          await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$id/$path')));
          await tester.pump();
        }
      }

      final angles = find.byType(TurnsAndDegreesField);
      expect(angles, findsAtLeast(3));
      for (final e in angles.evaluate()) {
        expect(e.size!.width, valueCellWidth);
      }
      final wells = find
          .byType(DragValueField)
          .evaluate()
          .where((e) =>
              !(e.widget as DragValueField).bare &&
              e.findAncestorWidgetOfExactType<TurnsAndDegreesField>() == null)
          .toList();
      expect(wells.length, greaterThan(8));
      expect(
          wells.where((e) => '${e.widget.key}'.contains('animation-')).length, 3);
      for (final e in wells) {
        expect(e.size!.width, valueCellWidth, reason: '${e.widget.key}');
      }
    }, skip: !engineAvailable);
  }
}
