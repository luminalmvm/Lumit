// How the icon set is drawn, and where a person's own icons come from.
//
// Every glyph in the set is an SVG string drawn with strokes, so one weight
// applies to the whole set at once: the style's own 1.5, or the one the
// person picked in Settings (Engraved is 1.25, Bold is 2). On top
// of that a folder of SVG files, one per icon and named after it
// (`pointer.svg`, `razor.svg`), replaces single icons or, dropped in whole,
// the lot. The folder lives beside the workspace store and is read once at
// launch and again from the Reload button.
//
// A file may be named after the glyph (`direct-select.svg`, `directSelect.svg`)
// or after the older icon name (`pointer.svg`). Case and punctuation are
// ignored, so all of those find the same icon.
//
// A file drawn in one colour is tinted like the set, so it follows hover and
// the active state. One drawn in several colours, or naming the theme's own as
// `var(--accent)`, keeps them, and only its `currentColor` parts follow.

import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show mapEquals;
import 'package:flutter/painting.dart' show Color;
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/theme/theme_tokens.dart';

import 'icons.dart' show LumitIcon, glyphOf;
import 'lumit_icons.dart';

enum IconSet {
  /// The style's own weight: 1.5, unless a style file sets another.
  regular,

  engraved,

  bold,
}

abstract final class IconStyle {
  /// The weight a picked set draws at, or null for the style's own.
  static double? weight;

  static String? folder;

  static final Map<String, String> _overrides = {};

  /// Cached restyled glyphs, keyed by the source and the weight.
  static final Map<(String, double, double), String> _restyled = {};

  static double weightFor(LumitTheme t) => weight ?? t.tokens.strokeWeight;

  static double? weightOf(IconSet set) => switch (set) {
        IconSet.regular => null,
        IconSet.engraved => 1.25,
        IconSet.bold => 2.0,
      };

  /// A name with case and punctuation dropped: `Direct select`,
  /// `direct-select` and `directSelect` are one icon.
  static String _key(String name) =>
      name.toLowerCase().replaceAll(RegExp('[^a-z0-9]'), '');

  /// Each glyph's name, by the glyph. The set's strings are constants, so the
  /// one a call site passes is the one in this map.
  static final Map<String, String> _names = {
    for (final e in LumitIcons.byName.entries) e.value: _key(e.key),
  };

  /// The person's own file for the icon called `name`, if there is one. For
  /// the few marks that are painted rather than drawn from the set.
  static String? own(String name) => _overrides[_key(name)];

  /// The SVG to draw for `glyph`, one of the [LumitIcons]: the person's own
  /// file if one is in the folder, else the glyph at the weight in force.
  static String resolve(String glyph, LumitTheme t, [double size = 16]) {
    final name = _names[glyph];
    final own = name == null ? null : _overrides[name];
    if (own != null) return own;
    final w = strokeFor(weightFor(t), size);
    final r = boxCorner(t);
    return _restyled.putIfAbsent((glyph, w, r), () => _restyle(glyph, w, r));
  }

  static double strokeFor(double weight, double size) {
    final px = size < 14
        ? math.max(1.0, weight * 5 / 6)
        : size > 20
            ? weight * size / 20
            : weight;
    return (px * 16 / size * 100).round() / 100;
  }

  static double boxCorner(LumitTheme t) =>
      (t.tokens.rSm * 0.75 - 2).clamp(0.0, 3.0);

  static final _rect = RegExp(r'<rect (?![^>]* rx=)([^>]*)>');
  static final _side = RegExp(r'(?:width|height)="([0-9.]+)"');

  static String _restyle(String glyph, double w, double r) {
    final out = glyph.replaceFirst('stroke-width="1.5"', 'stroke-width="$w"');
    if (r == 0) return out;
    return out.replaceAllMapped(_rect, (m) {
      var rx = r;
      for (final s in _side.allMatches(m[1]!)) {
        rx = math.min(rx, double.parse(s[1]!) / 4);
      }
      return '<rect rx="$rx" ${m[1]}>';
    });
  }

