import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/grade_bars.dart';
import 'package:lumit_flutter/panels/grade_range_bar.dart';
import 'package:lumit_flutter/panels/grade_wheel.dart';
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

  testWidgets('Escape drops a grade drag and the rest of it does nothing',
      (tester) async {
    const grey = [1.0, 1.0, 1.0];
    const black = Color(0xFF000000);
    final said = <String>[];
    void start() => said.add('start');
    void live(Object _) => said.add('live');
    void commit(Object _) => said.add('commit');
    void cancel() => said.add('cancel');
    for (final control in <Widget>[
      GradeRangeBar(
          range: (low: 0.2, high: 0.8, soft: 0),
          colours: const [black, Color(0xFFFFFFFF)],
          enabled: true,
          onStart: start,
          onLive: live,
          onCommit: commit,
          onCancel: cancel),
      GradeWheel(
          rgb: grey,
          neutral: 1,
          reach: 1,
          masterSpan: 1,
          size: 100,
          enabled: true,
          keyed: false,
          onStart: start,
          onLive: live,
          onCommit: commit,
          onCancel: cancel),
      GradeBars(
          rgb: grey,
          neutral: 1,
          span: 1,
          min: 0,
          max: 2,
          height: 100,
          enabled: true,
          keyed: false,
          colours: const [black, black, black, black],
          onStart: start,
          onLive: live,
          onCommit: commit,
          onCancel: cancel),
    ]) {
      said.clear();
      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(width: 200, child: control),
          ),
        ),
      ));
      final bars = control is GradeBars;
      final hand = await tester.startGesture(bars
          ? tester.getCenter(find.byKey(const ValueKey('grade-bar-0')))
          : control is GradeWheel
              ? const Offset(50, 50)
              : const Offset(100, 5));
      final by = bars ? const Offset(0, 30) : const Offset(30, 0);
      await hand.moveBy(by);
      await hand.moveBy(by);
      expect(said, contains('live'), reason: '$control');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      expect(said.last, 'cancel', reason: '$control');
      await hand.moveBy(by);
      await hand.up();
      await tester.pump(const Duration(milliseconds: 500));
      expect(said.last, 'cancel', reason: '$control');
      expect(said, isNot(contains('commit')), reason: '$control');
    }
  });
}
