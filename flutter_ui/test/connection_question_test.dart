import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/connection_question.dart';
import 'package:lumit_flutter/src/rust/api/connections.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

Future<Future<bool>> ask(WidgetTester tester, Size size, String location,
    {int count = 1}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  late BuildContext host;
  await tester.pumpWidget(Directionality(
    textDirection: TextDirection.ltr,
    child: MediaQuery(
        data: MediaQueryData(size: size),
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
  final request =
      BridgeConnection(name: 'name', location: location, count: count);
  final answer = askConnection(host, request);
  await tester.pumpAndSettle();
  return answer;
}

void main() {
  final long = r'\\' + List.filled(4, 'n' * 60).join('.');

  testWidgets('a long network name still allows declining with the keyboard',
      (tester) async {
    final answer = await ask(tester, const Size(302, 220), long);
    expect(find.byKey(const ValueKey('connection-allow')).hitTestable(),
        findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(await answer, isFalse);
  });

  testWidgets('a long network name is shown whole in the smallest window',
      (tester) async {
    final answer = await ask(tester, const Size(840, 560), long);
    final scroll = tester.state<ScrollableState>(find.byType(Scrollable));
    expect(scroll.position.maxScrollExtent, 0);
    expect(tester.takeException(), isNull);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(await answer, isFalse);
  });

  testWidgets('a screen reader hears where the files are before the buttons',
      (tester) async {
    final semantics = tester.ensureSemantics();
    final answer = await ask(
        tester, const Size(840, 560), r'\\nas.invalid@8443\media',
        count: 12);
    final path = computerLabel(r'\\nas.invalid@8443\media');
    final text = 'This project contains 12 files which are stored on $path.';
    final read = [
      for (final node in tester.semantics.simulatedAccessibilityTraversal())
        node.label
    ];
    expect(find.semantics.byLabel('Connect to remote drive\n$text'),
        findsOneWidget);
    expect(read, containsAllInOrder([text, 'Not now', 'Connect']));
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    await answer;
    semantics.dispose();
  });
}
