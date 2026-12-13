
import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/timeline_group_row_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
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

    testWidgets('an open group carries a Group Parameters heading that holds '
        'its mode, its Retime and its effects', (tester) async {
      final p = withGroup();
      await mount(tester, p, const TimelinePanelFrb());
      expect(find.byKey(ValueKey<String>('tl-group-fx-${p.groupId}')),
          findsNothing,
          reason: 'no fx button: the heading is the way in');
      expect(find.byKey(ValueKey<String>('tl-group-count-${p.groupId}')),
          findsOneWidget);

      final params = groupParamsPath(p.groupId);
      expect(find.byKey(ValueKey<String>('tl-keys-prop-$params')),
          findsOneWidget,
          reason: 'the heading is there while the group is open');
      final mode = ValueKey<String>('tl-group-mode-${p.groupId}');
      expect(find.byKey(mode), findsNothing, reason: 'shut until twirled');

      await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$params')));
      await tester.pump();
      expect(find.byKey(mode), findsOneWidget);
      expect(find.byKey(ValueKey<String>('tl-group-retime-${p.groupId}')),
          findsOneWidget);

      final effects = effectsPath(groupFoldPrefix(p.groupId));
      expect(find.byKey(ValueKey<String>('tl-keys-prop-$effects')),
          findsOneWidget);
      expect(
          find.byKey(ValueKey<String>(
              'tl-keys-prop-${stylesPath(groupFoldPrefix(p.groupId))}')),
          findsNothing,
          reason: 'no Styles heading on a header that wears no style');
      final fxId = p.comp.getModel().groups.single.effects.single.id;
      final blur = ValueKey<String>(
          'tl-keys-prop-${effectPath(groupFoldPrefix(p.groupId), '$fxId')}');
      expect(find.byKey(blur), findsNothing);
      await tester.tap(find.byKey(ValueKey<String>('tl-twirl-$effects')));
      await tester.pump();
      expect(find.byKey(blur), findsOneWidget,
          reason: 'the effect sits under the Effects heading, with real rows');

      await tester.tap(find.byKey(ValueKey<String>('tl-group-twirl-${p.groupId}')));
      await tester.pump();
      expect(find.byKey(ValueKey<String>('tl-keys-prop-$params')), findsNothing);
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
