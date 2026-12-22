import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);
  testWidgets('Pixfrantu applies a searched look in one undo step',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    layer.addEffect(name: 'pixfrantu');
    p.uiState
      ..setSelectedComp(comp)
      ..selectedLayer.value = layer;
    p.uiState.model.refresh();
    final effect = layer.getEffects().single;
    final names = effect.presetNames();
    expect(names, hasLength(40));
    BridgeEffectValue read(String id) => layer
        .getEffects()
        .single
        .getInfo()
        .values
        .firstWhere((r) => r.id == id)
        .value;
    final original = read('warp_distance');
    await tester.pumpWidget(hostPanel(
      child: const EffectControlsPanelFrb(),
      state: p.state,
      uiState: p.uiState,
    ));
    await tester.pump();
    Future<void> selectLook([String name = 'Bad sector']) async {
      await tester
          .tap(find.byKey(ValueKey<String>('fx-choice-${effect.id()}-preset')));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(EditableText).last, name.toLowerCase());
      await tester.pumpAndSettle();
      await tester.tap(find.text(name).last);
      await tester.pumpAndSettle();
    }

    await selectLook();
    expect(read('preset'), const BridgeEffectValue.choice(1));
    expect(read('blur_on'), const BridgeEffectValue.bool(true));
    final curve = (read('warp_distance') as BridgeEffectValue_Float).field0;
    final keys = (curve as BridgeScalar_Keyframed).field0;
    expect(keys.map((k) => k.value), [0, 80, 0]);
    final end = keys.last.time;
    expect(end.num / end.den, closeTo(0.55171875, 1e-8));
    p.uiState.playheadFrame.value = 12;
    await tester.pumpAndSettle();
    await selectLook();
    final moved = (read('warp_distance') as BridgeEffectValue_Float).field0;
    final start = (moved as BridgeScalar_Keyframed).field0.first.time;
    expect(start.num, greaterThan(0));
    project.undo();
    expect((read('warp_distance') as BridgeEffectValue_Float).field0, curve);
    project.undo();
    expect(read('preset'), const BridgeEffectValue.choice(0));
    expect(read('warp_distance'), original);
    p.uiState.model.refresh();
    await tester.pumpAndSettle();
    for (final name in names.skip(33)) {
      await selectLook(name);
      expect(read('preset'), BridgeEffectValue.choice(names.indexOf(name)));
    }
    await selectLook('Standard');
    expect(read('preset'), const BridgeEffectValue.choice(0));
    for (final i in [...List.generate(names.length - 1, (i) => i + 1), 0]) {
      layer.applyEffectPreset(
          effect: layer.getEffects().single, preset: i, atFrame: 12);
      expect(read('preset'), BridgeEffectValue.choice(i), reason: names[i]);
    }
    expect(read('warp_distance'), original);
  });
}
