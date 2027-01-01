// Picking a language changes every word in the window at once, in the parts that
// only draw again when they are given something new as well.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a new language leaves none of the old one behind',
      (tester) async {
    tester.view.physicalSize = const Size(1800, 1100);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    addTearDown(() => useLocale(const Locale('en')));
    final p = freshProject();
    p.uiState.setSelectedComp(p.state.project!.newComposition(name: 'Scene'));

    Future<List<String>> words() async {
      for (var i = 0; i < 4; i++) {
        await tester.pump(const Duration(seconds: 1));
      }
      return [
        for (final text in tester.widgetList<RichText>(find.byType(RichText)))
          text.text.toPlainText(),
      ]..sort();
    }

    Future<List<String>> opened(String language) async {
      p.uiState.setLanguage(language);
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(LumitAppNew(p.state, p.uiState, welcome: false));
      return words();
    }

    final german = await opened('de');
    final english = await opened('en');
    expect(english, isNot(german));
    p.uiState.setLanguage('de');
    expect(await words(), german);
  });

  testWidgets('a painter that sees nothing new still paints the new words',
      (tester) async {
    var painted = 0;
    final language = ValueNotifier<String>('en');
    addTearDown(language.dispose);
    await tester.pumpWidget(LanguageChange(
        settings: language,
        locale: () => Locale(language.value),
        child: RepaintBoundary(
            child: CustomPaint(painter: _Counts(() => painted++)))));
    await tester.pump();
    expect(painted, 1);
    language.value = 'de';
    await tester.pump();
    expect(painted, 2);
  });
}

class _Counts extends CustomPainter {
  final void Function() painted;
  const _Counts(this.painted);

  @override
  void paint(Canvas canvas, Size size) => painted();

  @override
  bool shouldRepaint(_Counts old) => false;
}
