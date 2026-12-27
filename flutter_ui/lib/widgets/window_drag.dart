import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

typedef WindowPlace = ({Rect client, double scale});
typedef WindowHit = ({int view, Offset point, OverlayState overlay});

extension WindowCoordinates on WindowPlace {
  Offset toScreen(Offset position) => client.topLeft + position * scale;
  Offset fromScreen(Offset position) => (position - client.topLeft) / scale;
}

class WindowDrags extends InheritedWidget {
  final WindowHit? Function(int, Offset)? locate;

  const WindowDrags({super.key, required this.locate, required super.child});

  static WindowHit? target(Map<int, WindowPlace> places, int source, Offset at,
      OverlayState? Function(int) overlayFor) {
    final screen = places[source]?.toScreen(at);
    if (screen == null) return null;
    for (final MapEntry(key: view, value: place) in places.entries) {
      if (!place.client.contains(screen)) continue;
      if (view == source) return null;
      final overlay = overlayFor(view);
      if (overlay == null || !overlay.mounted) return null;
      return (view: view, point: place.fromScreen(screen), overlay: overlay);
    }
    return null;
  }

  static WindowDrags? of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<WindowDrags>();

  static WindowHit? at(BuildContext context, int view, Offset point) => context
      .getInheritedWidgetOfExactType<WindowDrags>()
      ?.locate
      ?.call(view, point);

  @override
  bool updateShouldNotify(WindowDrags oldWidget) => locate != oldWidget.locate;
}

mixin DragHitTesting on WidgetsBinding {
  int? _dropView;

  void updateDragIn(int view, Drag drag, DragUpdateDetails details) {
    _dropView = view;
    try {
      drag.update(details);
    } finally {
      _dropView = null;
    }
  }

  @override
  void hitTestInView(HitTestResult result, Offset position, int viewId) {
    final view = _dropView;
    _dropView = null;
    super.hitTestInView(result, position, view ?? viewId);
  }
}

class WindowDrag extends Drag {
  final Drag delegate;
  final int source;
  final WindowHit? Function(int, Offset) locate;
  final Widget feedback;
  final ValueNotifier<bool> away;
  final DragHitTesting binding;
  Offset position;
  Offset _last;
  DragUpdateDetails? original;
  WindowHit? remote;
  OverlayEntry? _entry;

  WindowDrag(this.delegate, this.source, this.locate, this.feedback, this.away,
      this.binding, this.position)
      : _last = position;

  @override
  void update(DragUpdateDetails details) {
    original = details;
    position += details.delta;
    final hit = locate(source, position);
    final point = hit?.point ?? position;
    final changed = remote?.overlay != hit?.overlay;
    remote = hit;
    if (changed) {
      _remove();
      away.value = hit != null;
      if (hit != null) {
        final entry = OverlayEntry(builder: _build);
        _entry = entry;
        hit.overlay.insert(entry);
      }
    } else {
      _entry?.markNeedsBuild();
    }
    final delta = point - _last;
    _last = point;
    binding.updateDragIn(
        hit?.view ?? source,
        delegate,
        DragUpdateDetails(
          sourceTimeStamp: details.sourceTimeStamp,
          delta: delta,
          globalPosition: point,
        ));
  }

  Widget _build(BuildContext context) {
    final hit = remote;
    if (hit == null || !hit.overlay.mounted) return const SizedBox.shrink();
    final box = hit.overlay.context.findRenderObject() as RenderBox;
    final at = box.globalToLocal(hit.point);
    return Positioned(
        left: at.dx,
        top: at.dy,
        child: IgnorePointer(child: ExcludeSemantics(child: feedback)));
  }

  void _remove() {
    _entry?.remove();
    _entry?.dispose();
    _entry = null;
  }

  @override
  void end(DragEndDetails details) {
    _remove();
    if (remote != null && !remote!.overlay.mounted) {
      delegate.cancel();
    } else {
      delegate.end(details);
    }
    away.value = false;
  }

  @override
  void cancel() {
    _remove();
    delegate.cancel();
    away.value = false;
  }
}
