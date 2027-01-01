// Tab hops between value wells, and the well it lands on is ready to type in
// (15-DESIGN §12A.3).
//
// Binding behaviour of every value field in a panel rather than of any one
// panel: the hop **opens the next well's editor with the whole value
// selected**, goes past other controls and **runs on past the end of a row**,
// with `Shift+Tab` mirroring back up. A well only walked through is not
// written.

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

final _written = <num>[];

Widget _harness() => MaterialApp(
      home: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: ValueTabScope(
          child: Overlay(
            initialEntries: [
              OverlayEntry(
                builder: (_) => Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    for (var row = 0; row < 2; row++)
                      Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          HouseButton(
                              onPressed: () {}, child: const Text('key')),
                          for (var col = 0; col < 2; col++)
                            DragValueField(
                              key: ValueKey('r${row}c$col'),
                              value: row * 10 + col,
                              min: 0,
                              max: 100,
                              suffix: (row, col) == (1, 1) ? ' px' : null,
                              onChanged: _written.add,
                            ),
                        ],
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );

String? _editing(WidgetTester tester) {
  final open = find.byType(EditableText).evaluate();
  if (open.isEmpty) return null;
  final field = tester.firstWidget<DragValueField>(find.ancestor(
    of: find.byType(EditableText),
    matching: find.byType(DragValueField),
  ));
  return (field.key as ValueKey<String>).value;
}

Future<void> _tab(WidgetTester tester, {bool shift = false}) async {
  if (shift) await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
  await tester.sendKeyEvent(LogicalKeyboardKey.tab);
  if (shift) await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('Tab walks the wells in reading order and writes only the typed',
      (tester) async {
    await tester.pumpWidget(_harness());
    await tester.tap(find.byKey(const ValueKey('r0c0')));
    await tester.pumpAndSettle();
    await _tab(tester);
    expect(_editing(tester), 'r0c1');
    final editor = tester.widget<EditableText>(find.byType(EditableText));
    expect(editor.controller.selection,
        const TextSelection(baseOffset: 0, extentOffset: 1));

    await tester.enterText(find.byType(EditableText), '7');
    await _tab(tester);
    expect(_editing(tester), 'r1c0');
    await _tab(tester, shift: true);
    expect(_editing(tester), 'r0c1');

    expect(_written, [7]);

    await tester.tap(find.byKey(const ValueKey('r1c1')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(EditableText), '12px');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(_written, [7, 12]);
  });

  testWidgets('Escape in a box reached by Tab rests there, and Tab moves on',
      (tester) async {
    _written.clear();
    await tester.pumpWidget(_harness());
    String? resting() {
      final at = FocusManager.instance.primaryFocus?.context;
      final field = at?.findAncestorWidgetOfExactType<DragValueField>();
      return (field?.key as ValueKey<String>?)?.value;
    }

    await _tab(tester);
    await _tab(tester);
    expect(_editing(tester), 'r0c0');
    await _tab(tester);
    expect(_editing(tester), 'r0c1');

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(_editing(tester), isNull);
    expect(resting(), 'r0c1');

    await _tab(tester);
    expect(_editing(tester), isNull);
    expect(resting(), isNull);
    expect(
        FocusManager.instance.primaryFocus?.context
            ?.findAncestorWidgetOfExactType<HouseButton>(),
        isNotNull);

    await _tab(tester);
    expect(_editing(tester), 'r1c0');
    for (final at in ['r1c0', null]) {
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(_editing(tester), isNull);
      expect(resting(), at);
    }

    await tester.tap(find.byKey(const ValueKey('r0c0')));
    await tester.pumpAndSettle();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(resting(), isNull, reason: 'a clicked box gives the keyboard back');
    expect(_written, isEmpty);
  });

  testWidgets('Enter on an untouched number keeps every digit it has',
      (tester) async {
    num? written;
    await tester.pumpWidget(MaterialApp(
      home: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Center(
          child: DragValueField(
            value: 33.3333,
            min: 0,
            max: 100,
            decimals: 1,
            onChanged: (v) => written = v,
          ),
        ),
      ),
    ));
    await tester.tap(find.byType(DragValueField));
    await tester.pumpAndSettle();
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(written, 33.3333);
  });
}
