import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/flare_window.dart';
import 'package:lumit_flutter/src/rust/api/flare.dart';
import 'package:lumit_flutter/widgets/escape_ladder.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('Backspace in a name leaves the element alone', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final p = freshProject();
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      size: const Size(1400, 900),
      child: FlareWindow(
        design: flarePresets()
            .firstWhere((p) => '"kind"'.allMatches(p.json).length > 1)
            .json,
        onUse: (_) {},
        onCancel: () {},
      ),
    ));
    await tester.pump();
    final row = find.byKey(const ValueKey('flare-element-1'));
    expect(row, findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('flare-name')));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
    await tester.pump();
    expect(row, findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
  });

  testWidgets('Escape drops a rename or a row drag and not the window',
      (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final p = freshProject();
    var closed = 0;
    addTearDown(EscapeLadder.register(EscapeRung.dialog, () {
      closed++;
      return true;
    }));
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      size: const Size(1400, 900),
      child: FlareWindow(
        design: flarePresets()
            .firstWhere((p) => '"kind"'.allMatches(p.json).length > 1)
            .json,
        onUse: (_) {},
        onCancel: () {},
      ),
    ));
    await tester.pump();
    final row = find.byKey(const ValueKey('flare-element-0'));
    String name() => tester
        .widgetList<Text>(find.descendant(of: row, matching: find.byType(Text)))
        .first
        .data!;
    final was = name();
    await tester.tap(row);
    await tester.tap(row);
    await tester.pump();
    final field = find.byKey(const ValueKey('flare-element-name-0'));
    await tester.enterText(field, 'Other');
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    expect(field, findsNothing);
    expect(name(), was);

    final grip = await tester.startGesture(
        tester.getCenter(find.byKey(const ValueKey('flare-grip-0'))));
    await grip.moveBy(const Offset(0, 30));
    await grip.moveBy(const Offset(0, 30));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await grip.up();
    await tester.pump();
    expect(name(), was);
    expect(closed, 0);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
  });
}
