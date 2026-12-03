import 'dart:math' as math;
import 'dart:ui' as ui;

import '../l10n/strings.dart';
import '../theme/brand.dart';
import '../theme/theme.dart';

void paintSplashProBadge(ui.Canvas canvas, double left, double centre) {
  const size = 12.0;
  final label = l10n.proTag.toUpperCase();
  ui.TextStyle style(ui.Paint? paint) => ui.TextStyle(
        foreground: paint,
        color: paint == null ? brandWordmarkPaper : null,
        fontFamily: LumitTheme.fontFamily,
        fontFamilyFallback: LumitTheme.fontFamilyFallback,
        fontSize: size,
        fontWeight: ui.FontWeight.w600,
        letterSpacing: 0.8,
      );
  ui.Paragraph lay(ui.TextStyle s) => (ui.ParagraphBuilder(ui.ParagraphStyle(
        maxLines: 1,
        fontFamily: LumitTheme.fontFamily,
        fontSize: size,
        fontWeight: ui.FontWeight.w600,
      ))
        ..pushStyle(s)
        ..addText(label))
      .build()
    ..layout(const ui.ParagraphConstraints(width: 120));
  final probe = lay(style(null));
  final width = probe.longestLine + 14, height = probe.height + 6;
  final box = ui.Rect.fromLTWH(left, centre - height / 2, width, height);
  final sweep =
      ui.Gradient.linear(box.topLeft, box.bottomRight, brandProSweep);
  final round = ui.Radius.circular(math.min(4, height / 2));
  canvas.drawRRect(
      ui.RRect.fromRectAndRadius(box, round), ui.Paint()..shader = sweep);
  canvas.drawRRect(ui.RRect.fromRectAndRadius(box.deflate(1), round),
      ui.Paint()..color = brandWordmarkInk.withValues(alpha: 0.92));
  final lettering = lay(style(ui.Paint()..shader = sweep));
  canvas.drawParagraph(
      lettering, ui.Offset(left + 7, box.top + (height - lettering.height) / 2));
}
