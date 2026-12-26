import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;
import 'package:flutter/widgets.dart';

Future<ui.Image?> decodeAssetTile(Uint8List bytes) async {
  if (bytes.isEmpty) return null;
  try {
    final codec = await ui.instantiateImageCodec(bytes);
    final frame = await codec.getNextFrame();
    codec.dispose();
    return frame.image;
  } catch (_) {
    return null;
  }
}

class AssetFramePainter extends CustomPainter {
  final ui.Image? picture;

  final int? frame;
  final int frames;

  AssetFramePainter({
    required this.picture,
    required this.frame,
    required this.frames,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final image = picture;
    if (image == null || size.isEmpty) return;
    final Rect source;
    if (frame case final f?) {
      final w = image.width / math.max(1, frames);
      source = Rect.fromLTWH(f * w, 0, w, image.height.toDouble());
    } else {
      source =
          Rect.fromLTWH(0, 0, image.width.toDouble(), image.height.toDouble());
    }
    final fit = source.width / source.height;
    final cell = size.width / size.height;
    final drawn = fit > cell
        ? Size(size.width, size.width / fit)
        : Size(size.height * fit, size.height);
    final target = Rect.fromCenter(
        center: size.center(Offset.zero),
        width: drawn.width,
        height: drawn.height);
    canvas.drawImageRect(
        image, source, target, Paint()..filterQuality = FilterQuality.medium);
  }

  @override
  bool shouldRepaint(AssetFramePainter old) =>
      old.picture != picture || old.frame != frame || old.frames != frames;
}
