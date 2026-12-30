import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  testWidgets('a tab moved out of a strip that closes leaves it alone',
      (tester) async {
    final tab = GlobalKey();
    Widget strips({required bool closed}) {
      final target = SlideTarget(
          key: tab, active: true, child: const SizedBox(width: 40, height: 20));
      const chip = BoxDecoration(color: Color(0xffffffff));
      return Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.all,
          showTooltips: false,
          child: Row(children: [
            if (!closed) SlideTray(chip: chip, child: target),
            SlideTray(
                key: const ValueKey('stays'),
                chip: chip,
                child: closed ? target : const SizedBox()),
          ]),
        ),
      );
    }

    await tester.pumpWidget(strips(closed: false));
    await tester.pumpWidget(strips(closed: true));
    expect(tester.takeException(), isNull);
    await tester.pumpAndSettle();
  });
}
