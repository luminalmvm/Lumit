// The scrub **modifier ladder** (docs/impl/timeline-interaction.md polish 27,
// `notes-editor-ux.md` §3): a value drag has four sensitivities —
// `Shift` ×10, nothing held ×1, `Ctrl` ×0.1, `Alt` ×0.01 — pressing one
// mid-drag takes effect at once, and while the drag runs a floating chip shows
// all four with the one in force boxed. Covers both drag surfaces —
// DragValueField and the draggable TimeReadout clock.

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/state/timecode.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/time_readout.dart';

/// An `Overlay` above the field, as the application's own root has: the ladder
/// chip is an overlay entry, so a host without one would quietly show nothing
/// and the tests below would assert against an absence.
Widget _host(Widget child) => Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(
          initialEntries: [OverlayEntry(builder: (_) => Center(child: child))],
        ),
      ),
    );

void main() {
  /// Drags a DragValueField 10 px with [modifier] held and returns how far the
  /// value moved. The first 30 px cross the gesture slop and are pumped away
  /// before the baseline is taken, so the measured move is exactly 10 px.
  Future<num> dragBy10px(WidgetTester tester,
      {LogicalKeyboardKey? modifier}) async {
    num value = 0;
    await tester.pumpWidget(_host(StatefulBuilder(
      builder: (_, setState) => DragValueField(
        value: value,
        min: -1000000,
        max: 1000000,
        onChanged: (v) => setState(() => value = v),
      ),
    )));

    final gesture = await tester.startGesture(
      tester.getCenter(find.byType(DragValueField)),
      kind: PointerDeviceKind.mouse,
    );
    await gesture.moveBy(const Offset(30, 0));
    await tester.pump();
    final before = value;

    if (modifier != null) await tester.sendKeyDownEvent(modifier);
    await gesture.moveBy(const Offset(10, 0));
    await tester.pump();
    if (modifier != null) await tester.sendKeyUpEvent(modifier);

    await gesture.up();
    await tester.pump();
    return value - before;
  }

  testWidgets('Escape drops a drag on a number box and on a slider',
      (tester) async {
    num shown = 5;
    final written = <num>[];
    Future<void> drop(Widget Function(StateSetter) build, Type type) async {
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
          _host(StatefulBuilder(builder: (_, set) => build(set))));
      final gesture = await tester.startGesture(
          tester.getCenter(find.byType(type)),
          kind: PointerDeviceKind.mouse);
      await gesture.moveBy(const Offset(20, 0));
      await tester.pump();
      await gesture.moveBy(const Offset(10, 0));
      await tester.pump();
      expect(shown, isNot(5));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(shown, 5);
      await gesture.moveBy(const Offset(10, 0));
      await gesture.up();
      await tester.pump();
      expect(shown, 5);
      expect(written, isEmpty);
    }

    await drop(
        (set) => DragValueField(
              value: shown,
              min: 0,
              max: 1000,
              onChangeLive: (v) => set(() => shown = v),
              onChanged: written.add,
            ),
        DragValueField);
    await drop(
        (set) => HouseSlider(
              value: shown.toDouble(),
              min: 0,
              max: 10,
              commitOnRelease: true,
              onChangeLive: (v) => set(() => shown = v),
              onChanged: written.add,
            ),
        HouseSlider);
    await drop(
        (set) => TimeReadout(
              frame: shown.toInt(),
              format: (f) => '$f',
              parse: int.tryParse,
              widthChars: 6,
              style: LumitTheme.dark().mono,
              minFrame: 0,
              maxFrame: 1000,
              draggable: true,
              onDragLive: (v) => set(() => shown = v),
              onCommit: written.add,
            ),
        TimeReadout);
  });

  testWidgets('shift makes the drag coarse: ten units per pixel',
      (tester) async {
    expect(
        await dragBy10px(tester, modifier: LogicalKeyboardKey.shiftLeft), 100);
  });

  testWidgets('command makes the drag fine on macOS', (tester) async {
    expect(await dragBy10px(tester, modifier: LogicalKeyboardKey.metaLeft),
        closeTo(1, 1e-9));
  }, variant: TargetPlatformVariant.only(TargetPlatform.macOS));

  /// A fast drag delivers several pointer events per frame — quicker than the
  /// caller can rebuild the field with each staged value. No travel may be
  /// lost to that: the drag keeps its own running value between rebuilds.
  /// Before this, every tick within a frame restarted from the stale prop, so
  /// a screen-wide scrub lost most of its distance and read as acceleration.
  testWidgets('a drag faster than the rebuilds loses no travel',
      (tester) async {
    final emitted = <num>[];
    await tester.pumpWidget(_host(DragValueField(
      value: 0,
      min: -1000000,
      max: 1000000,
      onChanged: emitted.add,
    )));

    final gesture = await tester.startGesture(
      tester.getCenter(find.byType(DragValueField)),
      kind: PointerDeviceKind.mouse,
    );
    await gesture.moveBy(const Offset(30, 0));
    await tester.pump();
    final base = emitted.isEmpty ? 0 : emitted.last;
    for (var i = 0; i < 10; i++) {
      await gesture.moveBy(const Offset(10, 0));
    }
    await gesture.up();
    await tester.pump();
    expect(emitted.last - base, 100,
        reason: 'all ten 10 px moves count, not only the last one');
  });

  Future<int> dragClock(WidgetTester tester,
      {required double px, LogicalKeyboardKey? modifier}) async {
    final live = <int>[];
    await tester.pumpWidget(_host(TimeReadout(
      key: const ValueKey('clock'),
      frame: 10,
      format: (f) => timecodeOfRate(f, 24, 1),
      parse: (text) => framesOfTimecode(text, 24, 1),
      widthChars: timecodeChars(24, 1),
      style: LumitTheme.dark().mono,
      minFrame: 0,
      maxFrame: 100000,
      draggable: true,
      onDragLive: live.add,
      onCommit: (_) {},
    )));

    final gesture = await tester.startGesture(
      tester.getCenter(find.byKey(const ValueKey('clock'))),
      kind: PointerDeviceKind.mouse,
    );
    await gesture.moveBy(const Offset(40, 0));
    await tester.pump();
    final before = live.isEmpty ? 10 : live.last;

    if (modifier != null) await tester.sendKeyDownEvent(modifier);
    await gesture.moveBy(Offset(px, 0));
    await tester.pump();
    if (modifier != null) await tester.sendKeyUpEvent(modifier);

    await gesture.up();
    await tester.pump();
    return (live.isEmpty ? 10 : live.last) - before;
  }

  testWidgets('the clock ticks one frame per four pixels, plain',
      (tester) async {
    expect(await dragClock(tester, px: 4), 1);
  });

  group('The floating ladder', () {
    List<String> boxed(WidgetTester tester) => [
          for (final label in ScrubLadder.labels)
            if ((tester
                        .widget<Container>(find
                            .ancestor(
                              of: find.text(label),
                              matching: find.byType(Container),
                            )
                            .first)
                        .decoration! as BoxDecoration)
                    .color !=
                null)
              label,
        ];

    testWidgets('rides a scrub and leaves with it', (tester) async {
      await tester.pumpWidget(_host(DragValueField(
        value: 0,
        min: -1000,
        max: 1000,
        onChanged: (_) {},
      )));
      expect(find.byType(ScrubLadder), findsNothing, reason: 'nothing at rest');

      final gesture = await tester.startGesture(
        tester.getCenter(find.byType(DragValueField)),
        kind: PointerDeviceKind.mouse,
      );
      await gesture.moveBy(const Offset(30, 0));
      await tester.pump();

      expect(find.byType(ScrubLadder), findsOneWidget,
          reason: 'the ladder is up while the drag runs');
      expect(boxed(tester), [l10n.scrubLadderBase],
          reason: 'nothing held is the base rung');

      // A modifier pressed **without the pointer moving** still changes what
      // the next pixel is worth, so the chip cannot wait for a drag update.
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      expect(boxed(tester), [l10n.scrubLadderCtrl],
          reason: 'the box follows the key, not the pointer');
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      expect(boxed(tester), [l10n.scrubLadderBase],
          reason: 'and follows it back up again');

      await gesture.up();
      await tester.pump();
      expect(find.byType(ScrubLadder), findsNothing,
          reason: 'gone the moment the pointer lifts (P1)');
    });
  });
}
