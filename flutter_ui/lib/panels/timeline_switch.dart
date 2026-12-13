import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../state/timeline_columns.dart' show switchCellWidth;
import '../widgets/controls.dart';
import 'timeline_metrics_frb.dart' show wholePixelInset;

const double switchGlyphSize = 13;

class SwitchFace extends StatelessWidget {
  const SwitchFace({
    super.key,
    required this.on,
    required this.height,
    this.loud = false,
    this.resting = false,
    this.dim = false,
    required this.mark,
    this.offMark,
  });

  final bool on;
  final double height;
  final bool loud;
  final bool resting;
  final bool dim;
  final String mark;
  final String? offMark;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ink = dim
        ? t.textDisabled
        : on
            ? (loud ? t.textSecondary : t.textPrimary)
            : loud || !resting
                ? t.textDisabled
                : t.textDisabled.withValues(alpha: 0);
    final off = offMark;
    final drawn =
        on || off == null || off == mark ? glyphFor(mark, on: on) : off;
    return HoverMark(
      builder: (context, lit) {
        final lifted = on ? ink : Color.lerp(ink, t.textSecondary, lit)!;
        return SizedBox(
          width: switchCellWidth,
          height: height,
          child: Align(
            alignment: Alignment.topLeft,
            child: Padding(
              padding: EdgeInsets.only(
                left: wholePixelInset(switchCellWidth, switchGlyphSize),
                top: wholePixelInset(height, switchGlyphSize),
              ),
              child: GlyphSwap(
                glyph: on,
                drawn: drawn,
                size: switchGlyphSize,
                colour: lifted,
                child: glyph.LumitIcon(drawn,
                    size: switchGlyphSize, colour: lifted),
              ),
            ),
          ),
        );
      },
    );
  }
}
