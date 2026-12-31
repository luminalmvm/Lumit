import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  testWidgets('a control inside a row shows its own tip and not the row\'s',
      (tester) async {
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: MediaQuery(
        data: const MediaQueryData(),
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: true,
          child: Overlay(initialEntries: [
            OverlayEntry(
              builder: (_) => const Align(
                alignment: Alignment.topLeft,
                child: LumitTooltip(
                  message: 'row',
                  child: SizedBox(
                    width: 200,
                    height: 40,
                    child: Align(
                      alignment: Alignment.centerLeft,
                      child: LumitTooltip(
                        message: 'arrow',
                        child: SizedBox.square(dimension: 20),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ]),
        ),
      ),
    ));
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: const Offset(400, 400));
    Future<void> rest(Offset at, {required bool row, required bool arrow}) async {
      await mouse.moveTo(at);
      await tester.pump(const Duration(milliseconds: 600));
      await tester.pump();
      expect(find.text('row'), row ? findsOneWidget : findsNothing);
      expect(find.text('arrow'), arrow ? findsOneWidget : findsNothing);
    }

    await rest(const Offset(10, 20), row: false, arrow: true);
    await rest(const Offset(150, 20), row: true, arrow: false);
    await rest(const Offset(10, 20), row: false, arrow: true);
    await rest(const Offset(400, 400), row: false, arrow: false);
    await mouse.removePointer();
  });
}
