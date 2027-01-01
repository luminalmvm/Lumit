
import 'dart:ui' show Locale;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';

void main() {
  // Every test in this file changes the global, so put it back afterwards or a
  // later test file in the same process inherits a German interface.
  tearDown(() => useLocale(const Locale('en')));

  test('a hand-edited settings file cannot stop Lumit opening', () {
    for (final tag in ['', 'not-a-language', 'zz_ZZ', '!!']) {
      expect(() => useLocale(localeFromTag(tag)), returnsNormally,
          reason: 'the tag $tag must resolve to something');
      expect(l10n.menuFile, isNotEmpty);
    }
  });

  test('every supported language names itself in the picker', () {
    // Without this, a language shipped without an endonym would show a blank
    // row — and somebody who had already chosen it could not read their way
    // back to English.
    expect(languageNames.keys.toSet(),
        Strings.supportedLocales.map(localeTag).toSet());
  });

  test('a saved language this build does not know is named as English', () {
    for (final tag in ['', 'not-a-language', 'zz_ZZ', '!!']) {
      expect(languageName(tag), 'English');
    }
    expect(languageName('zh_Hant'), languageNames['zh-Hant']);
  });
}
