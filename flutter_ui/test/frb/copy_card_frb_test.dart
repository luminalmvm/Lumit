import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/control_rows.dart';
import 'package:lumit_flutter/panels/properties_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/template.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('undo while typing in a copy takes back the typing alone',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final inner = project.newComposition(name: 'Title');
    final words = inner.addTextLayer();
    final control = inner.addControls(rows: [layerControlRow(BridgeRowKind.text, words.internallayerId, 'Words')]).single;
    final outer = project.newComposition(name: 'Scene');
    final copy = outer.addPrecompLayer(comp: inner);
    final steps = project.appliedSteps();
    copy.rename(name: 'Mine');
    expect(project.appliedSteps(), steps + 1);

    p.uiState.setSelectedComp(outer);
    p.uiState.selectedLayer.value = copy;
    p.uiState.model.refresh();
    await tester.pumpWidget(hostPanel(
        state: p.state, uiState: p.uiState, child: const PropertiesPanelFrb()));
    await settleFrb(tester, minRounds: 4);
    final box = find.descendant(
        of: find.byKey(ValueKey<String>('copy-words-row-$control')),
        matching: find.byType(EditableText));
    await tester.tap(box);
    await tester.pump();
    for (final text in ['C', 'Ch', 'Cha']) {
      p.state.settleHistory(typing: false);
      await tester.enterText(box, text);
      await tester.pump();
    }
    p.state.undo();
    await tester.pump();
    expect(project.appliedSteps(), steps + 1);
    expect(copy.getName(), 'Mine');
    await tester.pump(const Duration(seconds: 1));
  }, skip: !engineAvailable);
}
