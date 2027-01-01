import 'package:flutter/widgets.dart';

import '../src/rust/api.dart' show BridgeError;
import '../src/rust/api/composition.dart';
import '../src/rust/api/footage.dart' show BridgeSourceStreams;
import '../state/drag_payloads.dart';
import 'timeline_drop.dart' show TimelineFiles;
import 'viewer_shape_layer.dart' show ShapeSpace;

class ItemDropBoxes extends ChangeNotifier {
  Object? _data;
  List<Size> _sizes = const [];
  Offset? _at;

  void show(CompositionReference comp, Object data, Offset? at) {
    if (data != _data) {
      _data = data;
      _sizes = const [];
      _measure(comp, data);
    }
    if (at == _at) return;
    _at = at;
    notifyListeners();
  }

  void clear() {
    if (_data == null) return;
    _data = null;
    _sizes = const [];
    _at = null;
    notifyListeners();
  }

  Future<void> _measure(CompositionReference comp, Object data) async {
    final paths = data is TimelineFiles ? data.paths : const <String>[];
    final items = droppedProjectItems(data) ?? const [];
    if (paths.isEmpty && items.isEmpty ||
        sourceDragOf(data)?.streams == BridgeSourceStreams.audio) {
      return;
    }
    try {
      final sizes = await comp.dropSizes(items: items, paths: paths);
      if (_data != data) return;
      _sizes = [for (final (w, h) in sizes) Size(w, h)];
      notifyListeners();
    } on BridgeError {
      return;
    }
  }

  List<Rect> on(ShapeSpace space) {
    final at = _at;
    if (at == null) return const [];
    return [
      for (final size in _sizes)
        Rect.fromCenter(
            center: at,
            width: size.width * space.screenScale,
            height: size.height * space.screenScale),
    ];
  }
}

class ItemDropOutline extends CustomPainter {
  final ItemDropBoxes boxes;
  final ShapeSpace space;
  final Color colour;

  ItemDropOutline(this.boxes, this.space, this.colour) : super(repaint: boxes);

  @override
  void paint(Canvas canvas, Size size) {
    canvas.clipRect(Offset.zero & size);
    final fill = Paint()..color = colour.withValues(alpha: 0.06);
    final line = Paint()
      ..color = colour
      ..strokeWidth = 1.5
      ..style = PaintingStyle.stroke;
    for (final box in boxes.on(space).toSet()) {
      canvas
        ..drawRect(box, fill)
        ..drawRect(box, line);
    }
  }

  @override
  bool shouldRepaint(ItemDropOutline old) =>
      old.boxes != boxes || old.space != space || old.colour != colour;
}
