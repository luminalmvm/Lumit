import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/timeline_layer_menu_frb.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/state/source_asks.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('Move out of group takes every selected layer', (tester) async {
    final p = freshProject();
    final ui = p.uiState;
    final comp = p.state.project!.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    final layers = [for (var i = 0; i < 3; i++) comp.addSolidLayer()];
    comp.groupLayers(
        layerIds: [for (final l in layers) l.internallayerId], name: 'Group');
    ui.model.refresh();
    ui.setSelection([layers[0], layers[1]]);
    late BuildContext context;
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: ui,
      child: Builder(builder: (c) {
        context = c;
        return const SizedBox();
      }),
    ));
    final entry = ui.model.layers.firstWhere(
        (e) => e.layer.internallayerId == layers[0].internallayerId);
    layerMenuEntries(context, p.state, ui, entry)
        .firstWhere((e) => e.label == l10n.moveOutOfGroup)
        .onPressed!();
    expect(ui.model.groups.single.members, [layers[2].internallayerId]);
  });

  testWidgets('a nested composition is asked for sound after a change in it',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final inner = project.newComposition(name: 'Inner');
    final outer = project.newComposition(name: 'Outer');
    outer.addPrecompLayer(comp: inner);
    p.uiState.setSelectedComp(outer);
    p.uiState.model.refresh();
    late BuildContext context;
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      child: Builder(builder: (c) {
        context = c;
        return const SizedBox();
      }),
    ));
    final asks = SourceAsks();
    final entry = p.uiState.model.layers.single;
    bool due() => asks.due(context, entry, settled: false);
    void change(ItemReference item) => p.state.handleChange(ScopedChange(
        project: project, item: item, items: false, local: true));
    expect(due(), isTrue);
    expect(due(), isFalse);
    change(ItemReference.composition(outer));
    expect(due(), isFalse);
    change(ItemReference.composition(inner));
    expect(due(), isTrue);
  });
}
