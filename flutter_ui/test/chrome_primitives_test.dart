
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/timeline_outline_frb.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  final t = LumitTheme.dark();

  Widget host(Widget child) => Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: t,
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Overlay(
            initialEntries: [
              OverlayEntry(builder: (_) => Center(child: child))
            ],
          ),
        ),
      );

  /// **A choice a list cannot honour is drawn dead, not dropped**. The
  /// export's colour dropdown lists every space the project's colour config
  /// names, and some of them the config cannot actually deliver; removing those
  /// rows would leave the reader hunting for a name they know is in their own
  /// file, so the row stays, quiet, with the reason on hover.
  testWidgets('a dropdown option with a reason cannot be chosen',
      (tester) async {
    String? chosen;
    await tester.pumpWidget(host(BareDropdown<String>(
      value: 'a',
      options: const ['a', 'b'],
      label: (v) => v,
      disabledReason: (v) => v == 'b' ? 'not from here' : null,
      onChanged: (v) => chosen = v,
    )));
    await tester.pump();

    await tester.tap(find.byType(BareDropdown<String>));
    await tester.pumpAndSettle();

    final drawn = tester.widget<RichText>(
        find.descendant(of: find.text('b'), matching: find.byType(RichText)));
    expect(drawn.text.style?.color, t.textDisabled,
        reason: 'listed, and visibly not on offer');
    await tester.tap(find.text('b'));
    await tester.pumpAndSettle();
    expect(chosen, isNull, reason: 'a dead row writes nothing');
    expect(find.text('b'), findsOneWidget,
        reason: 'and it does not close the menu either');

    await tester.tap(find.text('a').last);
    await tester.pumpAndSettle();
    expect(chosen, 'a');
  });

  /// **A null option can be chosen.** Several dropdowns offer "no particular
  /// one" as their first entry — Follow the machine on General, System default
  /// on Audio — and the menu answers `null` when it is *dismissed*, so picking
  /// that entry and clicking away used to be the same answer: the option was in
  /// the list, drew a tick, and could not be taken.
  testWidgets('a dropdown whose options include null can pick it',
      (tester) async {
    String? chosen = 'a';
    var picks = 0;
    await tester.pumpWidget(host(BareDropdown<String?>(
      value: 'a',
      options: const [null, 'a'],
      label: (v) => v ?? 'none',
      onChanged: (v) {
        chosen = v;
        picks++;
      },
    )));
    await tester.pump();

    await tester.tap(find.byType(BareDropdown<String?>));
    await tester.pumpAndSettle();
    await tester.tap(find.text('none'));
    await tester.pumpAndSettle();
    expect(picks, 1, reason: 'the null row answered');
    expect(chosen, isNull);

    await tester.tap(find.byType(BareDropdown<String?>));
    await tester.pumpAndSettle();
    await tester.tapAt(const Offset(5, 5));
    await tester.pumpAndSettle();
    expect(picks, 1);
  });

  testWidgets('a switch keeps its knob inside its track right to left',
      (tester) async {
    await tester.pumpWidget(host(Directionality(
      textDirection: TextDirection.rtl,
      child: HouseToggle(value: true, onChanged: (_) {}),
    )));
    await tester.pumpAndSettle();
    final track = tester.getRect(find.byType(AnimatedContainer));
    final knob = tester.getRect(find.descendant(
        of: find.byType(AnimatedSlide), matching: find.byType(Container)));
    expect(knob.left, greaterThanOrEqualTo(track.left));
    expect(knob.right, lessThan(track.center.dx));
  });

  testWidgets('the Timeline scrollbar draws in a gutter shorter than its thumb',
      (tester) async {
    final controller = ScrollController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(host(Column(mainAxisSize: MainAxisSize.min, children: [
      SizedBox(
        width: 100,
        height: 100,
        child: SingleChildScrollView(
            controller: controller,
            child: const SizedBox(width: 100, height: 400)),
      ),
      SizedBox(
          width: 10, height: 12, child: GutterScrollbar(controller: controller)),
    ])));
    controller.jumpTo(50);
    await tester.pump();
    expect(tester.takeException(), isNull);
    expect(find.byKey(const ValueKey('tl-gutter-thumb')), findsOneWidget);
  });
}
