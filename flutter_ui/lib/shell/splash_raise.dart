import 'dart:ui' as ui;

import '../theme/brand.dart';

void paintRaised(
    ui.Canvas canvas, ui.Rect bounds, bool light, void Function() draw) {
  const ink = brandWordmarkInk;
  final reach = bounds.inflate(40);

  void shape(double alpha, {double dy = 0, ui.ImageFilter? filter}) {
    canvas.save();
    canvas.translate(0, dy);
    canvas.saveLayer(
        reach,
        ui.Paint()
          ..colorFilter = ui.ColorFilter.mode(
              ink.withValues(alpha: alpha), ui.BlendMode.srcIn)
          ..imageFilter = filter);
    draw();
    canvas.restore();
    canvas.restore();
  }

  shape(light ? 0.08 : 0.17,
      dy: 6, filter: ui.ImageFilter.blur(sigmaX: 9, sigmaY: 9));
  shape(light ? 0.09 : 0.19,
      dy: 1.5, filter: ui.ImageFilter.blur(sigmaX: 1.6, sigmaY: 1.6));
  shape(light ? 0.05 : 0.09,
      filter: ui.ImageFilter.dilate(radiusX: 0.8, radiusY: 0.8));

  canvas.saveLayer(reach, ui.Paint());
  draw();
  canvas.drawRect(
      bounds,
      ui.Paint()
        ..blendMode = ui.BlendMode.srcATop
        ..shader = ui.Gradient.linear(bounds.topCenter, bounds.bottomCenter, [
          ink.withValues(alpha: 0),
          ink.withValues(alpha: light ? 0 : 0.04),
        ], [
          0.35,
          1
        ]));
  canvas.saveLayer(reach, ui.Paint()..blendMode = ui.BlendMode.srcATop);
  shape(light ? 0 : 0.07);
  canvas.translate(0, -1.4);
  canvas.saveLayer(reach, ui.Paint()..blendMode = ui.BlendMode.dstOut);
  draw();
  canvas.restore();
  canvas.restore();
  canvas.restore();
}
