import 'package:flutter/gestures.dart'
    show PointerSignalEvent, PointerScrollEvent;
import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../state/keymap.dart' show wheelDelta;
import '../theme/theme.dart';

class GraphCamera extends ValueNotifier<({Offset pan, double zoom})> {
  GraphCamera() : super((pan: Offset.zero, zoom: 1.0));

  Offset get pan => value.pan;
  double get zoom => value.zoom;
  set pan(Offset at) => value = (pan: at, zoom: zoom);

  Offset toCanvas(Offset local) => (local - pan) / zoom;

  bool wheel(PointerSignalEvent event) {
    if (event is! PointerScrollEvent) return false;
    final next = (zoom * (wheelDelta(event) > 0 ? 0.9 : 1.1)).clamp(0.2, 2.0);
    if (next == zoom) return false;
    final anchor = toCanvas(event.localPosition);
    value = (pan: event.localPosition - anchor * next, zoom: next);
    return true;
  }

  Widget viewport(Widget Function(Size) builder) => LayoutBuilder(
        builder: (_, box) => ListenableBuilder(
          listenable: this,
          builder: (_, __) => builder(box.biggest),
        ),
      );

  Widget transform(Widget child) => Transform(
        transform: Matrix4.identity()
          ..setEntry(0, 3, pan.dx)
          ..setEntry(1, 3, pan.dy)
          ..setEntry(0, 0, zoom)
          ..setEntry(1, 1, zoom),
        child: child,
      );

  Widget label(LumitTheme t, Key key) => ListenableBuilder(
        listenable: this,
        builder: (_, __) => Text(
          l10n.graphZoom((zoom * 100).round()),
          key: key,
          style: t.mono.copyWith(fontSize: 10, color: t.textMuted),
        ),
      );
}
