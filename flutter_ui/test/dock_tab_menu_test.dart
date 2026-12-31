
import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/shell/dock_widget.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/tab_wheel.dart';

void main() {
  DockSplit layout() => DockSplit(
        DockAxis.horizontal,
        [
          DockTabs([DockPane(Panel.project), DockPane(Panel.hierarchy)]),
          DockPane(Panel.viewer),
        ],
        [0.5, 0.5],
      );

  Widget harness(DockSplit root,
          {required VoidCallback onLayoutChanged,
          ValueNotifier<PaneId?>? active,
          ValueNotifier<PaneId?>? maximised}) =>
      Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Overlay(
            initialEntries: [
              OverlayEntry(
                builder: (context) => DockWidget(
                  root: root,
                  buildPanel: (context, pane) => SizedBox(
                      key: ValueKey<String>('pane-${pane.panel.name}')),
                  onLayoutChanged: onLayoutChanged,
                  activePanel: active ?? ValueNotifier<PaneId?>(null),
                  maximised: maximised ?? ValueNotifier<PaneId?>(null),
                ),
              ),
            ],
          ),
        ),
      );

  Future<void> rightClickTab(WidgetTester tester, String title) async {
    final at = tester.getCenter(find.text(LumitTheme.dark().kickerCase(title)));
    final gesture = await tester.startGesture(at, buttons: kSecondaryButton);
    await gesture.up();
    await tester.pump();
  }

  tearDown(closeLumitPopups);

  testWidgets('the tab menu closes the panel', (tester) async {
    final root = layout();
    var layoutChanges = 0;
    await tester
        .pumpWidget(harness(root, onLayoutChanged: () => layoutChanges++));

    await rightClickTab(tester, Panel.hierarchy.title);
    expect(find.text(l10n.closePanel), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('tab-menu-close')));
    await tester.pump();
    expect(panelsIn(root), isNot(contains(Panel.hierarchy)),
        reason: 'Close panel drops it from the arrangement');
    expect(panelsIn(root), contains(Panel.project));
    expect(layoutChanges, 1, reason: 'and the arrangement is persisted');
    expect(lumitPopupOpen, isFalse);
  });

  testWidgets('a double-click on another tab puts a maximised group back',
      (tester) async {
    final maximised = ValueNotifier<PaneId?>(Panel.project.pane());
    await tester.pumpWidget(
        harness(layout(), onLayoutChanged: () {}, maximised: maximised));
    final tab =
        find.text(LumitTheme.dark().kickerCase(Panel.hierarchy.title));
    await tester.tap(tab);
    await tester.pump();
    await tester.tap(tab);
    await tester.pump();
    expect(maximised.value, isNull);
  });

  testWidgets('a tab scrolled out of its strip takes no drop', (tester) async {
    final root = DockSplit(
      DockAxis.horizontal,
      [
        DockTabs([
          for (final panel in [
            Panel.project,
            Panel.graph,
            Panel.properties,
            Panel.effectControls,
            Panel.scopes,
            Panel.mixer,
            Panel.timeline,
          ])
            DockPane(panel),
        ]),
        DockTabs([DockPane(Panel.hierarchy), DockPane(Panel.audio)]),
        DockPane(Panel.easing),
      ],
      [0.3, 0.35, 0.35],
    );
    await tester.pumpWidget(harness(root, onLayoutChanged: () {}));
    Offset title(Panel panel) => tester
        .getCenter(find.text(LumitTheme.dark().kickerCase(panel.title)).first);
    final drag = await tester.startGesture(title(Panel.easing));
    await drag.moveBy(const Offset(-20, 0));
    await tester.pump();
    await drag.moveTo(title(Panel.hierarchy) + const Offset(4, 0));
    await tester.pump();
    await drag.up();
    await tester.pump();
    expect(groupOf(root, Panel.easing.pane())?.children.map((c) => c.panel),
        [Panel.hierarchy, Panel.easing, Panel.audio]);
  });

  testWidgets('the keyboard goes to the panel a tab brings forward',
      (tester) async {
    final active = ValueNotifier<PaneId?>(Panel.project.pane());
    addTearDown(active.dispose);
    await tester
        .pumpWidget(harness(layout(), onLayoutChanged: () {}, active: active));

    await tester.tap(
        find.text(LumitTheme.dark().kickerCase(Panel.hierarchy.title)));
    await tester.pump();
    expect(active.value?.panel, Panel.hierarchy);
  });

  testWidgets('a press on a tab that has just gone does nothing',
      (tester) async {
    final root = layout();
    final tabs = root.children[0] as DockTabs;
    await tester.pumpWidget(harness(root, onLayoutChanged: () {}));
    final tab = tester.getCenter(
        find.text(LumitTheme.dark().kickerCase(Panel.hierarchy.title)));
    tabs.children.removeLast();
    await tester.tapAt(tab);
    expect(tester.takeException(), isNull);
    expect(tabs.active, 0);
  });

  testWidgets('the wheel over a strip goes through its tabs', (tester) async {
    final root = layout();
    final tabs = root.children[0] as DockTabs;
    final active = ValueNotifier<PaneId?>(null);
    addTearDown(active.dispose);
    await tester
        .pumpWidget(harness(root, onLayoutChanged: () {}, active: active));
    Future<void> wheel(Offset at, double dy) async {
      await tester.sendEventToBinding(
          PointerScrollEvent(position: at, scrollDelta: Offset(0, dy)));
      await tester.pump();
    }

    final strip = tester.getCenter(
        find.text(LumitTheme.dark().kickerCase(Panel.project.title)));
    await wheel(strip, 100);
    expect(tabs.active, 1);
    expect(active.value?.panel, Panel.hierarchy);
    await wheel(strip, 100);
    expect(tabs.active, 1, reason: 'the last tab is the end');
    await wheel(strip, -20);
    expect(tabs.active, 1, reason: 'a nudge is not a step');
    await wheel(strip, -80);
    expect(tabs.active, 0);
    await wheel(strip + const Offset(0, 200), 100);
    expect(tabs.active, 0, reason: 'over the panel the wheel is its own');

    expect(steppedTab(2, 3, 1, loop: true), 0);
    expect(steppedTab(0, 3, -1, loop: true), 2);
  });
}
