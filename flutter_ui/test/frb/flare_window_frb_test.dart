import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/flare_window.dart';
import 'package:lumit_flutter/src/rust/api/flare.dart';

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
}
