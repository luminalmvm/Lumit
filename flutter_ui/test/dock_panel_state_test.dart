// Panel state must survive the active flip and tab switches. Three regressions
// for the "state resets when a panel flips active/inactive" defect (desk-test
// round 5): the pane chrome kept a constant composed tree shape across the
// active flip (a null-vs-non-null foregroundDecoration used to add or remove a
// DecoratedBox layer, so Flutter discarded the pane's Element subtree and its
// State — scroll offsets and half-armed gesture recognisers with it); and a
// tab group now keeps every tab's body alive offstage rather than building only
// the active one.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/dock_widget.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

/// A dock tab, by the panel's name. Tab labels are kickers (docs/15-DESIGN.md
/// §7.1), so what is on screen is the capitalised form of the sentence-case
/// string — the transform is the style's, not the arb file's.
Finder _tab(String title) => find.text(LumitTheme.dark().kickerCase(title));

int _scrollBodyBuilds = 0;

class _ScrollBody extends StatefulWidget {
  final ScrollController controller;
  const _ScrollBody(this.controller);

  @override
  State<_ScrollBody> createState() => _ScrollBodyState();
}

class _ScrollBodyState extends State<_ScrollBody> {
  _ScrollBodyState() {
    _scrollBodyBuilds++;
  }

  @override
  Widget build(BuildContext context) {
    return ListView(
      controller: widget.controller,
      children: [
        for (var i = 0; i < 60; i++)
          SizedBox(height: 30, child: Text('row $i')),
      ],
    );
  }
}

Widget _harness({
  required DockSplit root,
  required PanelBuilder buildPanel,
  required ValueNotifier<PaneId?> active,
}) {
  return Directionality(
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
              buildPanel: buildPanel,
              onLayoutChanged: () {},
              activePanel: active,
              maximised: ValueNotifier<PaneId?>(null),
            ),
          ),
        ],
      ),
    ),
  );
}

