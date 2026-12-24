import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/grade_range_bar.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  testWidgets('both soft handles widen outwards on a hue range over red',
      (tester) async {
    for (final (from, by) in [(0.85, -20.0), (0.15, 20.0)]) {
      GradeRange? wrote;
      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: 200,
              child: GradeRangeBar(
                range: (low: -0.1, high: 0.1, soft: 0.05),
                periodic: true,
                colours: const [Color(0xFF000000), Color(0xFFFFFFFF)],
                enabled: true,
                onStart: () {},
                onLive: (_) {},
                onCommit: (r) => wrote = r,
                onCancel: () {},
              ),
            ),
          ),
        ),
      ));
      await tester.dragFrom(Offset(from * 200, 25), Offset(by, 0));
      expect(wrote?.soft, closeTo(0.15, 0.001));
    }
  });

  testWidgets('a range closed at the left end opens again', (tester) async {
    GradeRange? wrote;
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: 200,
            child: GradeRangeBar(
              range: (low: 0, high: 0, soft: 0),
              colours: const [Color(0xFF000000), Color(0xFFFFFFFF)],
              enabled: true,
              onStart: () {},
              onLive: (_) {},
              onCommit: (r) => wrote = r,
              onCancel: () {},
            ),
          ),
        ),
      ),
    ));
    await tester.dragFrom(const Offset(1, 5), const Offset(100, 0));
    expect(wrote?.high, closeTo(0.5, 0.01));
    expect(wrote?.low, 0);
  });
}
