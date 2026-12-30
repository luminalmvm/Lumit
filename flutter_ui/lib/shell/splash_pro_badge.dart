import 'dart:math' as math;
import 'dart:ui' as ui;

import '../l10n/strings.dart';
import '../theme/brand.dart';
import '../theme/theme.dart';

void paintProPlate(ui.Canvas canvas, ui.Rect box, double radius,
    {double pass = 0, bool glow = true}) {
  final shape = ui.RRect.fromRectAndRadius(box, ui.Radius.circular(radius));
  if (glow) {
    canvas.drawRRect(
        shape,
        ui.Paint()
          ..color = brandKeyBlueLight.withValues(alpha: 0.26)
          ..maskFilter = const ui.MaskFilter.blur(ui.BlurStyle.outer, 5));
  }
  canvas.drawRRect(
      shape,
      ui.Paint()
        ..shader =
            ui.Gradient.linear(box.topLeft, box.bottomRight, brandProSweep));
  canvas.drawDRRect(
      shape,
      shape.deflate(0.75),
      ui.Paint()
        ..shader = ui.Gradient.linear(box.topCenter, box.bottomCenter, [
          brandWordmarkPaper.withValues(alpha: 0.75),
          brandWordmarkPaper.withValues(alpha: 0),
        ]));
  if (pass <= 0 || pass >= 1) return;
  final middle = ui.Offset(
      box.left + box.width * (pass * 2.4 - 0.7), box.center.dy);
  final half = ui.Offset(box.width * 0.35, box.height * 0.35);
  final clear = brandWordmarkPaper.withValues(alpha: 0);
  canvas.drawRRect(
      shape,
      ui.Paint()
        ..shader = ui.Gradient.linear(middle - half, middle + half,
            [clear, brandWordmarkPaper.withValues(alpha: 0.8), clear], [0, 0.5, 1]));
}

void paintSplashProBadge(ui.Canvas canvas, double left, double centre) {
  const size = 12.0;
  final lettering = (ui.ParagraphBuilder(ui.ParagraphStyle(
    maxLines: 1,
    fontFamily: LumitTheme.fontFamily,
    fontSize: size,
    fontWeight: ui.FontWeight.w600,
  ))
        ..pushStyle(ui.TextStyle(
          color: brandWordmarkInk,
          fontFamily: LumitTheme.fontFamily,
          fontFamilyFallback: LumitTheme.fontFamilyFallback,
          fontSize: size,
          fontWeight: ui.FontWeight.w600,
          letterSpacing: 0.8,
        ))
        ..addText(l10n.proTag.toUpperCase()))
      .build()
    ..layout(const ui.ParagraphConstraints(width: 120));
  final width = lettering.longestLine + 14, height = lettering.height + 6;
  final box = ui.Rect.fromLTWH(left, centre - height / 2, width, height);
  paintProPlate(canvas, box, math.min(4, height / 2));
  canvas.drawParagraph(
      lettering, ui.Offset(left + 7, box.top + (height - lettering.height) / 2));
}
