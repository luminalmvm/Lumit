
import 'dart:io';
import 'dart:ui';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';

int r(Color c) => (c.r * 255).round();
int g(Color c) => (c.g * 255).round();
int b(Color c) => (c.b * 255).round();

void main() {
  test('scheme mode matches built theme', () {
    for (final scheme in LumitColorScheme.values) {
      expect(scheme.build().mode, scheme.mode, reason: scheme.name);
    }
  });

  test('dark scheme viewer surround is exactly neutral (r == g == b)', () {
    for (final scheme in LumitColorScheme.values
        .where((s) => s.mode == ThemeMode2.dark)) {
      final c = scheme.build().viewerSurround;
      expect(g(c), r(c), reason: '$scheme viewer surround not neutral');
      expect(b(c), r(c), reason: '$scheme viewer surround not neutral');
    }
  });

  test('both faces are named by the theme and bundled by pubspec', () {
    // A family the theme asks for but pubspec never declares renders as the
    // platform default and nothing complains, so pin the pair together.
    expect(LumitTheme.fontFamily, 'Hanken Grotesk');
    expect(LumitTheme.dark().mono.fontFamily, 'Paper Mono');
    final pubspec = File('pubspec.yaml').readAsStringSync();
    expect(pubspec, contains('family: Hanken Grotesk'));
    expect(pubspec, contains('family: Paper Mono'));
    // Every fallback the theme names has to be bundled too, or Cyrillic
    // drops to whatever the platform has.
    expect(LumitTheme.monoFontFamilyFallback.first, 'Geist Mono');
    expect(pubspec, contains('family: Geist Mono'));
  });
}
