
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

  Widget harness(DockSplit root, {required VoidCallback onLayoutChanged}) =>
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
                  activePanel: ValueNotifier<PaneId?>(null),
                  maximised: ValueNotifier<PaneId?>(null),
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

  testWidgets('the wheel over a strip goes through its tabs', (tester) async {
    final root = layout();
    final tabs = root.children[0] as DockTabs;
    await tester.pumpWidget(harness(root, onLayoutChanged: () {}));
    Future<void> wheel(Offset at, double dy) async {
      await tester.sendEventToBinding(
          PointerScrollEvent(position: at, scrollDelta: Offset(0, dy)));
      await tester.pump();
    }

    final strip = tester.getCenter(
        find.text(LumitTheme.dark().kickerCase(Panel.project.title)));
    await wheel(strip, 100);
    expect(tabs.active, 1);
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
