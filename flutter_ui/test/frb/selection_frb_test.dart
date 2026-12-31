import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  test('what goes from a composition goes from the selection', () {
    final p = freshProject();
    final project = p.state.project!;
    final ui = p.uiState;
    final comp = project.newComposition(name: 'Scene');
    final empty = project.newComposition(name: 'Empty');
    final layer = comp.addSolidLayer();
    ui
      ..setSelectedComp(comp)
      ..setSelection([layer])
      ..setSelectedComp(empty)
      ..model.refresh();
    expect(ui.selectedLayers.value, isEmpty);

    ui.setSelectedComp(comp);
    ui.model.refresh();
    ui.setSelection([layer]);
    expect(ui.addEffect(layer, 'blur'), isTrue);
    expect(ui.selectedEffects.value, hasLength(1));
    project.undo();
    ui.model.refresh();
    expect(ui.selectedEffects.value, isEmpty);
    expect(copySelectionFrb(ui), isTrue);

    final other = comp.addSolidLayer();
    ui.model.refresh();
    ui.pickedPart.value = (layer: layer.internallayerId, part: 'part');
    ui.setSelection([other]);
    expect(ui.pickedPart.value, isNull);
  });
}
