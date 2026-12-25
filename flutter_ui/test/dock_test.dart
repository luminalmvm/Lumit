import 'package:flutter/gestures.dart';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/dock_widget.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  /// **A panel that has been folded away must not cost anyone their
  /// arrangement**. Every workspace saved while the Node preview existed still
  /// names it, and the pane lookup used to be a bare `!` — so reading one back
  /// threw, and the stored layout took the settings with it. A pane naming a
  /// panel this build does not have is dropped instead, and what is left opens
  /// as it was.
  test('a saved layout naming a panel that has gone opens without it', () {
    final saved = {
      'kind': 'split',
      'axis': 'horizontal',
      'shares': [0.7, 0.3],
      'children': [
        {'kind': 'pane', 'panel': 'viewer'},
        {
          'kind': 'tabs',
          'active': 1,
          'children': [
            {'kind': 'pane', 'panel': 'scopes'},
            {'kind': 'pane', 'panel': 'nodePreview'},
          ],
        },
      ],
    };
    final parsed = DockNode.fromJson(saved);
    expect(parsed, isA<DockSplit>());
    final root = parsed! as DockSplit;
    expect([for (final c in root.children) c.runtimeType.toString()].length, 2,
        reason: 'the viewer and the tab group both survive');
    final tabs = root.children[1] as DockTabs;
    expect([for (final c in tabs.children) c.panel], [Panel.scopes]);
    expect(tabs.active, 0,
        reason: 'the fronted tab had gone, so the group opens on what is left');
    expect(root.shares, [0.7, 0.3], reason: 'the shares stay with their panes');
  });

  test('closing a tab beside the front one leaves the front one there', () {
    final root = defaultLayout();
    final tabs = groupOf(root, Panel.project.pane())!..front(1);
    closePane(root, Panel.project.pane());
    expect(tabs.activePane.panel, Panel.effectControls);
  });

  test('serialisation round-trips the tree', () {
    final root = defaultLayout();
    (root.children[0] as DockSplit).shares[0] = 0.3;
    ((root.children[0] as DockSplit).children[0] as DockTabs).active = 1;
    final json = root.toJson();
    final back = DockNode.fromJson(json) as DockSplit;
    expect(back.toJson(), json);
    expect(((back.children[0] as DockSplit).children[0] as DockTabs).active, 1);
  });

  /// The floating windows are in the arrangement, so a settings file, a
  /// project's own record or a `.lumworkspace` that has them must read back
  /// whole: their panels, their places and where each panel came from.
  test('floating windows round-trip with their places', () {
    final root = defaultLayout();
    final window = floatPane(root, Panel.notes.pane(),
        frame: const FloatingFrame(Rect.fromLTWH(-1800, 40, 900, 600),
            maximised: true, display: Rect.fromLTWH(-1920, 0, 1920, 1080)))!;
    window.onTop = true;
    floatGroup(root, Panel.text.pane());
    final json = root.toJson();
    final back = DockNode.fromJson(json) as DockSplit;
    expect(back.toJson(), json);
    expect(back.windows, hasLength(2));
    expect(back.windows.first.frame, window.frame);
    expect(back.windows.first.onTop, isTrue);
    expect(panelsIn(back).toSet(), panelsIn(defaultLayout()).toSet(),
        reason: 'every panel is still there, once');
    dockPane(back, Panel.notes.pane());
    expect(groupOf(back, Panel.project.pane())?.children.map((c) => c.panel),
        contains(Panel.notes));
    expect(defaultLayout().toJson().containsKey('windows'), isFalse);
  });

  test('a file naming a pane twice keeps its first place', () {
    final json = defaultLayout().toJson()
      ..['windows'] = [
        {
          'id': 1,
          'root': {
            'kind': 'split',
            'axis': 'horizontal',
            'shares': [1.0],
            'children': [
              {'kind': 'pane', 'panel': 'viewer'},
            ],
          },
        },
      ];
    final back = DockNode.fromJson(json) as DockSplit;
    expect(back.windows, isEmpty, reason: 'the Viewer is already in the main window');
    expect(panelsIn(back).where((p) => p == Panel.viewer), hasLength(1));
  });

  group('panel visibility (the Window menu tick list)', () {
    test('hiding drops the panel and showing puts it back, fronted', () {
      final root = defaultLayout();
      expect(panelVisible(root, Panel.align), isTrue);

      setPanelVisible(root, Panel.align, false);
      expect(panelVisible(root, Panel.align), isFalse);
      expect(panelsIn(root).toSet().length, panelsIn(root).length,
          reason: 'no panel appears twice after a removal');

      setPanelVisible(root, Panel.align, true);
      expect(panelVisible(root, Panel.align), isTrue);
      final tabs = panelsIn(root);
      expect(tabs.where((p) => p == Panel.align), hasLength(1));
    });

    test('the last panel standing cannot be hidden', () {
      final root =
          DockSplit(DockAxis.vertical, [DockPane(Panel.viewer)], [1.0]);
      setPanelVisible(root, Panel.viewer, false);
      expect(panelsIn(root), [Panel.viewer],
          reason: 'an empty dock has no way back');
      expect(floatPane(root, Panel.viewer.pane()), isNull,
          reason: 'nor does a main window with nothing in it');
    });
  });

  group('Panels declare a minimum, and the seam respects it', () {
    /// **The seam stops at the floor** — the owner's own gesture. Dragging the
    /// boundary between Project and Viewer all the way to the left used to
    /// take the Project panel down to a sliver, which is where it crashed.
    testWidgets('dragging a seam past a panel\'s floor is refused',
        (tester) async {
      final root = DockSplit(DockAxis.horizontal,
          [DockPane(Panel.project), DockPane(Panel.viewer)], [0.5, 0.5]);
      tester.view.physicalSize = const Size(1000, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Overlay(initialEntries: [
            OverlayEntry(
              builder: (context) => DockWidget(
                root: root,
                buildPanel: (context, pane) => SizedBox.expand(
                    key: ValueKey<String>('pane-${pane.panel.name}')),
                onLayoutChanged: () {},
                activePanel: ValueNotifier<PaneId?>(null),
                maximised: ValueNotifier<PaneId?>(null),
              ),
            ),
          ]),
        ),
      ));
      await tester.pump();

      final pane = find.byKey(const ValueKey<String>('pane-project'));
      final seam = tester.getRect(pane).centerRight.translate(4, 0);
      // Far further than the panel could ever give — one drag, so the refusal
      // is not something a slower gesture could creep past.
      await tester.dragFrom(seam, const Offset(-900, 0));
      await tester.pump();

      expect(tester.getRect(pane).width,
          greaterThanOrEqualTo(panelMinWidth(Panel.project)),
          reason: 'the seam will not shrink a panel past its own minimum');
    });
  });

  testWidgets('a drag where seams meet moves them both ways', (tester) async {
    final top = DockSplit(DockAxis.horizontal,
        [DockPane(Panel.project), DockPane(Panel.viewer)], [0.5, 0.5]);
    final root = DockSplit(
        DockAxis.vertical, [top, DockPane(Panel.notes)], [0.5, 0.5]);
    tester.view.physicalSize = const Size(1600, 1200);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    var saves = 0;
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(initialEntries: [
          OverlayEntry(
            builder: (context) => DockWidget(
              root: root,
              buildPanel: (context, pane) => SizedBox.expand(
                  key: ValueKey<String>('pane-${pane.panel.name}')),
              onLayoutChanged: () => saves++,
              activePanel: ValueNotifier<PaneId?>(null),
              maximised: ValueNotifier<PaneId?>(null),
            ),
          ),
        ]),
      ),
    ));
    await tester.pump();

    Rect project() =>
        tester.getRect(find.byKey(const ValueKey<String>('pane-project')));
    Future<Offset> drag(Offset from) async {
      final was = project();
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: from);
      await mouse.down(from);
      for (var i = 0; i < 4; i++) {
        await mouse.moveBy(const Offset(15, 20));
        await tester.pump();
      }
      await mouse.up();
      await mouse.removePointer();
      await tester.pump();
      return project().bottomRight - was.bottomRight;
    }

    void moved(Offset by, {required bool x, required bool y}) {
      expect(by.dx, x ? greaterThan(30) : closeTo(0, 1));
      expect(by.dy, y ? greaterThan(30) : closeTo(0, 1));
    }

    moved(await drag(project().bottomRight + const Offset(4, -3)),
        x: true, y: true);
    expect(saves, 1);
    moved(await drag(project().bottomRight + const Offset(4, 4)),
        x: true, y: true);
    moved(await drag(project().centerRight + const Offset(4, 0)),
        x: true, y: false);
    moved(await drag(project().bottomCenter + const Offset(0, 4)),
        x: false, y: true);
  });
}
