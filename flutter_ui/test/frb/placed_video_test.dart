import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/retime_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_layer_menu_frb.dart';
import 'package:lumit_flutter/shell/menu_animation_frb.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show MenuEntry;
import 'package:lumit_flutter/shell/menu_layer_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeRational;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/retime.dart';

import 'frb_test_support.dart';

typedef _Placed = ({
  LumitState state,
  LumitUiState uiState,
  CompositionReference comp,
  LayerReference layer,
});

_Placed _place() {
  final p = freshProject();
  final project = p.state.project!;
  final comp = project.newComposition(name: 'Scene');
  final file = File('../web/src/assets/projects/stack.mp4').absolute;
  comp.addFootageLayer(footage: project.importFootage(path: file.path));
  final layer = comp
      .getLayers()
      .firstWhere((l) => l.getInfo().kind == BridgeLayerKind.sequence);
  p.uiState.setSelectedComp(comp);
  p.uiState.model.refresh();
  p.uiState.setSelection([layer]);
  return (state: p.state, uiState: p.uiState, comp: comp, layer: layer);
}

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a placed video has the rows of a layer that plays a file',
      (tester) async {
    final p = _place();
    final ui = p.uiState;
    BridgeLayerEntry entry() => ui.model.byId(p.layer.internallayerId)!;
    late BuildContext context;
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: ui,
      child: Builder(builder: (c) {
        context = c;
        return const SizedBox();
      }),
    ));
    MenuEntry row(List<MenuEntry> rows, String label) =>
        rows.firstWhere((e) => e.label == label);
    List<MenuEntry> menu() =>
        layerMenuEntries(context, p.state, ui, entry());
    List<MenuEntry> under(String label) => row(menu(), label).children!;

    expect(entry().info.source, isA<ItemReference_Footage>());
    expect(hasLayerWaveform(entry().info), isFalse);
    expect(row(menu(), l10n.menuReplaceSource), isNotNull);
    expect(row(menu(), l10n.menuRevealInProject).onPressed, isNotNull);

    row(under(l10n.controlsAdd), l10n.controlsFootage).onPressed!();
    expect(p.comp.getTemplate()!.controls.single.layerName, entry().info.name);

    row(under(l10n.retime), l10n.menuEnableRetime).onPressed!();
    ui.model.refresh();
    expect(entry().info.clips.single.retimed, isTrue);
    row(under(l10n.retime), l10n.menuDisableRetime).onPressed!();
    ui.model.refresh();
    expect(entry().info.clips.single.retimed, isFalse);

    row(under(l10n.columnSwitches), l10n.menuFlow).onPressed!();
    ui.model.refresh();
    expect(flowRow(p.state, ui).checked, isTrue);

    expect(trackCameraRow(p.state, ui).onPressed, isNotNull);
    stabiliseRow(p.state, ui).onPressed!();
    ui.model.refresh();
    expect(entry().info.effects.single.name, 'stabilise');
    expect(stabiliseRow(p.state, ui).onPressed, isNull);
  });

  testWidgets('Stabilise goes on the clip picked in the NLE timeline',
      (tester) async {
    final p = _place();
    final ui = p.uiState;
    final footage = p.layer.getSourceItem() as ItemReference_Footage;
    BridgeRational secs(int n) => BridgeRational(num: n, den: 1);
    p.comp.cutPlace(
        footage: footage.field0,
        sourceIn: secs(0),
        sourceOut: secs(1),
        atFrame: 0,
        insert: false,
        linked: true);
    ui.model.refresh();
    final row = p.comp.getLayers().first;
    ui.setSelection([row]);
    expect(stabiliseRow(p.state, ui).onPressed, isNull);

    ui.selectTimelineClip(row, row.getClips().single.id);
    stabiliseRow(p.state, ui).onPressed!();
    ui.model.refresh();
    final info = ui.model.byId(row.internallayerId)!.info;
    expect(info.effects, isEmpty);
    expect(info.clips.single.effects.map((e) => e.name), contains('stabilise'));
    expect(stabiliseRow(p.state, ui).onPressed, isNull);
  });

  testWidgets('the Retime panel works on the row of a placed video',
      (tester) async {
    final p = _place();
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      child: const RetimePanelFrb(),
      size: const Size(420, 700),
    ));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('retime-toggle')));
    await tester.pump();
    expect(p.layer.getClips().single.retimed, isTrue);
    await tester.tap(find.byKey(const ValueKey('retime-interp-blend')));
    await tester.pump();
    expect(p.layer.getInterpolation(), BridgeRetimeInterp.blend);
  });
}
