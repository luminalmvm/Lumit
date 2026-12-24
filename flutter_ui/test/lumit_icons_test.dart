
import 'dart:convert';
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
// Prefixed: `icons.dart`'s enum is also called `LumitIcon`, and the widget that
// draws one glyph owns that name here.
import 'package:lumit_flutter/icons/icon_style.dart';
import 'package:lumit_flutter/icons/icons.dart' as icons;
import 'package:lumit_flutter/icons/lumit_icon.dart';
import 'package:lumit_flutter/icons/lumit_icons.dart';

Map<String, String> _glyphBodies() {
  final data = jsonDecode(File('tool/icons/glyphs.json').readAsStringSync())
      as Map<String, dynamic>;
  return {
    for (final section
        in (data['sections'] as List).cast<Map<String, dynamic>>())
      for (final glyph
          in (section['glyphs'] as List).cast<Map<String, dynamic>>())
        glyph['name'] as String: glyph['body'] as String,
  };
}

/// The generator's wrapper, rebuilt here so an edited body in glyphs.json
/// without a re-run fails this test instead of quietly shipping the old
/// drawing.
String _document(String body) => '<svg viewBox="0 0 16 16" fill="none" '
    'stroke="currentColor" stroke-width="1.5" stroke-linecap="round" '
    'stroke-linejoin="round">$body</svg>';

void main() {
  test('the replaced count is icons, not files', () {
    final dir = Directory.systemTemp.createTempSync('lumit-icons');
    addTearDown(() {
      IconStyle.folder = null;
      IconStyle.reload();
      dir.deleteSync(recursive: true);
    });
    for (final name in ['select', 'pointer', 'no-such-icon']) {
      File('${dir.path}/$name.svg').writeAsStringSync('<svg></svg>');
    }
    IconStyle.folder = dir.path;
    IconStyle.reload();
    expect(IconStyle.overrideCount, 1);
  });

  test(
      'every glyph in the source file reached the generated map, drawing and all',
      () {
    final bodies = _glyphBodies();
    expect(bodies, isNotEmpty);
    expect(LumitIcons.byName.keys, unorderedEquals(bodies.keys),
        reason: 'lib/icons/lumit_icons.dart is stale — run '
            '`dart run tool/icons/gen_lumit_icons.dart`');
    bodies.forEach((name, body) {
      expect(LumitIcons.byName[name], _document(body),
          reason: '$name is stale — run '
              '`dart run tool/icons/gen_lumit_icons.dart`');
    });
  });

  test('every document carries the set grammar and nothing coloured', () {
    LumitIcons.byName.forEach((name, svg) {
      expect(svg, startsWith('<svg viewBox="0 0 16 16"'), reason: name);
      expect(svg, contains('stroke="currentColor"'), reason: name);
      expect(svg, contains('stroke-width="1.5"'), reason: name);
      expect(svg, endsWith('</svg>'), reason: name);
      // Monochrome only (docs/15-DESIGN.md §5): the Channels glyph is coloured
      // by the Viewer at runtime, not in the glyph.
      expect(RegExp('#[0-9a-fA-F]{3,8}').hasMatch(svg), isFalse, reason: name);
    });
  });

  /// The gate that keeps the icon list closed.
  ///
  /// Every name the app asks for by [icons.LumitIcon] draws a glyph of the set,
  /// bar the zoom slider's hills, which are painter-drawn on purpose.
  /// A member added without a drawing fails here rather than shipping a mark
  /// that means something else.
  testWidgets('every icon the app asks for is a drawing of the set',
      (tester) async {
    const painterDrawn = <icons.LumitIcon>{
      icons.LumitIcon.zoomExtent,
    };
    for (final icon in icons.LumitIcon.values) {
      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: icons.lumitIcon(icon,
            size: icons.iconSize, color: const Color(0xffffffff)),
      ));
      expect(find.byType(LumitIcon),
          painterDrawn.contains(icon) ? findsNothing : findsOneWidget,
          reason: icon.name);
    }
  });
}
