import 'package:flutter/gestures.dart' show PointerDeviceKind;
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

  Widget moving(ValueNotifier<Widget> shown) => Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.all,
          showTooltips: false,
          child: Overlay(initialEntries: [
            OverlayEntry(
              builder: (_) => Center(
                child: ValueListenableBuilder<Widget>(
                  valueListenable: shown,
                  builder: (_, child, __) => child,
                ),
              ),
            ),
          ]),
        ),
      );

  testWidgets('a mark can go away while it is held down', (tester) async {
    final shown = ValueNotifier<Widget>(HoverMark(
      swells: true,
      builder: (_, __) =>
          const SizedBox(width: 40, height: 40, child: Text('Close')),
    ));
    addTearDown(shown.dispose);
    await tester.pumpWidget(moving(shown));
    final mouse =
        await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: Offset.zero);
    await mouse.moveTo(tester.getCenter(find.text('Close')));
    await tester.pumpAndSettle();
    await mouse.down(tester.getCenter(find.text('Close')));
    await tester.pump();
    shown.value = const SizedBox();
    await tester.pump();
    await mouse.up();
    await tester.pump();
    expect(tester.takeException(), isNull);
    await mouse.removePointer();
  });

  testWidgets('a dragged thing can go away as it is let go', (tester) async {
    final shown = ValueNotifier<Widget>(const LiftDraggable<String>(
      data: 'a',
      feedback: SizedBox(width: 30, height: 20),
      child: SizedBox(width: 40, height: 40, child: Text('Drag')),
    ));
    addTearDown(shown.dispose);
    await tester.pumpWidget(moving(shown));
    final drag = await tester.startGesture(tester.getCenter(find.text('Drag')));
    await drag.moveBy(const Offset(60, 30));
    await tester.pump();
    await drag.up();
    shown.value = const SizedBox();
    await tester.pump();
    expect(tester.takeException(), isNull);
    await tester.pumpAndSettle();
  });
}