void main() {
  testWidgets('flipping a bare pane inactive keeps its State and scroll offset',
      (tester) async {
    final controller = ScrollController(keepScrollOffset: false);
    addTearDown(controller.dispose);
    final active = ValueNotifier<PaneId?>(Panel.project.pane());
    addTearDown(active.dispose);

    await tester.pumpWidget(_harness(
      root: DockSplit(
        DockAxis.horizontal,
        [DockPane(Panel.project), DockPane(Panel.viewer)],
        [0.5, 0.5],
      ),
      buildPanel: (context, pane) => pane.panel == Panel.project
          ? _ScrollBody(controller)
          : const Text('pane B'),
      active: active,
    ));
    await tester.pump();

    controller.jumpTo(120);
    await tester.pump();
    final stateBefore = tester.state(find.byType(_ScrollBody));
    final buildsBefore = _scrollBodyBuilds;
    expect(controller.offset, 120);

    await tester.tap(find.text('pane B'));
    await tester.pump();

    expect(active.value, Panel.viewer.pane());
    expect(
        identical(tester.state(find.byType(_ScrollBody)), stateBefore), isTrue,
        reason: 'pane A kept the same State object across the flip');
    expect(_scrollBodyBuilds, buildsBefore,
        reason: 'pane A body was not reconstructed');
    expect(controller.offset, 120, reason: 'the scroll offset survived');
  });

  testWidgets('Tab goes through one pane before the next', (tester) async {
    final active = ValueNotifier<PaneId?>(Panel.project.pane());
    addTearDown(active.dispose);
    await tester.pumpWidget(FocusScope(
      child: _harness(
        root: DockSplit(
          DockAxis.horizontal,
          [DockPane(Panel.project), DockPane(Panel.viewer)],
          [0.5, 0.5],
        ),
        buildPanel: (context, pane) => Column(children: [
          for (final row in [1, 2])
            HouseButton(
                onPressed: () {}, child: Text('${pane.panel.name} $row')),
        ]),
        active: active,
      ),
    ));
    await tester.pump();

    Focus.of(tester.element(find.text('project 1'))).requestFocus();
    await tester.pump();
    final order = <String>[];
    for (var i = 0; i < 4; i++) {
      final at = FocusManager.instance.primaryFocus!;
      order.add(tester
          .widget<Text>(find.descendant(
              of: find.byElementPredicate((el) => el == at.context),
              matching: find.byType(Text)))
          .data!);
      at.nextFocus();
      await tester.pump();
    }
    expect(order, ['project 1', 'project 2', 'viewer 1', 'viewer 2']);
  });

  testWidgets('a pane made too narrow and wide again keeps its State',
      (tester) async {
    final controller = ScrollController(keepScrollOffset: false);
    addTearDown(controller.dispose);
    Future<void> at(double width) => tester.pumpWidget(Directionality(
          textDirection: TextDirection.ltr,
          child: ThemeScope(
            theme: LumitTheme.dark(),
            animationLevel: AnimationLevel.none,
            showTooltips: false,
            child: Align(
              alignment: Alignment.topLeft,
              child: SizedBox(
                width: width,
                height: 300,
                child:
                    PanelFloor(minWidth: 200, child: _ScrollBody(controller)),
              ),
            ),
          ),
        ));

    await at(300);
    controller.jumpTo(120);
    final before = tester.state(find.byType(_ScrollBody));
    for (final width in [150.0, 300.0]) {
      await at(width);
      expect(identical(tester.state(find.byType(_ScrollBody)), before), isTrue);
      expect(controller.offset, 120);
    }
  });

  /// Airyzz's rule (663b6cc, restored after a merge overwrote it): invisible
  /// panels are not built — not at all before first shown, and not again
  /// while hidden, however often the dock itself rebuilds.
  testWidgets(
      'a hidden tab is never built until shown, nor rebuilt while hidden',
      (tester) async {
    final builds = <Panel, int>{};
    final active = ValueNotifier<PaneId?>(null);
    addTearDown(active.dispose);

    await tester.pumpWidget(_harness(
      root: DockSplit(
        DockAxis.horizontal,
        [
          DockTabs([DockPane(Panel.project), DockPane(Panel.hierarchy)],
              active: 0),
        ],
        [1.0],
      ),
      buildPanel: (context, pane) {
        builds[pane.panel] = (builds[pane.panel] ?? 0) + 1;
        return Text('body of ${pane.panel.title}');
      },
      active: active,
    ));
    await tester.pump();

    expect(builds[Panel.project], isNotNull, reason: 'the visible tab built');
    expect(builds[Panel.hierarchy], isNull,
        reason: 'a tab never shown builds nothing at all');

    active.value = Panel.project.pane();
    await tester.pump();
    expect(builds[Panel.hierarchy], isNull,
        reason: 'dock rebuilds never cascade into hidden tabs');

    await tester.tap(_tab('Hierarchy'));
    await tester.pump();
    expect(builds[Panel.hierarchy], isNotNull);
    final shown = builds[Panel.hierarchy]!;
    await tester.tap(_tab('Project'));
    await tester.pump();
    active.value = null;
    await tester.pump();
    expect(builds[Panel.hierarchy], shown,
        reason: 'hidden again, it is not rebuilt however the dock stirs');
  });

  testWidgets('a tab group preserves a hidden tab\'s scroll offset',
      (tester) async {
    final controller = ScrollController(keepScrollOffset: false);
    addTearDown(controller.dispose);
    final active = ValueNotifier<PaneId?>(null);
    addTearDown(active.dispose);

    await tester.pumpWidget(_harness(
      root: DockSplit(
        DockAxis.horizontal,
        [
          DockTabs([DockPane(Panel.project), DockPane(Panel.hierarchy)],
              active: 0),
        ],
        [1.0],
      ),
      buildPanel: (context, pane) => pane.panel == Panel.project
          ? _ScrollBody(controller)
          : const Text('body of Hierarchy'),
      active: active,
    ));
    await tester.pump();

    controller.jumpTo(90);
    await tester.pump();
    expect(controller.offset, 90);

    await tester.tap(_tab('Hierarchy'));
    await tester.pump();
    expect(find.text('body of Hierarchy'), findsOneWidget);

    await tester.tap(_tab('Project'));
    await tester.pump();

    expect(controller.offset, 90,
        reason: 'the hidden tab kept its scroll offset alive');
  });
}
