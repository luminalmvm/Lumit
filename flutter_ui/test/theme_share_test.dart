
import 'dart:io' hide Platform;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/theme/custom_theme.dart';
import 'package:lumit_flutter/theme/style_sheet.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/theme/theme_file.dart';
import 'package:lumit_flutter/theme/theme_tokens.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// A settings file of this test's own: every workspace call that changes a
/// theme saves, and the store is machine state a test must not reach.
String _scratchStore(String name) =>
    '${Directory.systemTemp.path}${Platform.pathSeparator}'
    'lumit-test-$name${Platform.pathSeparator}workspace.json';

Workspace _workspace(String name) {
  final dir = File(_scratchStore(name)).parent;
  if (dir.existsSync()) dir.deleteSync(recursive: true);
  Workspace.storeOverride = _scratchStore(name);
  addTearDown(() => Workspace.storeOverride = null);
  return Workspace();
}

void main() {
  test('a problem names the line it is on', () {
    final style = StyleSheet.parse(
        'button {\n  radius: 4;\n  colr: red;\n}\n', name: 'Mine');
    expect(style.problems.single, startsWith('Line 3:'));
  });

  group('the theme file', () {
    test('a theme survives being written and read', () {
      final made = CustomTheme.from('Mine', LumitTheme.catppuccinMocha());
      final read = readThemeFile(encodeThemeFile(made));
      expect(read.refusal, isNull);
      expect(read.theme!.name, 'Mine');
      expect(read.theme!.mode, ThemeMode2.dark);
      // The file holds only what differs from its base, so compare the
      // themes they build rather than the stored maps.
      final want = made.build(ThemeShape.studio);
      final got = read.theme!.build(ThemeShape.studio);
      for (final token in themeTokens) {
        expect(token.read(got), token.read(want), reason: token.key);
      }
    });

    test('a theme kept in the settings keeps its see-through colours', () {
      final made = CustomTheme.from('Mine', LumitTheme.dark());
      final got = CustomTheme.fromJson(made.toJson())!.build(ThemeShape.studio);
      final want = made.build(ThemeShape.studio);
      for (final token in themeTokens) {
        expect(token.read(got).a, closeTo(token.read(want).a, 0.005),
            reason: token.key);
      }
    });

    /// Picking the wrong file is a normal thing to do, so it comes back as a
    /// sentence rather than an exception.
    test('what is not a theme is refused with a reason', () {
      for (final text in ['not json at all', '[]', '"a string"']) {
        final read = readThemeFile(text);
        expect(read.theme, isNull, reason: text);
        expect(read.refusal, isNotNull, reason: text);
      }
      expect(
          readThemeFile('{"format": "lumit-keymap", "bindings": []}').refusal,
          l10n.themeFileNotATheme);
      // A theme with no name could not be selected once it was in.
      expect(readThemeFile('{"colours": {"accent": "#ffffff"}}').theme, isNull);
      // And a named theme with nothing in it is a file that would change
      // nothing, which is worth saying rather than silently importing.
      expect(readThemeFile('{"name": "Empty", "colours": {}}').theme, isNull);
    });
  });

  group('the shelf of verbs', () {
    test('an import never overwrites a theme of the same name', () {
      final ws = _workspace('theme-import');
      ws.saveCustomTheme(CustomTheme.from('Ocean', LumitTheme.dark()));

      final incoming = CustomTheme.from('Ocean', LumitTheme.light());
      final landed = ws.importCustomTheme(incoming);

      expect(landed, 'Ocean 2');
      expect(ws.customThemes.map((t) => t.name), ['Ocean', 'Ocean 2']);
      expect(ws.customThemeName, 'Ocean 2', reason: 'an import selects itself');
      expect(ws.customThemes.first.mode, ThemeMode2.dark,
          reason: 'the one that was already there is untouched');
      expect(ws.theme.mode, ThemeMode2.light);
    });

    test('two theme files with one name are both listed', () {
      final ws = _workspace('theme-twins');
      ws.saveCustomTheme(CustomTheme.from('Night', LumitTheme.dark()));
      final file = Directory(Workspace.themesFolder()).listSync().single as File;
      file.copySync('${file.parent.path}${Platform.pathSeparator}Night 2.lumtheme');
      ws.reloadThemes();
      expect(ws.customThemes.map((t) => t.name), ['Night 2', 'Night']);
      expect(ws.themeNameAt(file.path), 'Night');
    });

    test('an imported theme survives a restart', () {
      final ws = _workspace('theme-import-persist');
      final read = readThemeFile(
          encodeThemeFile(CustomTheme.from('Ocean', LumitTheme.gruvboxDark())));
      ws.importCustomTheme(read.theme!);

      final restored = Workspace()..applyJson(ws.toJson());
      expect(restored.customThemes.single.name, 'Ocean');
      expect(restored.customThemeName, 'Ocean');
      for (final token in themeTokens) {
        expect(token.read(restored.theme), token.read(LumitTheme.gruvboxDark()),
            reason: token.key);
      }
    });
  });
}
