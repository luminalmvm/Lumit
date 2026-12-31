import 'dart:collection';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import 'timeline_memory.dart';

typedef _PreviewKey = (String, int);
typedef _Cell = (_PreviewKey, Object, ui.Rect, ui.Rect, VoidCallback?);
typedef _Page = ({ui.Image image, int bytes, List<_PreviewKey> keys});

class CutZoomPreviews extends ChangeNotifier implements TimelinePool {
  CutZoomPreviews(this._memory);

  final TimelineMemory _memory;
  static const _maxWidth = 2048;
  static const _compact = 1.5;
  static const _labelled = 1.2;
  static final _logCompact = math.log(_compact);
  static final _logLabelled = math.log(_labelled);
  final _images =
      <_PreviewKey, ({Object source, ui.Image image, ui.Rect cell})>{};
  final _pages = Queue<_Page>();
  _Strip? _row;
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
    for (final page in _pages) {
      page.image.dispose();
    }
    _row?.recorder.endRecording().dispose();
    _row = null;
    _pages.clear();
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
    if (_pages.isEmpty) return false;
    final page = _pages.removeFirst();
    for (final id in page.keys) {
      if (_images[id]?.image == page.image) _images.remove(id);
    }
    bytes -= page.bytes;
    page.image.dispose();
    return true;
  }

  void flushOverlap(ui.Canvas canvas, double left) {
    if (_row case final row? when left < row.right) flush(canvas);
  }

  void flush(ui.Canvas canvas) {
    final row = _row;
    if (row == null) return;
    _row = null;
    final picture = row.recorder.endRecording();
    final image = picture.toImageSync(row.width, row.height);
    picture.dispose();
    final keys = <_PreviewKey>[];
    _pages.add((image: image, bytes: row.bytes, keys: keys));
    for (final (key, source, tile, box, overlay) in row.entries) {
      keys.add(key);
      _images[key] = (source: source, image: image, cell: tile);
      canvas.drawImageRect(image, tile, box, _paint);
      overlay?.call();
    }
  }

  void paint(ui.Canvas canvas, ui.Rect box, String id, Object source,
      void Function(ui.Canvas) draw,
      {VoidCallback? overlay}) {
    final fine = overlay != null;
    final step = fine ? _logLabelled : _logCompact;
    final key = (id, (math.log(box.width) / step).floor());
    if (_images[key] case final cached? when cached.source == source) {
      canvas.drawImageRect(cached.image, cached.cell, box, _paint);
      overlay?.call();
      return;
    }
    final w = (box.width * _scale * (fine ? _labelled : _compact)).ceil();
    final h = (box.height * _scale).ceil();
    if (_row case final row?
        when row.width + w + 2 > _maxWidth || row.height != h) {
      flush(canvas);
    }
    final cost = (_row == null ? 1024 : 0) + (w + 2) * h * 4 + 128;
    final limit = _memory.limit ~/ 8;
    if (w <= 0 || w + 2 > _maxWidth || h <= 0 || cost > limit) {
      draw(canvas);
      overlay?.call();
      return;
    }
    while ((bytes + cost > limit || cost > _memory.available) && evict()) {}
    if (bytes + cost > limit || cost > _memory.available) {
      draw(canvas);
      overlay?.call();
      return;
    }
    final row = _row ??= _Strip(h);
    final tile =
        ui.Rect.fromLTWH(row.width + 1.0, 0, w.toDouble(), h.toDouble());
    row.canvas
      ..save()
      ..clipRect(tile, doAntiAlias: false)
      ..translate(tile.left, 0)
      ..scale(w / box.width, h / box.height)
      ..translate(-box.left, -box.top);
    draw(row.canvas);
    row.canvas.restore();
    row.entries.add((key, source, tile, box, overlay));
    row.width += w + 2;
    row.right = box.right;
    row.bytes += cost;
    bytes += cost;
  }
}

class _Strip {
  _Strip(this.height);

  final int height;
  final entries = <_Cell>[];
  final recorder = ui.PictureRecorder();
  late final canvas = ui.Canvas(recorder);
  double right = 0;
  int width = 0;
  int bytes = 0;
}
