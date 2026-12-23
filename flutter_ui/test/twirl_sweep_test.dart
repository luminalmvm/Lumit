import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/row_marquee.dart';
import 'package:lumit_flutter/widgets/twirl_sweep.dart';

void main() {
  late List<bool> open;
  late int boxes;

  Future<void> mount(WidgetTester tester, List<bool> from) async {
    open = [...from];
    boxes = 0;
    final scroll = ScrollController();
    addTearDown(scroll.dispose);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.forScheme(LumitColorScheme.dark, ThemeShape.studio),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(initialEntries: [
          OverlayEntry(
              builder: (_) => Align(
                    alignment: Alignment.topLeft,
                    child: SizedBox(
                      width: 300,
                      height: 500,
                      child: StatefulBuilder(
                        builder: (context, setState) => RowMarquee(
                          scroll: scroll,
                          onStart: (_) => boxes++,
                          onSelect: (_, __, ___) {},
                          child: ListView(
                            controller: scroll,
                            children: [
                              for (var i = 0; i < open.length; i++)
                                SizedBox(
                                  height: open[i] ? 80 : 20,
                                  child: Align(
                                    alignment: Alignment.topLeft,
                                    child: TwirlSweep(
                                      open: open[i],
                                      onToggle: () =>
                                          setState(() => open[i] = !open[i]),
                                      child: GestureDetector(
                                        key: ValueKey(i),
                                        behavior: HitTestBehavior.opaque,
                                        onTap: () =>
                                            setState(() => open[i] = !open[i]),
                                        child: const SizedBox(
                                            width: 16, height: 20),
                                      ),
                                    ),
                                  ),
                                ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  )),
        ]),
      ),
    ));
  }

  Future<void> sweep(WidgetTester tester, int from, int to) async {
    final start = tester.getCenter(find.byKey(ValueKey(from)));
    final end = tester.getCenter(find.byKey(ValueKey(to)));
    final mouse =
        await tester.startGesture(start, kind: PointerDeviceKind.mouse);
    for (var i = 1; i <= 12; i++) {
      await mouse.moveTo(Offset.lerp(start, end, i / 12)!);
      await tester.pump();
    }
    await mouse.up();
    await tester.pumpAndSettle();
  }

  testWidgets('a sweep turns each twirl it passes, and draws no box',
      (tester) async {
    await mount(tester, [false, false, false, false]);
    await sweep(tester, 0, 2);
    expect(open, [true, true, true, false]);
    expect(boxes, 0);

    await mount(tester, [false, false, false, false]);
    await sweep(tester, 3, 1);
    expect(open, [false, true, true, true]);
    expect(boxes, 0);
  });

  testWidgets('a sweep only takes twirls the way the first one goes',
      (tester) async {
    await mount(tester, [true, false, true, false]);
    await sweep(tester, 0, 3);
    expect(open, [false, false, false, false]);
  });

  testWidgets('a click still turns one', (tester) async {
    await mount(tester, [false, false]);
    await tester.tap(find.byKey(const ValueKey(1)));
    await tester.pumpAndSettle();
    expect(open, [false, true]);
  });
}
