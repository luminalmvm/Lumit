import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/connection_question.dart';
import 'package:lumit_flutter/src/rust/api/connections.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  testWidgets('a long network name still allows declining with the keyboard',
      (tester) async {
    const size = Size(302, 220);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    late BuildContext host;
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: MediaQuery(
          data: const MediaQueryData(size: size),
          child: ThemeScope(
            theme: LumitTheme.dark(),
            animationLevel: AnimationLevel.none,
            showTooltips: false,
            child: Overlay(initialEntries: [
              OverlayEntry(builder: (context) {
                host = context;
                return const SizedBox.expand();
              })
            ]),
          )),
    ));
    final name = List.filled(4, 'n' * 60).join('.');
    final request = BridgeConnection(
        name: name, location: r'\\' + name + r'\' + 's' * 255, count: 1);
    final answer = askConnection(host, request);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('connection-allow')).hitTestable(),
        findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(await answer, isFalse);
  });
}
