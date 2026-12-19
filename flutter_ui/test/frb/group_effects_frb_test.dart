
import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_group_row_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/shell/precompose_dialog_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeLayerSwitch;
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Group header effects (frb)', () {
    ({
      LumitState state,
      LumitUiState uiState,
      CompositionReference comp,
      UuidValue groupId,
    }) withGroup({bool dressed = true}) {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      comp.addSolidLayer();
      final ids = [for (final l in comp.getLayers()) l.internallayerId];
      final gid = comp.groupLayers(layerIds: ids, name: 'Band');
      if (dressed) comp.addGroupEffect(group: gid, name: 'blur');
      p.uiState.setSelectedComp(comp);
      return (state: p.state, uiState: p.uiState, comp: comp, groupId: gid);
    }

    Future<void> mount(WidgetTester tester, dynamic p, Widget child) async {
      tester.view.physicalSize = const Size(1600, 700);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1600, 700),
        child: child,
      ));
      await tester.pump();
      await settleFrb(tester, minRounds: 6);
    }

    testWidgets('moving a member down to another group keeps the target still',
        (tester) async {
      final p = withGroup(dressed: false);
      final member = p.comp.getModel().groups.single.members.first;
      final target = p.comp.createLayerGroup(name: 'Destination');
      p.comp.moveGroupEntries(
          entries: [target], target: p.groupId, drop: BridgeGroupDrop.after);
      p.uiState.model.refresh();
      await mount(tester, p, const TimelinePanelFrb());
      final source = find.byWidgetPredicate(
          (w) => w is TimelineEntryDrag && w.entry.id == member);
      final header = find.byKey(ValueKey('tl-group-name-$target'));
      final end = tester.getCenter(header);
      final drag = await tester.startGesture(tester.getCenter(source),
          kind: PointerDeviceKind.mouse);
      await drag.moveBy(const Offset(30, 0));
      await tester.pump();
      expect(tester.getCenter(header), end);
      await drag.moveTo(end);
      await tester.pump();
      await drag.up();
      await tester.pumpAndSettle();
      final groups = p.comp.getModel().groups;
      expect(groups.singleWhere((g) => g.id == target).members, [member]);
      expect(groups.singleWhere((g) => g.id == p.groupId).members,
          isNot(contains(member)));
    });

    testWidgets('duplicating a header keeps its stack and empty descendants '
        'through undo and redo', (tester) async {
      final p = withGroup();
      final child = p.comp.createLayerGroup(name: 'Empty');
      p.comp.moveGroupEntries(
          entries: [child], target: p.groupId, drop: BridgeGroupDrop.inside);
      p.uiState.model.refresh();
      await mount(tester, p, const TimelinePanelFrb());
      await tester.tap(find.byKey(ValueKey('tl-group-name-${p.groupId}')),
          buttons: 2);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('tl-group-menu-duplicate')));
      await tester.pumpAndSettle();

      final copy = p.uiState.selectedGroupHeader.value!;
      final groups = p.comp.getModel().groups;
      final original = groups.singleWhere((g) => g.id == p.groupId);
      final copied = groups.singleWhere((g) => g.id == copy);
      expect(copied.members, hasLength(2));
      expect(copied.members.any(original.members.contains), isFalse);
      expect(copied.effects.single.id, isNot(original.effects.single.id));
      final nested = groups.singleWhere((g) => g.parent == copy);
      expect(nested.id, isNot(child));
      expect(nested.members, isEmpty);
      expect(nested.solo || nested.locked, isFalse);
      p.state.project!.undo();
      expect(p.comp.getModel().groups, hasLength(2));
      expect(p.comp.getLayers(), hasLength(2));
      p.state.project!.redo();
      expect(p.comp.getModel().groups.singleWhere((g) => g.id == copy).members,
          copied.members);
    });

    testWidgets('Precompose on a picked header asks about the group, '
        'whichever way it is opened', (tester) async {
      final p = withGroup(dressed: false);
      await mount(tester, p, const TimelinePanelFrb());
      await tester.tap(find.byKey(ValueKey('tl-group-name-${p.groupId}')));
      // Past the double-click wait, in case the name picks only after it.
      await tester.pump(kDoubleTapTimeout * 2);
      await tester.pumpAndSettle();
      expect(p.uiState.selectedGroupHeader.value, p.groupId);
      // What Ctrl+Shift+C and Layer > Precompose pass: the picked layers,
      // no group.
      showPrecomposeDialogFrb(
        context: tester.element(find.byType(TimelinePanelFrb)),
        comp: p.comp,
        selectedLayers: p.uiState.selectedLayers.value,
        ui: p.uiState,
        workspace: p.uiState.workspace,
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('precompose-keep-group')), findsOneWidget);
      expect(find.byKey(const ValueKey('precompose-leave')), findsNothing);
    });

    testWidgets('Delete group takes the group, its layers and the groups in '
        'it, as one undo step', (tester) async {
      final p = withGroup();
      // A locked member goes with its group, and comes back locked.
      p.comp.getLayers().first.setSwitch(
          switch_: BridgeLayerSwitch.locked, on_: true);
      p.comp.addSolidLayer();
      final child = p.comp.createLayerGroup(name: 'Empty');
      p.comp.moveGroupEntries(
          entries: [child], target: p.groupId, drop: BridgeGroupDrop.inside);
      p.uiState.model.refresh();
      await mount(tester, p, const TimelinePanelFrb());
      await tester.tap(find.byKey(ValueKey('tl-group-name-${p.groupId}')),
          buttons: 2);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('tl-group-menu-delete')));
      await tester.pumpAndSettle();

      expect(p.comp.getModel().groups, isEmpty);
      expect(p.comp.getLayers(), hasLength(1), reason: 'the loose layer stays');
      p.state.project!.undo();
      expect(p.comp.getModel().groups, hasLength(2));
      expect(p.comp.getLayers(), hasLength(3));
      expect(
          p.comp.getLayers().where((l) => l.getSwitches().locked), hasLength(1));
    });

    testWidgets('the panel takes the header as its subject and adds to the '
        'group', (tester) async {
      final p = withGroup();
      p.uiState.selectedGroupHeader.value = p.groupId;
      await mount(tester, p, const EffectControlsPanelFrb());

      expect(find.text('Band'), findsOneWidget,
          reason: 'the header line names the group, the way it names a layer');
      expect(find.byKey(const ValueKey<String>('fx-card-group-0')),
          findsOneWidget, reason: 'the header\'s stack draws as cards');

      p.uiState.setSelection([p.comp.getLayers().first]);
      expect(p.uiState.selectedGroupHeader.value, isNull);
    });
  });
}
