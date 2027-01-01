
import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_panel.dart' show portInk;
import 'package:lumit_flutter/src/rust/api/graph.dart' show BridgePortType;
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/theme/theme_tokens.dart';

void main() {
  group('the token list', () {
    /// A theme file names its colours by these keys, so one renamed or dropped
    /// is a colour lost from every file already saved.
    test('covers every colour on the theme', () {
      final onTheStruct = <String>{
        'surface0', 'surface1', 'surface2', 'surface3', 'surface4',
        'textPrimary', 'textSecondary', 'textMuted', 'textDisabled',
        'hairline', 'hairlineStrong',
        'accent', 'accentHover', 'animated', 'success', 'warning', 'error',
        'cacheDisk',
        'marker',
        'timelineOutOfRange', 'selectionFill', 'room',
        'curve0', 'curve1', 'curve2', 'curve3',
        'waveformRest', 'waveformLow', 'waveformMid', 'waveformHigh',
        'layerFootage', 'layerSequence', 'layerPrecomp',
        'layerSolid', 'layerText', 'layerCamera',
        // Only in a theme file, never in the editor: the Viewer surround,
        // which stays neutral unless a file says otherwise, the socket
        // colours, whose legend follows them, and the label chips.
        'viewerSurround',
        'socketImage', 'socketNumber', 'socketColour', 'socketShape',
        'socketAudio',
        for (var i = 1; i <= LumitTheme.labelCount; i++) 'label$i',
      };
      final listed = themeTokens.map((t) => t.key).toSet();
      expect(listed, onTheStruct);
    });

    test('every token reads and writes its own field', () {
      const probe = Color(0xff123456);
      for (final token in themeTokens) {
        final changed = token.write(LumitTheme.dark(), probe);
        expect(token.read(changed), probe,
            reason: '${token.key} does not read back what it wrote');
        final others = themeTokens.where((o) => o.key != token.key);
        for (final other in others) {
          expect(other.read(changed), other.read(LumitTheme.dark()),
              reason: '${token.key} also moved ${other.key}');
        }
      }
    });
  });

  /// The token that says "this is animated or in hand" (15-DESIGN
  /// §3.1). Every scheme has to carry one — a keyframe diamond nobody can see
  /// is worse than no colour at all — and it has to hold against the panel it
  /// is drawn on, which on a light scheme means a much darker amber than the
  /// dark ramp's.
  group('the animated token', () {
    /// WCAG relative luminance, so "3:1" here means what it means everywhere
    /// else in the spec rather than a plain average.
    double luminance(Color c) {
      double channel(double v) => v <= 0.03928
          ? v / 12.92
          : math.pow((v + 0.055) / 1.055, 2.4) as double;
      return 0.2126 * channel(c.r) +
          0.7152 * channel(c.g) +
          0.0722 * channel(c.b);
    }

    double contrast(Color a, Color b) {
      final la = luminance(a), lb = luminance(b);
      return (math.max(la, lb) + 0.05) / (math.min(la, lb) + 0.05);
    }

    test('every scheme carries one that reads on its own panel', () {
      // Grey room is the one exception to the second check: amber dissolves
      // into its signal, so keyed and in hand share it and the keyframe's
      // shape says the rest.
      const oneSignal = {LumitColorScheme.greyRoom};
      for (final scheme in LumitColorScheme.values) {
        final t = scheme.build();
        expect(contrast(t.animated, t.surface1), greaterThanOrEqualTo(3.0),
            reason: '${scheme.name} draws keyframes it cannot show');
        if (oneSignal.contains(scheme)) {
          expect(t.animated, t.accent,
              reason: '${scheme.name} has one signal, not two');
          continue;
        }
        expect(t.animated, isNot(t.accent),
            reason: '${scheme.name} would say "keyed" and "in hand" alike');
      }
      expect(LumitTheme.dark().animated, const Color(0xffd8a24a));
    });

    test('a row on a wire says so in words that read', () {
      for (final scheme in LumitColorScheme.values) {
        final t = scheme.build();
        for (final ink in [
          t.warning,
          for (final type in BridgePortType.values) portInk(t, type),
        ]) {
          expect(contrast(t.readable(ink), t.surface1),
              greaterThanOrEqualTo(4.5),
              reason: scheme.name);
        }
        final number = portInk(t, BridgePortType.number);
        expect(t.readable(number) == number,
            scheme != LumitColorScheme.catppuccinLatte,
            reason: scheme.name);
      }
    });

    test('a switched-off value still reads, and reads quieter than a live one',
        () {
      for (final scheme in LumitColorScheme.values) {
        final t = scheme.build();
        for (final well in [t.surface0, t.surface1, t.surface2]) {
          final off = contrast(t.dimmed.textPrimary, well);
          expect(off, greaterThan(4.4), reason: scheme.name);
          expect(off, lessThan(contrast(t.textPrimary, well) * 0.75),
              reason: scheme.name);
        }
      }
    });
  });
}
