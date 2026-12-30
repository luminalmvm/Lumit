import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/pro_button.dart';

void main() {
  Widget host(Widget child) => Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Center(child: child),
        ),
      );
  final buttons = {
    'HouseButton': HouseButton(onPressed: () {}, child: const Text('Add')),
    'ProButton': ProButton(onPressed: () {}, child: const Text('Add')),
  };
  for (final MapEntry(key: name, value: button) in buttons.entries) {
    testWidgets('$name can go away while it is held down', (tester) async {
      await tester.pumpWidget(host(button));
      final press = await tester.startGesture(tester.getCenter(find.text('Add')));
      await tester.pump();
      await tester.pumpWidget(host(const SizedBox()));
      await press.up();
      expect(tester.takeException(), isNull);
    });
  }
}
