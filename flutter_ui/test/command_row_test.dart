import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  Future<List<String>> press(WidgetTester tester, {required bool enabled}) async {
    final log = <String>[];
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Align(
          alignment: Alignment.topLeft,
          child: FloatSurface(
            width: 200,
            child: commandRow('Reset', enabled ? () => log.add('act') : null,
                () => log.add('close'),
                id: 'reset'),
          ),
        ),
      ),
    ));
    await tester.tap(find.byKey(const ValueKey<String>('reset')));
    await tester.pumpAndSettle();
    return log;
  }

  testWidgets('a row closes its menu, then acts once', (tester) async {
    expect(await press(tester, enabled: true), ['close', 'act']);
  });

  testWidgets('a disabled row neither closes nor acts', (tester) async {
    expect(await press(tester, enabled: false), isEmpty);
  });
}