  /// Read every `<name>.svg` in [folder]; a missing folder is no icons.
  /// Whether anything changed, so a redraw happens only when it has to.
  static bool reload() {
    final before = Map.of(_overrides);
    _overrides.clear();
    // The style's icons first, so the person's own folder wins over them.
    for (final dir in under) {
      _overrides.addAll(_read(dir));
    }
    final own = folder == null ? const <String, String>{} : _read(folder!);
    _own = own.keys.toSet();
    _overrides.addAll(own);
    return !mapEquals(before, _overrides);
  }

  static List<String> under = const [];
  static Set<String> _own = const {};

  static Map<String, String> _read(String dir) {
    final found = <String, String>{};
    final d = Directory(dir);
    if (!d.existsSync()) return found;
    for (final entry in d.listSync()) {
      if (entry is! File || !entry.path.toLowerCase().endsWith('.svg')) {
        continue;
      }
      final name = entry.uri.pathSegments.last;
      final String text;
      try {
        text = entry.readAsStringSync();
      } on FileSystemException {
        // Locked, or not UTF-8: that icon keeps its usual drawing.
        continue;
      }
      if (text.contains('<svg')) {
        found[_key(name.substring(0, name.length - 4))] = text;
      }
    }
    // A file under the older name stands in for its glyph, unless the glyph
    // has a file of its own.
    for (final icon in LumitIcon.values) {
      final own = found[_key(icon.name)];
      final glyph = glyphOf(icon);
      final name = glyph == null ? null : _names[glyph];
      if (own != null &&
          name != null &&
          !_names.containsValue(_key(icon.name))) {
        found.putIfAbsent(name, () => own);
      }
    }
    return found;
  }

  static int get overrideCount => {
        ..._names.values,
        for (final icon in LumitIcon.values)
          if (glyphOf(icon) == null) _key(icon.name),
      }.intersection(_own).length;

  static final Map<String, bool> _keeps = {};

  /// Whether [svg] keeps its own colours rather than being tinted: it names
  /// one of the theme's, or draws in more than one, a gradient or a picture.
  /// `currentColor` counts as a colour, so a red dot beside tinted lines keeps
  /// its red.
  static bool keepsColours(String svg) => _keeps.putIfAbsent(svg, () {
        if (svg.contains('var(--') ||
            RegExp(r'<(linearGradient|radialGradient|image)\b').hasMatch(svg)) {
          return true;
        }
        final seen = <String>{};
        for (final m in RegExp(
                r'''(?:fill|stroke|color)\s*[:=]\s*["']?\s*([^;"'\s>)]+\)?)''',
                caseSensitive: false)
            .allMatches(svg)) {
          var v = m[1]!.toLowerCase();
          if (v == 'none' || v == 'transparent' || v.startsWith('url(')) {
            continue;
          }
          if (RegExp(r'^#[0-9a-f]{3}$').hasMatch(v)) {
            v = '#${v[1]}${v[1]}${v[2]}${v[2]}${v[3]}${v[3]}';
          }
          seen.add(v);
          if (seen.length > 1) return true;
        }
        return false;
      });

  static final Map<String, String> _themed = {};
  static LumitTheme? _themedFor;

  /// [svg] with each `var(--name)` in it, or `var(--name, #fallback)`, made
  /// the theme's colour of that name. A name the theme doesn't have takes
  /// the fallback, or the tint.
  static String themed(String svg, LumitTheme t) {
    if (!svg.contains('var(--')) return svg;
    if (!identical(_themedFor, t)) {
      _themed.clear();
      _themedFor = t;
    }
    return _themed.putIfAbsent(
        svg,
        () => svg.replaceAllMapped(
                RegExp(r'var\(\s*--([a-zA-Z0-9-]+)\s*(?:,\s*([^)]+))?\)'),
                (m) {
              final k = _key(m[1]!);
              for (final token in themeTokens) {
                if (_key(token.key) == k) return _hex(token.read(t));
              }
              return m[2]?.trim() ?? 'currentColor';
            }));
  }

  static String _hex(Color c) {
    int byte(double v) => (v * 255).round().clamp(0, 255);
    return 'rgba(${byte(c.r)},${byte(c.g)},${byte(c.b)},${c.a.toStringAsFixed(3)})';
  }
}
