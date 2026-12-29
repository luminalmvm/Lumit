import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/comp_settings_frb.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/escape_ladder.dart';

void main() {
  late (int, int) rate;
  late bool auto;
  late List<Object> written;
  late int entered;
  late int shut;
  late List<bool> typing;

  setUp(() {
    rate = (24, 1);
    auto = false;
    written = [];
    entered = 0;
    shut = 0;
    typing = [];
    addTearDown(EscapeLadder.register(EscapeRung.dialog, () {
      shut++;
      return true;
    }));
  });

  Widget host(
          {bool word = false,
          bool live = false,
          bool panel = false,
          double max = 10000}) =>
      MaterialApp(
        home: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Overlay(initialEntries: [
            OverlayEntry(
              builder: (_) => Center(
                child: StatefulBuilder(
                  builder: (context, set) =>
                      Row(mainAxisSize: MainAxisSize.min, children: [
                      SizedBox(
                        width: 160,
                        child: RateField(
                          rate: auto ? (30000, 1001) : rate,
                          max: max,
                          live: live,
                          word: word
                              ? ValueChoice.word('Composition',
                                  value: 30000 / 1001,
                                  chosen: auto,
                                  onPicked: () => set(() {
                                        auto = true;
                                        written.add('Composition');
                                      }))
                              : null,
                          onChanged: (r) => set(() {
                            auto = false;
                            rate = r;
                            written.add(r);
                          }),
                          onSubmitted: panel ? null : () => entered++,
                          onTyped: typing.add,
                        ),
                      ),
                      SizedBox(
                        width: 80,
                        child: DragValueField(
                          key: const ValueKey('next'),
                          value: 7,
                          min: 0,
                          max: 100,
                          onChanged: (_) {},
                        ),
                      ),
                      const SizedBox(width: 60, height: 60, key: ValueKey('off')),
                  ]),
                ),
              ),
            ),
          ]),
        ),
      );

  final box = find.byType(RateField);
  final rows = find.byType(MenuRow);
  Finder row(String text) => find.descendant(of: rows, matching: find.text(text));
  Offset arrowOf(WidgetTester tester) =>
      tester.getCenter(find.descendant(of: box, matching: find.byType(Caret)));
  Offset numberOf(WidgetTester tester) =>
      tester.getTopRight(box) + const Offset(-32, 10);
  String typed(WidgetTester tester) =>
      tester.widget<EditableText>(find.byType(EditableText)).controller.text;

  Future<void> press(WidgetTester tester, Offset at) async {
    await tester.tapAt(at, kind: PointerDeviceKind.mouse);
    await tester.pumpAndSettle();
  }

  Future<void> key(WidgetTester tester, LogicalKeyboardKey key) async {
    await tester.sendKeyEvent(key);
    await tester.pumpAndSettle();
  }

  Future<void> type(WidgetTester tester, String text) async {
    final editor =
        find.descendant(of: box, matching: find.byType(EditableText));
    if (editor.evaluate().isEmpty) await press(tester, numberOf(tester));
    await tester.enterText(editor, text);
    await tester.pump();
  }

  Future<void> enter(WidgetTester tester) async {
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
  }

  testWidgets('a press selects the number and clicking away takes what is typed',
      (tester) async {
    await tester.pumpWidget(host());
    await press(tester, numberOf(tester));
    final text = tester
        .widget<EditableText>(find.byType(EditableText))
        .controller
        .value;
    expect((text.text, text.selection.start, text.selection.end), ('24', 0, 2));

    for (final (said, pair) in [
      ('50 fps', (50, 1)),
      ('23,976', (24000, 1001)),
      ('24000/1001', (24000, 1001)),
      ('60*2', (120, 1)),
    ]) {
      await type(tester, said);
      await tester.tap(find.byKey(const ValueKey('off')),
          kind: PointerDeviceKind.mouse, warnIfMissed: false);
      await tester.pumpAndSettle();
      expect(rate, pair, reason: said);
    }
  });

  testWidgets('opening and leaving changes nothing', (tester) async {
    rate = (1000000, 33367);
    await tester.pumpWidget(host());
    await press(tester, numberOf(tester));
    expect(typed(tester), '29.97');
    await key(tester, LogicalKeyboardKey.tab);
    await press(tester, arrowOf(tester));
    await key(tester, LogicalKeyboardKey.escape);
    await key(tester, LogicalKeyboardKey.escape);
    expect(written, isEmpty);
    expect(rate, (1000000, 33367));
  });

  testWidgets('Enter presses the window unless the number had to change',
      (tester) async {
    await tester.pumpWidget(host());
    await type(tester, '30');
    await enter(tester);
    expect((rate, entered), ((30, 1), 1));

    await type(tester, '20000');
    await enter(tester);
    expect((rate, entered), ((10000, 1), 1));
    expect(typed(tester), '10000');
    await enter(tester);
    expect(entered, 2);

    await type(tester, 'half');
    await enter(tester);
    expect((rate, entered), ((10000, 1), 2));
    expect(typed(tester), '10000');
    await type(tester, '0');
    await enter(tester);
    expect((rate, entered), ((10000, 1), 2));
    await tester.pump(const Duration(seconds: 1));
  });

  testWidgets('Escape shuts the list, then the typing, then the window',
      (tester) async {
    await tester.pumpWidget(host());
    await type(tester, '30');
    await key(tester, LogicalKeyboardKey.escape);
    expect(written, isEmpty);
    expect(shut, 0);
    expect(find.byType(EditableText), findsNothing);

    await press(tester, arrowOf(tester));
    expect(rows, findsWidgets);
    await key(tester, LogicalKeyboardKey.escape);
    expect(rows, findsNothing);
    expect(shut, 0);
    await key(tester, LogicalKeyboardKey.escape);
    expect(shut, 1);
  });

  testWidgets('the arrow opens the list on what is set, and a row sets it',
      (tester) async {
    await tester.pumpWidget(host(word: true));
    await press(tester, arrowOf(tester));
    expect(row('Composition'), findsOneWidget);
    await tester.tap(row('23.976'));
    await tester.pumpAndSettle();
    expect(rate, (24000, 1001));
    expect(rows, findsNothing);
    expect(typed(tester), '23.976');

    await press(tester, arrowOf(tester));
    await press(tester, arrowOf(tester));
    expect(rows, findsNothing);

    await type(tester, '41');
    await press(tester, arrowOf(tester));
    expect(rate, (41, 1));
    expect(rows, findsWidgets);
    await tester.tap(row('Composition'));
    await tester.pumpAndSettle();
    expect(auto, isTrue);
    expect(find.descendant(of: box, matching: find.text('Composition')),
        findsOneWidget);
  });

  testWidgets('the arrow keys open the list, move in it and pick',
      (tester) async {
    await tester.pumpWidget(host());
    await press(tester, numberOf(tester));
    await key(tester, LogicalKeyboardKey.arrowDown);
    expect(rows, findsWidgets);
    expect(written, isEmpty);
    await key(tester, LogicalKeyboardKey.arrowDown);
    await key(tester, LogicalKeyboardKey.enter);
    expect((rate, entered), ((25, 1), 0));
    expect(rows, findsNothing);

    await key(tester, LogicalKeyboardKey.arrowUp);
    await key(tester, LogicalKeyboardKey.home);
    await key(tester, LogicalKeyboardKey.enter);
    final (_, num, den) = compRatePresets.first;
    expect(rate, (num, den));

    await key(tester, LogicalKeyboardKey.arrowDown);
    await key(tester, LogicalKeyboardKey.end);
    await key(tester, LogicalKeyboardKey.enter);
    final (_, lastNum, lastDen) = compRatePresets.last;
    expect(rate, (lastNum, lastDen));

    await key(tester, LogicalKeyboardKey.arrowDown);
    await tester.enterText(find.byType(EditableText), '5');
    await tester.pumpAndSettle();
    expect(rows, findsNothing);
    await key(tester, LogicalKeyboardKey.tab);
    expect(rate, (5, 1));
    expect(
        find.descendant(
            of: find.byKey(const ValueKey('next')),
            matching: find.byType(EditableText)),
        findsOneWidget);
  });

  testWidgets('in a panel the keyboard is let go once a number is in',
      (tester) async {
    await tester.pumpWidget(host(panel: true, word: true));
    void letGo(String after) {
      expect(find.byType(EditableText), findsNothing, reason: after);
      expect(FocusManager.instance.primaryFocus, isA<FocusScopeNode>(),
          reason: after);
    }

    await press(tester, arrowOf(tester));
    await tester.tap(row('50'));
    await tester.pumpAndSettle();
    expect(rate, (50, 1));
    letGo('a pick');

    await press(tester, numberOf(tester));
    await key(tester, LogicalKeyboardKey.arrowDown);
    await key(tester, LogicalKeyboardKey.home);
    await key(tester, LogicalKeyboardKey.enter);
    expect(auto, isTrue);
    letGo('a pick with the keys');

    await type(tester, '20000');
    await enter(tester);
    expect(rate, (10000, 1));
    letGo('Enter');

    await press(tester, arrowOf(tester));
    await key(tester, LogicalKeyboardKey.escape);
    letGo('the list shut again');
    await tester.pump(const Duration(seconds: 1));
  });

  testWidgets('a space over the number is not an empty box', (tester) async {
    await tester.pumpWidget(host(panel: true, word: true));
    await type(tester, ' ');
    await press(tester, tester.getCenter(find.byKey(const ValueKey('off'))));
    expect(written, isEmpty);
    expect(find.byType(EditableText), findsNothing);
  });

  testWidgets('typing says how it ended', (tester) async {
    await tester.pumpWidget(host());
    await type(tester, '3');
    await key(tester, LogicalKeyboardKey.escape);
    expect(typing, [true, false]);
    typing.clear();
    await type(tester, 'abc');
    await key(tester, LogicalKeyboardKey.tab);
    expect(typing, [true, false]);
    typing.clear();
    await type(tester, '30');
    await key(tester, LogicalKeyboardKey.tab);
    expect((typing.last, rate), (true, (30, 1)));
    await tester.pump(const Duration(seconds: 1));
  });

  testWidgets('the pointer leaving the list leaves its row lit',
      (tester) async {
    await tester.pumpWidget(host());
    await press(tester, arrowOf(tester));
    final mouse = TestPointer(7, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(mouse.hover(tester.getCenter(row('50'))));
    await tester.pump();
    await tester.sendEventToBinding(mouse.hover(const Offset(2, 2)));
    await tester.pump();
    await key(tester, LogicalKeyboardKey.enter);
    expect((rate, entered), ((50, 1), 0));
  });

  testWidgets('left empty, the box goes back to its word', (tester) async {
    await tester.pumpWidget(host(word: true));
    await type(tester, '');
    await key(tester, LogicalKeyboardKey.tab);
    expect(written, ['Composition']);
    await type(tester, '48');
    await key(tester, LogicalKeyboardKey.tab);
    expect((auto, rate), (false, (48, 1)));
  });

  testWidgets('a drag steps in whole numbers and Escape puts the rate back',
      (tester) async {
    rate = (24000, 1001);
    await tester.pumpWidget(host(live: true));
    final drag = await tester.startGesture(numberOf(tester),
        kind: PointerDeviceKind.mouse);
    await drag.moveBy(const Offset(4, 0));
    for (var i = 0; i < 5; i++) {
      await drag.moveBy(const Offset(4, 0));
      await tester.pump();
    }
    expect(rate.$2, 1);
    expect(rate.$1, greaterThan(24));
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(rate, (24000, 1001));
    await drag.up();
    await tester.pumpAndSettle();
    expect(rate, (24000, 1001));
    expect(shut, 0);
  });

  testWidgets('a drag past the end turns round at once', (tester) async {
    await tester.pumpWidget(host(live: true));
    final drag = await tester.startGesture(numberOf(tester),
        kind: PointerDeviceKind.mouse);
    for (var i = 0; i < 10; i++) {
      await drag.moveBy(const Offset(-40, 0));
      await tester.pump();
    }
    expect(rate, (1, 1));
    await drag.moveBy(const Offset(12, 0));
    await tester.pump();
    expect(rate, (4, 1));
    await drag.up();
    await tester.pumpAndSettle();
  });

  testWidgets('Escape on a drag from a word writes nothing', (tester) async {
    auto = true;
    await tester.pumpWidget(host(word: true));
    final drag = await tester.startGesture(numberOf(tester),
        kind: PointerDeviceKind.mouse);
    for (var i = 0; i < 6; i++) {
      await drag.moveBy(const Offset(4, 0));
      await tester.pump();
    }
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await drag.up();
    await tester.pumpAndSettle();
    expect(written, isEmpty);
    expect(auto, isTrue);
  });

  testWidgets('the wheel over the box never changes it', (tester) async {
    await tester.pumpWidget(host());
    final pointer = TestPointer(1, PointerDeviceKind.mouse)
      ..hover(numberOf(tester));
    await tester.sendEventToBinding(pointer.scroll(const Offset(0, 40)));
    await tester.pumpAndSettle();
    expect(written, isEmpty);
  });

  testWidgets('a row that cannot be used says why and stays put',
      (tester) async {
    num value = 100;
    await tester.pumpWidget(MaterialApp(
      home: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: true,
        child: Overlay(initialEntries: [
          OverlayEntry(
            builder: (_) => Center(
              child: SizedBox(
                width: 120,
                child: DragValueField(
                  name: 'Size',
                  value: value,
                  min: 1,
                  max: 400,
                  choices: const [
                    ValueChoice(100),
                    ValueChoice(200, disabledReason: 'Bigger than the picture'),
                  ],
                  onChanged: (v) => value = v,
                ),
              ),
            ),
          ),
        ]),
      ),
    ));
    await tester.tap(find.byType(Caret), kind: PointerDeviceKind.mouse);
    await tester.pumpAndSettle();
    await tester.tap(row('200'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(value, 100);
    expect(rows, findsNWidgets(2));
    expect(
        find.byWidgetPredicate((w) =>
            w is LumitTooltip && w.message == 'Bigger than the picture'),
        findsOneWidget);
  });

  testWidgets('a screen reader hears the name, the number and the list',
      (tester) async {
    final handle = tester.ensureSemantics();
    auto = true;
    await tester.pumpWidget(host(word: true));
    expect(find.bySemanticsLabel('Frame rate'), findsOneWidget);
    expect(
        tester.getSemantics(find.bySemanticsLabel('Frame rate')).value,
        '29.97, Composition');
    final arrow = tester.getSemantics(find.bySemanticsLabel('Frame rate list'));
    expect(
        arrow,
        isSemantics(isButton: true, hasExpandedState: true, hasTapAction: true));

    void tapArrow() => tester.binding.performSemanticsAction(
        SemanticsActionEvent(
            type: SemanticsAction.tap,
            viewId: tester.view.viewId,
            nodeId: arrow.id));
    tapArrow();
    await tester.pumpAndSettle();
    expect(rows, findsWidgets);
    tester.takeAnnouncements();
    await key(tester, LogicalKeyboardKey.arrowDown);
    expect(tester.takeAnnouncements().map((a) => a.message), ['23.976']);
    tapArrow();
    await tester.pumpAndSettle();
    expect(rows, findsNothing);
    handle.dispose();
  });

  testWidgets('every text size in the list reads the same way',
      (tester) async {
    await tester.pumpWidget(MaterialApp(
      home: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(initialEntries: [
          OverlayEntry(
            builder: (_) => Center(
              child: SizedBox(
                width: 84,
                child: DragValueField(
                  name: 'Size',
                  value: 24,
                  min: 1,
                  max: 2000,
                  decimals: 1,
                  suffix: ' px',
                  choices: const [
                    ValueChoice(24),
                    ValueChoice(96),
                    ValueChoice(120),
                    ValueChoice(400),
                  ],
                  onChanged: (_) {},
                ),
              ),
            ),
          ),
        ]),
      ),
    ));
    await tester.tap(find.byType(Caret), kind: PointerDeviceKind.mouse);
    await tester.pumpAndSettle();
    for (final size in ['24 px', '96 px', '120 px', '400 px']) {
      expect(row(size), findsOneWidget);
    }
  });
}
