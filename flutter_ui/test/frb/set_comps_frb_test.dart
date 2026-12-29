import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/widgets/controls.dart'
    show Caret, HouseCheckbox, MenuRow;
import 'package:lumit_flutter/shell/set_comps_frb.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('only the ticked settings change, nested comps included',
      (tester) async {
    tester.view.physicalSize = const Size(1000, 800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final p = freshProject();
    final project = p.state.project!;
    final inner = project.newComposition(name: 'Inner');
    final outer = project.newComposition(name: 'Outer');
    outer.addPrecompLayer(comp: inner, row: 0);
    final was = inner.getSettings();

    await tester.pumpWidget(hostPanel(
      child: Builder(
        builder: (context) => GestureDetector(
          key: const ValueKey('open'),
          behavior: HitTestBehavior.opaque,
          onTap: () => showSetCompsFrb(context: context, comps: [outer]),
          child: const SizedBox(width: 200, height: 40),
        ),
      ),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1000, 800),
    ));
    await tester.tap(find.byKey(const ValueKey('open')));
    await tester.pumpAndSettle();
    final rate = find.byKey(const ValueKey('set-comps-fps'));
    await tester.tap(find.descendant(of: rate, matching: find.byType(Caret)));
    await tester.pumpAndSettle();
    await tester.tap(find.descendant(
        of: find.byType(MenuRow), matching: find.text('23.976')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('set-comps-nested')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('set-comps-apply')));
    await tester.pumpAndSettle();

    for (final comp in [inner, outer]) {
      final now = comp.getSettings();
      expect((now.fpsNum, now.fpsDen), (24000, 1001));
      expect((now.width, now.height, now.duration),
          (was.width, was.height, was.duration));
    }
    expect(inner.getSettings().name, 'Inner');

    project.undo();
    expect(inner.getSettings().fpsNum, was.fpsNum);
    expect(outer.getSettings().fpsNum, was.fpsNum);
  });

  testWidgets('typing that is refused or undone leaves each comp its own',
      (tester) async {
    tester.view.physicalSize = const Size(1000, 800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final p = freshProject();
    final comps = [
      for (final (name, rate, width) in [
        ('Film', (24000, 1001), 1920),
        ('Screen', (60, 1), 1280),
      ])
        p.state.project!.newComposition(name: name)
          ..setSettings(
              settings: CompChanges(rate: rate, width: width)
                  .over(p.state.project!.newComposition(name: '-').getSettings())),
    ];
    List<(int, int, int)> now() => [
          for (final comp in comps)
            if (comp.getSettings() case final s)
              (s.fpsNum, s.fpsDen, s.width)
        ];
    const own = [(24000, 1001, 1920), (60, 1, 1280)];
    expect(now(), own);

    await tester.pumpWidget(hostPanel(
      child: Builder(
        builder: (context) => GestureDetector(
          key: const ValueKey('open'),
          behavior: HitTestBehavior.opaque,
          onTap: () => showSetCompsFrb(context: context, comps: comps),
          child: const SizedBox(width: 200, height: 40),
        ),
      ),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1000, 800),
    ));
    Future<void> open() async {
      await tester.tap(find.byKey(const ValueKey('open')));
      await tester.pumpAndSettle();
    }

    Finder box(String id) => find.byKey(ValueKey('set-comps-$id'));
    bool ticked(String id) =>
        tester.widget<HouseCheckbox>(box('on-$id')).value;
    Future<void> type(String id, String text) async {
      await tester.tap(box(id));
      await tester.pumpAndSettle();
      await tester.enterText(
          find.descendant(of: box(id), matching: find.byType(EditableText)),
          text);
      await tester.pump();
    }

    Future<void> leave() async {
      await tester.tap(box('title-strip'), kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
    }

    await open();
    for (final (id, row) in [('fps', 'rate'), ('width', 'width')]) {
      await type(id, 'abc');
      expect(ticked(row), isTrue);
      await leave();
      expect(ticked(row), isFalse, reason: 'refused');
    }
    await type('fps', '3');
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(ticked('rate'), isFalse, reason: 'undone');
    await type('shutter', '90');
    await tester.tap(box('apply'));
    await tester.pumpAndSettle();
    expect(now(), own);
    expect(comps.map((c) => c.getSettings().shutterAngle), [90, 90]);

    await open();
    await type('fps', '50');
    await leave();
    await type('fps', 'abc');
    await tester.tap(box('apply'));
    await tester.pumpAndSettle();
    expect(now(), [(50, 1, 1920), (50, 1, 1280)]);
    await tester.pump(const Duration(seconds: 1));
  });

  testWidgets('shortening the open comp brings the playhead back inside',
      (tester) async {
    tester.view.physicalSize = const Size(1000, 800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Open');
    p.uiState.setSelectedComp(comp);
    p.uiState.playheadFrame.value = comp.durationFrames() - 1;

    await tester.pumpWidget(hostPanel(
      child: Builder(
        builder: (context) => GestureDetector(
          key: const ValueKey('open'),
          behavior: HitTestBehavior.opaque,
          onTap: () => showSetCompsFrb(context: context, comps: [comp]),
          child: const SizedBox(width: 200, height: 40),
        ),
      ),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1000, 800),
    ));
    await tester.tap(find.byKey(const ValueKey('open')));
    await tester.pumpAndSettle();
    await tester.enterText(
        find.byKey(const ValueKey('set-comps-duration')), '00:00:01:00');
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('set-comps-apply')));
    await tester.pumpAndSettle();

    expect(p.uiState.playheadFrame.value, comp.durationFrames() - 1);
  });
}
