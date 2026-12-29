import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import 'timeline_memory.dart';

class CutZoomPreviews extends ChangeNotifier implements TimelinePool {
  CutZoomPreviews(this._memory);

  final TimelineMemory _memory;
  static const _step = 1.5;
  static final _logStep = math.log(_step);
  final _images = <(String, int), _Preview>{};
  final _paint = ui.Paint()
    ..filterQuality = ui.FilterQuality.low
    ..isAntiAlias = false;
  double _scale = 0;
  bool get active => _scale > 0;
  @override
  int bytes = 0;

  void begin(double pixelRatio) {
    if (active) return;
    _memory.add(this);
    _scale = pixelRatio;
  }

  void end({bool repaint = true}) {
    if (!active) return;
    _memory.remove(this);
    _scale = 0;
    for (final preview in _images.values) {
      preview.image.dispose();
    }
    _images.clear();
    bytes = 0;
    if (repaint) notifyListeners();
  }

  @override
  void dispose() {
    end(repaint: false);
    super.dispose();
  }

  @override
  bool evict() {
    if (_images.isEmpty) return false;
    _remove(_images.keys.first);
    return true;
  }

  void _remove((String, int) id) {
    final old = _images.remove(id)!;
    bytes -= old.bytes;
    old.image.dispose();
  }

  void paint(ui.Canvas canvas, ui.Rect box, String id, Object source,
      void Function(ui.Canvas) draw) {
    final key = (id, (math.log(box.width) / _logStep).floor());
    var preview = _images[key];
    if (preview == null || preview.source != source) {
      if (preview != null) _remove(key);
      final x = _scale * _step;
      final w = (box.width * x).ceil();
      final h = (box.height * _scale).ceil();
      final cost = 1024 + w * h * 4;
      final limit = _memory.limit ~/ 8;
      if (w <= 0 || h <= 0 || cost > limit) {
        draw(canvas);
        return;
      }
      while ((bytes + cost > limit || cost > _memory.available) && evict()) {}
      if (cost > _memory.available) {
        draw(canvas);
        return;
      }
      final recorder = ui.PictureRecorder();
      draw(ui.Canvas(recorder)
        ..scale(w / box.width, h / box.height)
        ..translate(-box.left, -box.top));
      final picture = recorder.endRecording();
      final image = picture.toImageSync(w, h);
      picture.dispose();
      preview = _images[key] = _Preview(source, cost, image);
      bytes += cost;
    }
    final image = preview.image;
    canvas.drawImageRect(
        image,
        ui.Rect.fromLTWH(0, 0, image.width.toDouble(), image.height.toDouble()),
        box,
        _paint);
  }
}

class _Preview {
  const _Preview(this.source, this.bytes, this.image);
  final Object source;
  final int bytes;
  final ui.Image image;
}
